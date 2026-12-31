//! Read-only image previews for project files and locally cached Git LFS objects.
//!
//! PNG, JPEG, GIF and WebP are served as they are; SVG, ICO, BMP and TIFF
//! are drawn as PNG here, so every client can show them.

use crate::{asset, blobs, lfs, mime::sniff_mime, util::sha256_hex};
use domovoi_model::typed::{AssetCreateUrlResult, LfsObjectState};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tokio::fs::{self, File};
use tokio::io::AsyncReadExt;

pub const ROUTE_PREFIX: &str = "/api/assets/project-image";
const KIND: &str = "project-image-read-v1";
pub const TTL_MS: i64 = 5 * 60_000;
/// The most a preview reads of a file (or of a Git LFS object).
pub const MAX_BYTES: u64 = 20 * 1024 * 1024;
const MAX_PIXELS: usize = 32_000_000;
const TOO_LARGE: &str = "This image exceeds the 20 MiB preview limit.";
const BAD_IMAGE: &str = "This file could not be read as a supported image.";

/// Why an image has no preview.
#[derive(Debug, PartialEq)]
pub enum ImageError {
    /// A Git LFS pointer whose object can't be shown (not downloaded, too
    /// large, not matching): the reader says so beside the pointer.
    Lfs(LfsObjectState),
    Message(String),
}

impl From<&str> for ImageError {
    fn from(message: &str) -> Self {
        Self::Message(message.into())
    }
}

impl ImageError {
    fn message(self) -> String {
        match self {
            Self::Message(message) => message,
            Self::Lfs(_) => "This Git LFS image can't be shown.".into(),
        }
    }
}

/// A project image's preview link.
pub struct Issued {
    pub url: String,
    pub byte_length: u64,
    /// SHA-256 of the image: its Git LFS oid, when it is kept there.
    pub digest: String,
}

/// A content-addressed diff image published to the blob store (`/api/blob/<token>/display`).
pub struct PublishedDiffImage {
    pub url: String,
    pub digest: String,
    pub byte_length: u64,
    pub width: u32,
    pub height: u32,
    pub is_svg: bool,
    pub lfs: Option<domovoi_model::typed::ProjectFileLfs>,
}

/// Validates raw bytes (or a Git LFS pointer when `lfs_dir` is provided),
/// rasterizes SVG/ICO/BMP/TIFF to PNG, stores the result in `blobs`, and returns
/// a signed display URL plus metadata. Returns `Ok(None)` when the bytes are not
/// a supported image.
pub async fn issue_bytes(
    userdata: &Path,
    mut bytes: Vec<u8>,
    path: &Path,
    lfs_dir: Option<&Path>,
) -> Result<Option<PublishedDiffImage>, ImageError> {
    let extension = image_extension(path);
    let pointer = extension.and_then(|_| lfs::parse_pointer(&bytes));
    let (mime, byte_length, lfs_meta) = if let Some(pointer) = pointer {
        let directory = lfs_dir.ok_or(ImageError::Lfs(LfsObjectState::Missing))?;
        bytes = lfs::read_object(directory, &pointer, MAX_BYTES)
            .await
            .map_err(ImageError::Lfs)?;
        let mime = image_mime(&bytes, extension).ok_or(BAD_IMAGE)?;
        let lfs_meta = domovoi_model::typed::ProjectFileLfs {
            oid: pointer.oid,
            size: pointer.size,
            state: LfsObjectState::Cached,
        };
        (mime, pointer.size, Some(lfs_meta))
    } else {
        if bytes.len() as u64 > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        let Some(mime) = image_mime(&bytes, extension) else {
            return Ok(None);
        };
        let len = bytes.len() as u64;
        (mime, len, None)
    };
    if mime != "image/svg+xml" && mime != "image/x-icon" {
        let size = imagesize::blob_size(&bytes).map_err(|_| BAD_IMAGE)?;
        if size.width == 0 || size.height == 0 {
            return Err(BAD_IMAGE.into());
        }
        if size.width.saturating_mul(size.height) > MAX_PIXELS {
            return Err("This image exceeds the 32 megapixel preview limit.".into());
        }
    }
    let is_svg = mime == "image/svg+xml";
    let owned = userdata.to_owned();
    let image = Image {
        mime,
        bytes,
        digest: String::new(),
    };
    let blob = tokio::task::spawn_blocking(move || {
        if drawn_as_png(image.mime) {
            blobs::put(&owned, &raster_png(&image, None)?, "image/png").ok()
        } else {
            blobs::put(&owned, &image.bytes, image.mime).ok()
        }
    })
    .await
    .ok()
    .flatten()
    .ok_or(BAD_IMAGE)?;
    let asset = blobs::asset(userdata, &blob, None, None)
        .map_err(|_| ImageError::Message("Could not open an image preview.".into()))?;
    Ok(Some(PublishedDiffImage {
        url: asset.relative_url,
        digest: blob.sha,
        byte_length,
        width: blob.width,
        height: blob.height,
        is_svg,
        lfs: lfs_meta,
    }))
}

#[derive(Serialize, Deserialize)]
struct Claims {
    kind: String,
    root: PathBuf,
    relative_path: String,
    digest: String,
    expires_at: i64,
    #[serde(default)]
    icon: bool,
}

pub async fn issue(
    userdata: &Path,
    root: &Path,
    resolved: &Path,
    relative_path: &str,
) -> Result<Option<Issued>, ImageError> {
    let Some(image) = load(resolved, Path::new(relative_path), false).await? else {
        return Ok(None);
    };
    let claims = Claims {
        kind: KIND.into(),
        root: root.to_owned(),
        relative_path: relative_path.into(),
        digest: image.digest.clone(),
        expires_at: crate::time_fmt::now_millis() + TTL_MS,
        icon: false,
    };
    let token = asset::sign_asset_claims(userdata, &claims)
        .map_err(|_| "Could not open an image preview.")?;
    Ok(Some(Issued {
        url: format!("{ROUTE_PREFIX}/{token}"),
        byte_length: image.bytes.len() as u64,
        digest: image.digest,
    }))
}

/// A URL for an image file anywhere on this machine that an agent looked at
/// (`media-file`): an absolute local path to a supported image, at most 20 MiB.
/// It is served from the image store (`crate::blobs`), with a thumbnail; an
/// SVG, ICO, BMP or TIFF is drawn as PNG first. The client asks again after
/// [`TTL_MS`], so a file that changed is shown as it is now. `None` when it
/// is gone or is no image.
pub async fn issue_media(
    userdata: &Path,
    path: &str,
) -> Result<Option<AssetCreateUrlResult>, String> {
    let given = Path::new(path);
    // A network path (`//host/share`) is never read on a link's behalf.
    if !given.is_absolute()
        || path.starts_with("//")
        || path.starts_with("\\\\")
        || image_extension(given).is_none()
    {
        return Ok(None);
    }
    let Ok(resolved) = fs::canonicalize(given).await else {
        return Ok(None);
    };
    let Some(name) = resolved
        .file_name()
        .and_then(|n| n.to_str())
        .map(str::to_owned)
    else {
        return Ok(None);
    };
    if !fs::metadata(&resolved).await.is_ok_and(|m| m.is_file()) {
        return Ok(None);
    }
    let refresh_at = crate::time_fmt::now_millis() + TTL_MS;
    let answer = |blob: blobs::Blob| {
        blobs::asset(userdata, &blob, Some(refresh_at), Some(path.to_owned()))
            .map(Some)
            .map_err(|_| "Could not open an image preview.".to_owned())
    };
    // A PNG, JPEG, GIF or WebP stored before and unchanged since is not read again.
    if let Some(mime) = image_extension(&resolved).and_then(blobs::web_mime) {
        let (userdata, file) = (userdata.to_owned(), resolved.clone());
        if let Ok(Ok(blob)) =
            tokio::task::spawn_blocking(move || blobs::put_file(&userdata, &file, mime)).await
        {
            return answer(blob);
        }
    }
    let Some(image) = load(&resolved, Path::new(&name), false)
        .await
        .map_err(ImageError::message)?
    else {
        return Ok(None);
    };
    let owned = userdata.to_owned();
    let blob = tokio::task::spawn_blocking(move || {
        if drawn_as_png(image.mime) {
            blobs::put(&owned, &raster_png(&image, None)?, "image/png").ok()
        } else {
            blobs::put(&owned, &image.bytes, image.mime).ok()
        }
    })
    .await
    .ok()
    .flatten()
    .ok_or(BAD_IMAGE)?;
    answer(blob)
}

pub async fn issue_icon(
    userdata: &Path,
    root: &Path,
    resolved: &Path,
    relative_path: &str,
) -> Option<(String, String, i64)> {
    let image = load(resolved, Path::new(relative_path), true)
        .await
        .ok()??;
    let digest = image.digest.clone();
    // Verify that the source can be rendered before returning it as an automatic choice.
    tokio::task::spawn_blocking(move || raster_png(&image, Some(ICON_SIDE)))
        .await
        .ok()??;
    let expires_at = crate::time_fmt::now_millis() + TTL_MS;
    let claims = Claims {
        kind: KIND.into(),
        root: root.to_owned(),
        relative_path: relative_path.into(),
        digest: digest.clone(),
        expires_at,
        icon: true,
    };
    let token = asset::sign_asset_claims(userdata, &claims).ok()?;
    Some((format!("{ROUTE_PREFIX}/{token}"), digest, expires_at))
}

const ICON_SIDE: u32 = 128;

/// `source` as PNG, fitted into `side` × `side` when given.
fn raster_png(source: &Image, side: Option<u32>) -> Option<Vec<u8>> {
    if source.mime == "image/svg+xml" {
        return svg_to_png(&source.bytes, side.map_or(2048.0, |s| s as f32));
    }
    let format = match source.mime {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        "image/gif" => image::ImageFormat::Gif,
        "image/webp" => image::ImageFormat::WebP,
        "image/x-icon" => image::ImageFormat::Ico,
        "image/bmp" => image::ImageFormat::Bmp,
        "image/tiff" => image::ImageFormat::Tiff,
        _ => return None,
    };
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(&source.bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some((MAX_PIXELS * 4) as u64);
    reader.limits(limits);
    let mut decoded = reader.decode().ok()?;
    if let Some(side) = side {
        decoded = decoded.thumbnail(side, side);
    }
    let mut png = std::io::Cursor::new(Vec::new());
    decoded.write_to(&mut png, image::ImageFormat::Png).ok()?;
    Some(png.into_inner())
}

/// Formats not every client draws: served as PNG.
fn drawn_as_png(mime: &str) -> bool {
    matches!(
        mime,
        "image/svg+xml" | "image/x-icon" | "image/bmp" | "image/tiff"
    )
}

pub async fn read(userdata: &Path, token: &str) -> Option<(&'static str, Vec<u8>)> {
    let claims: Claims = asset::verify_asset_claims(userdata, token)?;
    if claims.kind != KIND || claims.expires_at <= crate::time_fmt::now_millis() {
        return None;
    }
    let path = Path::new(&claims.relative_path);
    let resolved = fs::canonicalize(claims.root.join(path)).await.ok()?;
    if !resolved.starts_with(&claims.root) || !fs::metadata(&resolved).await.ok()?.is_file() {
        return None;
    }
    let image = load(&resolved, path, claims.icon).await.ok()??;
    if image.digest != claims.digest {
        return None;
    }
    if claims.icon {
        Some((
            "image/png",
            tokio::task::spawn_blocking(move || raster_png(&image, Some(ICON_SIDE)))
                .await
                .ok()??,
        ))
    } else if drawn_as_png(image.mime) {
        Some((
            "image/png",
            tokio::task::spawn_blocking(move || raster_png(&image, None))
                .await
                .ok()??,
        ))
    } else {
        Some((image.mime, image.bytes))
    }
}

struct Image {
    mime: &'static str,
    bytes: Vec<u8>,
    digest: String,
}

/// The image type a file's extension names, of those previews show.
pub fn image_extension(path: &Path) -> Option<&'static str> {
    match path.extension()?.to_str()?.to_ascii_lowercase().as_str() {
        "png" => Some("image/png"),
        "jpg" | "jpeg" => Some("image/jpeg"),
        "gif" => Some("image/gif"),
        "webp" => Some("image/webp"),
        "svg" => Some("image/svg+xml"),
        "ico" => Some("image/x-icon"),
        "bmp" => Some("image/bmp"),
        "tif" | "tiff" => Some("image/tiff"),
        _ => None,
    }
}

/// The image `head` starts, by its signature. ICO, BMP and TIFF signatures
/// are short, so they only count with their file extension.
fn image_mime(head: &[u8], extension: Option<&'static str>) -> Option<&'static str> {
    sniff_mime(head)
        .filter(|mime| mime.starts_with("image/"))
        .or_else(|| {
            let expected = extension?;
            let matches = match expected {
                "image/svg+xml" => true,
                "image/x-icon" => head.starts_with(&[0, 0, 1, 0]),
                "image/bmp" => head.starts_with(b"BM"),
                "image/tiff" => head.starts_with(b"II*\0") || head.starts_with(b"MM\0*"),
                _ => false,
            };
            matches.then_some(expected)
        })
}

async fn load(resolved: &Path, path: &Path, icon: bool) -> Result<Option<Image>, ImageError> {
    let extension = image_extension(path);
    let detect = |bytes: &[u8]| {
        if icon && bytes.starts_with(&[0, 0, 1, 0]) {
            Some("image/x-icon")
        } else {
            image_mime(bytes, extension)
        }
    };
    let mut file = File::open(resolved)
        .await
        .map_err(|e| ImageError::Message(e.to_string()))?;
    let mut bytes = Vec::new();
    (&mut file)
        .take(lfs::POINTER_LIMIT as u64)
        .read_to_end(&mut bytes)
        .await
        .map_err(|e| ImageError::Message(e.to_string()))?;

    let pointer = extension.and_then(|_| lfs::parse_pointer(&bytes));
    let (mime, digest) = if let Some(pointer) = pointer {
        let directory = resolved
            .parent()
            .ok_or(ImageError::Lfs(LfsObjectState::Missing))?;
        bytes = lfs::read_object(directory, &pointer, MAX_BYTES)
            .await
            .map_err(ImageError::Lfs)?;
        (detect(&bytes).ok_or(BAD_IMAGE)?, pointer.oid)
    } else {
        let mime = match detect(&bytes) {
            Some(mime) => mime,
            None if extension.is_some() => return Err(BAD_IMAGE.into()),
            None => return Ok(None),
        };
        if file
            .metadata()
            .await
            .map_err(|e| ImageError::Message(e.to_string()))?
            .len()
            > MAX_BYTES
        {
            return Err(TOO_LARGE.into());
        }
        file.take(MAX_BYTES + 1 - bytes.len() as u64)
            .read_to_end(&mut bytes)
            .await
            .map_err(|e| ImageError::Message(e.to_string()))?;
        if bytes.len() as u64 > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        (mime, sha256_hex(&bytes))
    };
    if mime != "image/svg+xml" && mime != "image/x-icon" {
        let size = imagesize::blob_size(&bytes).map_err(|_| BAD_IMAGE)?;
        if size.width == 0 || size.height == 0 {
            return Err(BAD_IMAGE.into());
        }
        if size.width.saturating_mul(size.height) > MAX_PIXELS {
            return Err("This image exceeds the 32 megapixel preview limit.".into());
        }
    }
    Ok(Some(Image {
        mime,
        bytes,
        digest,
    }))
}

fn svg_to_png(bytes: &[u8], max_side: f32) -> Option<Vec<u8>> {
    use resvg::{tiny_skia, usvg};
    static FONTS: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();
    let xml = roxmltree::Document::parse_with_options(
        std::str::from_utf8(bytes).ok()?,
        roxmltree::ParsingOptions {
            nodes_limit: 50_000,
            ..Default::default()
        },
    )
    .ok()?;
    let embedded_budget = parking_lot::Mutex::new(MAX_PIXELS);
    let decode_embedded = usvg::ImageHrefResolver::default_data_resolver();
    let options = usvg::Options {
        image_href_resolver: usvg::ImageHrefResolver {
            resolve_data: Box::new(|_, data, options| {
                let mime = image_mime(&data, None)?;
                let size = imagesize::blob_size(&data).ok()?;
                let pixels = size.width.checked_mul(size.height)?;
                let mut remaining = embedded_budget.lock();
                *remaining = remaining.checked_sub(pixels)?;
                decode_embedded(mime, data, options)
            }),
            resolve_string: Box::new(|_, _| None),
        },
        fontdb: FONTS
            .get_or_init(|| {
                let mut db = usvg::fontdb::Database::new();
                db.load_system_fonts();
                Arc::new(db)
            })
            .clone(),
        ..Default::default()
    };
    let tree = usvg::Tree::from_xmltree(&xml, &options).ok()?;
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = (max_side / width.max(height)).min(1.0);
    let mut pixmap = tiny_skia::Pixmap::new(
        (width * scale).ceil() as u32,
        (height * scale).ceil() as u32,
    )?;
    resvg::render(
        &tree,
        tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    pixmap.encode_png().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn an_image_an_agent_viewed_gets_a_link_anywhere_but_nothing_else_does() {
        let dir = std::env::temp_dir().join(format!("domovoi-media-{}", crate::util::new_uuid()));
        std::fs::create_dir(&dir).unwrap();
        let shot = dir.join("shot.svg");
        std::fs::write(
            &shot,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#,
        )
        .unwrap();
        std::fs::write(dir.join("notes.txt"), "text").unwrap();
        let asset = issue_media(&dir, shot.to_str().unwrap())
            .await
            .unwrap()
            .expect("a link");
        let token = asset
            .relative_url
            .strip_prefix(&format!("{}/", blobs::ROUTE_PREFIX))
            .unwrap()
            .strip_suffix("/display")
            .unwrap();
        let (_, mime, sha) =
            blobs::read(&dir, token, blobs::Variant::Display).expect("served from the image store");
        assert_eq!(mime, "image/png", "drawn as PNG");
        assert_eq!(asset.file_revision.as_deref(), Some(sha.as_str()));
        assert!(
            asset.expires_at.as_i64().unwrap() <= crate::time_fmt::now_millis() + TTL_MS,
            "asked for again soon: the file may change"
        );
        assert!(
            issue_media(&dir, dir.join("notes.txt").to_str().unwrap())
                .await
                .unwrap()
                .is_none(),
            "not an image"
        );
        assert!(
            issue_media(&dir, "shot.svg").await.unwrap().is_none(),
            "not an absolute path"
        );
        assert!(
            issue_media(&dir, dir.join("gone.png").to_str().unwrap())
                .await
                .unwrap()
                .is_none()
        );
        // The file changed: asked for again, it is another image.
        std::fs::write(
            &shot,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="2"/>"#,
        )
        .unwrap();
        let changed = issue_media(&dir, shot.to_str().unwrap())
            .await
            .unwrap()
            .expect("a link");
        assert_ne!(changed.file_revision, asset.file_revision);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn expired_image_claim_is_refused() {
        let dir =
            std::env::temp_dir().join(format!("domovoi-image-link-{}", crate::util::new_uuid()));
        std::fs::create_dir(&dir).unwrap();
        let path = dir.join("picture.svg");
        std::fs::write(
            &path,
            r#"<svg xmlns="http://www.w3.org/2000/svg" width="1" height="1"/>"#,
        )
        .unwrap();
        let digest = sha256_hex(&std::fs::read(&path).unwrap());
        let token = |expires_at| {
            asset::sign_asset_claims(
                &dir,
                &Claims {
                    kind: KIND.into(),
                    root: dir.canonicalize().unwrap(),
                    relative_path: "picture.svg".into(),
                    digest: digest.clone(),
                    expires_at,
                    icon: false,
                },
            )
            .unwrap()
        };
        assert!(
            read(&dir, &token(crate::time_fmt::now_millis() + TTL_MS))
                .await
                .is_some()
        );
        assert!(
            read(&dir, &token(crate::time_fmt::now_millis() - 1))
                .await
                .is_none()
        );
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[tokio::test]
    async fn issue_bytes_publishes_svg_and_rejects_non_image_and_missing_lfs() {
        let dir =
            std::env::temp_dir().join(format!("domovoi-diff-img-{}", crate::util::new_uuid()));
        std::fs::create_dir(&dir).unwrap();
        let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="8" height="4"/>"#;
        let published = issue_bytes(&dir, svg.to_vec(), Path::new("icons/logo.svg"), None)
            .await
            .unwrap()
            .expect("svg published");
        assert!(published.is_svg);
        assert_eq!((published.width, published.height), (8, 4));
        assert!(published.url.starts_with(blobs::ROUTE_PREFIX));

        assert!(
            issue_bytes(&dir, b"plain text".to_vec(), Path::new("notes.txt"), None)
                .await
                .unwrap()
                .is_none()
        );

        let pointer = b"version https://git-lfs.github.com/spec/v1\noid sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef\nsize 1234\n";
        let err = issue_bytes(&dir, pointer.to_vec(), Path::new("tex.png"), Some(&dir))
            .await
            .err()
            .expect("missing lfs object");
        assert_eq!(err, ImageError::Lfs(LfsObjectState::Missing));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
