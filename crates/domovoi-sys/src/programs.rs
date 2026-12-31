//! Where the programs Domovoi runs are found.

use std::path::{Path, PathBuf};

/// The folders searched for a tool: PATH (already merged with the login
/// shell's at startup), then where CLIs usually live.
pub fn search_dirs() -> Vec<PathBuf> {
    let path = std::env::var("PATH").unwrap_or_default();
    let known = crate::shell_env::well_known_dirs(&crate::util::home_dir())
        .join(crate::shell_env::SEPARATOR);
    std::env::split_paths(&crate::shell_env::merge(&[&path, &known])).collect()
}

pub fn is_executable(p: &Path) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        p.metadata()
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
    }
    // Windows runs a file by its extension: a program, or a batch file
    // (npm's `claude.cmd`, `codex.cmd`).
    #[cfg(not(unix))]
    {
        p.is_file()
            && p.extension().and_then(|e| e.to_str()).is_some_and(|e| {
                RUNNABLE_EXTENSIONS
                    .iter()
                    .any(|r| r.eq_ignore_ascii_case(e))
            })
    }
}

/// What Windows starts a command by, in `PATHEXT`'s default order. Script
/// hosts (`.js`, `.vbs`) are left out: a process can't be started from them.
#[cfg(not(unix))]
const RUNNABLE_EXTENSIONS: [&str; 4] = ["com", "exe", "bat", "cmd"];

/// `p` if it can be run. On Windows, also `p` with each runnable extension
/// added, the way a shell looks a command name up (`claude` finds `claude.cmd`).
pub fn runnable(p: &Path) -> Option<PathBuf> {
    if is_executable(p) {
        return Some(p.to_owned());
    }
    #[cfg(not(unix))]
    for ext in RUNNABLE_EXTENSIONS {
        let mut with = p.as_os_str().to_owned();
        with.push(".");
        with.push(ext);
        let with = PathBuf::from(with);
        if is_executable(&with) {
            return Some(with);
        }
    }
    None
}

/// The first of `dirs` that has a program called `name`.
pub fn find_in(dirs: &[PathBuf], name: &str) -> Option<PathBuf> {
    dirs.iter().find_map(|d| runnable(&d.join(name)))
}
