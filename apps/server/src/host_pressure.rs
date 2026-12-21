//! Whether the machine runs short of memory or disk, after t3code's
//! `HostResources.ts`: its levels, and its margins for leaving one (so a
//! level does not flicker). Sampled every few seconds while a client listens,
//! and once when an agent asks.
//!
//! Memory is what the system says of itself: macOS' own pressure level, and
//! on Linux the share of time tasks waited for memory (PSI). On Windows, and
//! on a Linux without PSI, only the disk is watched. t3code's CPU and I/O
//! kinds are left out.

use crate::time_fmt::now_millis;
use domovoi_model::typed::{HostPressure, HostPressureLevel, HostPressureSevereSince};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, OnceLock};
use std::time::Duration;
use tokio::sync::watch;

const INTERVAL: Duration = Duration::from_secs(5);
/// Nobody listened for longer than this: a problem may have cleared and come
/// back, so it counts as a new one.
const EPISODE_GAP_MS: i64 = 30_000;
/// A level is left only well below where it was entered.
const EXIT_RATIO: f64 = 0.4;
const GIB: u64 = 1 << 30;

/// Where Domovoi keeps its data and worktrees, set once at start.
static FOLDERS: OnceLock<Vec<PathBuf>> = OnceLock::new();

#[derive(Default)]
struct Monitor {
    sampled_at: i64,
    /// A task is sampling for the listeners.
    running: bool,
}

static MONITOR: LazyLock<parking_lot::Mutex<Monitor>> = LazyLock::new(Default::default);
static CURRENT: LazyLock<watch::Sender<HostPressure>> =
    LazyLock::new(|| watch::channel(HostPressure::default()).0);

/// What one look at the machine found; `None` is what it could not read.
#[derive(Debug, Clone, Copy, Default)]
struct Sample {
    /// Linux: percent of the last 10 s in which some, or all, tasks waited for memory.
    memory_some: Option<f64>,
    memory_full: Option<f64>,
    /// macOS `kern.memorystatus_vm_pressure_level`: 1 normal, 2 warning, 4 critical.
    darwin_memory: Option<i32>,
    /// The fullest of Domovoi's volumes: bytes free, and its size where known.
    disk: Option<(u64, Option<u64>)>,
}

pub fn set_folders(folders: Vec<PathBuf>) {
    let _ = FOLDERS.set(folders);
}

/// The pressure as it changes, starting with the latest known.
pub fn subscribe() -> watch::Receiver<HostPressure> {
    let receiver = CURRENT.subscribe();
    let mut monitor = MONITOR.lock();
    if !monitor.running {
        monitor.running = true;
        drop(monitor);
        tokio::spawn(async {
            loop {
                refresh().await;
                tokio::time::sleep(INTERVAL).await;
                let mut monitor = MONITOR.lock();
                if CURRENT.receiver_count() == 0 {
                    monitor.running = false;
                    return;
                }
            }
        });
    }
    receiver
}

/// The pressure now: the latest sample, or a new one when that is old.
pub async fn read() -> HostPressure {
    let age = now_millis() - MONITOR.lock().sampled_at;
    if age > 2 * INTERVAL.as_millis() as i64 {
        refresh().await;
    }
    CURRENT.borrow().clone()
}

/// The pressure as last sampled, for a note that must not wait.
pub fn latest() -> HostPressure {
    let age = now_millis() - MONITOR.lock().sampled_at;
    if age > EPISODE_GAP_MS {
        return HostPressure::default();
    }
    CURRENT.borrow().clone()
}

async fn refresh() {
    // A stalled network volume must not hold up a worker of the runtime.
    let Ok(sample) = tokio::task::spawn_blocking(look).await else {
        return;
    };
    let now = now_millis();
    let gap = {
        let mut monitor = MONITOR.lock();
        let gap = now - monitor.sampled_at;
        monitor.sampled_at = now;
        gap
    };
    CURRENT.send_if_modified(|current| {
        let before = if gap > EPISODE_GAP_MS {
            HostPressure::default()
        } else {
            current.clone()
        };
        let next = advance(&before, &sample, now);
        let changed = *current != next;
        *current = next;
        changed
    });
}

fn advance(before: &HostPressure, sample: &Sample, now: i64) -> HostPressure {
    let memory = memory_level(before.memory, sample);
    let disk = match sample.disk {
        Some((free, total)) => disk_level(before.disk, free, total),
        None => before.disk,
    };
    let since = |level: HostPressureLevel, before: Option<u64>| {
        (level == HostPressureLevel::Severe).then(|| before.unwrap_or(now as u64))
    };
    HostPressure {
        memory,
        disk,
        disk_free_bytes: sample.disk.map(|(free, _)| roughly(free)),
        severe_since: HostPressureSevereSince {
            memory: since(memory, before.severe_since.memory),
            disk: since(disk, before.severe_since.disk),
        },
    }
}

fn memory_level(before: HostPressureLevel, sample: &Sample) -> HostPressureLevel {
    let darwin = sample.darwin_memory.map(|level| match level {
        4.. => HostPressureLevel::Severe,
        2.. => HostPressureLevel::Elevated,
        _ => HostPressureLevel::None,
    });
    let some = sample
        .memory_some
        .map(|share| grade(before, share, 10.0, f64::INFINITY));
    let full = sample
        .memory_full
        .map(|share| grade(before, share, 2.0, 10.0));
    // Nothing could be read: the level stays as it was.
    [darwin, some, full]
        .into_iter()
        .flatten()
        .max()
        .unwrap_or(before)
}

fn grade(before: HostPressureLevel, value: f64, elevated: f64, severe: f64) -> HostPressureLevel {
    let holds = |level: HostPressureLevel, threshold: f64| {
        value
            >= if before >= level {
                threshold * EXIT_RATIO
            } else {
                threshold
            }
    };
    if holds(HostPressureLevel::Severe, severe) {
        HostPressureLevel::Severe
    } else if holds(HostPressureLevel::Elevated, elevated) {
        HostPressureLevel::Elevated
    } else {
        HostPressureLevel::None
    }
}

fn disk_level(before: HostPressureLevel, free: u64, total: Option<u64>) -> HostPressureLevel {
    let below = |level: HostPressureLevel, most: u64, percent: u64| {
        let limit = total.map_or(most, |total| most.min(total / 100 * percent));
        free < if before >= level {
            limit / 4 * 5
        } else {
            limit
        }
    };
    if below(HostPressureLevel::Severe, 5 * GIB, 5) {
        HostPressureLevel::Severe
    } else if below(HostPressureLevel::Elevated, 20 * GIB, 15) {
        HostPressureLevel::Elevated
    } else {
        HostPressureLevel::None
    }
}

/// Up to an eighth coarser, so ordinary use does not send every sample.
fn roughly(bytes: u64) -> u64 {
    let step = 1u64 << bytes.max(1).ilog2().saturating_sub(3).max(20);
    bytes / step * step
}

fn look() -> Sample {
    let mut sample = Sample {
        darwin_memory: darwin_memory(),
        disk: FOLDERS
            .get()
            .into_iter()
            .flatten()
            .filter_map(|folder| space(folder))
            .min_by_key(|(free, _)| *free),
        ..Sample::default()
    };
    if cfg!(target_os = "linux")
        && let Ok(psi) = std::fs::read_to_string("/proc/pressure/memory")
    {
        sample.memory_some = psi_average(&psi, "some");
        sample.memory_full = psi_average(&psi, "full");
    }
    sample
}

/// A PSI file's `avg10` of a kind, in percent.
fn psi_average(text: &str, kind: &str) -> Option<f64> {
    text.lines()
        .find_map(|line| line.strip_prefix(kind))?
        .split_whitespace()
        .find_map(|field| field.strip_prefix("avg10="))?
        .parse()
        .ok()
}

#[cfg(target_os = "macos")]
fn darwin_memory() -> Option<i32> {
    let mut level: libc::c_int = 0;
    let mut size = std::mem::size_of_val(&level);
    // SAFETY: a NUL-terminated name, and an out value of the size given.
    let failed = unsafe {
        libc::sysctlbyname(
            c"kern.memorystatus_vm_pressure_level".as_ptr(),
            (&raw mut level).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    (failed == 0).then_some(level)
}

#[cfg(not(target_os = "macos"))]
fn darwin_memory() -> Option<i32> {
    None
}

/// Bytes free for this user on `folder`'s volume, and the volume's size.
#[cfg(unix)]
fn space(folder: &Path) -> Option<(u64, Option<u64>)> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(folder.as_os_str().as_bytes()).ok()?;
    // SAFETY: all zeros is a statvfs.
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `path` is a NUL-terminated string and `stat` a statvfs to fill.
    let read = unsafe { libc::statvfs(path.as_ptr(), &mut stat) } == 0;
    read.then(|| {
        let block = stat.f_frsize as u64;
        (
            stat.f_bavail as u64 * block,
            Some(stat.f_blocks as u64 * block),
        )
    })
}

#[cfg(windows)]
fn space(folder: &Path) -> Option<(u64, Option<u64>)> {
    crate::win::free_space(folder).map(|free| (free, None))
}

#[cfg(test)]
mod tests {
    use super::*;
    use HostPressureLevel::{Elevated, None as Calm, Severe};

    #[test]
    fn a_level_is_left_well_below_where_it_was_entered() {
        let full = |share| Sample {
            memory_full: Some(share),
            ..Sample::default()
        };
        assert_eq!(memory_level(Calm, &full(1.9)), Calm);
        assert_eq!(memory_level(Calm, &full(9.0)), Elevated);
        assert_eq!(memory_level(Calm, &full(10.0)), Severe);
        assert_eq!(memory_level(Severe, &full(5.0)), Severe);
        assert_eq!(memory_level(Severe, &full(3.0)), Elevated);
        assert_eq!(memory_level(Elevated, &full(0.5)), Calm);
        // Unread: as it was.
        assert_eq!(memory_level(Severe, &Sample::default()), Severe);
        let darwin = |level| Sample {
            darwin_memory: Some(level),
            ..Sample::default()
        };
        assert_eq!(memory_level(Severe, &darwin(1)), Calm);
        assert_eq!(memory_level(Calm, &darwin(4)), Severe);

        let total = Some(1000 * GIB);
        assert_eq!(disk_level(Calm, 25 * GIB, total), Calm);
        assert_eq!(disk_level(Calm, 19 * GIB, total), Elevated);
        assert_eq!(disk_level(Calm, 4 * GIB, total), Severe);
        assert_eq!(disk_level(Severe, 6 * GIB, total), Severe);
        assert_eq!(disk_level(Severe, 7 * GIB, total), Elevated);
        // A small volume is not short for being small.
        assert_eq!(disk_level(Calm, 4 * GIB, Some(20 * GIB)), Calm);
    }

    #[test]
    fn a_problem_keeps_its_start_until_it_ends() {
        let disk = |free| Sample {
            disk: Some((free, Some(1000 * GIB))),
            ..Sample::default()
        };
        let first = advance(&HostPressure::default(), &disk(GIB), 1_000);
        assert_eq!(first.severe_since.disk, Some(1_000));
        let second = advance(&first, &disk(2 * GIB), 6_000);
        assert_eq!(second.severe_since.disk, Some(1_000));
        let over = advance(&second, &disk(500 * GIB), 11_000);
        assert_eq!((over.disk, over.severe_since.disk), (Calm, None));
        let again = advance(&over, &disk(GIB), 16_000);
        assert_eq!(again.severe_since.disk, Some(16_000));
    }

    #[test]
    fn the_machine_is_read() {
        let psi = "some avg10=12.50 avg60=3.00 avg300=1.00 total=1\nfull avg10=2.25 avg60=0.00 avg300=0.00 total=1\n";
        assert_eq!(psi_average(psi, "some"), Some(12.5));
        assert_eq!(psi_average(psi, "full"), Some(2.25));
        assert!(space(&std::env::temp_dir()).is_some_and(|(free, _)| free > 0));
        if cfg!(target_os = "macos") {
            assert!(darwin_memory().is_some_and(|level| level >= 1));
        }
    }
}
