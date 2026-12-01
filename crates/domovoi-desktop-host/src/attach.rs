//! A picture made ready to send with a message, the way every Domovoi app
//! makes it ready (`UploadPolicyView`): scaled to fit the longest side the
//! policy allows and encoded as JPEG at its quality; a picture that is
//! see-through anywhere stays PNG, and a GIF (it may move) goes as it is.
//! The desktop clients read the file or the clipboard themselves and hand
//! the bytes here; the core uploads them as they are.

use domovoi_core::view::UploadPolicyView;
use image::{DynamicImage, ImageFormat, imageops::FilterType};

/// The most a picture may weigh, as sent.
pub const MAX_BYTES: usize = UploadPolicyView::MAX_BYTES as usize;
/// The most a picture may weigh before it is made ready (it may shrink).
const MAX_SOURCE_BYTES: usize = 64 * 1024 * 1024;
/// The most pixels a picture is decoded at.
const MAX_PIXELS: u64 = 100_000_000;

/// A picture as `AddAttachment` takes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Attachment {
    pub name: String,
    pub mime_type: String,
    pub size_bytes: u64,
    pub bytes: Vec<u8>,
}

/// The format of encoded picture bytes that a message can carry, from their
/// first bytes: (extension, MIME type).
pub fn sniff(bytes: &[u8]) -> Option<(&'static str, &'static str)> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(("png", "image/png"))
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some(("jpg", "image/jpeg"))
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some(("gif", "image/gif"))
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some(("webp", "image/webp"))
    } else {
        None
    }
}

/// The attachment for a file's `bytes`, called `name`. The reason, for the
/// user, when it is not a picture a message can carry or is too large.
pub fn from_bytes(name: &str, bytes: &[u8]) -> Result<Attachment, String> {
    let Some((_, mime_type)) = sniff(bytes) else {
        return Err(format!("{name} can't be attached: only PNG, JPEG, GIF and WebP pictures can."));
    };
    let too_large = || format!("{name} is larger than {} MB.", MAX_BYTES / (1024 * 1024));
    if mime_type == "image/gif" {
        return if bytes.len() > MAX_BYTES { Err(too_large()) } else { Ok(attachment(name, mime_type, bytes.to_vec())) };
    }
    if bytes.len() > MAX_SOURCE_BYTES {
        return Err(too_large());
    }
    let format = ImageFormat::from_mime_type(mime_type).ok_or_else(|| format!("{name} could not be read."))?;
    let mut reader = image::ImageReader::with_format(std::io::Cursor::new(bytes), format);
    let mut limits = image::Limits::default();
    limits.max_alloc = Some(MAX_PIXELS * 4);
    reader.limits(limits);
    let decoded = reader.decode().map_err(|error| format!("{name} could not be read: {error}"))?;
    // A JPEG that fits already is sent as it is: encoding it again only loses detail.
    let fits = decoded.width().max(decoded.height()) <= UploadPolicyView::MAX_EDGE;
    if mime_type == "image/jpeg" && fits && bytes.len() <= MAX_BYTES {
        return Ok(attachment(name, mime_type, bytes.to_vec()));
    }
    let (mime_type, prepared) = prepare(decoded).map_err(|error| format!("{name} could not be encoded: {error}"))?;
    if prepared.len() > MAX_BYTES {
        return Err(too_large());
    }
    Ok(attachment(&renamed(name, mime_type), mime_type, prepared))
}

fn attachment(name: &str, mime_type: &str, bytes: Vec<u8>) -> Attachment {
    Attachment { name: name.to_owned(), mime_type: mime_type.to_owned(), size_bytes: bytes.len() as u64, bytes }
}

/// `name` with the extension of what it is now sent as.
fn renamed(name: &str, mime_type: &str) -> String {
    let extension = if mime_type == "image/png" { "png" } else { "jpg" };
    let stem = std::path::Path::new(name).file_stem().and_then(|stem| stem.to_str()).filter(|stem| !stem.is_empty()).unwrap_or("picture");
    format!("{stem}.{extension}")
}

/// The picture scaled to fit the policy's longest side and encoded: JPEG at
/// its quality, or PNG when it is see-through anywhere.
fn prepare(image: DynamicImage) -> Result<(&'static str, Vec<u8>), image::ImageError> {
    let edge = UploadPolicyView::MAX_EDGE;
    let image = if image.width().max(image.height()) > edge { image.resize(edge, edge, FilterType::Lanczos3) } else { image };
    let mut out = std::io::Cursor::new(Vec::new());
    if image.color().has_alpha() && image.to_rgba8().pixels().any(|pixel| pixel.0[3] < 255) {
        image.write_to(&mut out, ImageFormat::Png)?;
        return Ok(("image/png", out.into_inner()));
    }
    let encoder = image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, UploadPolicyView::JPEG_QUALITY);
    image.to_rgb8().write_with_encoder(encoder)?;
    Ok(("image/jpeg", out.into_inner()))
}

/// The attachment for the file at `path`.
pub fn from_file(path: &std::path::Path) -> Result<Attachment, String> {
    let name = path.file_name().and_then(|name| name.to_str()).unwrap_or("picture");
    let bytes = std::fs::read(path).map_err(|error| format!("{name} could not be read: {error}"))?;
    from_bytes(name, &bytes)
}

/// The attachment for a bitmap (a picture pasted from the clipboard): `rgba`
/// is `width` × `height` pixels of four bytes each.
pub fn from_rgba(name: &str, width: usize, height: usize, rgba: &[u8]) -> Result<Attachment, String> {
    let failed = |error: &dyn std::fmt::Display| format!("The pasted picture could not be encoded: {error}");
    let (w, h) = (u32::try_from(width).map_err(|e| failed(&e))?, u32::try_from(height).map_err(|e| failed(&e))?);
    let pixels = image::RgbaImage::from_raw(w, h, rgba.to_vec()).ok_or_else(|| failed(&"the size does not match the pixels"))?;
    let (mime_type, bytes) = prepare(DynamicImage::ImageRgba8(pixels)).map_err(|e| failed(&e))?;
    if bytes.len() > MAX_BYTES {
        return Err(format!("{name} is larger than {} MB.", MAX_BYTES / (1024 * 1024)));
    }
    Ok(attachment(&renamed(name, mime_type), mime_type, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn encoded(image: DynamicImage, format: ImageFormat) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image.write_to(&mut out, format).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_picture_is_told_by_its_bytes_not_its_name() {
        let gif = b"GIF89a\x01\x00\x01\x00";
        let attachment = from_bytes("notes.txt", gif).expect("a GIF, whatever it is called");
        assert_eq!((attachment.mime_type.as_str(), attachment.bytes.as_slice()), ("image/gif", &gif[..]), "a GIF goes as it is");
        let refused = from_bytes("picture.png", b"just text").expect_err("text is not a picture");
        assert!(refused.contains("picture.png"), "{refused}");
    }

    #[test]
    fn an_opaque_picture_goes_as_jpeg_scaled_to_fit() {
        let big = DynamicImage::ImageRgb8(image::RgbImage::from_pixel(5120, 2880, image::Rgb([10, 120, 200])));
        let attachment = from_bytes("screen.png", &encoded(big, ImageFormat::Png)).unwrap();
        assert_eq!((attachment.name.as_str(), attachment.mime_type.as_str()), ("screen.jpg", "image/jpeg"));
        let size = image::load_from_memory(&attachment.bytes).unwrap();
        assert_eq!((size.width(), size.height()), (4096, 2304));
        assert_eq!(attachment.size_bytes, attachment.bytes.len() as u64);

        let photo = encoded(DynamicImage::ImageRgb8(image::RgbImage::from_pixel(800, 600, image::Rgb([1, 2, 3]))), ImageFormat::Jpeg);
        assert_eq!(from_bytes("photo.jpg", &photo).unwrap().bytes, photo, "a JPEG that fits is not encoded again");
    }

    #[test]
    fn a_see_through_picture_stays_png() {
        let pixels = image::RgbaImage::from_fn(64, 32, |x, _| image::Rgba([255, 0, 0, if x < 8 { 0 } else { 255 }]));
        let attachment = from_bytes("logo.webp", &encoded(DynamicImage::ImageRgba8(pixels), ImageFormat::Png)).unwrap();
        assert_eq!((attachment.name.as_str(), attachment.mime_type.as_str()), ("logo.png", "image/png"));
    }

    #[test]
    fn a_pasted_bitmap_is_made_ready_the_same_way() {
        let attachment = from_rgba("pasted-image.png", 2, 1, &[255, 0, 0, 255, 0, 0, 255, 255]).expect("two pixels encode");
        assert_eq!((attachment.name.as_str(), attachment.mime_type.as_str()), ("pasted-image.jpg", "image/jpeg"), "opaque");
        let clear = from_rgba("pasted-image.png", 1, 1, &[0, 0, 0, 0]).unwrap();
        assert_eq!(clear.mime_type, "image/png");
        assert!(from_rgba("pasted-image.png", 2, 2, &[0; 4]).is_err(), "too few bytes for the size");
    }
}
