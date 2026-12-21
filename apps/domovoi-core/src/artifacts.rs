//! Artifact identification, titling, version grouping, and isolated preview
//! document generation shared across all native shells.

use crate::view::{ArtifactSummaryView, ArtifactVersionView};

pub use domovoi_model::artifacts::{
    artifact_kind_for_language, artifact_kind_for_path, artifact_link_path, extract_title,
    is_html_document, is_svg_document,
};

/// Markdown destinations are URL-encoded, unlike file-change record paths.
#[cfg(test)]
pub fn html_link_path(destination: &str) -> Option<String> {
    let path = destination.split(['?', '#']).next()?;
    let decoded = percent_encoding::percent_decode_str(path)
        .decode_utf8()
        .ok()?;
    domovoi_model::artifacts::is_html_path(&decoded).then(|| decoded.into_owned())
}

#[boltffi::export]
pub fn workspace_html_path(root: &str, path: &str) -> Option<String> {
    domovoi_model::artifacts::workspace_html_path(root, path)
}

#[boltffi::export]
pub fn workspace_artifact_path(root: &str, path: &str) -> Option<String> {
    domovoi_model::artifacts::workspace_artifact_path(root, path)
}

fn attribute(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Wraps an SVG document into a centered, theme-aware HTML preview document.
fn wrap_svg(source: &str, dark: bool) -> String {
    let bg = if dark { "#18181b" } else { "#ffffff" };
    let fg = if dark { "#f4f4f5" } else { "#18181b" };
    format!(
        r#"<html><head><style>
html,body{{margin:0;padding:16px;min-height:100vh;box-sizing:border-box;display:flex;align-items:center;justify-content:center;background:{bg};color:{fg};}}
svg{{max-width:100%;max-height:calc(100vh - 32px);height:auto;width:auto;display:block;}}
</style></head><body>{source}</body></html>"#
    )
}

#[boltffi::export]
pub fn html_preview_document(source: &str, interactive: bool) -> String {
    artifact_preview_document("html", source, interactive, false)
}

/// Builds the isolated preview HTML document for `"html"` or `"svg"` artifacts.
///
/// - Static mode (`interactive == false`) uses `script-src 'none'`.
/// - Interactive mode (`interactive == true`) mounts the document inside an
///   opaque-origin `<iframe sandbox="allow-scripts">` after verifying
///   `self.origin === 'null'` and blocking WebRTC, and bridges uncaught JS
///   errors read-only to native shells (`domovoiArtifact` / `DomovoiArtifact`).
#[boltffi::export]
pub fn artifact_preview_document(
    kind: &str,
    source: &str,
    interactive: bool,
    dark: bool,
) -> String {
    if source.len() > 2 * 1024 * 1024 {
        return String::new();
    }
    let owned_svg;
    let body_source = if kind.eq_ignore_ascii_case("svg") {
        owned_svg = wrap_svg(source, dark);
        owned_svg.as_str()
    } else {
        source
    };
    let script = if interactive {
        "'unsafe-inline'"
    } else {
        "'none'"
    };
    let policy = format!(
        "<meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; script-src {script}; style-src 'unsafe-inline'; img-src data: blob:; font-src data:; media-src data: blob:; connect-src 'none'; frame-src 'none'; worker-src 'none'; form-action 'none'; base-uri 'none'; webrtc 'block'\">"
    );
    let viewport = "<meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">";
    let bg = if dark { "#18181b" } else { "#ffffff" };
    let fg = if dark { "#f4f4f5" } else { "#18181b" };
    let scheme = if dark { "dark" } else { "light" };
    let theme_style = format!(
        "<style>:root{{color-scheme:{scheme};--domovoi-bg:{bg};--domovoi-fg:{fg};}}html,body{{background:{bg};color:{fg};}}</style>"
    );
    if !interactive {
        // WebKit does not paint srcdoc with content scripts disabled. The
        // dedicated native view disables script execution and navigation.
        return format!("<!doctype html>{policy}{viewport}{theme_style}{body_source}");
    }
    // Inject a read-only error forwarder inside the opaque iframe before the
    // artifact's scripts run; the outer frame forwards it to native shells.
    let error_hook = r#"<script>
(() => {
  const send = (msg, line) => {
    try { parent.postMessage({ __domovoiArtifactError: true, message: String(msg || 'Runtime error'), line: Number(line) || 0 }, '*'); } catch (_) {}
  };
  window.addEventListener('error', e => send(e.message || (e.error && e.error.message), e.lineno));
  window.addEventListener('unhandledrejection', e => send(e.reason && (e.reason.message || String(e.reason)), 0));
  const origErr = console.error;
  console.error = function(...args) {
    if (args.length) send(args.map(a => typeof a === 'string' ? a : (a && a.message) || String(a)).join(' '), 0);
    return origErr ? origErr.apply(console, args) : undefined;
  };
})();
</script>"#;
    let document = format!("{policy}{viewport}{theme_style}{error_hook}{body_source}");
    let encoded = serde_json::to_string(&document)
        .unwrap_or_default()
        .replace('<', "\\u003c");
    let bootstrap = format!(
        r#"<!doctype html>{policy}{viewport}<script>
(() => {{
const opaque = self.origin === 'null';
const hasRTC = ['RTCPeerConnection', 'webkitRTCPeerConnection', 'mozRTCPeerConnection', 'RTCIceTransport']
    .some(name => typeof globalThis[name] !== 'undefined');
if (opaque) {{
    document.open();
    const staticPolicy = '<meta http-equiv="Content-Security-Policy" content="script-src \'none\'">';
    document.write('<!doctype html>' + (hasRTC ? staticPolicy : '') + {encoded});
    document.close();
    if (hasRTC) document.addEventListener('DOMContentLoaded', () => {{
        const notice = document.createElement('p');
        notice.textContent = 'Interactive preview is unavailable on this runtime. The static preview is shown.';
        notice.style.cssText = 'font: 14px system-ui; padding: 0.65rem; background: #fff4d6; color: #3f3000;';
        document.body.prepend(notice);
    }});
}} else {{
    document.addEventListener('DOMContentLoaded', () => {{
        document.body.textContent = 'Interactive preview is unavailable on this runtime. Turn off interactivity for the static view.';
    }});
}}
}})();
</script>"#
    );
    let contents = attribute(&bootstrap);
    format!(
        r#"<!doctype html><meta name="viewport" content="width=device-width, initial-scale=1"><style>
html,body,iframe {{ width:100%; height:100%; margin:0; border:0; display:block; background:{bg}; }}
</style><script>
window.addEventListener('message', (ev) => {{
  const d = ev.data;
  if (!d || d.__domovoiArtifactError !== true) return;
  try {{
    if (window.webkit && window.webkit.messageHandlers && window.webkit.messageHandlers.domovoiArtifact) {{
      window.webkit.messageHandlers.domovoiArtifact.postMessage({{ kind: 'error', message: String(d.message || ''), line: Number(d.line) || 0 }});
    }} else if (window.DomovoiArtifact && typeof window.DomovoiArtifact.onError === 'function') {{
      window.DomovoiArtifact.onError(String(d.message || ''), Number(d.line) || 0);
    }}
  }} catch (_) {{}}
}});
</script><iframe title="HTML artifact" sandbox="allow-scripts" referrerpolicy="no-referrer" srcdoc="{contents}"></iframe>"#
    )
}

// ---- Unified thread artifact collection & version grouping ----

pub use domovoi_model::artifacts::{
    Collector, DiscoveredArtifact as CollectedArtifact, DiscoveredVersion as CollectedVersion,
    EntryInput,
};

/// Inline block anchors end in their block index. Transcript row IDs can
/// contain colons of their own.
pub fn row_anchor<'a>(artifact_id: &str, item_id: &'a str) -> &'a str {
    if artifact_id.starts_with("inline:")
        && let Some((row, index)) = item_id.rsplit_once(':')
        && index.parse::<usize>().is_ok()
    {
        row
    } else {
        item_id
    }
}

pub fn summary_view(item: domovoi_model::artifacts::GalleryArtifact) -> ArtifactSummaryView {
    let item_id = row_anchor(&item.id, &item.item_id).to_owned();
    ArtifactSummaryView {
        id: item.id,
        title: item.title,
        kind: item.kind,
        language: item.language,
        latest_version: item.latest_version,
        version_count: item.version_count,
        item_id,
        path: item.path,
        hosted_url: item.hosted_url,
        streaming: item.streaming,
    }
}

pub fn version_view(version: domovoi_model::artifacts::GalleryVersion) -> ArtifactVersionView {
    ArtifactVersionView {
        version: version.version,
        summary: version.summary,
        item_id: version.item_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A Windows server's worktree: backslashes, either case of the drive
    /// and folders, `file:///C:/…` links.
    #[test]
    fn paths_in_a_windows_worktree() {
        let root = r"C:\Users\Me\Work";
        assert_eq!(
            workspace_html_path(root, r"C:\Users\Me\Work\docs\index.html").as_deref(),
            Some("docs/index.html")
        );
        assert_eq!(
            workspace_html_path(root, "c:/users/me/work/docs/index.html").as_deref(),
            Some("docs/index.html")
        );
        assert_eq!(
            workspace_html_path(root, "file:///C:/Users/Me/Work/index.html").as_deref(),
            Some("index.html")
        );
        assert_eq!(
            workspace_artifact_path(root, r"charts\diagram.svg").as_deref(),
            Some("charts/diagram.svg")
        );
        for path in [
            r"C:\Users\Me\Work2\index.html",
            r"D:\Users\Me\Work\index.html",
            r"..\escape.html",
        ] {
            assert!(workspace_html_path(root, path).is_none(), "{path}");
        }
        assert_eq!(
            extract_title("html", "", Some(r"C:\Users\Me\Work\docs\report.html")),
            "report.html"
        );
    }

    #[test]
    fn paths_must_be_in_the_worktree() {
        assert_eq!(
            workspace_html_path("/tmp/work", "file:///tmp/work/docs/INDEX.HTML").as_deref(),
            Some("docs/INDEX.HTML")
        );
        assert_eq!(
            workspace_html_path("/tmp/work", "./demo.htm").as_deref(),
            Some("demo.htm")
        );
        assert_eq!(
            workspace_artifact_path("/tmp/work", "charts/diagram.svg").as_deref(),
            Some("charts/diagram.svg")
        );
        assert_eq!(
            workspace_artifact_path("/tmp/work", "ui/Widget.tsx").as_deref(),
            Some("ui/Widget.tsx")
        );
        for path in [
            "https://host/index.html",
            "../escape.html",
            "/tmp/work-two/index.html",
            "index.html#anchor",
        ] {
            assert!(workspace_html_path("/tmp/work", path).is_none(), "{path}");
            assert!(
                workspace_artifact_path("/tmp/work", path).is_none(),
                "{path}"
            );
        }
    }

    #[test]
    fn workspace_links_decode_url_paths_before_validation() {
        let path = html_link_path("reports/Quarter%20one.HTML#summary").unwrap();
        assert_eq!(
            workspace_html_path("/work", &path).as_deref(),
            Some("reports/Quarter one.HTML")
        );
        let svg_path = artifact_link_path("diagrams/Arch%20v2.svg").unwrap();
        assert_eq!(
            workspace_artifact_path("/work", &svg_path).as_deref(),
            Some("diagrams/Arch v2.svg")
        );
        let traversal = html_link_path("%2e%2e/report.html").unwrap();
        assert!(workspace_html_path("/work", &traversal).is_none());
        assert!(html_link_path("report.pdf").is_none());
    }

    #[test]
    fn full_documents_titling_and_preview_isolation() {
        assert!(is_html_document(
            " <!DOCTYPE html>\n<html><title>Sales Report</title><p>Hi</p></html> "
        ));
        assert!(!is_html_document("A fragment\n<html><p>Hi</p></html>"));
        assert!(is_svg_document(
            "<svg viewBox=\"0 0 10 10\"><title>Flow</title></svg>"
        ));
        assert_eq!(
            extract_title(
                "html",
                "<html><head><title>Sales Report</title></head></html>",
                None
            ),
            "Sales Report"
        );
        assert_eq!(
            extract_title(
                "react",
                "export default function PricingCalc() { return null; }",
                None
            ),
            "PricingCalc"
        );
        assert_eq!(
            extract_title("svg", "<svg><title>System Map</title></svg>", None),
            "System Map"
        );
        assert_eq!(
            extract_title("markdown", "# Architecture Notes\nBody", None),
            "Architecture Notes"
        );

        let source = "</iframe><script>window.example = true</script>";
        let preview = html_preview_document(source, false);
        assert!(preview.starts_with("<!doctype html><meta http-equiv="));
        assert!(preview.contains("script-src 'none'"));
        let interactive = artifact_preview_document("html", source, true, true);
        assert!(interactive.contains("sandbox=\"allow-scripts\""));
        assert!(interactive.contains("self.origin"));
        assert!(interactive.contains("__domovoiArtifactError"));
        assert!(interactive.contains("color-scheme:dark"));
        assert_eq!(interactive.matches("</iframe>").count(), 1);
    }

    #[test]
    fn collector_groups_versions_by_id_path_and_title() {
        let mut c = Collector::default();
        let (id1, v1) = c.push(EntryInput {
            explicit_id: Some("dash".into()),
            item_id: "i1".into(),
            title: "Dashboard".into(),
            kind: "html".into(),
            language: "html".into(),
            source: Some("<html>v1</html>".into()),
            path: None,
            hosted_url: None,
            summary: "Initial".into(),
            streaming: false,
        });
        let (id2, v2) = c.push(EntryInput {
            explicit_id: Some("dash".into()),
            item_id: "i2".into(),
            title: "Dashboard".into(),
            kind: "html".into(),
            language: "html".into(),
            source: Some("<html>v2</html>".into()),
            path: None,
            hosted_url: Some("https://claude.ai/artifact/dash".into()),
            summary: "Added filters".into(),
            streaming: false,
        });
        assert_eq!((id1, v1), ("dash".into(), 1));
        assert_eq!((id2, v2), ("dash".into(), 2));
        let all = c.finish();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].versions.len(), 2);
        assert_eq!(
            all[0].hosted_url.as_deref(),
            Some("https://claude.ai/artifact/dash")
        );
    }
}
