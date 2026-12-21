//! Layout for the images shown together in a conversation row.
//!
//! The gallery packs images into rows of a common height. Rows fill the
//! available chat width when that keeps a comfortable height, but never crop
//! an image or stretch a short final row across the whole conversation.

use domovoi_core::view::ImageView;

pub const GAP: f32 = 4.0;
/// A long group starts with this many images; the overflow tile expands it.
pub const COLLAPSED_COUNT: usize = 6;
/// Activity previews are a shelf, not message content, so they collapse sooner.
pub const COMPACT_COUNT: usize = 3;

const FALLBACK_ASPECT: f32 = 4.0 / 3.0;
const MIN_ASPECT: f32 = 0.45;
const MAX_ASPECT: f32 = 3.2;
const MIN_WIDTH: f32 = 160.0;
const MIN_ROW_HEIGHT: f32 = 96.0;
/// Small originals stop growing at twice their pixel size.
const SMALL_IMAGE_SCALE: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Density {
    /// Images that are the subject of a conversation message.
    Message,
    /// Images summarizing tool output inside an activity group.
    Compact,
}

struct Metrics {
    target: f32,
    min_height: f32,
    max_height: f32,
    lone_max_height: f32,
    max_per_row: usize,
}

fn metrics(density: Density, width: f32) -> Metrics {
    match density {
        Density::Message => Metrics {
            target: (width * 0.24).clamp(150.0, 190.0),
            min_height: ((width * 0.24).clamp(150.0, 190.0) * 0.65).max(MIN_ROW_HEIGHT),
            max_height: (width * 0.42).clamp(160.0, 320.0),
            lone_max_height: (width * 0.55).clamp(200.0, 420.0),
            max_per_row: if width >= 640.0 {
                4
            } else if width >= 360.0 {
                3
            } else {
                2
            },
        },
        Density::Compact => Metrics {
            target: 108.0,
            min_height: 92.0,
            max_height: (width * 0.4).clamp(96.0, 128.0),
            lone_max_height: 128.0,
            max_per_row: if width >= 300.0 { 3 } else { 2 },
        },
    }
}

/// Number of images shown before the overflow tile, for a gallery in the
/// given state.
pub fn visible_count(total: usize, expanded: bool, density: Density) -> usize {
    let limit = match density {
        Density::Message => COLLAPSED_COUNT,
        Density::Compact => COMPACT_COUNT,
    };
    if expanded { total } else { total.min(limit) }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    /// Index in the original image list.
    pub index: usize,
    pub width: f32,
    pub height: f32,
}

#[derive(Clone, Debug, PartialEq)]
pub struct GalleryRow {
    pub height: f32,
    pub tiles: Vec<Tile>,
}

fn aspect(image: &ImageView) -> f32 {
    if image.width == 0 || image.height == 0 {
        FALLBACK_ASPECT
    } else {
        (image.width as f32 / image.height as f32).clamp(MIN_ASPECT, MAX_ASPECT)
    }
}

fn tile_width(image: &ImageView, height: f32, aspect: f32) -> f32 {
    let natural = aspect * height;
    if image.width == 0 {
        return natural;
    }
    let cap = image.width as f32 * SMALL_IMAGE_SCALE;
    natural.min(cap).max(height.min(cap))
}

/// Clamps a requested image index to a non-empty gallery. Navigation does not
/// wrap: stepping past either end stays on the end image.
pub fn clamp_index(index: usize, len: usize) -> Option<usize> {
    (len > 0).then(|| index.min(len - 1))
}

pub fn step_index(index: usize, delta: i32, len: usize) -> Option<usize> {
    if len == 0 {
        return None;
    }
    let last = len - 1;
    let next = index as i64 + i64::from(delta);
    Some(next.clamp(0, last as i64) as usize)
}

/// Lays out message images using the conversation rules.
#[cfg(test)]
pub fn layout(images: &[ImageView], available: f32, visible: usize) -> Vec<GalleryRow> {
    layout_for(images, available, visible, Density::Message)
}

/// Lays out the first `visible` images in rows bounded by `available` width.
pub fn layout_for(
    images: &[ImageView],
    available: f32,
    visible: usize,
    density: Density,
) -> Vec<GalleryRow> {
    let images = &images[..images.len().min(visible)];
    if images.is_empty() {
        return Vec::new();
    }
    let width = available.max(MIN_WIDTH);
    let Metrics {
        target,
        min_height,
        max_height,
        lone_max_height,
        max_per_row,
    } = metrics(density, width);

    let mut rows = Vec::new();
    let mut start = 0;
    while start < images.len() {
        let first = aspect(&images[start]);
        let mut aspects = vec![first];
        let mut total = first;
        let mut height = width;
        while aspects.len() < max_per_row && start + aspects.len() < images.len() {
            let next = aspect(&images[start + aspects.len()]);
            let count = aspects.len() + 1;
            let candidate = (width - GAP * (count - 1) as f32) / (total + next);
            if candidate < min_height {
                break;
            }
            // Keep extending only while the new height lands closer to the
            // comfortable target. This makes a pair of wide images large, a
            // trio of screenshots fit three across, and portraits share a row.
            if (candidate - target).abs() >= (height - target).abs() {
                break;
            }
            aspects.push(next);
            total += next;
            height = candidate;
        }
        let limit = if aspects.len() == 1 && images.len() == 1 && density == Density::Message {
            lone_max_height
        } else {
            max_height
        };
        height = if aspects.len() == 1 {
            height.min(limit)
        } else {
            height.min(max_height)
        };
        let tiles = aspects
            .iter()
            .enumerate()
            .map(|(offset, &ratio)| {
                let index = start + offset;
                let width = tile_width(&images[index], height, ratio);
                Tile {
                    index,
                    width,
                    height: (width / ratio).min(height),
                }
            })
            .collect();
        rows.push(GalleryRow { height, tiles });
        start += aspects.len();
    }
    rows
}

#[cfg(test)]
mod tests {
    use super::*;

    fn image(width: u32, height: u32) -> ImageView {
        ImageView {
            name: format!("{width}x{height}"),
            width,
            height,
            ..Default::default()
        }
    }

    fn row_width(row: &GalleryRow) -> f32 {
        row.tiles.iter().map(|tile| tile.width).sum::<f32>()
            + GAP * row.tiles.len().saturating_sub(1) as f32
    }

    #[test]
    fn six_screenshots_form_two_readable_rows() {
        let images = vec![image(1600, 1000); 6];
        let rows = layout(&images, 780.0, 6);
        assert_eq!(rows.len(), 2);
        for row in &rows {
            assert_eq!(row.tiles.len(), 3);
            assert!(row.height >= 140.0 && row.height <= 180.0);
            assert!(row_width(row) <= 780.01);
        }
    }

    #[test]
    fn two_images_use_the_width_at_a_larger_size() {
        let images = vec![image(1600, 1000); 2];
        let rows = layout(&images, 780.0, 2);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].tiles.len(), 2);
        assert!(rows[0].height >= 220.0);
        assert!((row_width(&rows[0]) - 780.0).abs() < 0.01);
    }

    #[test]
    fn narrow_chats_stack_without_overflow() {
        let images = vec![image(1600, 1000); 4];
        let rows = layout(&images, 280.0, 4);
        assert!(rows.iter().all(|row| row.tiles.len() <= 2));
        for row in &rows {
            assert!(row_width(row) <= 280.01, "{row:?}");
        }
    }

    #[test]
    fn tall_images_are_bounded_and_small_originals_are_not_blurred() {
        let portrait = vec![image(600, 1800); 4];
        let rows = layout(&portrait, 780.0, 4);
        assert!(rows.iter().all(|row| row.height <= 320.0));
        assert!(rows.iter().all(|row| row_width(row) <= 780.01));

        let tiny = vec![image(64, 48); 3];
        let rows = layout(&tiny, 780.0, 3);
        for tile in rows.iter().flat_map(|row| &row.tiles) {
            assert!(tile.width <= 128.0);
            assert!(tile.height <= 96.0 + 0.01);
        }
    }

    #[test]
    fn a_lone_message_image_can_grow_beyond_the_group_row_height() {
        let images = vec![image(1600, 1000)];
        let rows = layout_for(&images, 780.0, 1, Density::Message);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].height > 320.0);
        assert!(rows[0].height <= 420.0);
    }

    #[test]
    fn activity_previews_are_a_compact_shelf() {
        let images = vec![image(1600, 1000); 3];
        let rows = layout_for(&images, 780.0, 3, Density::Compact);
        assert_eq!(rows.len(), 1);
        assert!(rows[0].height <= 128.0);
        assert!(rows[0].tiles.len() <= 3);
        assert_eq!(visible_count(8, false, Density::Compact), 3);
        assert_eq!(visible_count(8, true, Density::Compact), 8);
    }

    #[test]
    fn unknown_dimensions_get_a_stable_placeholder_ratio() {
        let images = vec![image(0, 0), image(0, 0)];
        let rows = layout(&images, 600.0, 2);
        assert_eq!(rows.len(), 1);
        let first = rows[0].tiles[0].width / rows[0].tiles[0].height;
        assert!((first - FALLBACK_ASPECT).abs() < 0.01);
    }

    #[test]
    fn viewer_navigation_stops_at_the_ends_without_wrapping() {
        assert_eq!(step_index(2, -1, 6), Some(1));
        assert_eq!(step_index(0, -1, 6), Some(0));
        assert_eq!(step_index(5, 1, 6), Some(5));
        assert_eq!(step_index(4, 100, 6), Some(5));
        assert_eq!(step_index(0, -100, 6), Some(0));
        assert_eq!(clamp_index(usize::MAX, 6), Some(5));
        assert_eq!(clamp_index(0, 0), None);
        assert_eq!(step_index(0, 1, 0), None);
    }

    #[test]
    fn order_and_visible_limit_are_preserved() {
        let images: Vec<_> = (0..8).map(|i| image(1000 + i, 700)).collect();
        let rows = layout(&images, 780.0, COLLAPSED_COUNT);
        let indices: Vec<_> = rows
            .iter()
            .flat_map(|row| &row.tiles)
            .map(|tile| tile.index)
            .collect();
        assert_eq!(indices, (0..COLLAPSED_COUNT).collect::<Vec<_>>());
    }
}
