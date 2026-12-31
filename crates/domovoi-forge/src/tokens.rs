//! The credentials of the trackers that are not reached through a CLI.

use crate::util::server_secrets;
use std::path::Path;

/// A standalone issue tracker's secret name,
/// stable across releases so a saved key survives upgrades.
pub fn tracker_secret(tracker: &str) -> String {
    use base64::Engine;
    format!(
        "issue-tracker-{}-token",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(tracker)
    )
}

/// The credential stored for a standalone issue tracker, if one is.
pub fn tracker_token(userdata: &Path, tracker: &str) -> std::io::Result<Option<String>> {
    match std::fs::read_to_string(server_secrets(userdata).join(tracker_secret(tracker))) {
        Ok(token) => Ok(Some(token.trim().to_owned()).filter(|t| !t.is_empty())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

/// Stores a standalone issue tracker's credential, readable by the user only.
pub fn set_tracker_token(userdata: &Path, tracker: &str, token: &str) -> std::io::Result<()> {
    let dir = server_secrets(userdata);
    std::fs::create_dir_all(&dir)?;
    let path = dir.join(tracker_secret(tracker));
    crate::util::write_secret(&dir, &path, token.as_bytes())
}

/// Forgets a standalone issue tracker's credential; none stored is no failure.
pub fn remove_tracker_token(userdata: &Path, tracker: &str) -> std::io::Result<()> {
    match std::fs::remove_file(server_secrets(userdata).join(tracker_secret(tracker))) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e),
        _ => Ok(()),
    }
}
