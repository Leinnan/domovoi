//! The status bar icon: Domovoi's keeper's lantern with a hearth flame inside
//! (optically tuned for 16–22pt from the geometry in `tools/icons.py`), with a
//! bottom-right badge for the state, drawn at start (no image assets). The
//! lantern stays centred in all states, and badges carve a transparent knockout
//! halo so they remain crisp over the plinth corner. The glyph is black or
//! white to match the bar, with a green dot when a device is connected and a
//! red exclamation badge on an error. macOS gets a template image (which the
//! system tints) while there is no mark to colour.

use super::model::IconKind;
use tiny_skia::{
    BlendMode, Color, FillRule, LineCap, Paint, PathBuilder, Pixmap, Stroke, Transform,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Style {
    /// Black with alpha only (macOS template image).
    Template,
    /// For a light bar: black glyph.
    OnLight,
    /// For a dark bar: white glyph.
    OnDark,
}

enum Op {
    Line((f32, f32)),
    Cubic((f32, f32), (f32, f32), (f32, f32)),
}

/// RGBA pixels of a `size`×`size` icon.
pub fn render(kind: IconKind, style: Style, size: u32) -> Vec<u8> {
    let mut pixmap = Pixmap::new(size, size).expect("a non-empty icon");
    // Drawn on a 44-unit grid (22×22pt @2x on macOS, scaled for 64px elsewhere).
    let scale = Transform::from_scale(size as f32 / 44.0, size as f32 / 44.0);
    let (r, g, b) = if style == Style::OnDark {
        (255, 255, 255)
    } else {
        (0, 0, 0)
    };
    // Off: the same glyph, faded.
    let glyph_alpha = if kind == IconKind::Off { 115 } else { 255 };
    let mut glyph = Paint::default();
    glyph.set_color_rgba8(r, g, b, glyph_alpha);
    glyph.anti_alias = true;

    // Optically tuned 16–22pt keeper's lantern derived from tools/icons.py:
    // wider silhouette, sturdier walls, enlarged bail ring and clearer flame
    // separation so it carries the same visual weight as neighbouring menu bar
    // glyphs. Mapped from the 1024 grid (midpoint 512, 478; height 728) to the
    // optical centre of the 44-unit grid (22.0, 21.6) at scale 0.0475.
    const S: f32 = 0.0475;
    let map = |(x, y): (f32, f32)| (22.0 + (x - 512.0) * S, 21.6 + (y - 478.0) * S);
    let trace = |builder: &mut PathBuilder, start: (f32, f32), ops: &[Op]| {
        let (x, y) = map(start);
        builder.move_to(x, y);
        for op in ops {
            match *op {
                Op::Line(p) => {
                    let (x, y) = map(p);
                    builder.line_to(x, y);
                }
                Op::Cubic(p1, p2, p3) => {
                    let ((x1, y1), (x2, y2), (x3, y3)) = (map(p1), map(p2), map(p3));
                    builder.cubic_to(x1, y1, x2, y2, x3, y3);
                }
            }
        }
        builder.close();
    };

    // 1. Top bail ring (filled even-odd separately so the ring/cap overlap never cancels out).
    let mut ring = PathBuilder::new();
    for radius in [68.0_f32, 30.0] {
        let (cx, cy) = map((512.0, 182.0));
        if let Some(oval) = tiny_skia::Rect::from_xywh(
            cx - radius * S,
            cy - radius * S,
            2.0 * radius * S,
            2.0 * radius * S,
        ) {
            ring.push_oval(oval);
        }
    }
    if let Some(path) = ring.finish() {
        pixmap.fill_path(&path, &glyph, FillRule::EvenOdd, scale, None);
    }

    // 2. Tapered lantern body with arched window cut out by the even-odd rule.
    let mut frame = PathBuilder::new();
    trace(
        &mut frame,
        (452.79, 252.29),
        &[
            Op::Cubic((485.49, 238.88), (538.51, 238.88), (571.21, 252.29)),
            Op::Line((801.80, 346.89)),
            Op::Cubic((814.06, 351.92), (814.62, 361.25), (803.06, 367.73)),
            Op::Line((786.22, 377.16)),
            Op::Cubic((779.47, 380.94), (773.36, 390.24), (772.57, 397.93)),
            Op::Line((737.43, 740.07)),
            Op::Cubic((736.64, 747.76), (741.44, 757.11), (748.16, 760.95)),
            Op::Line((760.64, 768.08)),
            Op::Cubic((770.23, 773.56), (778.00, 786.95), (778.00, 798.00)),
            Op::Line((778.00, 812.00)),
            Op::Cubic((778.00, 828.57), (764.57, 842.00), (748.00, 842.00)),
            Op::Line((276.00, 842.00)),
            Op::Cubic((259.43, 842.00), (246.00, 828.57), (246.00, 812.00)),
            Op::Line((246.00, 798.00)),
            Op::Cubic((246.00, 786.95), (253.77, 773.56), (263.36, 768.08)),
            Op::Line((275.84, 760.95)),
            Op::Cubic((282.56, 757.11), (287.36, 747.76), (286.57, 740.07)),
            Op::Line((251.43, 397.93)),
            Op::Cubic((250.64, 390.24), (244.53, 380.94), (237.78, 377.16)),
            Op::Line((220.94, 367.73)),
            Op::Cubic((209.38, 361.25), (209.94, 351.92), (222.20, 346.89)),
        ],
    );
    // Arched window cutout.
    trace(
        &mut frame,
        (512.0, 404.0),
        &[
            Op::Cubic((601.47, 404.0), (698.0, 476.53), (698.0, 566.0)),
            Op::Line((672.0, 716.0)),
            Op::Cubic((672.0, 730.36), (660.36, 742.0), (646.0, 742.0)),
            Op::Line((378.0, 742.0)),
            Op::Cubic((363.64, 742.0), (352.0, 730.36), (352.0, 716.0)),
            Op::Line((326.0, 566.0)),
            Op::Cubic((326.0, 476.53), (422.53, 404.0), (512.0, 404.0)),
        ],
    );
    if let Some(path) = frame.finish() {
        pixmap.fill_path(&path, &glyph, FillRule::EvenOdd, scale, None);
    }

    // 3. Solid hearth flame inside the lantern window.
    let mut flame = PathBuilder::new();
    trace(
        &mut flame,
        (512.0, 480.0),
        &[
            Op::Cubic((531.68, 526.0), (594.0, 572.0), (594.0, 624.9)),
            Op::Cubic((594.0, 698.5), (556.28, 710.0), (512.0, 710.0)),
            Op::Cubic((467.72, 710.0), (430.0, 698.5), (430.0, 624.9)),
            Op::Cubic((430.0, 572.0), (492.32, 526.0), (512.0, 480.0)),
        ],
    );
    if let Some(path) = flame.finish() {
        pixmap.fill_path(&path, &glyph, FillRule::Winding, scale, None);
    }

    let mut clear = Paint::default();
    clear.blend_mode = BlendMode::Clear;
    clear.anti_alias = true;

    let mut mark = Paint::default();
    mark.anti_alias = true;
    match kind {
        IconKind::Connected => {
            // Transparent knockout halo around the bottom-right status dot.
            if let Some(halo) = PathBuilder::from_circle(35.0, 35.0, 7.8) {
                pixmap.fill_path(&halo, &clear, FillRule::Winding, scale, None);
            }
            // A filled dot: green where colour is allowed.
            mark.set_color(if style == Style::Template {
                Color::BLACK
            } else {
                Color::from_rgba8(52, 199, 89, 255)
            });
            if let Some(dot) = PathBuilder::from_circle(35.0, 35.0, 5.5) {
                pixmap.fill_path(&dot, &mark, FillRule::Winding, scale, None);
            }
        }
        IconKind::Error => {
            // Transparent knockout halo around the bottom-right error badge.
            if let Some(halo) = PathBuilder::from_circle(35.0, 35.0, 9.4) {
                pixmap.fill_path(&halo, &clear, FillRule::Winding, scale, None);
            }
            // A circular badge: red with a crisp white exclamation mark where
            // colour is allowed, or black with a punched-out mark as a template.
            mark.set_color(if style == Style::Template {
                Color::BLACK
            } else {
                Color::from_rgba8(255, 69, 58, 255)
            });
            if let Some(badge) = PathBuilder::from_circle(35.0, 35.0, 7.2) {
                pixmap.fill_path(&badge, &mark, FillRule::Winding, scale, None);
            }
            let mut bang_paint = Paint::default();
            bang_paint.anti_alias = true;
            if style == Style::Template {
                bang_paint.blend_mode = BlendMode::Clear;
            } else {
                bang_paint.set_color(Color::WHITE);
            }
            let mut bang = PathBuilder::new();
            bang.move_to(35.0, 31.4);
            bang.line_to(35.0, 35.4);
            if let Some(path) = bang.finish() {
                pixmap.stroke_path(
                    &path,
                    &bang_paint,
                    &Stroke {
                        width: 2.4,
                        line_cap: LineCap::Round,
                        ..Default::default()
                    },
                    scale,
                    None,
                );
            }
            if let Some(dot) = PathBuilder::from_circle(35.0, 38.8, 1.35) {
                pixmap.fill_path(&dot, &bang_paint, FillRule::Winding, scale, None);
            }
        }
        IconKind::On | IconKind::Off => {}
    }
    // tiny-skia keeps premultiplied pixels; icons want straight alpha.
    pixmap
        .pixels()
        .iter()
        .flat_map(|p| {
            let c = p.demultiply();
            [c.red(), c.green(), c.blue(), c.alpha()]
        })
        .collect()
}

/// A QR code as a PNG: black modules on white, with a quiet zone.
pub fn qr_png(text: &str) -> Option<Vec<u8>> {
    const MODULE: u32 = 10;
    const QUIET: u32 = 4;
    let code = qrcode::QrCode::new(text.as_bytes()).ok()?;
    let width = code.width() as u32;
    let size = (width + 2 * QUIET) * MODULE;
    let mut pixmap = Pixmap::new(size, size)?;
    pixmap.fill(Color::WHITE);
    let mut black = Paint::default();
    black.set_color(Color::BLACK);
    black.anti_alias = false;
    for (i, colour) in code.to_colors().into_iter().enumerate() {
        if colour == qrcode::Color::Dark {
            let (x, y) = (i as u32 % width, i as u32 / width);
            let rect = tiny_skia::Rect::from_xywh(
                ((x + QUIET) * MODULE) as f32,
                ((y + QUIET) * MODULE) as f32,
                MODULE as f32,
                MODULE as f32,
            )?;
            pixmap.fill_rect(rect, &black, Transform::identity(), None);
        }
    }
    pixmap.encode_png().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opaque(pixels: &[u8]) -> usize {
        pixels.chunks(4).filter(|p| p[3] > 200).count()
    }

    #[test]
    fn each_state_draws_something_different() {
        let kinds = [
            IconKind::Off,
            IconKind::On,
            IconKind::Connected,
            IconKind::Error,
        ];
        let icons: Vec<Vec<u8>> = kinds
            .iter()
            .map(|k| render(*k, Style::Template, 44))
            .collect();
        assert!(icons.iter().all(|i| i.len() == 44 * 44 * 4));
        for a in 0..icons.len() {
            for b in a + 1..icons.len() {
                assert_ne!(
                    icons[a], icons[b],
                    "{:?} and {:?} look the same",
                    kinds[a], kinds[b]
                );
            }
        }
        // Off is the faded glyph: nothing fully opaque; On has solid strokes.
        assert_eq!(opaque(&icons[0]), 0);
        assert!(opaque(&icons[1]) > 150);
        assert!(opaque(&icons[2]) > opaque(&icons[1]), "the dot adds pixels");
        // A template image is black with alpha only.
        for icon in &icons {
            assert!(icon.chunks(4).all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0));
        }
    }

    #[test]
    fn lantern_is_centered_and_stable_across_states() {
        const SIZE: u32 = 44;
        let on = render(IconKind::On, Style::Template, SIZE);
        let connected = render(IconKind::Connected, Style::Template, SIZE);
        let error = render(IconKind::Error, Style::Template, SIZE);

        let alpha = |buf: &[u8], x: u32, y: u32| buf[((y * SIZE + x) * 4 + 3) as usize];

        let (mut min_x, mut max_x, mut min_y, mut max_y) = (SIZE, 0, SIZE, 0);
        for y in 0..SIZE {
            for x in 0..SIZE {
                if alpha(&on, x, y) > 200 {
                    min_x = min_x.min(x);
                    max_x = max_x.max(x);
                    min_y = min_y.min(y);
                    max_y = max_y.max(y);
                }
            }
        }
        let canvas_mid = (SIZE - 1) as f32 / 2.0;
        let cx = (min_x + max_x) as f32 / 2.0;
        let cy = (min_y + max_y) as f32 / 2.0;
        assert!(
            (cx - canvas_mid).abs() <= 0.5,
            "lantern horizontal centre {cx} drifted from {canvas_mid} (x={min_x}..={max_x})"
        );
        assert!(
            (cy - canvas_mid).abs() <= 1.0,
            "lantern vertical centre {cy} drifted from {canvas_mid} (y={min_y}..={max_y})"
        );
        assert!(
            min_y >= 3 && max_y <= SIZE - 4,
            "lantern needs breathing room (y={min_y}..={max_y})"
        );

        // Top half stays byte-for-byte identical when badges appear at bottom-right.
        let half = (SIZE * (SIZE / 2) * 4) as usize;
        assert_eq!(
            &on[..half],
            &connected[..half],
            "connected badge must not shift the lantern"
        );
        assert_eq!(
            &on[..half],
            &error[..half],
            "error badge must not shift the lantern"
        );

        // The knockout halo clears the plinth corner between the badge and lantern.
        assert!(
            alpha(&on, 28, 37) > 200,
            "expected solid plinth at (28, 37)"
        );
        assert!(
            alpha(&connected, 28, 37) < 30,
            "expected transparent halo cutout at (28, 37)"
        );
    }

    #[test]
    fn themes_and_sizes() {
        let dark = render(IconKind::Connected, Style::OnDark, 64);
        assert_eq!(dark.len(), 64 * 64 * 4);
        assert!(
            dark.chunks(4)
                .any(|p| p[3] > 200 && p[0] > 240 && p[1] > 240 && p[2] > 240),
            "a white glyph"
        );
        assert!(
            dark.chunks(4)
                .any(|p| p[3] > 200 && p[1] > 150 && p[0] < 120),
            "a green dot"
        );
        let light = render(IconKind::Error, Style::OnLight, 32);
        assert!(
            light
                .chunks(4)
                .any(|p| p[3] > 200 && p[0] > 200 && p[1] < 120),
            "a red mark"
        );
    }

    #[test]
    fn qr_codes_are_png_images() {
        let png = qr_png("domovoi://connect?ticket=endpointabc&code=ABCD-EFGH&name=Mac").unwrap();
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        let decoded = Pixmap::decode_png(&png).unwrap();
        assert!(decoded.width() == decoded.height() && decoded.width() >= 290);
        // The quiet zone is white, the finder pattern's corner black.
        assert_eq!(decoded.pixel(5, 5).unwrap().red(), 255);
        assert_eq!(decoded.pixel(45, 45).unwrap().red(), 0);
    }
}
