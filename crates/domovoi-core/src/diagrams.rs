//! Mermaid diagrams, drawn by the server: a shell names a completed Mermaid
//! block with a key of its own (`LoadDiagram`), the core asks the server for
//! a URL of it as a PNG (`assets.createUrl`, resource `mermaid-diagram`), and
//! the view lists each diagram's URL by key. When the server cannot draw one
//! it fails the call, and the shell shows the source.

use crate::{
    Model,
    model::Connection,
    requests,
    rpc::Route,
    update::{Cmd, call, uuid},
    view::DiagramView,
};
use crux_core::{Command, render::render};
use domovoi_model::typed::AssetCreateUrlResult;
use std::collections::VecDeque;

/// Diagrams kept; the oldest asked for go first.
const LIMIT: usize = 64;
/// How long a URL is used when the server gave no expiry.
const DEFAULT_TTL_MS: i64 = 60_000;

#[derive(Default)]
pub struct State {
    entries: VecDeque<Entry>,
}

struct Entry {
    key: String,
    /// The server it was asked of (`Model::active_env`).
    server: Option<String>,
    /// The call's identity, kept after it answers so renewals get a new load key.
    request: String,
    url: Option<String>,
    /// When `url` stops working; `None` while the call is out.
    expires_at: Option<i64>,
    /// Asked for while there was no connection.
    offline: bool,
}

impl State {
    fn get(&self, key: &str) -> Option<&Entry> {
        self.entries.iter().find(|e| e.key == key)
    }
}

/// Asks the server to draw `source`, unless a URL for `key` is on its way or still valid.
pub fn load(model: &mut Model, key: String, source: String, dark: bool) -> Cmd {
    let server = model.active_env.clone();
    if model.diagrams.get(&key).is_some_and(|e| {
        e.server == server && !e.offline && e.expires_at.is_none_or(|at| at > model.now_ms)
    }) {
        return Command::done();
    }
    model.diagrams.entries.retain(|e| e.key != key);
    while model.diagrams.entries.len() >= LIMIT {
        model.diagrams.entries.pop_front();
    }
    let connected = model.connection == Connection::Connected;
    let request = if connected { uuid() } else { String::new() };
    model.diagrams.entries.push_back(Entry {
        key: key.clone(),
        server,
        request: request.clone(),
        url: None,
        expires_at: (!connected).then_some(model.now_ms),
        offline: !connected,
    });
    if !connected {
        return render();
    }
    call(
        model,
        requests::mermaid_diagram(&source, dark),
        Route::Diagram { key, request },
    )
    .and(render())
}

/// The server's answer (`None`: it failed or could not be read).
pub fn reply(model: &mut Model, key: &str, request: &str, result: Option<AssetCreateUrlResult>) {
    let now = model.now_ms;
    let Some(entry) = model
        .diagrams
        .entries
        .iter_mut()
        .find(|e| e.key == key && e.request == request && e.expires_at.is_none())
    else {
        return;
    };
    let result = result.filter(|asset| {
        let url = &asset.relative_url;
        url.strip_prefix("/api/blob/")
            .and_then(|path| path.strip_suffix("/display"))
            .or_else(|| url.strip_prefix("/api/assets/diagram/"))
            .is_some_and(|token| {
                !token.is_empty()
                    && token != "."
                    && token != ".."
                    && token
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'))
            })
    });
    entry.expires_at = Some(
        result
            .as_ref()
            .and_then(|asset| asset.expires_at.as_i64())
            .filter(|at| *at > now)
            .unwrap_or(now + DEFAULT_TTL_MS),
    );
    entry.url = result.map(|asset| asset.relative_url);
}

/// Calls that died with the socket count as asked for offline: they are
/// asked again once it is back.
pub fn disconnected(model: &mut Model) {
    let now = model.now_ms;
    for entry in &mut model.diagrams.entries {
        if entry.expires_at.is_none() {
            entry.request.clear();
            entry.expires_at = Some(now);
            entry.offline = true;
        }
    }
}

pub fn view(model: &Model) -> Vec<DiagramView> {
    let connected = model.connection == Connection::Connected;
    model
        .diagrams
        .entries
        .iter()
        .map(|e| {
            let current = e.server == model.active_env;
            let stale =
                !current || e.offline || e.expires_at.is_some_and(|at| at <= model.shown_ms);
            DiagramView {
                key: e.key.clone(),
                url: e
                    .url
                    .as_ref()
                    .filter(|_| current && !stale)
                    .map(|url| format!("{}{url}", model.server_url)),
                pending: current && e.expires_at.is_none(),
                failed: current && !e.offline && e.expires_at.is_some() && e.url.is_none(),
                offline: !connected && (stale || e.url.is_none()),
                load_key: (connected && stale).then(|| {
                    format!(
                        "{}\0{}\0{}\0{}",
                        model.attempt,
                        model.active_env.as_deref().unwrap_or_default(),
                        e.request,
                        e.expires_at.unwrap_or_default()
                    )
                }),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn connected() -> Model {
        let mut model = Model::default();
        model.connection = Connection::Connected;
        model.server_url = "http://127.0.0.1:1".into();
        model.now_ms = 1_000;
        model.shown_ms = 1_000;
        model
    }

    fn request(model: &Model, key: &str) -> String {
        model.diagrams.get(key).expect("asked for").request.clone()
    }

    #[test]
    fn a_drawn_diagram_has_its_url_until_it_expires() {
        for path in [
            "/api/blob/signed.token/display",
            "/api/assets/diagram/signed.token",
        ] {
            drawn_diagram_expiry(path);
        }
    }

    fn asset(path: &str, expires: i64) -> AssetCreateUrlResult {
        AssetCreateUrlResult {
            relative_url: path.into(),
            expires_at: expires.into(),
            source_path: None,
            image_dimensions: None,
            file_revision: None,
            thumbnail_url: None,
        }
    }

    fn drawn_diagram_expiry(path: &str) {
        let source = "flowchart LR\nA-->B";
        let mut model = connected();
        let _ = load(&mut model, "k".into(), source.into(), true);
        let shown = view(&model);
        assert!(shown[0].pending && shown[0].url.is_none() && shown[0].load_key.is_none());
        let asked = request(&model, "k");
        reply(&mut model, "k", &asked, Some(asset(path, 61_000)));
        let shown = view(&model);
        assert_eq!(shown[0].url, Some(format!("http://127.0.0.1:1{path}")));
        assert!(!shown[0].failed && shown[0].load_key.is_none());
        model.now_ms = 61_000;
        model.shown_ms = 61_000;
        let first = &view(&model)[0];
        assert!(
            first.url.is_none() && first.load_key.is_some(),
            "expired: ask again"
        );
        let _ = load(&mut model, "k".into(), source.into(), true);
        let renewed = request(&model, "k");
        reply(&mut model, "k", &renewed, Some(asset(path, 121_000)));
        model.shown_ms = 121_000;
        assert_ne!(view(&model)[0].load_key, first.load_key);
    }

    #[test]
    fn an_unexpected_url_has_a_short_failure_cooldown() {
        for path in [
            "https://example.com/api/blob/signed.token/display",
            "//example.com/api/assets/diagram/signed.token",
            "/api/blob/signed.token/thumb",
            "/api/blob/../display",
            "/api/assets/diagram/signed.token?query",
            "/api/assets/diagram/%2e%2e",
        ] {
            let mut model = connected();
            let _ = load(&mut model, "k".into(), "flowchart LR\nA-->B".into(), true);
            let asked = request(&model, "k");
            reply(&mut model, "k", &asked, Some(asset(path, 86_400_000)));
            assert!(view(&model)[0].failed, "{path}");
            assert_eq!(model.diagrams.get("k").unwrap().expires_at, Some(61_000));
        }
    }

    #[test]
    fn a_failed_call_shows_as_failed_and_offline_ones_wait_for_the_socket() {
        let mut model = connected();
        let _ = load(&mut model, "k".into(), "nonsense".into(), false);
        let asked = request(&model, "k");
        reply(&mut model, "k", &asked, None);
        assert!(view(&model)[0].failed);

        let mut model = Model::default();
        let _ = load(&mut model, "k".into(), "flowchart LR\nA-->B".into(), false);
        let shown = view(&model);
        assert!(shown[0].offline && !shown[0].failed && shown[0].load_key.is_none());
        model.connection = Connection::Connected;
        assert!(view(&model)[0].load_key.is_some(), "connected: ask again");
    }

    #[test]
    fn reconnecting_ignores_the_interrupted_request_reply() {
        let mut model = connected();
        let source = "flowchart LR\nA-->B";
        let _ = load(&mut model, "k".into(), source.into(), false);
        let interrupted = request(&model, "k");
        model.connection = Connection::Reconnecting;
        disconnected(&mut model);
        assert!(view(&model)[0].offline);

        model.connection = Connection::Connected;
        let _ = load(&mut model, "k".into(), source.into(), false);
        reply(
            &mut model,
            "k",
            &interrupted,
            Some(asset("/api/blob/old.token/display", 61_000)),
        );
        assert!(view(&model)[0].pending && view(&model)[0].url.is_none());
        let current = request(&model, "k");
        reply(
            &mut model,
            "k",
            &current,
            Some(asset("/api/blob/new.token/display", 61_000)),
        );
        assert!(
            view(&model)[0]
                .url
                .as_deref()
                .is_some_and(|url| url.ends_with("/api/blob/new.token/display"))
        );
    }

    #[test]
    fn the_request_names_the_diagram_and_its_theme() {
        let request = requests::mermaid_diagram("pie\n\"a\": 1", true);
        assert_eq!(request.method(), "assets.createUrl");
        let payload = serde_json::to_value(request.payload()).expect("payload");
        assert_eq!(payload["resource"]["_tag"], "mermaid-diagram");
        assert_eq!(payload["resource"]["theme"], "dark");
    }
}
