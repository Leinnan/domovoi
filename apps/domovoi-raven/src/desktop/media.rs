//! File selection and native image previews. Image upload preparation runs on the host worker.

#[cfg(target_os = "macos")]
use std::mem::MaybeUninit;
use std::path::PathBuf;
use std::sync::mpsc::{self, TryRecvError};
use std::sync::{Arc, OnceLock};

#[cfg(target_os = "macos")]
use block2::RcBlock;
use domovoi_core::view::{ImageView, ViewModel};
#[cfg(target_os = "macos")]
use objc2::MainThreadMarker;
#[cfg(target_os = "macos")]
use objc2::rc::Retained;
#[cfg(target_os = "macos")]
use objc2_app_kit::{
    NSModalResponseOK, NSOpenPanel, NSPasteboard, NSPasteboardTypeFileURL, NSPasteboardTypePNG,
    NSPasteboardTypeTIFF, NSWindow,
};
#[cfg(target_os = "macos")]
use objc2_foundation::{NSArray, NSString, NSURL};
#[cfg(target_os = "macos")]
use objc2_uniform_type_identifiers::{UTTypeGIF, UTTypeJPEG, UTTypePNG, UTTypeWebP};
use raven::*;

use super::widgets::*;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DraftTarget {
    environment: String,
    thread: Option<String>,
    project: Option<String>,
    draft_revision: u32,
}

impl DraftTarget {
    pub fn from_view(view: &ViewModel) -> Self {
        Self {
            environment: view.connection.active_environment_id.clone(),
            thread: view.thread.as_ref().map(|thread| thread.id.clone()),
            project: view.sidebar.selected_project_id.clone(),
            draft_revision: view.composer.draft_revision,
        }
    }
}

#[cfg(target_os = "macos")]
pub struct ImagePicker {
    panel: Retained<NSOpenPanel>,
    complete: mpsc::Receiver<bool>,
}

#[cfg(target_os = "macos")]
impl ImagePicker {
    pub fn open(window: Rid) -> Option<Self> {
        let panel = NSOpenPanel::openPanel(MainThreadMarker::new()?);
        panel.setTitle(Some(&NSString::from_str("Attach image")));
        panel.setPrompt(Some(&NSString::from_str("Attach")));
        panel.setCanChooseDirectories(false);
        panel.setCanChooseFiles(true);
        panel.setAllowsMultipleSelection(false);
        // These are the system's constant types on Raven's supported macOS versions.
        let types = unsafe { [UTTypePNG, UTTypeJPEG, UTTypeGIF, UTTypeWebP] };
        panel.setAllowedContentTypes(&NSArray::from_slice(&types));
        let (sender, complete) = mpsc::sync_channel(1);
        let completion = RcBlock::new(move |result| {
            let _ = sender.try_send(result == NSModalResponseOK);
        });
        let mut native = MaybeUninit::uninit();
        if unsafe { Rwindow_get_native_handle(window, native.as_mut_ptr()) } == 0 {
            return None;
        }
        let native = unsafe { native.assume_init() };
        if native.system != R_WINDOW_SYSTEM_COCOA || native.display.is_null() {
            return None;
        }
        // Raven's Cocoa display is the NSWindow, owned by the UI thread.
        let parent = unsafe { &*native.display.cast::<NSWindow>() };
        panel.beginSheetModalForWindow_completionHandler(parent, &completion);
        Some(Self { panel, complete })
    }

    pub fn selection(&self) -> Result<Option<PathBuf>, TryRecvError> {
        Ok(if self.complete.try_recv()? {
            self.panel.URL().and_then(|url| url.to_file_path())
        } else {
            None
        })
    }
}

#[cfg(not(target_os = "macos"))]
pub struct ImagePicker {
    complete: mpsc::Receiver<Option<PathBuf>>,
}

#[cfg(not(target_os = "macos"))]
impl ImagePicker {
    pub fn open(_window: Rid) -> Option<Self> {
        let (sender, complete) = mpsc::sync_channel(1);
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .set_title("Attach image")
                .add_filter("Images", &["png", "jpg", "jpeg", "gif", "webp"])
                .pick_file();
            let _ = sender.try_send(picked);
        });
        Some(Self { complete })
    }

    pub fn selection(&self) -> Result<Option<PathBuf>, TryRecvError> {
        self.complete.try_recv()
    }
}

#[derive(Clone)]
pub struct FetchImage {
    pub url: String,
    pub cache_key: String,
}

impl From<ImageView> for FetchImage {
    fn from(value: ImageView) -> Self {
        Self {
            url: value.url,
            cache_key: value.cache_key,
        }
    }
}

const SVG_MAX_DIMENSION: f32 = 2400.0;
const SVG_RETINA_SCALE: f32 = 2.0;

fn svg_fontdb() -> &'static Arc<resvg::usvg::fontdb::Database> {
    static FONTS: OnceLock<Arc<resvg::usvg::fontdb::Database>> = OnceLock::new();
    FONTS.get_or_init(|| {
        let mut db = resvg::usvg::fontdb::Database::new();
        db.load_system_fonts();
        Arc::new(db)
    })
}

/// Rasterizes an SVG (including `<text>` elements using system fonts) into
/// straight RGBA8 pixels suitable for `Rtexture_create_from_pixels`.
fn render_svg_rgba(bytes: &[u8]) -> Option<(i32, i32, Vec<u8>)> {
    let options = resvg::usvg::Options {
        fontdb: Arc::clone(svg_fontdb()),
        ..Default::default()
    };
    let tree = resvg::usvg::Tree::from_data(bytes, &options).ok()?;
    let size = tree.size();
    if size.width() <= 0.0 || size.height() <= 0.0 {
        return None;
    }
    let max_side = size.width().max(size.height());
    let scale = SVG_RETINA_SCALE
        .min(SVG_MAX_DIMENSION / max_side)
        .max(1.0 / max_side);
    let width = ((size.width() * scale).ceil() as u32).max(1);
    let height = ((size.height() * scale).ceil() as u32).max(1);
    let mut pixmap = resvg::tiny_skia::Pixmap::new(width, height)?;
    let transform = resvg::tiny_skia::Transform::from_scale(
        width as f32 / size.width(),
        height as f32 / size.height(),
    );
    resvg::render(&tree, transform, &mut pixmap.as_mut());

    // `tiny_skia::Pixmap` stores premultiplied RGBA; convert to straight RGBA8.
    let mut rgba = pixmap.take();
    for px in rgba.chunks_exact_mut(4) {
        let a = px[3];
        if a > 0 && a < 255 {
            let a_u16 = u16::from(a);
            px[0] = ((u16::from(px[0]) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
            px[1] = ((u16::from(px[1]) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
            px[2] = ((u16::from(px[2]) * 255 + a_u16 / 2) / a_u16).min(255) as u8;
        }
    }
    Some((
        i32::try_from(width).ok()?,
        i32::try_from(height).ok()?,
        rgba,
    ))
}

/// The texture for an SVG document.
pub fn create_svg_texture(bytes: &[u8]) -> Rid {
    render_svg_rgba(bytes).map_or(R_INVALID_ID, |(width, height, rgba)| unsafe {
        Rtexture_create_from_pixels(rgba.as_ptr(), width, height)
    })
}

/// The texture for encoded picture bytes (PNG, JPEG, GIF or WebP).
pub fn create_texture(bytes: &[u8]) -> Rid {
    unsafe {
        if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
            image::load_from_memory_with_format(bytes, image::ImageFormat::WebP).map_or(
                R_INVALID_ID,
                |image| {
                    let rgba = image.into_rgba8();
                    match (i32::try_from(rgba.width()), i32::try_from(rgba.height())) {
                        (Ok(width), Ok(height)) => {
                            Rtexture_create_from_pixels(rgba.as_ptr(), width, height)
                        }
                        _ => R_INVALID_ID,
                    }
                },
            )
        } else {
            Rtexture_create(bytes.as_ptr().cast(), bytes.len())
        }
    }
}

// Windows and Linux paste pictures, not files (`pasteboard_image`).
#[cfg(target_os = "macos")]
const IMAGE_EXTENSIONS: [&str; 5] = ["png", "jpg", "jpeg", "gif", "webp"];

#[cfg(target_os = "macos")]
fn is_image_path(path: &std::path::Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|allowed| extension.eq_ignore_ascii_case(allowed))
        })
}

#[cfg(target_os = "macos")]
fn pasteboard_types(board: &NSPasteboard) -> Vec<String> {
    let Some(types) = board.types() else {
        return Vec::new();
    };
    (0..types.count())
        .map(|index| types.objectAtIndex(index).to_string())
        .collect()
}

#[cfg(target_os = "macos")]
fn pasteboard_file_urls(board: &NSPasteboard) -> Vec<PathBuf> {
    let Some(list) = board.propertyListForType(unsafe { NSPasteboardTypeFileURL }) else {
        return Vec::new();
    };
    let Ok(array) = list.downcast::<NSArray>() else {
        return Vec::new();
    };
    let mut paths = Vec::new();
    for index in 0..array.count() {
        let item = array.objectAtIndex(index);
        let Ok(text) = item.downcast::<NSString>() else {
            continue;
        };
        if let Some(url) = NSURL::URLWithString(&text)
            && let Some(path) = url.to_file_path()
        {
            paths.push(path);
        }
    }
    paths
}

/// Whether the general pasteboard holds a picture to paste into the composer.
#[cfg(target_os = "macos")]
pub fn pasteboard_has_images() -> bool {
    let board = NSPasteboard::generalPasteboard();
    let types = pasteboard_types(&board);
    let png = unsafe { NSPasteboardTypePNG }.to_string();
    let tiff = unsafe { NSPasteboardTypeTIFF }.to_string();
    let file = unsafe { NSPasteboardTypeFileURL }.to_string();
    types.iter().any(|kind| {
        *kind == png
            || *kind == tiff
            || (*kind == file
                && pasteboard_file_urls(&board)
                    .iter()
                    .any(|path| is_image_path(path)))
    })
}

/// The first picture on the general pasteboard, as (name, bytes) for
/// `attach::from_bytes`.
#[cfg(target_os = "macos")]
pub fn pasteboard_image() -> Option<(String, Vec<u8>)> {
    let board = NSPasteboard::generalPasteboard();
    let types = pasteboard_types(&board);
    let file = unsafe { NSPasteboardTypeFileURL }.to_string();
    if types.iter().any(|kind| *kind == file)
        && let Some(path) = pasteboard_file_urls(&board)
            .into_iter()
            .find(|path| is_image_path(path))
    {
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or("Pasted image")
            .to_owned();
        let bytes = std::fs::read(&path).ok()?;
        return Some((name, bytes));
    }
    if let Some(data) = board.dataForType(unsafe { NSPasteboardTypePNG }) {
        return Some(("Pasted image.png".into(), data.to_vec()));
    }
    if let Some(data) = board.dataForType(unsafe { NSPasteboardTypeTIFF }) {
        let decoded =
            image::load_from_memory_with_format(&data.to_vec(), image::ImageFormat::Tiff).ok()?;
        let mut png = std::io::Cursor::new(Vec::new());
        decoded.write_to(&mut png, image::ImageFormat::Png).ok()?;
        return Some(("Pasted image.png".into(), png.into_inner()));
    }
    None
}

/// Whether the clipboard holds a picture to paste into the composer.
#[cfg(not(target_os = "macos"))]
pub fn pasteboard_has_images() -> bool {
    arboard::Clipboard::new()
        .and_then(|mut board| board.get_image())
        .is_ok()
}

/// The first picture on the clipboard, as (name, PNG bytes) for `attach::from_bytes`.
#[cfg(not(target_os = "macos"))]
pub fn pasteboard_image() -> Option<(String, Vec<u8>)> {
    let mut board = arboard::Clipboard::new().ok()?;
    let img = board.get_image().ok()?;
    let width = u32::try_from(img.width).ok()?;
    let height = u32::try_from(img.height).ok()?;
    let rgba = image::RgbaImage::from_raw(width, height, img.bytes.into_owned())?;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(rgba)
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    Some(("Pasted image.png".into(), png.into_inner()))
}

pub struct ImagePreview {
    pub root: Rid,
    status: Rid,
    image: Rid,
    texture: Rid,
    url: Option<String>,
    svg: bool,
}

impl ImagePreview {
    pub fn new(parent: Rid) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 6.0));
        let status = add(root, label("", 14.0, false));
        let image = fill(root, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
        unsafe { Rimage_set_stretch(image, R_STRETCH_FIT) };
        visible(root, false);
        Self {
            root,
            status,
            image,
            texture: R_INVALID_ID,
            url: None,
            svg: false,
        }
    }

    pub fn begin(&mut self, url: &str, svg: bool) -> bool {
        if self.url.as_deref() == Some(url) {
            return false;
        }
        self.reset();
        self.url = Some(url.to_owned());
        self.svg = svg;
        self.show_status("Loading image…");
        true
    }

    pub fn inline_svg(&mut self, source: &str) {
        self.reset();
        self.svg = true;
        self.set_bytes(source.as_bytes());
    }

    pub fn loaded(&mut self, url: &str, bytes: &[u8]) {
        if self.url.as_deref() == Some(url) {
            self.set_bytes(bytes);
        }
    }

    pub fn failed(&self, url: &str) {
        if self.url.as_deref() == Some(url) {
            self.show_status("Could not load the image.");
        }
    }

    fn show_status(&self, status: &str) {
        set_label(self.status, status);
        visible(self.status, !status.is_empty());
        visible(self.image, status.is_empty());
    }

    fn set_bytes(&mut self, bytes: &[u8]) {
        self.clear_texture();
        self.texture = unsafe {
            if self.svg {
                create_svg_texture(bytes)
            } else if bytes.starts_with(b"RIFF") && bytes.get(8..12) == Some(b"WEBP") {
                image::load_from_memory_with_format(bytes, image::ImageFormat::WebP).map_or(
                    R_INVALID_ID,
                    |image| {
                        let rgba = image.into_rgba8();
                        match (i32::try_from(rgba.width()), i32::try_from(rgba.height())) {
                            (Ok(width), Ok(height)) => {
                                Rtexture_create_from_pixels(rgba.as_ptr(), width, height)
                            }
                            _ => R_INVALID_ID,
                        }
                    },
                )
            } else {
                Rtexture_create(bytes.as_ptr().cast(), bytes.len())
            }
        };
        if self.texture == R_INVALID_ID {
            self.show_status("Could not display the image.");
        } else {
            unsafe { Rimage_set_texture(self.image, self.texture) };
            self.show_status("");
        }
    }

    pub fn reset(&mut self) {
        self.url = None;
        self.clear_texture();
    }

    fn clear_texture(&mut self) {
        if self.texture != R_INVALID_ID {
            unsafe {
                Rimage_set_texture(self.image, R_INVALID_ID);
                Rtexture_destroy(self.texture);
            }
            self.texture = R_INVALID_ID;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use domovoi_core::view::ThreadPageView;

    #[test]
    fn an_open_picker_does_not_follow_the_user_into_a_different_draft() {
        let mut view = ViewModel::default();
        view.connection.active_environment_id = "server".into();
        view.thread = Some(ThreadPageView {
            id: "thread".into(),
            ..Default::default()
        });
        let original = DraftTarget::from_view(&view);

        view.composer.draft = "Typing while the picture is prepared".into();
        assert_eq!(original, DraftTarget::from_view(&view));

        view.composer.draft_revision += 1;
        assert_ne!(original, DraftTarget::from_view(&view));
        view.composer.draft_revision = 0;
        view.connection.active_environment_id = "different server".into();
        assert_ne!(original, DraftTarget::from_view(&view));
    }

    #[test]
    fn svg_rasterizer_renders_text_elements() {
        let svg = br##"<svg xmlns="http://www.w3.org/2000/svg" width="200" height="80">
            <text x="10" y="50" font-family="sans-serif" font-size="32" fill="#ffffff">Hello</text>
        </svg>"##;
        let (width, height, rgba) = render_svg_rgba(svg).expect("valid svg");
        assert_eq!((width, height), (400, 160));
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        let non_transparent = rgba.chunks_exact(4).filter(|px| px[3] > 0).count();
        assert!(
            non_transparent > 50,
            "expected rendered text pixels, got {non_transparent}"
        );
    }

    #[test]
    fn svg_rasterizer_clamps_large_dimensions_and_rejects_invalid_data() {
        let huge = br##"<svg xmlns="http://www.w3.org/2000/svg" width="5000" height="2500">
            <rect width="5000" height="2500" fill="#336699"/>
        </svg>"##;
        let (width, height, _) = render_svg_rgba(huge).expect("huge svg");
        assert!(
            width <= 2400 && height <= 2400,
            "unexpected size {width}x{height}"
        );
        assert!(render_svg_rgba(b"not an svg").is_none());
    }
}
