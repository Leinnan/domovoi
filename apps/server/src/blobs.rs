//! Content-addressed images: every image a client is shown (an attachment, an
//! image in a tool's result, a file an agent looked at, a diagram), stored
//! once under its SHA-256 and served from one route at the size asked for.
//!
//! Files live in `<userdata>/blobs/<sha[0..2]>/<sha>.<ext>`; a smaller
//! rendering is made the first time it is asked for and kept beside it
//! (`<sha>.<variant>.<jpg|png>`).
//!
//! A URL is `/api/blob/<token>/<variant>`. The token is signed with the
//! attachment key and names the blob and a day it stops working, rounded to
//! whole days, so the same image has the same URL all day: a client's HTTP
//! cache and its own cache keyed by the SHA-256 both hit across requests and
//! launches. What a token names can't change, so the response is `immutable`.

use crate::{attachments, util::sha256_hex};
use domovoi_model::typed::{AssetCreateUrlResult, AssetImageDimensions};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub const ROUTE_PREFIX: &str = "/api/blob";
const KIND: &str = "blob-v1";
const DAY_MS: i64 = 24 * 60 * 60_000;
/// A token works until the end of the day this many days on (7 to 8 days).
const TTL_DAYS: i64 = 8;
/// The longest side of the full-size rendering; a larger image is scaled down.
pub const DISPLAY_EDGE: u32 = 4096;
/// A thumbnail's shorter side: enough for a 180-point tile at 3x, cropped to fill.
pub const THUMB_SHORT_EDGE: u32 = 600;
/// A thumbnail's longer side, for a very long screenshot.
pub const THUMB_LONG_EDGE: u32 = 2400;
const DISPLAY_QUALITY: u8 = 90;
const THUMB_QUALITY: u8 = 85;
/// The most a blob may be, and the most pixels one is decoded at.
pub const MAX_BYTES: u64 = 50 * 1024 * 1024;
const MAX_PIXELS: u64 = 64_000_000;

/// An image in the store.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Blob {
    pub sha: String,
    pub mime: &'static str,
    pub width: u32,
    pub height: u32,
}

/// Which rendering of a blob is asked for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    /// The image as stored, or scaled to fit [`DISPLAY_EDGE`].
    Display,
    /// Scaled for a tile ([`THUMB_SHORT_EDGE`], [`THUMB_LONG_EDGE`]).
    Thumb,
}

impl Variant {
    pub fn name(self) -> &'static str {
        match self {
            Self::Display => "display",
            Self::Thumb => "thumb",
        }
    }

    pub fn parse(name: &str) -> Option<Self> {
        match name {
            "display" => Some(Self::Display),
            "thumb" => Some(Self::Thumb),
            _ => None,
        }
    }

    /// The size this rendering of a `width` × `height` image has.
    pub fn fit(self, (width, height): (u32, u32)) -> (u32, u32) {
        let (short, long) = (
            width.min(height).max(1) as f64,
            width.max(height).max(1) as f64,
        );
        let scale = match self {
            Self::Display => (DISPLAY_EDGE as f64 / long).min(1.0),
            Self::Thumb => (THUMB_SHORT_EDGE as f64 / short)
                .min(THUMB_LONG_EDGE as f64 / long)
                .min(1.0),
        };
        if scale >= 1.0 {
            (width, height)
        } else {
            (
                ((width as f64 * scale).round() as u32).max(1),
                ((height as f64 * scale).round() as u32).max(1),
            )
        }
    }
}

/// The image types a blob may be: the ones every client draws.
pub fn web_mime(mime: &str) -> Option<&'static str> {
    match mime.trim().to_ascii_lowercase().as_str() {
        "image/png" => Some("image/png"),
        "image/jpeg" | "image/jpg" => Some("image/jpeg"),
        "image/gif" => Some("image/gif"),
        "image/webp" => Some("image/webp"),
        _ => None,
    }
}

fn extension(mime: &str) -> &'static str {
    match mime {
        "image/png" => "png",
        "image/jpeg" => "jpg",
        "image/gif" => "gif",
        _ => "webp",
    }
}

const EXTENSIONS: [(&str, &str); 4] = [
    ("png", "image/png"),
    ("jpg", "image/jpeg"),
    ("gif", "image/gif"),
    ("webp", "image/webp"),
];

pub fn root(userdata: &Path) -> PathBuf {
    userdata.join("blobs")
}

fn shard(userdata: &Path, sha: &str) -> PathBuf {
    root(userdata).join(&sha[..2])
}

/// A lowercase hex SHA-256.
pub fn is_sha(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn invalid(message: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message.to_owned())
}

/// Writes `bytes` to `path` whole or not at all.
fn write_atomically(path: &Path, bytes: &[u8]) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let part = path.with_extension(format!("{}.part", crate::util::new_uuid()));
    let written = std::fs::File::create(&part).and_then(|mut file| file.write_all(bytes));
    let result = written.and_then(|()| std::fs::rename(&part, path));
    if result.is_err() {
        let _ = std::fs::remove_file(&part);
    }
    result
}

/// Stores an image (PNG, JPEG, GIF or WebP); storing the same bytes again
/// writes nothing.
pub fn put(userdata: &Path, bytes: &[u8], mime: &str) -> io::Result<Blob> {
    let mime = web_mime(mime).ok_or_else(|| invalid("not an image type every client draws"))?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(invalid("image too large"));
    }
    let size = imagesize::blob_size(bytes).map_err(|_| invalid("not an image"))?;
    if size.width == 0 || size.height == 0 {
        return Err(invalid("an empty image"));
    }
    let sha = sha256_hex(bytes);
    let path = shard(userdata, &sha).join(format!("{sha}.{}", extension(mime)));
    if !path.is_file() {
        write_atomically(&path, bytes)?;
    }
    Ok(Blob {
        sha,
        mime,
        width: size.width as u32,
        height: size.height as u32,
    })
}

/// Files already stored, by path, size and modification time, so a file
/// shown again is not read and hashed again.
static FILES: parking_lot::Mutex<Option<HashMap<(PathBuf, u64, SystemTime), Blob>>> =
    parking_lot::const_mutex(None);
const FILES_KEPT: usize = 4096;

/// Stores an image file (see [`put`]); a file stored before and unchanged
/// since is answered from memory.
pub fn put_file(userdata: &Path, path: &Path, mime: &str) -> io::Result<Blob> {
    let meta = std::fs::metadata(path)?;
    if meta.len() > MAX_BYTES {
        return Err(invalid("image too large"));
    }
    let key = (path.to_owned(), meta.len(), meta.modified()?);
    if let Some(blob) = FILES
        .lock()
        .as_ref()
        .and_then(|files| files.get(&key))
        .cloned()
        && find(userdata, &blob.sha).is_some()
    {
        return Ok(blob);
    }
    let blob = put(userdata, &std::fs::read(path)?, mime)?;
    let mut files = FILES.lock();
    let files = files.get_or_insert_with(HashMap::new);
    if files.len() >= FILES_KEPT {
        files.clear();
    }
    files.insert(key, blob.clone());
    Ok(blob)
}

/// The stored file of a blob, and its type.
pub fn find(userdata: &Path, sha: &str) -> Option<(PathBuf, &'static str)> {
    if !is_sha(sha) {
        return None;
    }
    let dir = shard(userdata, sha);
    EXTENSIONS
        .iter()
        .map(|(ext, mime)| (dir.join(format!("{sha}.{ext}")), *mime))
        .find(|(path, _)| path.is_file())
}

/// A stored blob, as [`put`] answered it.
pub fn get(userdata: &Path, sha: &str) -> Option<Blob> {
    let (path, mime) = find(userdata, sha)?;
    let size = imagesize::size(&path).ok()?;
    Some(Blob {
        sha: sha.to_owned(),
        mime,
        width: size.width as u32,
        height: size.height as u32,
    })
}

/// The blob stored for `key` (a digest of what it was made from, such as a
/// diagram's source), so it is not made again after a restart.
pub fn keyed(userdata: &Path, key: &str) -> Option<Blob> {
    if !is_sha(key) {
        return None;
    }
    let sha = std::fs::read_to_string(root(userdata).join("keys").join(key)).ok()?;
    get(userdata, sha.trim())
}

/// Remembers that `key` made `blob` (see [`keyed`]).
pub fn remember_key(userdata: &Path, key: &str, blob: &Blob) -> io::Result<()> {
    if !is_sha(key) {
        return Err(invalid("not a digest"));
    }
    write_atomically(&root(userdata).join("keys").join(key), blob.sha.as_bytes())
}

/// One lock per first hex digit, so two requests don't render one image twice.
static RENDERING: [parking_lot::Mutex<()>; 16] = [const { parking_lot::const_mutex(()) }; 16];

/// The file of a blob's rendering, made now if it wasn't before. An
/// animated GIF is never scaled (it would lose its frames).
pub fn variant(userdata: &Path, sha: &str, variant: Variant) -> Option<(PathBuf, &'static str)> {
    let (original, mime) = find(userdata, sha)?;
    if mime == "image/gif" {
        return Some((original, mime));
    }
    let size = imagesize::size(&original).ok()?;
    let size = (size.width as u32, size.height as u32);
    let target = variant.fit(size);
    if target == size {
        return Some((original, mime));
    }
    let dir = shard(userdata, sha);
    let made = |ext: &str| dir.join(format!("{sha}.{}.{ext}", variant.name()));
    let existing = || {
        [("jpg", "image/jpeg"), ("png", "image/png")]
            .into_iter()
            .map(|(ext, mime)| (made(ext), mime))
            .find(|(path, _)| path.is_file())
    };
    if let Some(found) = existing() {
        return Some(found);
    }
    let _rendering = RENDERING[usize::from(sha.as_bytes()[0] % 16)].lock();
    if let Some(found) = existing() {
        return Some(found);
    }
    let quality = if variant == Variant::Thumb {
        THUMB_QUALITY
    } else {
        DISPLAY_QUALITY
    };
    let (bytes, mime) = render(&std::fs::read(&original).ok()?, target, quality)?;
    let path = made(if mime == "image/png" { "png" } else { "jpg" });
    write_atomically(&path, &bytes).ok()?;
    Some((path, mime))
}

/// `bytes` scaled to `target`: JPEG at `quality`, or PNG when the image is
/// see-through anywhere.
pub fn render(bytes: &[u8], target: (u32, u32), quality: u8) -> Option<(Vec<u8>, &'static str)> {
    let mut reader = image::ImageReader::new(io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    let decoded = reader.decode().ok()?;
    let scaled = if (decoded.width(), decoded.height()) == target {
        decoded
    } else {
        decoded.resize_exact(target.0, target.1, image::imageops::FilterType::Lanczos3)
    };
    encode(&scaled, quality)
}

/// An image as JPEG at `quality`, or as PNG when it is see-through anywhere.
pub fn encode(image: &image::DynamicImage, quality: u8) -> Option<(Vec<u8>, &'static str)> {
    let mut out = io::Cursor::new(Vec::new());
    if has_transparency(image) {
        image.write_to(&mut out, image::ImageFormat::Png).ok()?;
        return Some((out.into_inner(), "image/png"));
    }
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, quality);
    image.to_rgb8().write_with_encoder(encoder).ok()?;
    Some((out.into_inner(), "image/jpeg"))
}

fn has_transparency(image: &image::DynamicImage) -> bool {
    image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel.0[3] < 255)
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Claims {
    kind: String,
    sha: String,
    expires_at: i64,
}

/// A signed token for a blob, and when it stops working: the same all day.
fn token(userdata: &Path, sha: &str) -> io::Result<(String, i64)> {
    let expires_at = (crate::time_fmt::now_millis() / DAY_MS + TTL_DAYS) * DAY_MS;
    let token = attachments::sign_asset_claims(
        userdata,
        &Claims {
            kind: KIND.into(),
            sha: sha.to_owned(),
            expires_at,
        },
    )?;
    Ok((token, expires_at))
}

/// The URL of a blob's rendering.
fn url(token: &str, variant: Variant) -> String {
    format!("{ROUTE_PREFIX}/{token}/{}", variant.name())
}

/// What `assets.createUrl` answers for a blob: its full-size and thumbnail
/// URLs, its size and SHA-256. `refresh_at` is when the client should ask
/// again (the source may change, as a project file does), if sooner than the
/// token stops working.
pub fn asset(
    userdata: &Path,
    blob: &Blob,
    refresh_at: Option<i64>,
    source_path: Option<String>,
) -> io::Result<AssetCreateUrlResult> {
    let (token, expires_at) = token(userdata, &blob.sha)?;
    let size = (blob.width, blob.height);
    let display = url(&token, Variant::Display);
    let thumbnail = if blob.mime == "image/gif" || Variant::Thumb.fit(size) == size {
        display.clone()
    } else {
        url(&token, Variant::Thumb)
    };
    Ok(AssetCreateUrlResult {
        relative_url: display,
        expires_at: refresh_at
            .map_or(expires_at, |at| at.min(expires_at))
            .into(),
        source_path,
        image_dimensions: Some(AssetImageDimensions {
            width: u64::from(blob.width),
            height: u64::from(blob.height),
        }),
        file_revision: Some(blob.sha.clone()),
        thumbnail_url: Some(thumbnail),
    })
}

/// The file a blob URL serves, its type and SHA-256, while the token is valid.
pub fn read(
    userdata: &Path,
    token: &str,
    which: Variant,
) -> Option<(PathBuf, &'static str, String)> {
    let claims: Claims = attachments::verify_asset_claims(userdata, token)?;
    if claims.kind != KIND || claims.expires_at <= crate::time_fmt::now_millis() {
        return None;
    }
    let (path, mime) = variant(userdata, &claims.sha, which)?;
    Some((path, mime, claims.sha))
}

/// Moves the bytes of a tool result's images into the store: each image part
/// keeps its `mimeType` and gains `blob` (the SHA-256), `width` and `height`
/// in place of `data`. A part whose bytes are not an image every client
/// draws keeps them (it is left out when sent).
#[expect(
    clippy::disallowed_types,
    reason = "a tool's result is whatever shape the tool defines (MCP `CallToolResult` here)"
)]
pub fn externalize(userdata: &Path, item: &mut domovoi_model::typed::TurnItem) {
    use base64::Engine;
    for part in item.inline_image_parts_mut() {
        let Some(mime) = part
            .get("mimeType")
            .and_then(serde_json::Value::as_str)
            .and_then(web_mime)
        else {
            continue;
        };
        let Some(bytes) = part
            .get("data")
            .and_then(serde_json::Value::as_str)
            .and_then(|data| {
                base64::engine::general_purpose::STANDARD
                    .decode(data.trim())
                    .ok()
            })
        else {
            continue;
        };
        match put(userdata, &bytes, mime) {
            Ok(blob) => {
                part.remove("data");
                part.insert("blob".into(), serde_json::Value::from(blob.sha));
                part.insert("width".into(), serde_json::Value::from(blob.width));
                part.insert("height".into(), serde_json::Value::from(blob.height));
            }
            Err(error) => tracing::warn!("a tool result's image was kept inline: {error}"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn userdata() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("domovoi-blobs-{}", crate::util::new_uuid()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn png(width: u32, height: u32, alpha: u8) -> Vec<u8> {
        let image = image::RgbaImage::from_fn(width, height, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, alpha])
        });
        let mut out = io::Cursor::new(Vec::new());
        image::DynamicImage::ImageRgba8(image)
            .write_to(&mut out, image::ImageFormat::Png)
            .unwrap();
        out.into_inner()
    }

    #[test]
    fn sizes_fit_their_bounds() {
        assert_eq!(Variant::Display.fit((1000, 800)), (1000, 800));
        assert_eq!(Variant::Display.fit((8192, 4096)), (4096, 2048));
        assert_eq!(Variant::Thumb.fit((500, 400)), (500, 400));
        assert_eq!(Variant::Thumb.fit((2560, 1600)), (960, 600));
        assert_eq!(Variant::Thumb.fit((1456, 8000)), (437, 2400));
    }

    #[test]
    fn an_image_is_stored_once_and_rendered_smaller_on_demand() {
        let u = userdata();
        let bytes = png(1600, 1200, 255);
        let blob = put(&u, &bytes, "image/png").unwrap();
        assert_eq!(
            (blob.width, blob.height, blob.mime),
            (1600, 1200, "image/png")
        );
        assert_eq!(
            put(&u, &bytes, "IMAGE/PNG").unwrap(),
            blob,
            "the same bytes are the same blob"
        );
        assert_eq!(get(&u, &blob.sha), Some(blob.clone()));
        assert!(put(&u, &bytes, "image/svg+xml").is_err());
        assert!(put(&u, b"not an image", "image/png").is_err());

        let (display, mime) = variant(&u, &blob.sha, Variant::Display).unwrap();
        assert_eq!(
            (display, mime),
            find(&u, &blob.sha).unwrap(),
            "small enough already"
        );
        let (thumb, mime) = variant(&u, &blob.sha, Variant::Thumb).unwrap();
        assert_eq!(mime, "image/jpeg", "an opaque image becomes JPEG");
        let bytes = std::fs::read(&thumb).unwrap();
        assert!(bytes.starts_with(&[0xFF, 0xD8]));
        let size = imagesize::blob_size(&bytes).unwrap();
        assert_eq!((size.width, size.height), (800, 600));
        assert_eq!(
            variant(&u, &blob.sha, Variant::Thumb).unwrap().0,
            thumb,
            "made once"
        );
        std::fs::remove_dir_all(u).unwrap();
    }

    #[test]
    fn a_see_through_image_stays_png() {
        let u = userdata();
        let blob = put(&u, &png(1400, 1000, 100), "image/png").unwrap();
        let (thumb, mime) = variant(&u, &blob.sha, Variant::Thumb).unwrap();
        assert_eq!(mime, "image/png");
        assert!(std::fs::read(thumb).unwrap().starts_with(b"\x89PNG"));
        std::fs::remove_dir_all(u).unwrap();
    }

    #[test]
    fn urls_are_signed_stable_and_name_only_their_blob() {
        let u = userdata();
        let blob = put(&u, &png(1600, 1200, 255), "image/png").unwrap();
        let a = asset(&u, &blob, None, None).unwrap();
        let b = asset(&u, &blob, None, None).unwrap();
        assert_eq!(a, b, "the same URL all day");
        assert_eq!(a.file_revision.as_deref(), Some(blob.sha.as_str()));
        assert_eq!(
            a.image_dimensions,
            Some(AssetImageDimensions {
                width: 1600,
                height: 1200
            })
        );
        let thumb = a.thumbnail_url.clone().unwrap();
        assert!(
            thumb.ends_with("/thumb") && a.relative_url.ends_with("/display"),
            "{thumb}"
        );
        let token = a
            .relative_url
            .strip_prefix(&format!("{ROUTE_PREFIX}/"))
            .unwrap()
            .strip_suffix("/display")
            .unwrap();
        assert_eq!(read(&u, token, Variant::Display).unwrap().2, blob.sha);
        let (payload, signature) = token.split_once('.').unwrap();
        assert!(
            read(
                &u,
                &format!("{payload}.{}", signature.chars().rev().collect::<String>()),
                Variant::Display
            )
            .is_none()
        );
        let refreshed = asset(&u, &blob, Some(5), None).unwrap();
        assert_eq!(
            refreshed.expires_at,
            5.into(),
            "asked again when the source may change"
        );

        let small = put(&u, &png(300, 200, 255), "image/png").unwrap();
        let small = asset(&u, &small, None, None).unwrap();
        assert_eq!(
            small.thumbnail_url.as_deref(),
            Some(small.relative_url.as_str()),
            "one download for a small image"
        );
        std::fs::remove_dir_all(u).unwrap();
    }

    #[test]
    #[expect(
        clippy::disallowed_macros,
        reason = "an MCP result is a foreign format"
    )]
    fn a_tool_results_images_move_into_the_store() {
        use base64::Engine;
        let u = userdata();
        let data = base64::engine::general_purpose::STANDARD.encode(png(20, 10, 255));
        let mut item: domovoi_model::typed::TurnItem = serde_json::from_value(serde_json::json!({
            "type": "dynamic_tool", "id": "i", "threadId": "t", "runId": null, "nodeId": null, "providerThreadId": null, "providerTurnId": null,
            "nativeItemRef": null, "parentItemId": null, "ordinal": 1, "status": "completed", "title": null, "startedAt": null,
            "completedAt": null, "updatedAt": "2026-01-01T00:00:00.000Z", "toolName": "mcp__x__shot", "input": {},
            "output": { "content": [{ "type": "text", "text": "hi" }, { "type": "image", "mimeType": "image/png", "data": data }] }
        }))
        .unwrap();
        assert!(item.has_inline_images());
        externalize(&u, &mut item);
        assert!(!item.has_inline_images());
        let part = item.image_parts().next().unwrap();
        let sha = part["blob"].as_str().unwrap();
        assert_eq!(
            (
                part["width"].as_u64(),
                part["height"].as_u64(),
                part["mimeType"].as_str()
            ),
            (Some(20), Some(10), Some("image/png"))
        );
        assert!(find(&u, sha).is_some());
        std::fs::remove_dir_all(u).unwrap();
    }
}
