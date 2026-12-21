//! What the app does as it starts besides opening its window: a server to
//! connect to at once (`just windows-smoke`), and what Windows is told about
//! this app.

/// `DOMOVOI_SERVER`: a server's URL to connect to at once, with
/// `DOMOVOI_PAIRING`, a one-time code it minted (`domovoi-server pair`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Launch {
    pub server: Option<String>,
    pub pairing: Option<String>,
    /// `DOMOVOI_SMOKE=1`: the app ends once connected, or when the connection
    /// fails (exit code 1).
    pub smoke: bool,
}

impl Launch {
    pub fn from_env() -> Self {
        Self::from(|name| std::env::var(name).ok())
    }

    fn from(env: impl Fn(&str) -> Option<String>) -> Self {
        let env = |name: &str| env(name).filter(|value| !value.trim().is_empty());
        Launch {
            server: env("DOMOVOI_SERVER"),
            pairing: env("DOMOVOI_PAIRING"),
            smoke: env("DOMOVOI_SMOKE").is_some_and(|value| value == "1"),
        }
    }

    /// How a smoke run ended, once the connection has settled.
    pub fn smoke_result(
        &self,
        connection: &domovoi_core::view::ConnectionView,
    ) -> Option<Result<(), String>> {
        if !self.smoke {
            return None;
        }
        match connection.state.as_str() {
            "connected" => {
                println!(
                    "smoke: connected to {} ({})",
                    connection.environment_label, connection.server_version
                );
                Some(Ok(()))
            }
            "failed" => Some(Err(format!(
                "smoke: the connection failed: {}",
                connection.error.as_deref().unwrap_or("no reason given")
            ))),
            _ => None,
        }
    }
}

/// The taskbar button, the toasts and `domovoi://` links are this app's. Call
/// it before the first window opens.
#[cfg(windows)]
pub fn register_with_windows(identity: domovoi_desktop_host::Identity) {
    domovoi_desktop_host::windows::register_app_id(identity, toast_icon(identity));
    domovoi_desktop_host::windows::register_scheme();
}

/// Windows reads the toasts' icon from a file: one kept in the data folder.
#[cfg(windows)]
fn toast_icon(identity: domovoi_desktop_host::Identity) -> Option<std::path::PathBuf> {
    const ICON: &[u8] = include_bytes!("../../assets/app-icon-256.png");
    // A checkout without `git lfs pull` holds a pointer file, not a picture.
    if !ICON.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let dir = domovoi_desktop_host::default_data_dir(identity);
    let path = dir.join("app-icon.png");
    let kept = std::fs::read(&path).is_ok_and(|bytes| bytes == ICON)
        || std::fs::create_dir_all(&dir).is_ok() && std::fs::write(&path, ICON).is_ok();
    kept.then_some(path)
}

#[cfg(test)]
mod tests {
    use domovoi_core::view::ConnectionView;

    use super::Launch;

    #[test]
    fn the_server_and_code_come_from_the_environment() {
        let launch = Launch::from(|name| {
            Some(
                match name {
                    "DOMOVOI_SERVER" => "http://127.0.0.1:1",
                    "DOMOVOI_SMOKE" => "1",
                    _ => " ",
                }
                .to_owned(),
            )
        });
        assert_eq!(launch.server.as_deref(), Some("http://127.0.0.1:1"));
        assert_eq!(launch.pairing, None, "a blank value is none");
        assert!(launch.smoke);
        assert_eq!(Launch::from(|_| None), Launch::default());
    }

    #[test]
    fn a_smoke_run_ends_when_the_connection_settles() {
        let connection = |state: &str| ConnectionView {
            state: state.into(),
            error: Some("refused".into()),
            ..Default::default()
        };
        let smoke = Launch {
            smoke: true,
            ..Default::default()
        };
        assert_eq!(smoke.smoke_result(&connection("connecting")), None);
        assert_eq!(smoke.smoke_result(&connection("connected")), Some(Ok(())));
        assert!(
            matches!(smoke.smoke_result(&connection("failed")), Some(Err(e)) if e.contains("refused"))
        );
        assert_eq!(Launch::default().smoke_result(&connection("failed")), None);
    }
}
