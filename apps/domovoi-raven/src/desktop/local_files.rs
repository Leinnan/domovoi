//! Platform-native local file actions ("Reveal in Finder/Explorer",
//! "Open in Default App", "Open in Terminal") when the client runs on the same
//! device as the server.

use std::path::{Path, PathBuf};

/// Resolves a workspace-relative path against `root`.
pub fn resolve(root: &str, relative: &str) -> PathBuf {
    let rel = Path::new(relative);
    if relative.is_empty() {
        PathBuf::from(root)
    } else if rel.is_absolute() {
        rel.to_path_buf()
    } else {
        Path::new(root).join(rel)
    }
}

/// Starts `command` and collects it when it ends, so it leaves no zombie.
#[cfg(not(target_os = "windows"))]
fn launched(command: &mut std::process::Command) -> bool {
    match command.spawn() {
        Ok(mut child) => {
            std::thread::spawn(move || {
                let _ = child.wait();
            });
            true
        }
        Err(_) => false,
    }
}

/// `file://` address of `path`, everything but `/` and the unreserved
/// characters escaped: `dbus-send` splits its array at commas.
#[cfg(any(test, all(unix, not(target_os = "macos"))))]
fn file_uri(path: &[u8]) -> String {
    use std::fmt::Write;
    let mut uri = String::from("file://");
    for &byte in path {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            uri.push(byte.into());
        } else {
            let _ = write!(uri, "%{byte:02X}");
        }
    }
    uri
}

/// True only when the connected server is on this device and `path` exists locally.
pub fn can_reveal(same_device: bool, path: &Path) -> bool {
    same_device && !path.as_os_str().is_empty() && path.exists()
}

/// Reveals `path` in Finder (macOS), Explorer (Windows), or the file manager (Linux).
#[cfg_attr(
    not(target_os = "macos"),
    expect(
        clippy::disallowed_methods,
        reason = "GUI desktop action revealing a local path in the OS file manager"
    )
)]
pub fn reveal_in_file_manager(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSArray, NSString, NSURL};
        let ws = NSWorkspace::sharedWorkspace();
        if path.is_dir() {
            let p = NSString::from_str(&path.to_string_lossy());
            ws.selectFile_inFileViewerRootedAtPath(None, &p)
        } else {
            let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
            let urls = NSArray::from_retained_slice(&[url]);
            ws.activateFileViewerSelectingURLs(&urls);
            true
        }
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        // Explorer reads `/select,` only with backslashes, and only the path
        // quoted. A Windows path holds no `"`.
        let shown = path.to_string_lossy().replace('/', "\\");
        let argument = if path.is_dir() {
            format!("\"{shown}\"")
        } else {
            format!("/select,\"{shown}\"")
        };
        std::process::Command::new("explorer.exe")
            .raw_arg(argument)
            .spawn()
            .is_ok()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use std::os::unix::ffi::OsStrExt;
        let uri = file_uri(path.as_os_str().as_bytes());
        let folder = if path.is_dir() {
            path
        } else {
            path.parent().unwrap_or(path)
        }
        .to_owned();
        // The reply waits for the file manager to start; not on this thread.
        std::thread::spawn(move || {
            let shown = std::process::Command::new("dbus-send")
                .args([
                    "--session",
                    "--print-reply",
                    "--dest=org.freedesktop.FileManager1",
                    "/org/freedesktop/FileManager1",
                    "org.freedesktop.FileManager1.ShowItems",
                    &format!("array:string:{uri}"),
                    "string:",
                ])
                .status()
                .is_ok_and(|s| s.success());
            if !shown {
                launched(std::process::Command::new("xdg-open").arg(folder));
            }
        });
        true
    }
}

/// Opens `path` with the OS default application.
#[cfg_attr(
    not(target_os = "macos"),
    expect(
        clippy::disallowed_methods,
        reason = "GUI desktop action opening a local file with the OS default app"
    )
)]
pub fn open_in_default_app(path: &Path) -> bool {
    if !path.exists() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::NSWorkspace;
        use objc2_foundation::{NSString, NSURL};
        let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
        NSWorkspace::sharedWorkspace().openURL(&url)
    }
    #[cfg(target_os = "windows")]
    {
        domovoi_desktop_host::windows::open_path(path)
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        launched(std::process::Command::new("xdg-open").arg(path))
    }
}

/// Opens a terminal window rooted at `path` (or its parent directory if it is a file).
#[expect(
    clippy::disallowed_methods,
    reason = "GUI desktop action launching the user's local OS terminal at a chosen directory"
)]
pub fn open_in_terminal(path: &Path) -> bool {
    let dir = if path.is_dir() {
        path
    } else {
        path.parent().unwrap_or(path)
    };
    if !dir.exists() {
        return false;
    }
    #[cfg(target_os = "macos")]
    {
        launched(
            std::process::Command::new("open")
                .args(["-a", "Terminal"])
                .arg(dir),
        )
    }
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NEW_CONSOLE: u32 = 0x10;
        // Windows Terminal takes `;` to begin another command, quoted or not.
        std::process::Command::new("wt.exe")
            .arg("-d")
            .arg(dir.to_string_lossy().replace(';', "\\;"))
            .spawn()
            .or_else(|_| {
                std::process::Command::new("cmd.exe")
                    .creation_flags(CREATE_NEW_CONSOLE)
                    .current_dir(dir)
                    .spawn()
            })
            .is_ok()
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        ["x-terminal-emulator", "gnome-terminal", "konsole", "xterm"]
            .iter()
            .any(|name| launched(std::process::Command::new(name).current_dir(dir)))
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_file_address_escapes_what_dbus_and_urls_read() {
        assert_eq!(
            super::file_uri("/tmp/a b,#?%é.txt".as_bytes()),
            "file:///tmp/a%20b%2C%23%3F%25%C3%A9.txt"
        );
    }
}
