//! Inline image previews shared by message rows and activity groups.
//!
//! Layout stays in `gallery.rs`. This widget turns those rows into focusable
//! controls, keeps their textures in step, and makes an overflowing gallery
//! expand in place instead of growing into an unreadable strip of thumbnails.

use std::cell::Cell;
use std::collections::{HashMap, HashSet};
use std::ffi::c_void;
use std::rc::Rc;

use domovoi_core::view::ImageView;
use raven::*;

use super::gallery::{self, Density};
use super::icons;
use super::ui::Action;
use super::widgets::*;

struct Tile {
    cell: Rid,
    button: Rid,
    picture: Rid,
    retry: Rid,
    height: f32,
    index: usize,
    url: String,
    cache_key: String,
}

pub struct InlineGallery {
    root: Rid,
    gallery_id: String,
    toggle_key: String,
    side: bool,
    density: Density,
    signature: Option<Vec<String>>,
    tiles: Vec<Tile>,
    /// Focusable controls in visual order: images, then overflow or collapse.
    controls: Vec<Rid>,
}

fn placeholder(picture: Rid) {
    unsafe {
        Rimage_set_texture(picture, icons::texture("image"));
        Rimage_set_tint_text(picture, 1);
        Rimage_set_tint_color(picture, 1.0, 1.0, 1.0, 1.0);
    }
}

fn show_texture(picture: Rid, texture: Rid) {
    unsafe {
        Rimage_set_texture(picture, texture);
        Rimage_set_tint_text(picture, 0);
        Rimage_set_tint_color(picture, 1.0, 1.0, 1.0, 1.0);
    }
}

fn texture_dimensions(texture: Rid) -> Option<(u32, u32)> {
    if texture == R_INVALID_ID {
        return None;
    }
    let (mut width, mut height) = (0, 0);
    unsafe { Rtexture_get_size(texture, &mut width, &mut height) };
    (width > 0 && height > 0).then_some((width as u32, height as u32))
}

struct TileCallbacks {
    actions: Actions,
    intent: Box<dyn Fn(Rid) -> Action>,
    event: Box<dyn Fn(Rid, &REvent)>,
}

unsafe extern "C" fn release_tile_callbacks(_: Rid, context: *mut c_void) {
    drop(unsafe { Box::from_raw(context.cast::<TileCallbacks>()) });
}

unsafe extern "C" fn tile_clicked(widget: Rid, context: *mut c_void) {
    let callbacks = unsafe { &*context.cast::<TileCallbacks>() };
    callbacks
        .actions
        .borrow_mut()
        .push((callbacks.intent)(widget));
}

unsafe extern "C" fn tile_event(widget: Rid, event: *const REvent, context: *mut c_void) -> i32 {
    let callbacks = unsafe { &*context.cast::<TileCallbacks>() };
    (callbacks.event)(widget, unsafe { &*event });
    0
}

/// A tile needs both a click action and focus notifications for its outline.
/// Raven has one destroy callback, so both callbacks share this context.
fn tile_button(
    actions: &Actions,
    intent: impl Fn(Rid) -> Action + 'static,
    event: impl Fn(Rid, &REvent) + 'static,
    text: Option<&str>,
) -> Rid {
    let widget = match text {
        Some(text) => unsafe { Rbutton_create(string(text).as_ptr()) },
        None => unsafe { Rwidget_create(R_WIDGET_BUTTON) },
    };
    unsafe { Rbutton_set_style(widget, R_BUTTON_DEFAULT) };
    let callbacks = Box::new(TileCallbacks {
        actions: Rc::clone(actions),
        intent: Box::new(intent),
        event: Box::new(event),
    });
    let context = Box::into_raw(callbacks).cast();
    unsafe {
        Rwidget_set_destroy_callback(widget, Some(release_tile_callbacks), context);
        Rbutton_set_clicked_callback(widget, Some(tile_clicked), context);
        Rwidget_set_event_callback(widget, Some(tile_event), context);
    }
    widget
}

impl InlineGallery {
    pub fn new(
        parent: Rid,
        gallery_id: String,
        toggle_key: String,
        side: bool,
        density: Density,
    ) -> Self {
        let root = add(parent, panel(R_WIDGET_VBOX, gallery::GAP));
        unsafe {
            Rwidget_set_name(root, string(&format!("gallery-{gallery_id}")).as_ptr());
            Rslot_set_halign(root, R_HALIGN_LEFT);
        }
        visible(root, false);
        Self {
            root,
            gallery_id,
            toggle_key,
            side,
            density,
            signature: None,
            tiles: Vec::new(),
            controls: Vec::new(),
        }
    }

    pub fn root(&self) -> Rid {
        self.root
    }

    pub fn update(
        &mut self,
        images: &[ImageView],
        available: f32,
        expanded: bool,
        textures: &HashMap<String, Rid>,
        actions: &Actions,
    ) {
        let visible_count = gallery::visible_count(images.len(), expanded, self.density);
        let mut layout_images = images.to_vec();
        for image in &mut layout_images {
            if image.width > 0 && image.height > 0 {
                continue;
            }
            let (url, _) = thumb_request(image);
            if let Some((width, height)) = textures
                .get(&url)
                .and_then(|&texture| texture_dimensions(texture))
            {
                image.width = width;
                image.height = height;
            }
        }
        let mut signature = vec![format!(
            "{}:{:.0}:{}:{}:{}",
            self.gallery_id,
            available,
            expanded,
            visible_count,
            layout_images.len()
        )];
        for image in &layout_images {
            signature.push(format!(
                "{}:{}:{}x{}",
                image.tile_url(),
                image.name,
                image.width,
                image.height
            ));
        }
        if self.signature.as_ref() == Some(&signature) {
            return;
        }
        self.signature = Some(signature);

        unsafe { Rwidget_clear_children(self.root) };
        self.tiles.clear();
        self.controls.clear();
        if images.is_empty() {
            visible(self.root, false);
            return;
        }

        let rows = gallery::layout_for(&layout_images, available, visible_count, self.density);
        let mut focus_index = 0usize;
        let mut row_widgets = Vec::new();
        let mut row_widths = Vec::new();
        for row in rows {
            let row_widget = add(self.root, panel(R_WIDGET_HBOX, gallery::GAP));
            unsafe { Rslot_set_halign(row_widget, R_HALIGN_LEFT) };
            let mut used = 0.0;
            for tile in &row.tiles {
                let image_index = tile.index;
                let image = &images[image_index];
                let cell = add(row_widget, unsafe { Rwidget_create(R_WIDGET_OVERLAY) });
                class(cell, "gallery-cell");
                unsafe { Rwidget_set_size(cell, tile.width, tile.height) };
                let picture = add(cell, unsafe { Rwidget_create(R_WIDGET_IMAGE) });
                unsafe {
                    Rwidget_set_size(picture, tile.width, tile.height);
                    Rslot_set_halign(picture, R_HALIGN_CENTER);
                    Rslot_set_valign(picture, R_VALIGN_CENTER);
                    Rimage_set_stretch(picture, R_STRETCH_FIT);
                    Rimage_set_corner_radius(picture, 8.0);
                }
                placeholder(picture);

                let ring = add(cell, unsafe { Rwidget_create(R_WIDGET_BORDER) });
                class(ring, "gallery-focus-ring");
                outline_from_theme(ring, 2.0);
                unsafe {
                    Rwidget_set_size(ring, tile.width, tile.height);
                    Rborder_set_padding(ring, 4.0, 4.0, 4.0, 4.0);
                    Rslot_set_halign(ring, R_HALIGN_CENTER);
                    Rslot_set_valign(ring, R_VALIGN_CENTER);
                    visible(ring, false);
                }

                let gallery_id = self.gallery_id.clone();
                let all = images.to_vec();
                let side = self.side;
                let hovered = Rc::new(Cell::new(false));
                let focused = Rc::new(Cell::new(false));
                let expand_handle = Rc::new(Cell::new(R_INVALID_ID));
                let hovered_event = Rc::clone(&hovered);
                let focused_event = Rc::clone(&focused);
                let expand_event = Rc::clone(&expand_handle);
                let tile_button = add(
                    cell,
                    tile_button(
                        actions,
                        move |_| Action::OpenGallery {
                            gallery: gallery_id.clone(),
                            index: image_index,
                            images: all.clone(),
                            side,
                        },
                        move |_, event| {
                            match event.type_ {
                                R_EVENT_FOCUS_GAINED => focused_event.set(true),
                                R_EVENT_FOCUS_LOST => focused_event.set(false),
                                R_EVENT_MOUSE_ENTER => hovered_event.set(true),
                                R_EVENT_MOUSE_LEAVE => hovered_event.set(false),
                                _ => return,
                            }
                            let focused = focused_event.get();
                            visible(ring, focused);
                            let expand = expand_event.get();
                            if expand != R_INVALID_ID {
                                visible(expand, focused || hovered_event.get());
                            }
                        },
                        None,
                    ),
                );
                class(tile_button, "gallery-tile");
                unsafe {
                    Rwidget_set_size(tile_button, tile.width, tile.height);
                    Rwidget_set_name(
                        tile_button,
                        string(&format!("image-focus-{focus_index}")).as_ptr(),
                    );
                    Rwidget_set_focusable(tile_button, i32::from(focus_index == 0));
                    let label = if image.name.is_empty() {
                        format!("View image {} of {}", tile.index + 1, images.len())
                    } else {
                        format!(
                            "View {} ({}) of {}",
                            image.name,
                            tile.index + 1,
                            images.len()
                        )
                    };
                    Rwidget_set_tooltip(tile_button, string(&label).as_ptr());
                    Rwidget_set_accessible_name(tile_button, string(&label).as_ptr());
                }
                let expand = add(cell, label("↗", 10.0, true));
                class(expand, "gallery-expand");
                expand_handle.set(expand);
                unsafe {
                    Rwidget_set_accessible_hidden(expand, 1);
                    Rslot_set_halign(expand, R_HALIGN_RIGHT);
                    Rslot_set_valign(expand, R_VALIGN_TOP);
                    Rslot_set_padding(expand, 0.0, 5.0, 5.0, 0.0);
                    visible(expand, false);
                }

                let (url, cache_key) = thumb_request(image);
                let retry_action = Action::RetryInlineImage {
                    side: self.side,
                    url: url.clone(),
                    cache_key: cache_key.clone(),
                };
                let retry = add(
                    cell,
                    button("Retry", R_BUTTON_DEFAULT, actions, retry_action),
                );
                class(retry, "btn-secondary gallery-retry");
                unsafe {
                    Rslot_set_halign(retry, R_HALIGN_CENTER);
                    Rslot_set_valign(retry, R_VALIGN_CENTER);
                    visible(retry, false);
                }

                used += tile.width;
                if !row.tiles.is_empty() {
                    used += gallery::GAP;
                }
                self.controls.push(tile_button);
                self.tiles.push(Tile {
                    cell,
                    button: tile_button,
                    picture,
                    retry,
                    height: tile.height,
                    index: tile.index,
                    url,
                    cache_key,
                });
                focus_index += 1;
            }
            row_widths.push(used);
            row_widgets.push(row_widget);
        }

        let limit = match self.density {
            Density::Message => gallery::COLLAPSED_COUNT,
            Density::Compact => gallery::COMPACT_COUNT,
        };
        if !expanded && images.len() > visible_count {
            let extra = images.len() - visible_count;
            let height = self.tiles.last().map_or(96.0, |tile| tile.height);
            let available = available.max(gallery::GAP + height);
            let (row_index, fits) = row_widgets.last().map_or((0, false), |_| {
                let last = row_widths.len() - 1;
                (last, row_widths[last] + gallery::GAP + height <= available)
            });
            let row_widget = if fits {
                row_widgets[row_index]
            } else {
                let row = add(self.root, panel(R_WIDGET_HBOX, gallery::GAP));
                unsafe { Rslot_set_halign(row, R_HALIGN_LEFT) };
                row_widgets.push(row);
                row
            };
            let toggle_key = self.toggle_key.clone();
            let side = self.side;
            let text = format!("+{extra}");
            let cell = add(row_widget, unsafe { Rwidget_create(R_WIDGET_OVERLAY) });
            unsafe { Rwidget_set_size(cell, height, height) };
            let ring_slot = Rc::new(Cell::new(R_INVALID_ID));
            let ring_event = Rc::clone(&ring_slot);
            let more = add(
                cell,
                tile_button(
                    actions,
                    move |_| Action::ToggleGallery {
                        id: toggle_key.clone(),
                        side,
                    },
                    move |_, event| {
                        let ring = ring_event.get();
                        if ring == R_INVALID_ID {
                            return;
                        }
                        match event.type_ {
                            R_EVENT_FOCUS_GAINED => visible(ring, true),
                            R_EVENT_FOCUS_LOST => visible(ring, false),
                            _ => {}
                        }
                    },
                    Some(&text),
                ),
            );
            unsafe { Rwidget_set_size(more, height, height) };
            let ring = add(cell, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(ring, "gallery-focus-ring");
            outline_from_theme(ring, 2.0);
            unsafe {
                Rwidget_set_size(ring, height, height);
                Rslot_set_halign(ring, R_HALIGN_CENTER);
                Rslot_set_valign(ring, R_VALIGN_CENTER);
                Rwidget_set_hit_testable(ring, 0);
                visible(ring, false);
            }
            ring_slot.set(ring);
            class(more, "gallery-more-tile");
            let label = format!("Show {} more images", extra);
            unsafe {
                Rwidget_set_size(more, height, height);
                Rwidget_set_name(more, string(&format!("image-focus-{focus_index}")).as_ptr());
                Rwidget_set_focusable(more, 0);
                Rwidget_set_tooltip(more, string(&label).as_ptr());
                Rwidget_set_accessible_name(more, string(&label).as_ptr());
            }
            self.controls.push(more);
        } else if expanded && images.len() > limit {
            let toggle_key = self.toggle_key.clone();
            let side = self.side;
            let frame = add(self.root, unsafe { Rwidget_create(R_WIDGET_BORDER) });
            class(frame, "gallery-focus-ring");
            unsafe {
                Rborder_set_padding(frame, 3.0, 3.0, 3.0, 3.0);
                Rslot_set_halign(frame, R_HALIGN_LEFT);
            }
            let (mut r, mut g, mut b, mut a) = (0.0, 0.0, 0.0, 0.0);
            unsafe { Rwidget_get_color(frame, R_COLOR_BORDER, &mut r, &mut g, &mut b, &mut a) };
            unsafe { Rborder_set_outline(frame, 0.0, r, g, b, a) };
            let toggle = add(
                frame,
                tile_button(
                    actions,
                    move |_| Action::ToggleGallery {
                        id: toggle_key.clone(),
                        side,
                    },
                    move |_, event| match event.type_ {
                        R_EVENT_FOCUS_GAINED => unsafe {
                            Rborder_set_outline(frame, 2.0, r, g, b, a)
                        },
                        R_EVENT_FOCUS_LOST => unsafe {
                            Rborder_set_outline(frame, 0.0, r, g, b, a)
                        },
                        _ => {}
                    },
                    Some("Show fewer images"),
                ),
            );
            class(toggle, "chip gallery-more");
            unsafe {
                Rwidget_set_name(
                    toggle,
                    string(&format!("image-focus-{focus_index}")).as_ptr(),
                );
                Rwidget_set_focusable(toggle, 0);
                Rslot_set_halign(toggle, R_HALIGN_LEFT);
            }
            self.controls.push(toggle);
        }
        visible(self.root, !self.tiles.is_empty());
    }

    pub fn sync(
        &self,
        textures: &HashMap<String, Rid>,
        pending: &HashSet<String>,
        failed: &HashSet<String>,
        requests: &mut Vec<(String, String)>,
    ) {
        for tile in &self.tiles {
            if let Some(&texture) = textures.get(&tile.url) {
                show_texture(tile.picture, texture);
                visible(tile.retry, false);
                remove_class(tile.cell, "gallery-failed");
            } else if failed.contains(&tile.url) {
                placeholder(tile.picture);
                add_class(tile.cell, "gallery-failed");
                visible(tile.retry, true);
            } else {
                placeholder(tile.picture);
                visible(tile.retry, false);
                remove_class(tile.cell, "gallery-failed");
                if !pending.contains(&tile.url) {
                    requests.push((tile.url.clone(), tile.cache_key.clone()));
                }
            }
        }
    }

    /// Gives the gallery a single Tab stop and focuses the chosen image.
    pub fn focus(&self, index: usize) -> bool {
        let Some(tile) = self.tiles.iter().find(|tile| tile.index == index) else {
            return false;
        };
        self.focus_control(tile.button)
    }

    fn focus_control(&self, target: Rid) -> bool {
        if !is_visible(target) {
            return false;
        }
        for control in &self.controls {
            unsafe { Rwidget_set_focusable(*control, i32::from(*control == target)) };
        }
        unsafe { Rwidget_focus(target) };
        true
    }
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
