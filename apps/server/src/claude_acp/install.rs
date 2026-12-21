//! Domovoi's install of `claude-agent-acp`, for `provider.install.*`.
//!
//! - One release is installed: the one `defaults/claude-acp.json` names for
//!   this platform, with the checksum recorded there. It changes only with
//!   Domovoi, so the adapter a server runs is the one this build was tested
//!   with; nothing is taken from a "latest" channel.
//! - The archive is downloaded from the adapter's GitHub releases, its
//!   SHA-256 checked, and unpacked: two files, the adapter and the `claude`
//!   it starts, kept side by side. It is run once (`--version`) before it
//!   becomes the active one.
//! - Releases live under `<userdata>/tools/claude-acp/<platform>/versions/`,
//!   and `active.json` names the one in use, replaced at once: a failed
//!   update leaves the previous one running.
//! - Running agents hold a lease on the install, which is not removed under them.
//!
//! `DOMOVOI_CLAUDE_ACP_BINARY` names an adapter to run instead (it then finds
//! its own `claude` beside it). `DOMOVOI_CLAUDE_ACP_MANIFEST` names another
//! manifest file, for tests.

#![expect(
    clippy::disallowed_types,
    clippy::disallowed_macros,
    reason = "the release manifest and the install's own JSON records"
)]

use crate::config_failure::Failure;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::Duration;

/// Names an adapter executable to run instead of the installed one.
pub const BINARY_ENV: &str = "DOMOVOI_CLAUDE_ACP_BINARY";
const MANIFEST_ENV: &str = "DOMOVOI_CLAUDE_ACP_MANIFEST";
const MAX_DOWNLOAD_BYTES: u64 = 768 * 1024 * 1024;
const DOWNLOAD_TIMEOUT: Duration = Duration::from_secs(45 * 60);
const VALIDATION_TIMEOUT: Duration = Duration::from_secs(90);

/// The release this build runs, per platform.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Manifest {
    pub version: String,
    /// Where releases are downloaded from: `<releases>/v<version>/<archive>`.
    pub releases: String,
    pub platforms: BTreeMap<String, PlatformRelease>,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct PlatformRelease {
    pub archive: String,
    pub sha256: String,
}

/// The bundled manifest (or the one `DOMOVOI_CLAUDE_ACP_MANIFEST` names).
pub fn manifest() -> Manifest {
    let bundled = || {
        serde_json::from_str(include_str!("../../defaults/claude-acp.json"))
            .expect("the bundled manifest is valid")
    };
    match std::env::var(MANIFEST_ENV)
        .ok()
        .filter(|p| !p.trim().is_empty())
    {
        Some(path) => std::fs::read_to_string(path)
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_else(bundled),
        None => bundled(),
    }
}

/// A musl Linux (its loader is there).
fn musl() -> bool {
    cfg!(target_os = "linux")
        && ["/lib/libc.musl-aarch64.so.1", "/lib/libc.musl-x86_64.so.1"]
            .iter()
            .any(|p| Path::new(p).exists())
}

/// This machine as the manifest names platforms (`darwin-aarch64`, `linux-x86_64-musl`, `windows-x86_64`).
pub fn platform() -> String {
    platform_name(std::env::consts::OS, std::env::consts::ARCH, musl())
}

fn platform_name(os: &str, arch: &str, musl: bool) -> String {
    let os = if os == "macos" { "darwin" } else { os };
    format!(
        "{os}-{arch}{}",
        if os == "linux" && musl { "-musl" } else { "" }
    )
}

/// The adapter's file name here, and that of the `claude` beside it.
fn executables() -> (&'static str, &'static str) {
    if cfg!(windows) {
        ("claude-agent-acp.exe", "claude.exe")
    } else {
        ("claude-agent-acp", "claude")
    }
}

/// The release for this platform.
#[derive(Debug, Clone, PartialEq)]
struct Release {
    version: String,
    url: String,
    sha256: String,
}

fn release_of(manifest: &Manifest, platform: &str) -> Option<Release> {
    let p = manifest.platforms.get(platform)?;
    let version_ok = !manifest.version.is_empty()
        && manifest
            .version
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'));
    let archive_ok = !p.archive.is_empty()
        && p.archive
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'));
    let sha_ok = p.sha256.len() == 64 && p.sha256.chars().all(|c| c.is_ascii_hexdigit());
    (version_ok && archive_ok && sha_ok).then(|| Release {
        version: manifest.version.clone(),
        url: format!(
            "{}/v{}/{}",
            manifest.releases.trim_end_matches('/'),
            manifest.version,
            p.archive
        ),
        sha256: p.sha256.to_lowercase(),
    })
}

fn release() -> Result<Release, String> {
    let platform = platform();
    release_of(&manifest(), &platform).ok_or_else(|| format!("There is no Claude runtime for {platform}. Start the server with {BINARY_ENV}=/path/to/claude-agent-acp to use one you installed."))
}

// ---------------------------------------------------------------------------
// Where installs are
// ---------------------------------------------------------------------------

/// The install's folder of a server whose data is in `userdata`.
fn root_under(userdata: &Path) -> PathBuf {
    userdata.join("tools").join("claude-acp").join(platform())
}

fn root() -> PathBuf {
    root_under(&crate::antigravity::state_dir())
}

/// An installed release's record (`.install-complete.json`): its version, executable and size.
fn record(version_dir: &Path) -> Option<(String, String, u64)> {
    let v: Value = serde_json::from_str(
        &std::fs::read_to_string(version_dir.join(".install-complete.json")).ok()?,
    )
    .ok()?;
    Some((
        v["version"].as_str()?.to_owned(),
        v["executable"]["name"].as_str()?.to_owned(),
        v["executable"]["bytes"].as_u64()?,
    ))
}

/// The active release: its folder, version and adapter, checked whole.
fn active() -> Option<(PathBuf, String, PathBuf)> {
    active_in(&root())
}

fn active_in(root: &Path) -> Option<(PathBuf, String, PathBuf)> {
    let pointer: Value =
        serde_json::from_str(&std::fs::read_to_string(root.join("active.json")).ok()?).ok()?;
    let id = pointer["releaseId"].as_str().filter(|id| {
        !id.is_empty()
            && id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
    })?;
    let dir = root.join("versions").join(id);
    let (version, name, bytes) = record(&dir)?;
    let exe = dir.join(&name);
    let meta = std::fs::metadata(&exe).ok()?;
    (meta.len() == bytes
        && crate::providers::is_executable(&exe)
        && dir.join(executables().1).is_file())
    .then_some((dir, version, exe))
}

/// The adapter named by `DOMOVOI_CLAUDE_ACP_BINARY`, when one is.
fn overridden() -> Option<Result<PathBuf, String>> {
    let given = std::env::var(BINARY_ENV)
        .ok()
        .filter(|v| !v.trim().is_empty())?;
    let given = crate::util::expand_home(given.trim());
    Some(match crate::providers::runnable(Path::new(&given)) {
        Some(p) => Ok(crate::providers::resolve(p)),
        None => Err(format!(
            "The Claude runtime was not found at {given} ({BINARY_ENV} names it)."
        )),
    })
}

/// What tells the user the runtime is missing.
pub const NOT_INSTALLED: &str =
    "Claude's runtime is not installed. Install it in Settings → Providers.";

/// The adapter to run: the one `DOMOVOI_CLAUDE_ACP_BINARY` names, else the installed one.
pub fn executable() -> Result<PathBuf, String> {
    match overridden() {
        Some(named) => named,
        None => active()
            .map(|(_, _, exe)| exe)
            .ok_or_else(|| NOT_INSTALLED.to_owned()),
    }
}

/// [`executable`] of the server whose data is in `userdata`, for a command
/// that is not that server (`doctor`).
pub fn executable_under(userdata: &Path) -> Result<PathBuf, String> {
    match overridden() {
        Some(named) => named,
        None => active_in(&root_under(userdata))
            .map(|(_, _, exe)| exe)
            .ok_or_else(|| NOT_INSTALLED.to_owned()),
    }
}

// ---------------------------------------------------------------------------
// The installation's state
// ---------------------------------------------------------------------------

/// `ProviderInstallState` of the Claude driver.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstallState {
    pub driver: &'static str,
    pub operation_id: Option<String>,
    pub phase: &'static str,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
    /// The release this build runs (or is installing).
    pub version: Option<String>,
    pub installed_version: Option<String>,
    pub executable_path: Option<String>,
    pub source: Option<&'static str>,
    pub can_remove: bool,
    pub message: Option<String>,
}

impl InstallState {
    fn running(&self) -> bool {
        matches!(self.phase, "downloading" | "extracting" | "verifying")
    }
}

fn idle_state() -> InstallState {
    let installed = active();
    let custom = overridden().and_then(Result::ok);
    InstallState {
        driver: crate::providers::CLAUDE,
        operation_id: None,
        phase: "idle",
        downloaded_bytes: 0,
        total_bytes: None,
        version: release().ok().map(|r| r.version),
        installed_version: installed.as_ref().map(|(_, v, _)| v.clone()),
        executable_path: custom
            .as_ref()
            .or(installed.as_ref().map(|(_, _, e)| e))
            .map(|e| e.to_string_lossy().into_owned()),
        source: if custom.is_some() {
            Some("custom")
        } else {
            installed.as_ref().map(|_| "managed")
        },
        can_remove: root().exists(),
        message: None,
    }
}

fn state() -> &'static tokio::sync::watch::Sender<InstallState> {
    static STATE: OnceLock<tokio::sync::watch::Sender<InstallState>> = OnceLock::new();
    STATE.get_or_init(|| tokio::sync::watch::Sender::new(idle_state()))
}

fn update(change: impl FnOnce(&mut InstallState)) {
    state().send_modify(change);
    crate::providers::CLAUDE_COMMANDS_CHANGED.notify_one();
}

/// The install under way (its operation and task).
static RUNNING: Mutex<Option<(String, tokio::task::AbortHandle)>> = Mutex::new(None);

/// Whether an installation is under way.
pub fn busy() -> bool {
    state().borrow().running()
}

pub fn current() -> InstallState {
    state().borrow().clone()
}

/// Every state from now on.
pub fn subscribe() -> impl futures::Stream<Item = InstallState> + Send + 'static {
    let mut rx = state().subscribe();
    async_stream::stream! {
        loop {
            let s = rx.borrow_and_update().clone();
            yield s;
            if rx.changed().await.is_err() {
                break;
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Leases: running agents of the install
// ---------------------------------------------------------------------------

static LEASES: Mutex<Option<HashMap<PathBuf, usize>>> = Mutex::new(None);

/// An agent runs from the install while this is held.
#[derive(Debug)]
pub struct Lease(PathBuf);

impl Drop for Lease {
    fn drop(&mut self) {
        let mut leases = crate::util::locked(&LEASES);
        if let Some(n) = leases.get_or_insert_with(HashMap::new).get_mut(&self.0) {
            *n = n.saturating_sub(1);
        }
    }
}

/// A lease when `exe` is inside the install.
pub fn acquire(exe: &Path) -> Option<Lease> {
    let root = std::fs::canonicalize(root()).ok()?;
    let exe = std::fs::canonicalize(exe).ok()?;
    if !exe.starts_with(&root) {
        return None;
    }
    *crate::util::locked(&LEASES)
        .get_or_insert_with(HashMap::new)
        .entry(exe.clone())
        .or_default() += 1;
    Some(Lease(exe))
}

fn leased() -> bool {
    crate::util::locked(&LEASES)
        .as_ref()
        .is_some_and(|l| l.values().any(|n| *n > 0))
}

// ---------------------------------------------------------------------------
// Installing
// ---------------------------------------------------------------------------

/// The adapter run once: it must say it is the release it was installed as,
/// and start the Claude Code beside it. (That first start of a new program
/// can take the system a while to let through; it is waited for here, not by
/// the first question about who is signed in.)
async fn validate(exe: &Path, version: &str) -> Result<(), String> {
    let wrong = || {
        "The downloaded Claude runtime is not the release it claims to be. Nothing was installed."
            .to_owned()
    };
    let run = |args: &'static [&'static str]| {
        let mut cmd = crate::process::command(exe);
        super::scrub(&mut cmd);
        cmd.args(args).stdin(std::process::Stdio::null());
        crate::process::output(cmd, VALIDATION_TIMEOUT)
    };
    let out = run(&["--version"])
        .await
        .map_err(|e| format!("The installed Claude runtime did not start: {e}"))?;
    if !out.status.success() || String::from_utf8_lossy(&out.stdout).trim() != version {
        return Err(wrong());
    }
    let out = run(&["--cli", "--version"])
        .await
        .map_err(|e| format!("The installed Claude Code did not start: {e}"))?;
    if !out.status.success() || !String::from_utf8_lossy(&out.stdout).contains("(Claude Code)") {
        return Err(wrong());
    }
    Ok(())
}

/// Downloads, checks, unpacks, proves and activates a release.
async fn install(release: Release) -> Result<(), String> {
    let root = root();
    let versions = root.join("versions");
    std::fs::create_dir_all(&versions)
        .map_err(|e| format!("Could not create the Claude runtime's folder: {e}"))?;
    update(|s| s.can_remove = true);
    let release_id = format!("{}-{}", release.version, &release.sha256[..16]);
    let destination = versions.join(&release_id);
    let (adapter, claude) = executables();
    if destination.exists() {
        // Installed before: proved again, then made active.
        let (version, name, _) = record(&destination)
            .ok_or("The installed Claude runtime is incomplete. Remove it before reinstalling.")?;
        if version != release.version {
            return Err("The installed Claude runtime has the wrong version. Remove it before reinstalling.".into());
        }
        update(|s| {
            s.phase = "verifying";
            s.message = Some("Checking the installed runtime.".into());
        });
        validate(&destination.join(name), &release.version).await?;
        return activate(&root, &release_id, &release.version);
    }
    let staging = versions.join(format!(".install-{}", crate::util::new_uuid()));
    let runtime = staging.join("runtime");
    std::fs::create_dir_all(&runtime).map_err(|e| e.to_string())?;
    let result = async {
        let archive = staging.join(if release.url.to_lowercase().ends_with(".zip") { "download.zip" } else { "download.tar.gz" });
        download(&release, &archive).await?;
        update(|s| {
            s.phase = "extracting";
            s.message = Some("Extracting the verified runtime.".into());
        });
        extract(&archive, &runtime, &[adapter, claude]).await?;
        let exe = runtime.join(adapter);
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            for file in [&exe, &runtime.join(claude)] {
                std::fs::set_permissions(file, std::fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
        }
        update(|s| {
            s.phase = "verifying";
            s.message = Some("Checking the downloaded runtime.".into());
        });
        validate(&exe, &release.version).await?;
        let bytes = std::fs::metadata(&exe).map_err(|e| e.to_string())?.len();
        let record = json!({ "releaseId": release_id, "version": release.version, "sha256": release.sha256, "executable": { "name": adapter, "bytes": bytes } });
        std::fs::write(runtime.join(".install-complete.json"), format!("{record}\n")).map_err(|e| e.to_string())?;
        std::fs::rename(&runtime, &destination).map_err(|e| format!("Could not move the runtime into place: {e}"))?;
        activate(&root, &release_id, &release.version)
    }
    .await;
    let _ = std::fs::remove_dir_all(&staging);
    result
}

/// Points `active.json` at the release, replacing it at once.
fn activate(root: &Path, release_id: &str, version: &str) -> Result<(), String> {
    let pointer = root.join(format!("active.json.{}", crate::util::new_uuid()));
    std::fs::write(&pointer, json!({ "releaseId": release_id }).to_string())
        .map_err(|e| e.to_string())?;
    std::fs::rename(&pointer, root.join("active.json")).map_err(|_| "Could not activate the Claude runtime. The previous one is unchanged. Check for locked files and try again.".to_owned())?;
    let exe = active().map(|(_, _, exe)| exe);
    update(|s| {
        s.phase = "succeeded";
        s.installed_version = Some(version.to_owned());
        s.executable_path = exe.map(|e| e.to_string_lossy().into_owned());
        s.source = Some("managed");
        s.message = None;
    });
    // The provider list says it is installed now, and who is signed in.
    super::account::forget_all();
    Ok(())
}

async fn download(release: &Release, to: &Path) -> Result<(), String> {
    use sha2::Digest;
    use std::io::Write;
    let wrong = || {
        "The Claude runtime's download failed its checksum check. Nothing was installed.".to_owned()
    };
    let mut hash = sha2::Sha256::new();
    if let Some(path) = release.url.strip_prefix("file://") {
        // A release kept on this machine (tests).
        let bytes = std::fs::read(path)
            .map_err(|e| format!("Could not read the Claude runtime at {path}: {e}"))?;
        update(|s| {
            s.total_bytes = Some(bytes.len() as u64);
            s.downloaded_bytes = bytes.len() as u64;
        });
        hash.update(&bytes);
        if hex::encode(hash.finalize()) != release.sha256 {
            return Err(wrong());
        }
        return std::fs::write(to, bytes).map_err(|e| e.to_string());
    }
    let failed = "Could not download the Claude runtime from GitHub. Check the network connection and any proxy settings, then try again.".to_owned();
    let _ = rustls::crypto::ring::default_provider().install_default();
    let client = reqwest::Client::builder()
        .timeout(DOWNLOAD_TIMEOUT)
        .build()
        .map_err(|_| failed.clone())?;
    let mut answer = client
        .get(&release.url)
        .send()
        .await
        .map_err(|_| failed.clone())?;
    if !answer.status().is_success() {
        return Err(failed);
    }
    let total = answer.content_length();
    update(|s| s.total_bytes = total);
    let mut file = std::fs::File::create(to).map_err(|e| e.to_string())?;
    let (mut downloaded, mut shown) = (0u64, std::time::Instant::now());
    while let Some(chunk) = answer.chunk().await.map_err(|_| failed.clone())? {
        downloaded += chunk.len() as u64;
        if downloaded > MAX_DOWNLOAD_BYTES {
            return Err("The Claude runtime's download exceeded its allowed size.".into());
        }
        hash.update(&chunk);
        file.write_all(&chunk).map_err(|e| e.to_string())?;
        if shown.elapsed() >= Duration::from_millis(250) {
            shown = std::time::Instant::now();
            update(|s| s.downloaded_bytes = downloaded);
        }
    }
    update(|s| s.downloaded_bytes = downloaded);
    if hex::encode(hash.finalize()) != release.sha256 {
        return Err(wrong());
    }
    Ok(())
}

/// Unpacks `archive` into `to`: it must hold exactly `names`, as plain files.
/// `tar` reads both kinds here: bsdtar (macOS, Windows) unpacks a zip, and
/// the Linux releases are `tar.gz`.
async fn extract(archive: &Path, to: &Path, names: &[&str]) -> Result<(), String> {
    let wrong = || {
        "The Claude runtime's archive is not what a release holds. Nothing was installed."
            .to_owned()
    };
    let mut list = crate::process::command("tar");
    list.arg("-tf").arg(archive);
    let listed = crate::process::output(list, Duration::from_secs(300))
        .await
        .map_err(|_| wrong())?;
    let listed = String::from_utf8_lossy(&listed.stdout).into_owned();
    let mut entries: Vec<&str> = listed
        .lines()
        .map(|l| l.trim().trim_start_matches("./"))
        .filter(|l| !l.is_empty())
        .collect();
    entries.sort_unstable();
    let mut wanted = names.to_vec();
    wanted.sort_unstable();
    if entries != wanted {
        return Err(wrong());
    }
    let mut unpack = crate::process::command("tar");
    unpack.arg("-xf").arg(archive).arg("-C").arg(to);
    let out = crate::process::output(unpack, Duration::from_secs(600))
        .await
        .map_err(|_| "Could not extract the Claude runtime.".to_owned())?;
    let whole = names.iter().all(|name| {
        std::fs::symlink_metadata(to.join(name)).is_ok_and(|m| m.is_file() && m.len() > 0)
    });
    if !out.status.success() || !whole {
        return Err("Could not extract the Claude runtime.".into());
    }
    Ok(())
}

fn error(instance: &str, operation: &'static str, detail: &str) -> Failure {
    Failure::setup(instance, operation, detail)
}

/// Starts installing this build's release (or proving the installed one,
/// when it is that release), unless an install is under way already.
fn begin() -> Result<(), String> {
    let release = release()?;
    let installed = active();
    let operation_id = crate::util::new_uuid();
    let reuse = installed.filter(|(_, v, _)| *v == release.version);
    let mut running = crate::util::locked(&RUNNING);
    if running.is_some() || busy() {
        return Ok(());
    }
    update(|s| {
        s.operation_id = Some(operation_id.clone());
        s.phase = if reuse.is_some() {
            "verifying"
        } else {
            "downloading"
        };
        s.downloaded_bytes = 0;
        s.total_bytes = None;
        s.version = Some(release.version.clone());
        s.message = Some(
            if reuse.is_some() {
                "Checking the installed runtime."
            } else {
                "Downloading the Claude runtime (claude-agent-acp and Claude Code)."
            }
            .into(),
        );
    });
    let op = operation_id.clone();
    let task = tokio::spawn(async move {
        let result = match reuse {
            Some((_, version, exe)) => validate(&exe, &version).await.map(|()| {
                update(|s| {
                    s.phase = "succeeded";
                    s.installed_version = Some(version.clone());
                    s.message = None;
                });
            }),
            None => install(release).await,
        };
        if let Err(message) = result {
            update(|s| {
                if s.operation_id.as_deref() == Some(op.as_str()) && s.phase != "succeeded" {
                    s.phase = "failed";
                    s.message = Some(message);
                }
            });
        }
        let mut running = crate::util::locked(&RUNNING);
        if running.as_ref().is_some_and(|(id, _)| *id == op) {
            *running = None;
        }
    });
    *running = Some((operation_id, task.abort_handle()));
    Ok(())
}

/// `provider.install.start`: installs this build's release.
pub async fn start(instance: &str) -> Result<InstallState, Failure> {
    if !busy() {
        begin().map_err(|e| error(instance, "install", &e))?;
    }
    Ok(current())
}

/// A turn found no runtime: its install starts, unless one is under way or
/// an adapter was named. Says what the turn tells the user.
pub fn start_for_turn() -> String {
    if let Some(Err(e)) = overridden() {
        return e;
    }
    match begin() {
        Ok(()) => "Claude's runtime is not installed yet. Domovoi is installing it now (Settings → Providers shows how far it is); send the message again once it is done.".to_owned(),
        Err(e) => e,
    }
}

/// `provider.install.cancel`.
pub fn cancel(instance: &str, operation_id: &str) -> Result<InstallState, Failure> {
    if current().operation_id.as_deref() != Some(operation_id) {
        return Err(error(
            instance,
            "cancel-install",
            "This installation is no longer current. Refresh its status before cancelling.",
        ));
    }
    if let Some((id, task)) = crate::util::locked(&RUNNING).take() {
        if id == operation_id && busy() {
            task.abort();
            update(|s| {
                s.phase = "cancelled";
                s.message =
                    Some("Installation cancelled. The previous runtime is unchanged.".into());
            });
            // What the cancelled download left.
            if let Ok(entries) = std::fs::read_dir(root().join("versions")) {
                for e in entries
                    .flatten()
                    .filter(|e| e.file_name().to_string_lossy().starts_with(".install-"))
                {
                    let _ = std::fs::remove_dir_all(e.path());
                }
            }
        }
    }
    Ok(current())
}

/// `provider.install.remove`: not while it installs or an agent runs from it.
pub fn remove(instance: &str) -> Result<InstallState, Failure> {
    if busy() || leased() {
        return Err(error(
            instance,
            "remove-install",
            "Stop Claude's running threads before removing its runtime.",
        ));
    }
    std::fs::remove_dir_all(root())
        .or_else(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                Ok(())
            } else {
                Err(e)
            }
        })
        .map_err(|_| {
            error(
                instance,
                "remove-install",
                "Could not remove the Claude runtime. Check for open processes and try again.",
            )
        })?;
    update(|s| *s = idle_state());
    super::account::forget_all();
    Ok(current())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bundled_manifest_names_a_checked_release_for_each_platform() {
        let manifest: Manifest =
            serde_json::from_str(include_str!("../../defaults/claude-acp.json")).unwrap();
        assert!(
            manifest
                .releases
                .starts_with("https://github.com/agentclientprotocol/claude-agent-acp/")
        );
        for (os, arch, musl) in [
            ("macos", "aarch64", false),
            ("macos", "x86_64", false),
            ("linux", "aarch64", false),
            ("linux", "x86_64", true),
            ("windows", "x86_64", false),
            ("windows", "aarch64", false),
        ] {
            let platform = platform_name(os, arch, musl);
            let release = release_of(&manifest, &platform)
                .unwrap_or_else(|| panic!("a release for {platform}"));
            assert_eq!(release.version, manifest.version);
            assert!(
                release
                    .url
                    .contains(&format!("/v{}/claude-agent-acp-", manifest.version)),
                "{}",
                release.url
            );
            assert_eq!(
                release.url.ends_with(".tar.gz"),
                os == "linux",
                "tar for Linux, zip elsewhere: {}",
                release.url
            );
        }
        assert_eq!(platform_name("linux", "x86_64", true), "linux-x86_64-musl");
        assert!(release_of(&manifest, "freebsd-x86_64").is_none());
    }

    #[test]
    fn a_manifest_that_could_lead_elsewhere_is_no_release() {
        let manifest = |version: &str, archive: &str, sha: &str| Manifest {
            version: version.into(),
            releases: "https://example.test/releases".into(),
            platforms: BTreeMap::from([(
                "p".to_owned(),
                PlatformRelease {
                    archive: archive.into(),
                    sha256: sha.into(),
                },
            )]),
        };
        let sha = "ab".repeat(32);
        assert_eq!(
            release_of(&manifest("1.2.3", "a.zip", &sha), "p")
                .map(|r| r.url)
                .as_deref(),
            Some("https://example.test/releases/v1.2.3/a.zip")
        );
        assert!(
            release_of(&manifest("1.2.3", "../a.zip", &sha), "p").is_none(),
            "an archive name is a name, not a path"
        );
        assert!(release_of(&manifest("1/../2", "a.zip", &sha), "p").is_none());
        assert!(
            release_of(&manifest("1.2.3", "a.zip", "abc"), "p").is_none(),
            "no release without its checksum"
        );
    }
}
