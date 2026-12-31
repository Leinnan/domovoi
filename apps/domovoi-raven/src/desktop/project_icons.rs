use std::collections::{HashMap, HashSet};

use domovoi_core::companion::CompanionLook;
use domovoi_core::view::ProjectIconView;
use domovoi_desktop_host::palette::project_rgb;
use raven::*;

use super::widgets::*;

const SIZE: f32 = 18.0;

pub enum IconRequest<'a> {
    Resolve(&'a str),
    Fetch(&'a str),
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ImageState {
    Unrequested,
    Pending,
    Finished(Rid),
}

#[derive(Default)]
pub struct ProjectIcons {
    resolutions: HashMap<(String, String), bool>,
    images: HashMap<String, ImageState>,
    symbols: HashMap<&'static str, Rid>,
}

impl ProjectIcons {
    pub fn reconcile<'a>(&mut self, icons: impl Iterator<Item = &'a ProjectIconView>) {
        self.reconcile_with_urls(icons, std::iter::empty());
    }

    /// Keeps the textures for project icons and for any extra images a
    /// dialog is showing (file-picker thumbnails, for example).
    pub fn reconcile_with_urls<'a>(
        &mut self,
        icons: impl Iterator<Item = &'a ProjectIconView>,
        extra_urls: impl Iterator<Item = String>,
    ) {
        let mut resolutions = HashSet::new();
        let mut urls: HashSet<String> = extra_urls.collect();
        for icon in icons {
            if let Some(key) = &icon.load_key
                && !icon.project_id.is_empty()
            {
                resolutions.insert((icon.project_id.clone(), key.clone()));
            }
            if let Some(url) = &icon.image_url {
                urls.insert(url.clone());
            }
        }
        self.resolutions.retain(|key, _| resolutions.contains(key));
        for key in resolutions {
            self.resolutions.entry(key).or_insert(false);
        }
        // Rows have already switched to their new images before we free old textures.
        self.images.retain(|url, state| {
            if urls.contains(url) {
                return true;
            }
            if let ImageState::Finished(texture) = *state
                && texture != R_INVALID_ID
            {
                unsafe { Rtexture_destroy(texture) };
            }
            false
        });
        for url in urls {
            self.images
                .entry(url.clone())
                .or_insert(ImageState::Unrequested);
        }
    }

    pub fn prefetch(&mut self, mut send: impl FnMut(IconRequest<'_>) -> bool) {
        for (url, state) in &mut self.images {
            if *state == ImageState::Unrequested {
                if !send(IconRequest::Fetch(url)) {
                    return;
                }
                *state = ImageState::Pending;
            }
        }
        for ((project_id, _), sent) in &mut self.resolutions {
            if !*sent {
                if !send(IconRequest::Resolve(project_id)) {
                    return;
                }
                *sent = true;
            }
        }
    }

    pub fn finish(&mut self, url: &str, bytes: Option<&[u8]>) -> bool {
        let Some(state @ ImageState::Pending) = self.images.get_mut(url) else {
            return false;
        };
        // The server serves all project icon files as bounded PNG previews.
        let texture = bytes.map_or(R_INVALID_ID, |bytes| unsafe {
            Rtexture_create(bytes.as_ptr().cast(), bytes.len())
        });
        *state = ImageState::Finished(texture);
        true
    }

    pub fn image(&self, icon: &ProjectIconView) -> Rid {
        icon.image_url
            .as_deref()
            .map(|url| self.texture_for_url(url))
            .unwrap_or(R_INVALID_ID)
    }

    pub fn texture_for_url(&self, url: &str) -> Rid {
        match self.images.get(url) {
            Some(ImageState::Finished(texture)) => *texture,
            _ => R_INVALID_ID,
        }
    }

    pub fn symbol(&mut self, name: &str) -> Rid {
        let drawing = symbol_svg(name);
        *self.symbols.entry(drawing).or_insert_with(|| {
            let svg = drawing
                .replace("currentColor", "#ffffff")
                .replace("#000000", "#ffffff");
            unsafe { Rtexture_create_from_svg(svg.as_ptr().cast(), svg.len(), 2.0) }
        })
    }
}

pub struct IconTile {
    pub root: Rid,
    text: Rid,
    image: Rid,
    size: f32,
    drawn: Option<(ProjectIconView, bool, Rid)>,
}

impl IconTile {
    pub fn new(parent: Rid) -> Self {
        Self::sized(parent, SIZE)
    }

    pub fn sized(parent: Rid, size: f32) -> Self {
        let radius = size * 0.25;
        let root = surface(parent, 0.0, radius);
        let layers = add(root, unsafe { Rwidget_create(R_WIDGET_OVERLAY) });
        let text = add(layers, label("", size * 0.5, true));
        let image = add(layers, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
        unsafe {
            Rwidget_set_size(root, size, size);
            Rslot_set_valign(root, R_VALIGN_CENTER);
            Rwidget_set_accessible_hidden(root, 1);
            Rlabel_set_wrap(text, 0);
            Rlabel_set_text_align(text, R_TEXT_ALIGN_CENTER);
            Rslot_set_valign(text, R_VALIGN_CENTER);
            Rimage_set_stretch(image, R_STRETCH_FIT);
            Rimage_set_corner_radius(image, radius);
            #[cfg(debug_assertions)]
            {
                Rwidget_set_name(image, c"project-icon-image".as_ptr());
                Rwidget_set_name(text, c"project-icon-glyph".as_ptr());
            }
            Rslot_set_halign(image, R_HALIGN_CENTER);
            Rslot_set_valign(image, R_VALIGN_CENTER);
        }
        visible(root, false);
        Self {
            root,
            text,
            image,
            size,
            drawn: None,
        }
    }

    /// Shows a bot's picture in the place of a project's icon.
    pub fn show_bot(&mut self, look: &CompanionLook, paused: bool, dark: bool) {
        let texture = super::companion::picture(look, paused, dark);
        self.drawn = None;
        unsafe {
            Rborder_set_background(self.root, 0.0, 0.0, 0.0, 0.0);
            Rimage_set_texture(self.image, texture);
            Rwidget_set_size(self.image, self.size, self.size);
            Rimage_set_corner_radius(self.image, 0.0);
            Rimage_set_tint_color(self.image, 1.0, 1.0, 1.0, 1.0);
        }
        visible(self.text, false);
        visible(self.image, true);
        visible(self.root, true);
    }

    pub fn source(&self) -> Option<&ProjectIconView> {
        self.drawn.as_ref().map(|(icon, _, _)| icon)
    }

    pub fn update(&mut self, icon: Option<&ProjectIconView>, dark: bool, icons: &mut ProjectIcons) {
        let Some(icon) = icon else {
            if self.drawn.take().is_some() {
                unsafe { Rimage_set_texture(self.image, R_INVALID_ID) };
            }
            visible(self.root, false);
            return;
        };
        let asset = icons.image(icon);
        if self
            .drawn
            .as_ref()
            .is_some_and(|(previous, was_dark, texture)| {
                previous == icon && *was_dark == dark && *texture == asset
            })
        {
            visible(self.root, true);
            return;
        }
        self.drawn = Some((icon.clone(), dark, asset));

        let rgb = project_rgb(&icon.color, dark);
        let [red, green, blue] = [16, 8, 0].map(|shift| ((rgb >> shift) & 255) as f32 / 255.0);
        let symbol = asset == R_INVALID_ID && (icon.kind == "symbol" || icon.text.is_empty());
        let texture = if symbol {
            icons.symbol(&icon.symbol)
        } else {
            asset
        };
        let showing_image = texture != R_INVALID_ID;
        if !showing_image {
            set_label(
                self.text,
                if icon.text.is_empty() {
                    "?"
                } else {
                    &icon.text
                },
            );
        }
        unsafe {
            let alpha = if asset != R_INVALID_ID {
                0.0
            } else if dark {
                0.16
            } else {
                0.11
            };
            Rborder_set_background(self.root, red, green, blue, alpha);
            Rlabel_set_color(self.text, red, green, blue, 1.0);
            let radius = self.size * 0.25;
            let emoji = icon.kind == "emoji";
            Rlabel_set_text_size(
                self.text,
                if emoji {
                    self.size * 0.68
                } else if icon.text.chars().count() > 2 {
                    self.size * 0.36
                } else {
                    self.size * 0.5
                },
            );
            Rimage_set_texture(self.image, texture);
            let edge = if symbol {
                self.size * (2.0 / 3.0)
            } else {
                self.size
            };
            Rwidget_set_size(self.image, edge, edge);
            Rimage_set_corner_radius(self.image, if symbol { 0.0 } else { radius });
            let tint = if symbol { [red, green, blue] } else { [1.0; 3] };
            Rimage_set_tint_color(self.image, tint[0], tint[1], tint[2], 1.0);
        }
        visible(self.text, !showing_image);
        visible(self.image, showing_image);
        visible(self.root, true);
    }
}

fn symbol_svg(name: &str) -> &'static str {
    // Reuse the same Lucide artwork and compatibility names as the desktop clients.
    macro_rules! svg {
        ($file:literal) => {
            include_str!(concat!("../../assets/icons/", $file, ".svg"))
        };
    }
    match name {
        "folder-code" => svg!("folder-open"),
        "code-2" => svg!("code"),
        "terminal" => svg!("terminal"),
        "globe-2" => svg!("globe"),
        "server" => svg!("server"),
        "database" => svg!("database"),
        "bot" => svg!("bot"),
        "sparkles" => svg!("sparkles"),
        "smartphone" => svg!("smartphone"),
        "monitor" => svg!("monitor"),
        "cloud-cog" => svg!("cpu"),
        "package" => svg!("package"),
        "book-open" => svg!("book-open"),
        "flask-conical" => svg!("flask-conical"),
        "shield-check" => svg!("shield"),
        "rocket" => svg!("rocket"),
        "gamepad-2" => svg!("gamepad-2"),
        "music" => svg!("music"),
        "image" => svg!("image"),
        "shopping-bag" => svg!("shopping-bag"),
        "git-branch" => svg!("git-branch"),
        "workflow" => svg!("waypoints"),
        "wrench" => svg!("wrench"),
        "layers-3" => svg!("layers"),
        "message-square-dashed" => svg!("message-square"),
        _ => svg!("folder"),
    }
}

/// Canonical project icon symbols, in the order the other clients show them.
pub const SYMBOLS: [&str; 24] = [
    "folder-code",
    "code-2",
    "terminal",
    "globe-2",
    "server",
    "database",
    "bot",
    "sparkles",
    "smartphone",
    "monitor",
    "cloud-cog",
    "package",
    "book-open",
    "flask-conical",
    "shield-check",
    "rocket",
    "gamepad-2",
    "music",
    "image",
    "shopping-bag",
    "git-branch",
    "workflow",
    "wrench",
    "layers-3",
];

pub const EMOJIS: [&str; 30] = [
    "💻", "🛠️", "🚀", "🤖", "✨", "⚡", "🌐", "📱", "🖥️", "⌨️", "⚙️", "🗄️", "☁️", "📦", "📚", "🧪",
    "🔒", "🎮", "🎵", "🎬", "🖼️", "🛍️", "🔥", "💡", "🧩", "📊", "🧠", "🦄", "🐙", "🌱",
];

pub fn symbol_label(name: &str) -> String {
    name.replace('-', " ")
}
