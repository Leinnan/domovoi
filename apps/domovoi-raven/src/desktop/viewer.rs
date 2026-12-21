//! The full-pane image gallery: one image at a chosen scale, its siblings and
//! their loading state. Inline previews live in `inline_gallery.rs`; this
//! module owns the full-size textures loaded while a gallery is open.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use domovoi_core::view::ImageView;
use raven::*;

use super::gallery::{clamp_index, step_index};
use super::icons;
use super::media::{self, FetchImage};
use super::shortcuts;
use super::ui::Action;
use super::widgets::*;

const STRIP_WIDTH: f32 = 68.0;
const STRIP_HEIGHT: f32 = 48.0;
const STRIP_WINDOW: usize = 3;
const SWIPE_DISTANCE: f32 = 60.0;
const ZOOM_LEVELS: [f32; 10] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 2.5, 3.0, 4.0];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Zoom {
    Fit,
    Fixed(f32),
}

fn stepped_scale(current: f32, direction: i32) -> Option<f32> {
    if direction > 0 {
        ZOOM_LEVELS
            .iter()
            .copied()
            .find(|scale| *scale > current + 0.001)
    } else {
        ZOOM_LEVELS
            .iter()
            .rev()
            .copied()
            .find(|scale| *scale < current - 0.001)
    }
}

fn offset_at_center(fraction: f32, displayed: f32, viewport: f32) -> f32 {
    (fraction * displayed - viewport / 2.0).clamp(0.0, (displayed - viewport).max(0.0))
}

pub struct GalleryTarget {
    pub id: String,
    pub index: usize,
    pub images: Vec<ImageView>,
    pub side: bool,
}

struct Gallery {
    id: String,
    images: Vec<ImageView>,
    side: bool,
    opened: usize,
}

struct StripThumb {
    button: Rid,
    image: Rid,
    url: String,
}

struct Drag {
    start: Option<(f32, f32)>,
    last: (f32, f32),
    total_x: f32,
    total_y: f32,
}

impl Drag {
    fn reset(&mut self) {
        self.start = None;
        self.total_x = 0.0;
        self.total_y = 0.0;
    }
}

pub struct GalleryViewer {
    root: Rid,
    title: Rid,
    count: Rid,
    dimensions: Rid,
    zoom_label: Rid,
    fit: Rid,
    actual: Rid,
    scroll: Rid,
    image: Rid,
    status: Rid,
    status_label: Rid,
    retry: Rid,
    prev: Rid,
    next: Rid,
    strip_scroll: Rid,
    strip: Rid,
    strip_thumbs: Vec<StripThumb>,
    actions: Actions,
    gallery: Option<Gallery>,
    index: usize,
    zoom: Zoom,
    textures: HashMap<String, Rid>,
    pending: HashSet<String>,
    failed: HashSet<String>,
    natural: Option<(f32, f32)>,
    pan_x: f32,
    pan_y: f32,
    stage_size: (f32, f32),
}

fn thumb_request(image: &ImageView) -> (String, String) {
    let url = image.tile_url().to_owned();
    let cache_key = if !image.cache_key.is_empty() && !image.thumb_url.is_empty() {
        format!("{}-thumb", image.cache_key)
    } else {
        image.cache_key.clone()
    };
    (url, cache_key)
}

fn picture(parent: Rid) -> Rid {
    let image = add(parent, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
    unsafe {
        Rimage_set_stretch(image, R_STRETCH_FIT);
        Rimage_set_corner_radius(image, 6.0);
        Rimage_set_texture(image, icons::texture("image"));
        Rimage_set_tint_text(image, 1);
    }
    image
}

fn show_placeholder(image: Rid) {
    unsafe {
        Rimage_set_texture(image, icons::texture("image"));
        Rimage_set_tint_text(image, 1);
    }
}

fn show_texture(image: Rid, texture: Rid) {
    unsafe {
        Rimage_set_texture(image, texture);
        Rimage_set_tint_text(image, 0);
        Rimage_set_tint_color(image, 1.0, 1.0, 1.0, 1.0);
    }
}

fn texture_size(texture: Rid) -> Option<(f32, f32)> {
    if texture == R_INVALID_ID {
        return None;
    }
    let (mut width, mut height) = (0, 0);
    unsafe { Rtexture_get_size(texture, &mut width, &mut height) };
    if width <= 0 || height <= 0 {
        return None;
    }
    let density = unsafe { Rtexture_get_density(texture) };
    let density = if density > 0.0 { density } else { 1.0 };
    Some((width as f32 / density, height as f32 / density))
}

impl GalleryViewer {
    pub fn new(parent: Rid, actions: &Actions) -> Self {
        let root = fill(parent, panel(R_WIDGET_VBOX, 8.0));
        unsafe {
            Rwidget_set_name(root, c"gallery-viewer".as_ptr());
            Rwidget_set_focusable(root, 1);
            Rwidget_set_accessible_name(root, c"Image viewer".as_ptr());
        }

        let header = add(root, panel(R_WIDGET_HBOX, 8.0));
        let back = add(
            header,
            empty_button(R_BUTTON_DEFAULT, actions, |_| Action::CloseImagePreview),
        );
        class(back, "chip");
        unsafe {
            Rwidget_set_name(back, c"gallery-back".as_ptr());
            Rwidget_set_tooltip(back, c"Back to conversation".as_ptr());
            Rwidget_set_accessible_name(back, c"Back to conversation".as_ptr());
            Rslot_set_valign(back, R_VALIGN_CENTER);
        }
        let back_content = add(back, panel(R_WIDGET_HBOX, 4.0));
        let back_icon = icon(back_content, "arrow-left", 13.0);
        let back_label = add(back_content, label("Back", 11.5, false));
        unsafe {
            Rlabel_set_wrap(back_label, 0);
            Rslot_set_valign(back_icon, R_VALIGN_CENTER);
            Rslot_set_valign(back_label, R_VALIGN_CENTER);
        }

        let title = fill(header, label("", 17.0, true));
        unsafe {
            Rlabel_set_wrap(title, 0);
            Rslot_set_valign(title, R_VALIGN_CENTER);
        }
        let count = add(header, label("", 11.5, false));
        class(count, "pill-meta");
        let dimensions = add(header, label("", 11.5, false));
        class(dimensions, "muted");
        let zoom_label = add(header, label("", 11.5, false));
        class(zoom_label, "muted gallery-zoom-label");
        unsafe { Rlabel_set_wrap(zoom_label, 0) };
        let fit = add(
            header,
            button("Fit", R_BUTTON_DEFAULT, actions, Action::GalleryZoom(false)),
        );
        class(fit, "chip gallery-zoom");
        let actual = add(
            header,
            button("100%", R_BUTTON_DEFAULT, actions, Action::GalleryZoom(true)),
        );
        class(actual, "chip gallery-zoom");
        for widget in [count, dimensions, zoom_label, fit, actual] {
            unsafe {
                Rslot_set_valign(widget, R_VALIGN_CENTER);
                Rwidget_set_accessible_hidden(count, 0);
            }
        }
        unsafe {
            Rwidget_set_name(title, c"gallery-title".as_ptr());
            Rwidget_set_name(count, c"gallery-count".as_ptr());
            Rwidget_set_name(dimensions, c"gallery-dimensions".as_ptr());
            Rwidget_set_name(zoom_label, c"gallery-zoom".as_ptr());
            Rwidget_set_name(fit, c"gallery-fit".as_ptr());
            Rwidget_set_name(actual, c"gallery-actual".as_ptr());
        }
        visible(dimensions, false);

        let stage = add(root, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(stage, "gallery-stage");
        unsafe {
            Rborder_set_padding(stage, 48.0, 16.0, 48.0, 16.0);
            Rslot_set_fill(stage, 1.0);
        }
        outline_from_theme(stage, 1.0);
        let overlay = fill(stage, unsafe { Rwidget_create(R_WIDGET_OVERLAY) });

        // A plain canvas rather than a scroll box: the image always fills it,
        // and 100% panning changes the part of the texture drawn in place.
        let scroll = fill(overlay, unsafe { Rwidget_create(R_WIDGET_OVERLAY) });
        unsafe { Rwidget_set_name(scroll, c"gallery-canvas".as_ptr()) };
        let image = add(scroll, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
        unsafe {
            Rimage_set_stretch(image, R_STRETCH_FILL);
            Rimage_set_corner_radius(image, 4.0);
            Rslot_set_halign(image, R_HALIGN_CENTER);
            Rslot_set_valign(image, R_VALIGN_CENTER);
            Rwidget_set_accessible_name(image, c"Selected image".as_ptr());
        }
        show_placeholder(image);

        let prev = add(
            overlay,
            empty_button(R_BUTTON_DEFAULT, actions, |_| Action::GalleryStep(-1)),
        );
        class(prev, "gallery-nav");
        unsafe {
            Rwidget_set_size(prev, 36.0, 36.0);
            Rwidget_set_name(prev, c"gallery-prev".as_ptr());
            Rwidget_set_tooltip(prev, c"Previous image (Left)".as_ptr());
            Rwidget_set_accessible_name(prev, c"Previous image".as_ptr());
            Rslot_set_halign(prev, R_HALIGN_LEFT);
            Rslot_set_valign(prev, R_VALIGN_CENTER);
        }
        let prev_icon = icon(prev, "arrow-left", 18.0);
        unsafe {
            Rslot_set_halign(prev_icon, R_HALIGN_CENTER);
            Rslot_set_valign(prev_icon, R_VALIGN_CENTER);
        }

        let next = add(
            overlay,
            empty_button(R_BUTTON_DEFAULT, actions, |_| Action::GalleryStep(1)),
        );
        class(next, "gallery-nav");
        unsafe {
            Rwidget_set_size(next, 36.0, 36.0);
            Rwidget_set_name(next, c"gallery-next".as_ptr());
            Rwidget_set_tooltip(next, c"Next image (Right)".as_ptr());
            Rwidget_set_accessible_name(next, c"Next image".as_ptr());
            Rslot_set_halign(next, R_HALIGN_RIGHT);
            Rslot_set_valign(next, R_VALIGN_CENTER);
        }
        let next_icon = icon(next, "arrow-right", 18.0);
        unsafe {
            Rslot_set_halign(next_icon, R_HALIGN_CENTER);
            Rslot_set_valign(next_icon, R_VALIGN_CENTER);
        }

        let status = add(overlay, unsafe { Rwidget_create(R_WIDGET_BORDER) });
        class(status, "gallery-status");
        unsafe {
            Rborder_set_padding(status, 14.0, 10.0, 14.0, 10.0);
            Rslot_set_halign(status, R_HALIGN_CENTER);
            Rslot_set_valign(status, R_VALIGN_CENTER);
        }
        outline_from_theme(status, 1.0);
        let status_body = add(status, panel(R_WIDGET_VBOX, 8.0));
        let status_label = add(status_body, label("", 13.0, false));
        unsafe {
            Rlabel_set_wrap(status_label, 0);
            Rslot_set_halign(status_label, R_HALIGN_CENTER);
        }
        let retry = add(
            status_body,
            button("Retry", R_BUTTON_DEFAULT, actions, Action::GalleryRetry),
        );
        class(retry, "btn-secondary");
        unsafe { Rslot_set_halign(retry, R_HALIGN_CENTER) };
        visible(status, false);

        let strip_scroll = add(root, unsafe { Rwidget_create(R_WIDGET_SCROLL_BOX) });
        unsafe {
            Rscroll_box_set_orientation(strip_scroll, R_HORIZONTAL);
            Rwidget_set_size(strip_scroll, -1.0, STRIP_HEIGHT + 10.0);
            Rwidget_set_name(strip_scroll, c"gallery-strip-scroll".as_ptr());
        }
        let strip = add(strip_scroll, panel(R_WIDGET_HBOX, 4.0));
        unsafe {
            Rslot_set_halign(strip, R_HALIGN_LEFT);
            Rwidget_set_name(strip, c"gallery-strip".as_ptr());
        }
        visible(strip_scroll, false);
        let hints = add(root, label(shortcuts::VIEWER_HINTS, 11.0, false));
        class(hints, "gallery-hints");
        unsafe {
            Rslot_set_halign(hints, R_HALIGN_CENTER);
            Rwidget_set_accessible_hidden(hints, 1);
        }
        visible(root, false);

        let drag = Rc::new(RefCell::new(Drag {
            start: None,
            last: (0.0, 0.0),
            total_x: 0.0,
            total_y: 0.0,
        }));
        on_widget_event(scroll, actions, move |event| {
            let mut drag = drag.borrow_mut();
            match event.type_ {
                R_EVENT_MOUSE_DOWN if event.button == R_MOUSE_LEFT => {
                    if event.clicks >= 2 {
                        drag.reset();
                        Some(Action::GalleryToggleZoom)
                    } else {
                        drag.start = Some((event.x, event.y));
                        drag.last = (event.x, event.y);
                        drag.total_x = 0.0;
                        drag.total_y = 0.0;
                        None
                    }
                }
                R_EVENT_MOUSE_MOVE if drag.start.is_some() => {
                    let dx = event.x - drag.last.0;
                    let dy = event.y - drag.last.1;
                    drag.last = (event.x, event.y);
                    drag.total_x += dx;
                    drag.total_y += dy;
                    (dx != 0.0 || dy != 0.0).then_some(Action::GalleryDrag(dx, dy))
                }
                R_EVENT_MOUSE_UP if drag.start.take().is_some() => {
                    let (dx, dy) = (drag.total_x, drag.total_y);
                    drag.reset();
                    (dx.abs() >= SWIPE_DISTANCE && dx.abs() > dy.abs())
                        .then_some(Action::GallerySwipe(dx))
                }
                R_EVENT_MOUSE_WHEEL if event.wheel_x != 0.0 || event.wheel_y != 0.0 => Some(
                    Action::GalleryDrag(event.wheel_x * 48.0, event.wheel_y * 48.0),
                ),
                _ => None,
            }
        });

        Self {
            root,
            title,
            count,
            dimensions,
            zoom_label,
            fit,
            actual,
            scroll,
            image,
            status,
            status_label,
            retry,
            prev,
            next,
            strip_scroll,
            strip,
            strip_thumbs: Vec::new(),
            actions: Rc::clone(actions),
            gallery: None,
            index: 0,
            zoom: Zoom::Fit,
            textures: HashMap::new(),
            pending: HashSet::new(),
            failed: HashSet::new(),
            natural: None,
            pan_x: 0.0,
            pan_y: 0.0,
            stage_size: (0.0, 0.0),
        }
    }

    pub fn root(&self) -> Rid {
        self.root
    }

    pub fn focus(&self) {
        unsafe { Rwidget_focus(self.root) };
    }

    /// Re-fits after the window changes size without touching loaded textures.
    pub fn resize(&mut self) {
        if self.gallery.is_none() {
            return;
        }
        let size = (width(self.scroll), rect(self.scroll).1);
        if size.0 > 1.0 && size.1 > 1.0 && size != self.stage_size {
            let center = (self.zoom != Zoom::Fit)
                .then(|| self.center_fractions_at(self.stage_size.0, self.stage_size.1));
            self.apply_visual(true);
            if let Some(center) = center {
                self.place_at_center(center);
                self.apply_region();
            }
        }
    }

    pub fn opener(&self) -> Option<(String, usize, bool)> {
        self.gallery
            .as_ref()
            .map(|gallery| (gallery.id.clone(), gallery.opened, gallery.side))
    }

    pub fn open(&mut self, target: GalleryTarget) -> Vec<FetchImage> {
        self.close();
        let images = target.images;
        if images.is_empty() {
            return Vec::new();
        }
        let index = target.index.min(images.len() - 1);
        self.gallery = Some(Gallery {
            id: target.id,
            images,
            side: target.side,
            opened: index,
        });
        self.index = index;
        self.zoom = Zoom::Fit;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.rebuild_strip();
        self.refresh_chrome(true);
        self.apply_visual(true);
        self.prepare_loads()
    }

    pub fn step(&mut self, delta: i32) -> Vec<FetchImage> {
        let Some(len) = self.gallery.as_ref().map(|gallery| gallery.images.len()) else {
            return Vec::new();
        };
        let Some(next) = step_index(self.index, delta, len) else {
            return Vec::new();
        };
        self.select(next)
    }

    pub fn select(&mut self, index: usize) -> Vec<FetchImage> {
        let Some(len) = self.gallery.as_ref().map(|gallery| gallery.images.len()) else {
            return Vec::new();
        };
        let Some(index) = clamp_index(index, len) else {
            return Vec::new();
        };
        if index == self.index {
            return Vec::new();
        }
        self.index = index;
        self.zoom = Zoom::Fit;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        self.natural = None;
        self.refresh_chrome(true);
        self.apply_visual(true);
        self.prepare_loads()
    }

    pub fn retry(&mut self) -> Vec<FetchImage> {
        let Some(gallery) = &self.gallery else {
            return Vec::new();
        };
        let image = &gallery.images[self.index];
        let (tile, _) = thumb_request(image);
        self.failed.remove(&image.url);
        self.failed.remove(&tile);
        self.apply_visual(false);
        self.prepare_loads()
    }

    pub fn set_zoom(&mut self, actual: bool) {
        let zoom = if actual { Zoom::Fixed(1.0) } else { Zoom::Fit };
        self.set_scale(zoom, actual);
    }

    pub fn step_zoom(&mut self, direction: i32) {
        if let Some(scale) = stepped_scale(self.effective_scale(), direction) {
            self.set_scale(Zoom::Fixed(scale), true);
        }
    }

    fn set_scale(&mut self, zoom: Zoom, keep_center: bool) {
        if self.zoom == zoom {
            return;
        }
        let center = self.center_fractions();
        self.zoom = zoom;
        if keep_center {
            self.place_at_center(center);
        } else {
            self.pan_x = 0.0;
            self.pan_y = 0.0;
        }
        self.apply_visual(true);
    }

    fn view_size(&self) -> (f32, f32) {
        (width(self.scroll).max(1.0), rect(self.scroll).1.max(1.0))
    }

    fn drawing_size(&self) -> (f32, f32) {
        let (natural_width, natural_height) = self.natural_size();
        if natural_width <= 0.0 || natural_height <= 0.0 {
            (800.0, 600.0)
        } else {
            (natural_width, natural_height)
        }
    }

    fn fit_scale(&self) -> f32 {
        let (natural_width, natural_height) = self.drawing_size();
        let (view_width, view_height) = self.view_size();
        (view_width / natural_width)
            .min(view_height / natural_height)
            .max(0.01)
    }

    fn effective_scale(&self) -> f32 {
        match self.zoom {
            Zoom::Fit => self.fit_scale(),
            Zoom::Fixed(scale) => scale,
        }
    }

    fn center_fractions(&self) -> (f32, f32) {
        let (view_width, view_height) = self.view_size();
        self.center_fractions_at(view_width, view_height)
    }

    fn center_fractions_at(&self, view_width: f32, view_height: f32) -> (f32, f32) {
        let (natural_width, natural_height) = self.drawing_size();
        let scale = self.effective_scale();
        let (displayed_width, displayed_height) = (natural_width * scale, natural_height * scale);
        let x = if displayed_width <= view_width {
            0.5
        } else {
            (self.pan_x + view_width / 2.0) / displayed_width
        };
        let y = if displayed_height <= view_height {
            0.5
        } else {
            (self.pan_y + view_height / 2.0) / displayed_height
        };
        (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
    }

    fn place_at_center(&mut self, center: (f32, f32)) {
        let (view_width, view_height) = self.view_size();
        let (natural_width, natural_height) = self.drawing_size();
        let scale = self.effective_scale();
        let (max_x, max_y) = self.pan_limits_for(
            natural_width * scale,
            natural_height * scale,
            view_width,
            view_height,
        );
        self.pan_x = offset_at_center(center.0, natural_width * scale, view_width).min(max_x);
        self.pan_y = offset_at_center(center.1, natural_height * scale, view_height).min(max_y);
    }

    fn refresh_zoom_controls(&self) {
        if self.zoom == Zoom::Fit {
            add_class(self.fit, "gallery-active");
        } else {
            remove_class(self.fit, "gallery-active");
        }
        if matches!(self.zoom, Zoom::Fixed(scale) if (scale - 1.0).abs() < 0.001) {
            add_class(self.actual, "gallery-active");
        } else {
            remove_class(self.actual, "gallery-active");
        }
        let percent = (self.effective_scale() * 100.0).round() as i32;
        set_label(self.zoom_label, &format!("{percent}%"));
    }

    pub fn toggle_zoom(&mut self) {
        if self.zoom == Zoom::Fit {
            self.set_scale(Zoom::Fixed(1.0), true);
        } else {
            self.set_scale(Zoom::Fit, false);
        }
    }

    pub fn pan(&mut self, horizontal: f32, vertical: f32) {
        let (view_width, view_height) = self.view_size();
        let (max_x, max_y) = self.pan_limits();
        self.pan_x = (self.pan_x + view_width * horizontal / 100.0).clamp(0.0, max_x);
        self.pan_y = (self.pan_y + view_height * vertical / 100.0).clamp(0.0, max_y);
        self.apply_region();
    }

    pub fn drag(&mut self, dx: f32, dy: f32) {
        if !self.can_pan() {
            return;
        }
        let (max_x, max_y) = self.pan_limits();
        self.pan_x = (self.pan_x - dx).clamp(0.0, max_x);
        self.pan_y = (self.pan_y - dy).clamp(0.0, max_y);
        self.apply_region();
    }

    pub fn swipe(&mut self, dx: f32) -> Vec<FetchImage> {
        if self.can_pan() {
            return Vec::new();
        }
        if dx > 0.0 {
            self.step(-1)
        } else {
            self.step(1)
        }
    }

    pub fn loaded(&mut self, url: &str, bytes: &[u8]) -> Vec<FetchImage> {
        let Some((full, tile)) = self.gallery.as_ref().and_then(|gallery| {
            let referenced = gallery
                .images
                .iter()
                .any(|image| image.url == url || image.tile_url() == url);
            referenced.then(|| {
                let current = &gallery.images[self.index];
                (current.url.clone(), current.tile_url().to_owned())
            })
        }) else {
            self.pending.remove(url);
            return Vec::new();
        };
        self.pending.remove(url);
        let texture = media::create_texture(bytes);
        if texture == R_INVALID_ID {
            self.failed.insert(url.to_owned());
            if url == full || url == tile {
                self.apply_visual(false);
            }
            return Vec::new();
        }
        if let Some(previous) = self.textures.remove(url)
            && previous != R_INVALID_ID
            && previous != texture
        {
            show_placeholder(self.image);
            for thumb in &self.strip_thumbs {
                if thumb.url == url {
                    show_placeholder(thumb.image);
                }
            }
            unsafe { Rtexture_destroy(previous) };
        }
        self.textures.insert(url.to_owned(), texture);
        if url == full {
            self.natural = texture_size(texture);
            self.apply_visual(true);
        } else {
            self.apply_visual(false);
        }
        self.apply_strip_textures();
        if url == full {
            self.prepare_loads()
        } else {
            self.trim_textures();
            Vec::new()
        }
    }

    pub fn failed(&mut self, url: &str) {
        let Some((full, tile)) = self
            .current_urls()
            .map(|(f, t)| (f.to_owned(), t.to_owned()))
        else {
            return;
        };
        let referenced = self.gallery.as_ref().is_some_and(|gallery| {
            gallery
                .images
                .iter()
                .any(|image| image.url == url || image.tile_url() == url)
        });
        self.pending.remove(url);
        if !referenced {
            return;
        }
        self.failed.insert(url.to_owned());
        if url == full || url == tile {
            self.apply_visual(false);
        }
    }

    pub fn close(&mut self) {
        self.gallery = None;
        self.pending.clear();
        self.failed.clear();
        self.natural = None;
        self.zoom = Zoom::Fit;
        self.pan_x = 0.0;
        self.pan_y = 0.0;
        unsafe {
            Rwidget_set_visibility(self.status, R_COLLAPSED);
            Rwidget_set_visibility(self.strip_scroll, R_COLLAPSED);
            Rwidget_clear_children(self.strip);
        }
        self.strip_thumbs.clear();
        show_placeholder(self.image);
        for texture in self.textures.drain().map(|(_, texture)| texture) {
            if texture != R_INVALID_ID {
                unsafe { Rtexture_destroy(texture) };
            }
        }
    }

    fn rebuild_strip(&mut self) {
        unsafe { Rwidget_clear_children(self.strip) };
        self.strip_thumbs.clear();
        let Some(images) = self
            .gallery
            .as_ref()
            .map(|gallery| gallery.images.clone())
            .filter(|images| images.len() > 1)
        else {
            visible(self.strip_scroll, false);
            return;
        };
        let actions = Rc::clone(&self.actions);
        for (index, image) in images.iter().enumerate() {
            let button = add(
                self.strip,
                empty_button(R_BUTTON_DEFAULT, &actions, move |_| {
                    Action::GallerySelect(index)
                }),
            );
            class(button, "gallery-strip-thumb");
            let name = if image.name.is_empty() {
                format!("Image {}", index + 1)
            } else {
                format!("{} ({})", image.name, index + 1)
            };
            unsafe {
                Rwidget_set_size(button, STRIP_WIDTH, STRIP_HEIGHT);
                Rwidget_set_tooltip(button, string(&name).as_ptr());
                Rwidget_set_accessible_name(button, string(&name).as_ptr());
            }
            let thumb = picture(button);
            unsafe {
                Rwidget_set_size(thumb, STRIP_WIDTH - 4.0, STRIP_HEIGHT - 4.0);
                Rslot_set_halign(thumb, R_HALIGN_CENTER);
                Rslot_set_valign(thumb, R_VALIGN_CENTER);
            }
            let (url, _) = thumb_request(image);
            self.strip_thumbs.push(StripThumb {
                button,
                image: thumb,
                url,
            });
        }
        visible(self.strip_scroll, true);
    }

    fn refresh_chrome(&mut self, reveal: bool) {
        let Some((title, count, dimensions, many)) = self.gallery.as_ref().map(|gallery| {
            let image = &gallery.images[self.index];
            let title = if image.name.is_empty() {
                format!("Image {}", self.index + 1)
            } else {
                image.name.clone()
            };
            let count = if gallery.images.len() > 1 {
                format!("{} of {}", self.index + 1, gallery.images.len())
            } else {
                String::new()
            };
            let dimensions = (image.width > 0 && image.height > 0)
                .then(|| format!("{} × {}", image.width, image.height))
                .unwrap_or_default();
            (title, count, dimensions, gallery.images.len() > 1)
        }) else {
            return;
        };
        let total = self
            .gallery
            .as_ref()
            .map_or(1, |gallery| gallery.images.len());
        let display_title = if title.chars().count() > 36 {
            let mut short: String = title.chars().take(33).collect();
            short.push('…');
            short
        } else {
            title.clone()
        };
        set_label(self.title, &display_title);
        unsafe {
            Rwidget_set_tooltip(self.title, string(&title).as_ptr());
            Rwidget_set_accessible_name(self.title, string(&title).as_ptr());
        }
        set_label(self.count, &count);
        visible(self.count, many);
        if !dimensions.is_empty() {
            set_label(self.dimensions, &dimensions);
            visible(self.dimensions, true);
        }
        enabled(self.prev, self.index > 0);
        enabled(self.next, self.index + 1 < total);
        if self.index == 0 {
            add_class(self.prev, "inactive");
        } else {
            remove_class(self.prev, "inactive");
        }
        if self.index + 1 == total {
            add_class(self.next, "inactive");
        } else {
            remove_class(self.next, "inactive");
        }
        self.refresh_zoom_controls();
        for (index, thumb) in self.strip_thumbs.iter().enumerate() {
            if index == self.index {
                add_class(thumb.button, "active");
                if reveal {
                    unsafe { Rwidget_scroll_into_view(thumb.button) };
                }
            } else {
                remove_class(thumb.button, "active");
            }
        }
    }

    fn natural_size(&self) -> (f32, f32) {
        if let Some(natural) = self.natural {
            return natural;
        }
        if let Some(gallery) = &self.gallery {
            let image = &gallery.images[self.index];
            if image.width > 0 && image.height > 0 {
                return (image.width as f32, image.height as f32);
            }
        }
        (0.0, 0.0)
    }

    fn current_urls(&self) -> Option<(&str, &str)> {
        self.gallery.as_ref().map(|gallery| {
            let image = &gallery.images[self.index];
            (image.url.as_str(), image.tile_url())
        })
    }

    fn pan_limits_for(
        &self,
        displayed_width: f32,
        displayed_height: f32,
        view_width: f32,
        view_height: f32,
    ) -> (f32, f32) {
        (
            (displayed_width - view_width).max(0.0),
            (displayed_height - view_height).max(0.0),
        )
    }

    fn pan_limits(&self) -> (f32, f32) {
        let (natural_width, natural_height) = self.drawing_size();
        let scale = self.effective_scale();
        let (view_width, view_height) = self.view_size();
        self.pan_limits_for(
            natural_width * scale,
            natural_height * scale,
            view_width,
            view_height,
        )
    }

    fn can_pan(&self) -> bool {
        if self.zoom == Zoom::Fit {
            return false;
        }
        let (max_x, max_y) = self.pan_limits();
        max_x > 0.5 || max_y > 0.5
    }

    fn apply_region(&self) {
        unsafe {
            let (view_width, view_height) = self.view_size();
            let (natural_width, natural_height) = self.drawing_size();
            let scale = self.effective_scale();
            let (displayed_width, displayed_height) =
                (natural_width * scale, natural_height * scale);
            let widget_width = width(self.image).max(1.0);
            let widget_height = rect(self.image).1.max(1.0);
            let u = (widget_width / displayed_width).clamp(0.001, 1.0);
            let v = (widget_height / displayed_height).clamp(0.001, 1.0);
            let max_x = (displayed_width - view_width).max(0.0);
            let max_y = (displayed_height - view_height).max(0.0);
            let pan_x = self.pan_x.clamp(0.0, max_x);
            let pan_y = self.pan_y.clamp(0.0, max_y);
            let u0 = (pan_x / displayed_width).clamp(0.0, 1.0 - u);
            let v0 = (pan_y / displayed_height).clamp(0.0, 1.0 - v);
            Rimage_set_region(self.image, u0, v0, u0 + u, v0 + v);
        }
    }

    fn apply_visual(&mut self, reset_geometry: bool) {
        let Some((full, tile)) = self
            .current_urls()
            .map(|(full, tile)| (full.to_owned(), tile.to_owned()))
        else {
            return;
        };
        let texture = self
            .textures
            .get(&full)
            .or_else(|| self.textures.get(&tile))
            .copied();
        if let Some(texture) = texture {
            show_texture(self.image, texture);
        } else {
            show_placeholder(self.image);
        }
        if reset_geometry {
            if self.zoom == Zoom::Fit {
                self.natural = self
                    .textures
                    .get(&full)
                    .and_then(|&texture| texture_size(texture));
            }
            self.reset_geometry();
        }
        let full_ready = self.textures.contains_key(&full);
        if self.failed.contains(&full) {
            set_label(self.status_label, "Could not load the image.");
            visible(self.retry, true);
            visible(self.status, true);
        } else if !full_ready {
            set_label(self.status_label, "Loading image…");
            visible(self.retry, false);
            visible(self.status, true);
        } else {
            visible(self.status, false);
        }
        self.refresh_dimensions();
        self.refresh_zoom_controls();
    }

    fn refresh_dimensions(&mut self) {
        let (natural_width, natural_height) = self.natural_size();
        if natural_width > 0.0 && natural_height > 0.0 {
            set_label(
                self.dimensions,
                &format!(
                    "{} × {}",
                    natural_width.round() as u32,
                    natural_height.round() as u32
                ),
            );
            visible(self.dimensions, true);
        } else {
            set_label(self.dimensions, "");
            visible(self.dimensions, false);
        }
    }

    fn reset_geometry(&mut self) {
        let (view_width, view_height) = self.view_size();
        self.stage_size = (view_width, view_height);
        let (natural_width, natural_height) = self.drawing_size();
        let scale = self.effective_scale();
        let (displayed_width, displayed_height) = (natural_width * scale, natural_height * scale);
        let widget_width = displayed_width.min(view_width).max(1.0);
        let widget_height = displayed_height.min(view_height).max(1.0);
        unsafe {
            Rslot_set_fill(self.image, 0.0);
            Rwidget_set_size(self.image, widget_width, widget_height);
            Rimage_set_stretch(self.image, R_STRETCH_FILL);
        }
        if self.zoom == Zoom::Fit {
            self.pan_x = 0.0;
            self.pan_y = 0.0;
        } else {
            let (max_x, max_y) = self.pan_limits();
            self.pan_x = self.pan_x.clamp(0.0, max_x);
            self.pan_y = self.pan_y.clamp(0.0, max_y);
        }
        self.apply_region();
    }

    fn apply_strip_textures(&self) {
        for thumb in &self.strip_thumbs {
            if let Some(&texture) = self.textures.get(&thumb.url) {
                show_texture(thumb.image, texture);
                unsafe {
                    Rimage_set_stretch(thumb.image, R_STRETCH_COVER);
                    Rimage_set_corner_radius(thumb.image, 5.0);
                }
            } else {
                show_placeholder(thumb.image);
            }
        }
    }

    fn keep_urls(&self) -> HashSet<String> {
        let mut keep = HashSet::new();
        let Some(gallery) = &self.gallery else {
            return keep;
        };
        let start = self.index.saturating_sub(STRIP_WINDOW + 1);
        let end = (self.index + STRIP_WINDOW + 1).min(gallery.images.len().saturating_sub(1));
        for (index, image) in gallery.images.iter().enumerate() {
            if index < start || index > end {
                continue;
            }
            let (tile, _) = thumb_request(image);
            keep.insert(tile);
            if (index as isize - self.index as isize).abs() <= 1 {
                keep.insert(image.url.clone());
            }
        }
        keep
    }

    fn trim_textures(&mut self) {
        let keep = self.keep_urls();
        let removed: Vec<(String, Rid)> = self
            .textures
            .iter()
            .filter(|(url, _)| !keep.contains(url.as_str()))
            .map(|(url, texture)| (url.clone(), *texture))
            .collect();
        for (url, texture) in removed {
            let stage_uses = self
                .current_urls()
                .is_some_and(|(full, tile)| full == url || tile == url);
            if stage_uses {
                show_placeholder(self.image);
            }
            for thumb in &self.strip_thumbs {
                if thumb.url == url {
                    show_placeholder(thumb.image);
                }
            }
            self.textures.remove(&url);
            if texture != R_INVALID_ID {
                unsafe { Rtexture_destroy(texture) };
            }
        }
    }

    fn request(
        &mut self,
        url: String,
        cache_key: String,
        seen: &mut HashSet<String>,
        requests: &mut Vec<FetchImage>,
    ) {
        if url.is_empty()
            || self.textures.contains_key(&url)
            || self.pending.contains(&url)
            || self.failed.contains(&url)
            || !seen.insert(url.clone())
        {
            return;
        }
        self.pending.insert(url.clone());
        requests.push(FetchImage { url, cache_key });
    }

    fn prepare_loads(&mut self) -> Vec<FetchImage> {
        self.trim_textures();
        let Some((full_url, full_key, tile_url, tile_key, strip, neighbours)) =
            self.gallery.as_ref().map(|gallery| {
                let image = &gallery.images[self.index];
                let (tile_url, tile_key) = thumb_request(image);
                let start = self.index.saturating_sub(STRIP_WINDOW);
                let end = (self.index + STRIP_WINDOW).min(gallery.images.len() - 1);
                let strip: Vec<_> = gallery.images[start..=end]
                    .iter()
                    .map(thumb_request)
                    .collect();
                let neighbours: Vec<_> = [-1isize, 1]
                    .into_iter()
                    .filter_map(|offset| self.index.checked_add_signed(offset))
                    .filter_map(|index| gallery.images.get(index))
                    .map(|image| (image.url.clone(), image.cache_key.clone()))
                    .collect();
                (
                    image.url.clone(),
                    image.cache_key.clone(),
                    tile_url,
                    tile_key,
                    strip,
                    neighbours,
                )
            })
        else {
            return Vec::new();
        };
        let full_ready = self.textures.contains_key(&full_url);
        let mut requests = Vec::new();
        let mut seen = HashSet::new();
        if !full_ready {
            self.request(tile_url.clone(), tile_key, &mut seen, &mut requests);
            if tile_url != full_url {
                self.request(full_url.clone(), full_key, &mut seen, &mut requests);
            }
        }
        for (url, cache_key) in strip {
            self.request(url, cache_key, &mut seen, &mut requests);
        }
        if full_ready {
            for (url, cache_key) in neighbours {
                self.request(url, cache_key, &mut seen, &mut requests);
            }
        }
        requests
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zoom_steps_from_fit_go_larger_and_stop_at_the_ends() {
        // A 1280 image fitted into 864 is at 67.5%. The first press must not
        // shrink it to 50%.
        assert_eq!(stepped_scale(864.0 / 1280.0, 1), Some(0.75));
        assert_eq!(stepped_scale(0.75, 1), Some(1.0));
        assert_eq!(stepped_scale(0.75, -1), Some(0.5));
        assert_eq!(stepped_scale(4.0, 1), None);
        assert_eq!(stepped_scale(0.25, -1), None);
    }

    #[test]
    fn zooming_keeps_the_same_point_under_the_viewport_centre() {
        let displayed = 1600.0;
        let viewport = 864.0;
        let center = (500.0 + viewport / 2.0) / 1280.0;
        assert!((offset_at_center(center, displayed, viewport) - 733.0).abs() < 0.01);
        // A smaller image has no pan range, and the centre stays at zero.
        assert_eq!(offset_at_center(0.5, 400.0, viewport), 0.0);
    }

    #[test]
    fn panning_clamps_to_the_displayed_image() {
        assert_eq!(offset_at_center(1.0, 1600.0, 864.0), 736.0);
        assert_eq!(offset_at_center(0.0, 1600.0, 864.0), 0.0);
    }
}
