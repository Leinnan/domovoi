//! Artifact paths and preview documents (`domovoi_core`), exported to the native shells.

#[boltffi::export]
pub fn workspace_html_path(root: &str, path: &str) -> Option<String> {
    domovoi_core::workspace_html_path(root, path)
}

#[boltffi::export]
pub fn workspace_artifact_path(root: &str, path: &str) -> Option<String> {
    domovoi_core::workspace_artifact_path(root, path)
}

#[boltffi::export]
pub fn html_preview_document(source: &str, interactive: bool) -> String {
    domovoi_core::html_preview_document(source, interactive)
}

/// The isolated preview document for `"html"` or `"svg"` artifacts
/// (`domovoi_core::artifact_preview_document` says what each mode allows).
#[boltffi::export]
pub fn artifact_preview_document(
    kind: &str,
    source: &str,
    interactive: bool,
    dark: bool,
) -> String {
    domovoi_core::artifact_preview_document(kind, source, interactive, dark)
}
