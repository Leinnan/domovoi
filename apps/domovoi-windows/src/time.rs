//! The time of day on this machine, for when a turn ran, and how long ago
//! something was.

use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
use windows_sys::Win32::System::Time::{FileTimeToSystemTime, SystemTimeToTzSpecificLocalTime};

/// Between 1601 (where Windows counts from) and 1970, in milliseconds.
const EPOCH_GAP_MS: i64 = 11_644_473_600_000;

/// `unix_ms` as this machine's clock shows it, `14:02`, with the daylight
/// saving of that day. `None` for no time (0) or one Windows cannot place.
pub fn local_clock(unix_ms: i64) -> Option<String> {
    if unix_ms <= 0 {
        return None;
    }
    let ticks = unix_ms.checked_add(EPOCH_GAP_MS)?.checked_mul(10_000)? as u64;
    let file = FILETIME { dwLowDateTime: ticks as u32, dwHighDateTime: (ticks >> 32) as u32 };
    // SAFETY: plain value conversions into structs that live on this stack.
    let local = unsafe {
        let (mut utc, mut local): (SYSTEMTIME, SYSTEMTIME) = (std::mem::zeroed(), std::mem::zeroed());
        if FileTimeToSystemTime(&raw const file, &raw mut utc) == 0 || SystemTimeToTzSpecificLocalTime(std::ptr::null(), &raw const utc, &raw mut local) == 0 {
            return None;
        }
        local
    };
    Some(format!("{:02}:{:02}", local.wHour, local.wMinute))
}

/// The clock time of a moment given as RFC 3339 (`2026-11-26T14:02:00Z`), as `local_clock` has it.
pub fn clock_of(rfc3339: &str) -> Option<String> {
    local_clock(rfc3339.parse::<jiff::Timestamp>().ok()?.as_millisecond())
}

/// When a scheduled task runs next: the core's relative `next_run` ("in 3h")
/// with the clock time of `next_run_at`; `None` when it has no next run.
pub fn next_run_label(next_run: &str, next_run_at: &str) -> Option<String> {
    let relative = next_run.split('·').next().map(str::trim).filter(|r| !r.is_empty() && *r != "—");
    match (relative, clock_of(next_run_at)) {
        (None, clock) => clock,
        (Some("now"), _) => Some("now".into()),
        (Some(relative), None) => Some(relative.to_owned()),
        (Some(relative), Some(clock)) => Some(format!("{relative} · {clock}")),
    }
}

/// When a scheduled task last ran, from the core's `last_run_age` (`2h`,
/// `now`): "2h ago", "just now"; `None` when it never has.
pub fn last_run_ago(age: &str) -> Option<String> {
    match age {
        "" => None,
        "now" => Some("just now".into()),
        age => Some(format!("{age} ago")),
    }
}

/// How long ago a moment given as RFC 3339 was: "just now", "5m ago",
/// "3h ago", "2d ago"; `None` when it doesn't parse.
pub fn ago(rfc3339: &str) -> Option<String> {
    let at = rfc3339.parse::<jiff::Timestamp>().ok()?;
    Some(ago_from(at.as_second(), jiff::Timestamp::now().as_second()))
}

fn ago_from(at: i64, now: i64) -> String {
    match now - at {
        ..60 => "just now".into(),
        secs @ 60..3600 => format!("{}m ago", secs / 60),
        secs @ 3600..86_400 => format!("{}h ago", secs / 3600),
        secs => format!("{}d ago", secs / 86_400),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_reads_as_hours_and_minutes_and_none_is_none() {
        assert_eq!(local_clock(0), None);
        assert_eq!(clock_of("2023-11-14T22:13:20Z"), local_clock(1_700_000_000_000));
        assert_eq!(clock_of("soon"), None);
        let clock = local_clock(1_700_000_000_000).expect("a time in 2023");
        assert_eq!(clock.len(), 5);
        assert_eq!(clock.as_bytes()[2], b':');
        // Two minutes on, the minutes are two on (whatever the time zone).
        let later = local_clock(1_700_000_120_000).expect("two minutes later");
        let minutes = |c: &str| c[3..].parse::<u32>().expect("minutes");
        assert_eq!((minutes(&clock) + 2) % 60, minutes(&later));
    }

    #[test]
    fn task_runs_and_ages_read_as_words() {
        assert_eq!(next_run_label("—", ""), None);
        assert_eq!(next_run_label("in 3h", ""), Some("in 3h".into()));
        assert_eq!(next_run_label("now", "2023-11-14T22:13:20Z"), Some("now".into()));
        assert_eq!(next_run_label("in 3h · daily", "2023-11-14T22:13:20Z"), Some(format!("in 3h · {}", clock_of("2023-11-14T22:13:20Z").expect("a time"))));
        assert_eq!(last_run_ago(""), None);
        assert_eq!(last_run_ago("now"), Some("just now".into()));
        assert_eq!(last_run_ago("2h"), Some("2h ago".into()));
        assert_eq!(ago_from(1_000, 1_030), "just now");
        assert_eq!(ago_from(1_000, 1_300), "5m ago");
        assert_eq!(ago_from(0, 3 * 3600), "3h ago");
        assert_eq!(ago_from(0, 2 * 86_400), "2d ago");
        assert_eq!(ago("soon"), None);
    }
}
