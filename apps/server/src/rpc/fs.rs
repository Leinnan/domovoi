//! Filesystem RPCs: folder browsing (add-project dialog), project file reads,
//! and asset URLs.

use super::shell::{RecordOrNot, text_or_empty};
use crate::state::ConnCtx;
use crate::workspace::{BrowseFailure, Failure, FileFailure};
use domovoi_model::typed::{
    AssetCreateUrlResult, FilesystemBrowseEntry, FilesystemBrowseResult, LfsObjectState,
    ProjectFetchLfsObjectResult, ProjectFileLfs, ProjectReadFileResult,
};
use domovoi_rpc::Router;
use serde::Deserialize;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct BrowseInput {
    partial_path: String,
    cwd: Option<String>,
}

/// Why the folder a browse named was not listed: it is missing, or reading it failed with `message`.
fn browse_error(input: &BrowseInput, message: &str, missing: bool) -> Failure {
    Failure::Browse {
        partial_path: input.partial_path.clone(),
        message: message.to_owned(),
        cwd: input.cwd.clone(),
        path_missing: missing.then_some(true),
        failure: (!missing).then_some(BrowseFailure::ReadDirectoryFailed),
    }
}

/// Lists directories under the parent of `partialPath` (or `partialPath` itself
/// when it ends in `/`), filtered by the typed prefix, hidden entries excluded.
async fn browse(_ctx: Arc<ConnCtx>, input: BrowseInput) -> Result<FilesystemBrowseResult, Failure> {
    tokio::task::spawn_blocking(move || browse_blocking(input))
        .await
        .map_err(|e| Failure::Browse {
            partial_path: String::new(),
            message: e.to_string(),
            cwd: None,
            path_missing: None,
            failure: Some(BrowseFailure::ReadDirectoryFailed),
        })?
}

fn browse_blocking(input: BrowseInput) -> Result<FilesystemBrowseResult, Failure> {
    // A `\\?\C:\…` path takes no `/`, which the client may add.
    let expanded = crate::util::plain_path(Path::new(&crate::util::expand_home(
        &input.partial_path.replacen('~', "/HOME", 1),
    )))
    .to_string_lossy()
    .into_owned();
    let raw = if Path::new(&expanded).is_absolute() {
        PathBuf::from(&expanded)
    } else {
        match &input.cwd {
            Some(cwd) => Path::new(cwd).join(&expanded),
            None => {
                return Err(Failure::Browse {
                    partial_path: input.partial_path,
                    message: "Relative paths need a current project.".into(),
                    cwd: None,
                    path_missing: None,
                    failure: Some(BrowseFailure::CurrentProjectRequired),
                });
            }
        }
    };
    // A trailing separator (`\` too on Windows) lists the folder itself.
    let (dir, prefix) =
        if input.partial_path.ends_with(std::path::is_separator) || raw.as_os_str().is_empty() {
            (raw, String::new())
        } else {
            (
                raw.parent().map(Path::to_path_buf).unwrap_or(raw.clone()),
                raw.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default(),
            )
        };
    let read = match std::fs::read_dir(&dir) {
        Ok(r) => r,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            return Err(browse_error(&input, "Directory does not exist.", true));
        }
        Err(e) => return Err(browse_error(&input, &e.to_string(), false)),
    };
    let mut entries: Vec<(String, String)> = read
        .filter_map(Result::ok)
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false) || e.path().is_dir())
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            (!name.starts_with('.') && name.to_lowercase().starts_with(&prefix.to_lowercase()))
                .then(|| (name, e.path().to_string_lossy().into_owned()))
        })
        .collect();
    entries.sort();
    // A root keeps its separator: `C:` alone is drive C's current folder.
    let parent = if dir.parent().is_none() {
        dir.to_string_lossy().into_owned()
    } else {
        dir.to_string_lossy()
            .trim_end_matches(std::path::is_separator)
            .to_owned()
    };
    Ok(FilesystemBrowseResult {
        parent_path: if parent.is_empty() {
            "/".to_owned()
        } else {
            parent
        },
        entries: entries
            .into_iter()
            .map(|(name, full_path)| FilesystemBrowseEntry { name, full_path })
            .collect(),
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ReadFileInput {
    cwd: String,
    relative_path: String,
    #[serde(default)]
    allow_missing: bool,
    #[serde(default)]
    preview_images: bool,
}

const MAX_READ_BYTES: usize = 1 << 20;

async fn read_file(
    ctx: Arc<ConnCtx>,
    input: ReadFileInput,
) -> Result<ProjectReadFileResult, Failure> {
    let err = |failure: FileFailure, message: String| Failure::ReadFile {
        cwd: input.cwd.clone(),
        relative_path: input.relative_path.clone(),
        failure,
        message,
    };
    let cwd = input.cwd.clone();
    let rel = input.relative_path.clone();
    let allow_missing = input.allow_missing;
    let preview_images = input.preview_images;

    // Single blocking open: resolve paths, read metadata + up to 1 KiB head once,
    // and for ordinary non-image/non-LFS text files continue reading the SAME handle
    // bounded to MAX_READ_BYTES + 1.
    enum Opened {
        Missing,
        Ready {
            byte_length: u64,
            /// `None`: the file is binary.
            contents: Option<String>,
            truncated: bool,
        },
        NeedsPreview {
            root: PathBuf,
            resolved: PathBuf,
            head: Vec<u8>,
            pointer: Option<crate::lfs::Pointer>,
            may_be_image: bool,
            may_be_lfs_tracked: bool,
        },
    }

    let opened = tokio::task::spawn_blocking(move || -> Result<Opened, (FileFailure, String)> {
        use std::io::Read;
        let root = std::fs::canonicalize(&cwd)
            .map_err(|e| (FileFailure::OperationFailed, e.to_string()))?;
        let target = root.join(&rel);
        let resolved = match std::fs::canonicalize(&target) {
            Ok(p) => p,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound && allow_missing => {
                return Ok(Opened::Missing);
            }
            Err(e) => return Err((FileFailure::OperationFailed, e.to_string())),
        };
        if !resolved.starts_with(&root) {
            return Err((
                FileFailure::ResolvedPathOutsideRoot,
                "Path resolves outside the project.".into(),
            ));
        }
        let meta = std::fs::metadata(&resolved)
            .map_err(|e| (FileFailure::OperationFailed, e.to_string()))?;
        if !meta.is_file() {
            return Err((FileFailure::PathNotFile, "Not a file.".into()));
        }
        let mut file = std::fs::File::open(&resolved)
            .map_err(|e| (FileFailure::OperationFailed, e.to_string()))?;
        let mut head = Vec::with_capacity(crate::lfs::POINTER_LIMIT.min(meta.len() as usize));
        (&mut file)
            .take(crate::lfs::POINTER_LIMIT as u64)
            .read_to_end(&mut head)
            .map_err(|e| (FileFailure::OperationFailed, e.to_string()))?;

        if preview_images {
            let pointer = crate::lfs::parse_pointer(&head);
            let may_be_image = crate::file_images::image_extension(Path::new(&rel)).is_some()
                || domovoi_media::mime::sniff_mime(&head).is_some_and(|m| m.starts_with("image/"));
            let directory = resolved.parent().unwrap_or(&root);
            let may_be_lfs_tracked =
                pointer.is_none() && crate::lfs::repo_may_use_lfs(&root, directory);
            if pointer.is_some() || may_be_image || may_be_lfs_tracked {
                return Ok(Opened::NeedsPreview {
                    root,
                    resolved,
                    head,
                    pointer,
                    may_be_image,
                    may_be_lfs_tracked,
                });
            }
        }

        let mut buf = head;
        let remaining = (MAX_READ_BYTES as u64 + 1).saturating_sub(buf.len() as u64);
        if remaining > 0 {
            (&mut file)
                .take(remaining)
                .read_to_end(&mut buf)
                .map_err(|e| (FileFailure::OperationFailed, e.to_string()))?;
        }
        let truncated = buf.len() > MAX_READ_BYTES;
        let slice = &buf[..buf.len().min(MAX_READ_BYTES)];
        match std::str::from_utf8(slice) {
            Ok(text) => Ok(Opened::Ready {
                byte_length: meta.len(),
                contents: Some(text.to_owned()),
                truncated,
            }),
            Err(_) => {
                // If truncated mid-UTF-8 codepoint, trim up to 3 trailing bytes.
                if truncated {
                    let valid_up_to = std::str::from_utf8(slice)
                        .err()
                        .map(|e| e.valid_up_to())
                        .unwrap_or(0);
                    if slice.len() - valid_up_to <= 3
                        && let Ok(text) = std::str::from_utf8(&slice[..valid_up_to])
                    {
                        return Ok(Opened::Ready {
                            byte_length: meta.len(),
                            contents: Some(text.to_owned()),
                            truncated: true,
                        });
                    }
                }
                Ok(Opened::Ready {
                    byte_length: meta.len(),
                    contents: None,
                    truncated,
                })
            }
        }
    })
    .await
    .map_err(|e| err(FileFailure::OperationFailed, e.to_string()))?
    .map_err(|(f, m)| err(f, m))?;

    match opened {
        Opened::Missing => Ok(ProjectReadFileResult {
            relative_path: input.relative_path,
            contents: String::new(),
            byte_length: 0,
            truncated: false,
            image_url: None,
            exists: Some(false),
            lfs: None,
        }),
        Opened::Ready {
            byte_length,
            contents,
            truncated,
        } => {
            let Some(contents) = contents else {
                return Err(err(FileFailure::BinaryFile, "Binary file.".into()));
            };
            Ok(ProjectReadFileResult {
                relative_path: input.relative_path,
                contents,
                byte_length,
                truncated,
                image_url: None,
                exists: Some(true),
                lfs: None,
            })
        }
        Opened::NeedsPreview {
            root,
            resolved,
            head,
            pointer,
            may_be_image,
            may_be_lfs_tracked,
        } => {
            if let Some(preview) = read_preview(
                &ctx.state.paths.userdata,
                &root,
                &resolved,
                &input.relative_path,
                head,
                pointer,
                may_be_image,
                may_be_lfs_tracked,
            )
            .await
            .map_err(|message| err(FileFailure::OperationFailed, message))?
            {
                return Ok(preview);
            }
            // Image/LFS probe declined: bounded read on blocking pool.
            let (contents, byte_length, truncated) =
                tokio::task::spawn_blocking(move || read_text_bounded(&resolved))
                    .await
                    .map_err(|e| err(FileFailure::OperationFailed, e.to_string()))?
                    .map_err(|(f, m)| err(f, m))?;
            Ok(ProjectReadFileResult {
                relative_path: input.relative_path,
                contents,
                byte_length,
                truncated,
                image_url: None,
                exists: Some(true),
                lfs: None,
            })
        }
    }
}

fn read_text_bounded(resolved: &Path) -> Result<(String, u64, bool), (FileFailure, String)> {
    use std::io::Read;
    let meta =
        std::fs::metadata(resolved).map_err(|e| (FileFailure::OperationFailed, e.to_string()))?;
    let mut buf = Vec::with_capacity((MAX_READ_BYTES + 1).min(meta.len() as usize));
    std::fs::File::open(resolved)
        .map_err(|e| (FileFailure::OperationFailed, e.to_string()))?
        .take(MAX_READ_BYTES as u64 + 1)
        .read_to_end(&mut buf)
        .map_err(|e| (FileFailure::OperationFailed, e.to_string()))?;
    let truncated = buf.len() > MAX_READ_BYTES;
    let slice = &buf[..buf.len().min(MAX_READ_BYTES)];
    let contents = match std::str::from_utf8(slice) {
        Ok(text) => text.to_owned(),
        Err(e) if truncated && slice.len() - e.valid_up_to() <= 3 => {
            String::from_utf8_lossy(&slice[..e.valid_up_to()]).into_owned()
        }
        Err(_) => return Err((FileFailure::BinaryFile, "Binary file.".into())),
    };
    Ok((contents, meta.len(), truncated))
}

/// Text as `projects.readFile` gives it (at most 1 MiB); empty for a binary file.
fn text_of(bytes: &[u8]) -> (String, bool) {
    let slice = &bytes[..bytes.len().min(MAX_READ_BYTES)];
    match std::str::from_utf8(slice) {
        Ok(text) => (text.to_owned(), bytes.len() > MAX_READ_BYTES),
        Err(_) => (String::new(), false),
    }
}

/// A `previewImages` read (Domovoi's clients): an image's link, and for a
/// file kept in Git LFS its object (from the repository's cache) and state.
/// `None`: an ordinary file, read as t3code reads it.
#[expect(clippy::too_many_arguments)]
async fn read_preview(
    userdata: &Path,
    root: &Path,
    resolved: &Path,
    relative_path: &str,
    head: Vec<u8>,
    pointer: Option<crate::lfs::Pointer>,
    may_be_image: bool,
    may_be_lfs_tracked: bool,
) -> Result<Option<ProjectReadFileResult>, String> {
    let directory = resolved.parent().unwrap_or(root);
    let name = resolved
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(relative_path);
    let reply = |contents: String,
                 byte_length: u64,
                 truncated: bool,
                 image_url: Option<String>,
                 lfs: Option<ProjectFileLfs>| ProjectReadFileResult {
        relative_path: relative_path.to_owned(),
        contents,
        byte_length,
        truncated,
        image_url,
        exists: Some(true),
        lfs,
    };
    // A pointer whose object isn't shown: its text, and why.
    let unresolved = |pointer: &crate::lfs::Pointer, state: LfsObjectState| {
        let lfs = ProjectFileLfs {
            oid: pointer.oid.clone(),
            size: pointer.size,
            state,
        };
        reply(
            String::from_utf8_lossy(&head).into_owned(),
            pointer.size,
            false,
            None,
            Some(lfs),
        )
    };
    if may_be_image {
        match crate::file_images::issue(userdata, root, resolved, relative_path).await {
            Ok(Some(image)) => {
                let lfs = if pointer.is_some()
                    || (may_be_lfs_tracked && crate::lfs::tracked(directory, name).await)
                {
                    Some(ProjectFileLfs {
                        oid: image.digest,
                        size: image.byte_length,
                        state: LfsObjectState::Cached,
                    })
                } else {
                    None
                };
                return Ok(Some(reply(
                    String::new(),
                    image.byte_length,
                    false,
                    Some(image.url),
                    lfs,
                )));
            }
            Ok(None) => {}
            Err(crate::file_images::ImageError::Lfs(state)) => {
                let pointer = pointer.ok_or("The Git LFS pointer changed while it was read.")?;
                return Ok(Some(unresolved(&pointer, state)));
            }
            Err(crate::file_images::ImageError::Message(message)) => return Err(message),
        }
    }
    if let Some(pointer) = pointer {
        return Ok(Some(
            match crate::lfs::read_object(directory, &pointer, crate::file_images::MAX_BYTES).await
            {
                Ok(object) => {
                    let (contents, truncated) = text_of(&object);
                    let lfs = ProjectFileLfs {
                        oid: pointer.oid,
                        size: pointer.size,
                        state: LfsObjectState::Cached,
                    };
                    reply(contents, pointer.size, truncated, None, Some(lfs))
                }
                Err(state) => unresolved(&pointer, state),
            },
        ));
    }
    // Kept in LFS and checked out: the file is the object.
    if may_be_lfs_tracked && crate::lfs::tracked(directory, name).await {
        let bytes = tokio::fs::read(resolved).await.map_err(|e| e.to_string())?;
        let (contents, truncated) = text_of(&bytes);
        let lfs = ProjectFileLfs {
            oid: crate::util::sha256_hex(&bytes),
            size: bytes.len() as u64,
            state: LfsObjectState::Cached,
        };
        return Ok(Some(reply(
            contents,
            bytes.len() as u64,
            truncated,
            None,
            Some(lfs),
        )));
    }
    Ok(None)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FetchLfsObjectInput {
    cwd: String,
    relative_path: String,
}

/// Domovoi's own `projects.fetchLfsObject`: downloads a Git LFS file's
/// object into the repository's cache (the working tree is left as it is),
/// so its preview shows the object.
async fn fetch_lfs_object(
    _ctx: Arc<ConnCtx>,
    input: FetchLfsObjectInput,
) -> Result<ProjectFetchLfsObjectResult, Failure> {
    let err = |failure: FileFailure, message: String| Failure::ReadFile {
        cwd: input.cwd.clone(),
        relative_path: input.relative_path.clone(),
        failure,
        message,
    };
    let root = std::fs::canonicalize(&input.cwd)
        .map_err(|e| err(FileFailure::OperationFailed, e.to_string()))?;
    let resolved = std::fs::canonicalize(root.join(&input.relative_path))
        .map_err(|e| err(FileFailure::OperationFailed, e.to_string()))?;
    if !resolved.starts_with(&root) {
        return Err(err(
            FileFailure::ResolvedPathOutsideRoot,
            "Path resolves outside the project.".into(),
        ));
    }
    if !resolved.is_file() {
        return Err(err(FileFailure::PathNotFile, "Not a file.".into()));
    }
    let directory = resolved.parent().unwrap_or(&root);
    let name = resolved
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or(&input.relative_path);
    let head = crate::lfs::head(&resolved)
        .await
        .map_err(|e| err(FileFailure::OperationFailed, e.to_string()))?;
    let state = match crate::lfs::parse_pointer(&head) {
        Some(pointer) => crate::lfs::fetch(directory, name, &pointer)
            .await
            .map_err(|message| err(FileFailure::OperationFailed, message))?,
        // Checked out already: the file is the object.
        None if crate::lfs::tracked(directory, name).await => LfsObjectState::Cached,
        None => {
            return Err(err(
                FileFailure::OperationFailed,
                "This file isn't kept in Git LFS.".into(),
            ));
        }
    };
    Ok(ProjectFetchLfsObjectResult {
        relative_path: input.relative_path,
        state,
    })
}

/// `AssetCreateUrlInput` for attachments and project image assets.
#[derive(Deserialize, Default)]
struct CreateAssetUrlInput {
    #[serde(default)]
    resource: RecordOrNot<AssetResource>,
}

/// The fields needed for attachments, saved project icons, picker thumbnails,
/// and Mermaid diagrams (`mermaid-diagram`, Domovoi's own: `source` and a
/// `theme` of `dark` or `light`).
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct AssetResource {
    #[serde(default, rename = "_tag", deserialize_with = "text_or_empty")]
    tag: String,
    #[serde(default, deserialize_with = "text_or_empty")]
    attachment_id: String,
    #[serde(default, deserialize_with = "text_or_empty")]
    cwd: String,
    #[serde(default, deserialize_with = "text_or_empty")]
    path: String,
    #[serde(default, deserialize_with = "text_or_empty")]
    source: String,
    #[serde(default, deserialize_with = "text_or_empty")]
    theme: String,
    /// `media-file` and `tool-output-image`: the thread the image is shown in.
    #[serde(default, deserialize_with = "text_or_empty")]
    thread_id: String,
    /// `tool-output-image`: the tool call, and which of its result's images.
    #[serde(default, deserialize_with = "text_or_empty")]
    item_id: String,
    #[serde(default)]
    index: usize,
}

/// An unresolved icon uses the existing missing asset response.
async fn create_asset_url(
    ctx: Arc<ConnCtx>,
    RecordOrNot(input): RecordOrNot<CreateAssetUrlInput>,
) -> Result<AssetCreateUrlResult, crate::attachments::Failure> {
    let RecordOrNot(resource) = input.resource;
    let userdata = ctx.state.paths.userdata.clone();
    if resource.tag == "attachment" {
        let id = resource.attachment_id;
        return tokio::task::spawn_blocking(move || {
            crate::attachments::issue_asset_url(&userdata, &id)
        })
        .await
        .unwrap_or_else(|_| {
            Err(crate::attachments::Failure::AssetUrl {
                message: "Could not read the attachment.".into(),
            })
        });
    }
    // An image an agent looked at, anywhere on this machine.
    if resource.tag == "media-file"
        && let Some(asset) = crate::file_images::issue_media(&userdata, &resource.path)
            .await
            .map_err(|message| crate::attachments::Failure::AssetUrl { message })?
    {
        return Ok(asset);
    }
    if resource.tag == "tool-output-image" {
        let store = ctx.state.store.clone();
        let (thread_id, item_id, index) = (resource.thread_id, resource.item_id, resource.index);
        return tokio::task::spawn_blocking(move || {
            crate::tool_images::issue(&userdata, &store, &thread_id, &item_id, index)
        })
        .await
        .unwrap_or_else(|_| {
            Err(crate::attachments::Failure::AssetUrl {
                message: "Tool output image was not found.".into(),
            })
        });
    }
    if resource.tag == "mermaid-diagram" {
        return crate::diagrams::issue(
            &ctx.state.paths.userdata,
            &resource.source,
            resource.theme == "dark",
        )
        .await;
    }
    if resource.tag == "mermaid-diagram-svg" {
        return crate::diagrams::issue_svg(
            &ctx.state.paths.userdata,
            &resource.source,
            resource.theme == "dark",
        )
        .await;
    }
    if resource.tag == "artifact-bundle" {
        return crate::artifacts::issue_bundle(
            &ctx.state.paths.userdata,
            &resource.cwd,
            &resource.path,
        );
    }
    if resource.tag == "artifact-react" {
        return crate::artifacts::issue_react_preview(
            &ctx.state.paths.userdata,
            &resource.source,
            resource.theme == "dark",
        );
    }
    if matches!(
        resource.tag.as_str(),
        "project-favicon" | "draft-workspace-file"
    ) && let Ok(projects) = ctx.state.store.list_projects()
        && let Some(project) = projects
            .into_iter()
            .find(|project| crate::util::same_folder(&project.workspace_root, &resource.cwd))
    {
        let thumbnail = resource.tag == "draft-workspace-file";
        let selected = if thumbnail {
            Some(resource.path.as_str())
        } else {
            project.favicon_path.as_deref()
        };
        let automatic = !thumbnail && !crate::managed::is_scratch_root(&project.workspace_root);
        if let Some(asset) = crate::project_icons::asset(
            &ctx.state.paths.userdata,
            &project.workspace_root,
            selected,
            automatic,
        )
        .await
        {
            return Ok(asset);
        }
    }
    let expires_at = crate::time_fmt::now_millis() + crate::file_images::TTL_MS;
    Ok(AssetCreateUrlResult {
        relative_url: "/api/assets/none/project-favicon-missing".into(),
        expires_at: expires_at.into(),
        source_path: None,
        image_dimensions: None,
        file_revision: None,
        thumbnail_url: None,
    })
}

#[derive(serde::Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct ResolveIconsInput {
    #[serde(default)]
    project_ids: Vec<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolvedProjectIcon {
    project_id: String,
    relative_url: String,
    expires_at: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    source_path: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    file_revision: Option<String>,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct ResolveIconsResult {
    icons: Vec<ResolvedProjectIcon>,
}

async fn resolve_icons(
    ctx: Arc<ConnCtx>,
    input: ResolveIconsInput,
) -> Result<ResolveIconsResult, crate::attachments::Failure> {
    let projects =
        ctx.state
            .store
            .list_projects()
            .map_err(|e| crate::attachments::Failure::AssetUrl {
                message: format!("failed to list projects: {e}"),
            })?;
    let filter: std::collections::HashSet<&str> =
        input.project_ids.iter().map(String::as_str).collect();
    let targets: Vec<_> = projects
        .into_iter()
        .filter(|p| filter.is_empty() || filter.contains(p.id.as_str()))
        .collect();
    let userdata = ctx.state.paths.userdata.clone();
    let fallback_expires = crate::time_fmt::now_millis() + crate::file_images::TTL_MS;
    let futs = targets.into_iter().map(|project| {
        let userdata = userdata.clone();
        async move {
            let automatic = !crate::managed::is_scratch_root(&project.workspace_root);
            let asset = crate::project_icons::asset(
                &userdata,
                &project.workspace_root,
                project.favicon_path.as_deref(),
                automatic,
            )
            .await;
            match asset {
                Some(asset) => ResolvedProjectIcon {
                    project_id: project.id.as_str().to_owned(),
                    relative_url: asset.relative_url,
                    expires_at: asset.expires_at.as_i64().unwrap_or(fallback_expires),
                    source_path: asset.source_path,
                    file_revision: asset.file_revision,
                },
                None => ResolvedProjectIcon {
                    project_id: project.id.as_str().to_owned(),
                    relative_url: "/api/assets/none/project-favicon-missing".into(),
                    expires_at: fallback_expires,
                    source_path: None,
                    file_revision: None,
                },
            }
        }
    });
    let icons = futures::future::join_all(futs).await;
    Ok(ResolveIconsResult { icons })
}

pub fn register(r: Router<ConnCtx>) -> Router<ConnCtx> {
    r.unary("filesystem.browse", browse)
        .unary("projects.readFile", read_file)
        .unary("projects.fetchLfsObject", fetch_lfs_object)
        .unary("projects.resolveIcons", resolve_icons)
        .unary("assets.createUrl", create_asset_url)
}
