//! The status bar icon: Domovoi's fluffy cat head silhouette (from the
//! canonical 1024-grid geometry in `tools/icons.py`), drawn at start (no image
//! assets). The glyph is black or white to match the bar:
//! - `Off`: faded glyph with hollow eyes and nose.
//! - `On`: solid glyph with hollow eyes and nose.
//! - `Connected`: solid glyph whose two eyes glow green (no corner dot).
//! - `Error`: solid glyph with a red exclamation badge and transparent
//!   knockout halo at bottom-right.
//! macOS gets a template image (which the system tints) while there is no
//! colour to show (`Off`, `On`).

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

    // Canonical 1024-grid fluffy cat silhouette from tools/icons.py:
    // bounds x=138..886 (w=748, cx=512), y=148..846 (h=698, cy=497).
    // Scaled to 0.0485 on the 44-unit grid (~36.3 x 33.9 units, crisp margins).
    const S: f32 = 0.0485;
    let map = |(x, y): (f32, f32)| (22.0 + (x - 512.0) * S, 22.0 + (y - 497.0) * S);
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

    let left_eye_ops = [
        Op::Cubic((366.0, 476.0), (424.0, 482.0), (452.0, 520.0)),
        Op::Cubic((424.0, 556.0), (366.0, 558.0), (332.0, 512.0)),
    ];
    let right_eye_ops = [
        Op::Cubic((658.0, 476.0), (600.0, 482.0), (572.0, 520.0)),
        Op::Cubic((600.0, 556.0), (658.0, 558.0), (692.0, 512.0)),
    ];

    // 1. Fluffy cat head silhouette with eyes and nose punched out even-odd.
    let mut cat = PathBuilder::new();
    trace(
        &mut cat,
        (512.0, 246.0),
        &[
            Op::Cubic((456.0, 246.0), (404.0, 258.0), (362.0, 280.0)),
            Op::Line((250.0, 156.0)),
            Op::Cubic((234.0, 138.0), (208.0, 150.0), (212.0, 178.0)),
            Op::Line((234.0, 374.0)),
            Op::Cubic((194.0, 424.0), (174.0, 486.0), (174.0, 542.0)),
            Op::Cubic((150.0, 562.0), (134.0, 588.0), (138.0, 614.0)),
            Op::Cubic((162.0, 630.0), (186.0, 638.0), (212.0, 642.0)),
            Op::Cubic((188.0, 672.0), (182.0, 704.0), (198.0, 726.0)),
            Op::Cubic((226.0, 734.0), (256.0, 734.0), (286.0, 728.0)),
            Op::Cubic((334.0, 794.0), (418.0, 846.0), (512.0, 846.0)),
            Op::Cubic((606.0, 846.0), (690.0, 794.0), (738.0, 728.0)),
            Op::Cubic((768.0, 734.0), (798.0, 734.0), (826.0, 726.0)),
            Op::Cubic((842.0, 704.0), (836.0, 672.0), (812.0, 642.0)),
            Op::Cubic((838.0, 638.0), (862.0, 630.0), (886.0, 614.0)),
            Op::Cubic((890.0, 588.0), (874.0, 562.0), (850.0, 542.0)),
            Op::Cubic((850.0, 486.0), (830.0, 424.0), (790.0, 374.0)),
            Op::Line((812.0, 178.0)),
            Op::Cubic((816.0, 150.0), (790.0, 138.0), (774.0, 156.0)),
            Op::Line((662.0, 280.0)),
            Op::Cubic((620.0, 258.0), (568.0, 246.0), (512.0, 246.0)),
        ],
    );
    trace(&mut cat, (332.0, 512.0), &left_eye_ops);
    trace(&mut cat, (692.0, 512.0), &right_eye_ops);
    trace(
        &mut cat,
        (476.0, 626.0),
        &[
            Op::Cubic((496.0, 616.0), (528.0, 616.0), (548.0, 626.0)),
            Op::Cubic((542.0, 648.0), (526.0, 668.0), (512.0, 674.0)),
            Op::Cubic((498.0, 668.0), (482.0, 648.0), (476.0, 626.0)),
        ],
    );
    if let Some(path) = cat.finish() {
        pixmap.fill_path(&path, &glyph, FillRule::EvenOdd, scale, None);
    }

    let mut clear = Paint::default();
    clear.blend_mode = BlendMode::Clear;
    clear.anti_alias = true;

    let mut mark = Paint::default();
    mark.anti_alias = true;
    match kind {
        IconKind::Connected => {
            // Light up both almond eyes green where colour is allowed (solid
            // black in template mode) instead of adding a bottom-right dot.
            mark.set_color(if style == Style::Template {
                Color::BLACK
            } else {
                Color::from_rgba8(52, 199, 89, 255)
            });
            let mut eyes = PathBuilder::new();
            trace(&mut eyes, (332.0, 512.0), &left_eye_ops);
            trace(&mut eyes, (692.0, 512.0), &right_eye_ops);
            if let Some(path) = eyes.finish() {
                pixmap.fill_path(&path, &mark, FillRule::Winding, scale, None);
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
    fn cat_is_centered_and_stable_across_states() {
        const SIZE: u32 = 44;
        let on = render(IconKind::On, Style::Template, SIZE);
        let connected = render(IconKind::Connected, Style::Template, SIZE);
        let error = render(IconKind::Error, Style::Template, SIZE);

        let pixel = |buf: &[u8], x: u32, y: u32| {
            let i = ((y * SIZE + x) * 4) as usize;
            (buf[i], buf[i + 1], buf[i + 2], buf[i + 3])
        };
        let alpha = |buf: &[u8], x: u32, y: u32| pixel(buf, x, y).3;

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
            "cat horizontal centre {cx} drifted from {canvas_mid} (x={min_x}..={max_x})"
        );
        assert!(
            (cy - canvas_mid).abs() <= 1.0,
            "cat vertical centre {cy} drifted from {canvas_mid} (y={min_y}..={max_y})"
        );
        assert!(
            min_y >= 3 && max_y <= SIZE - 4,
            "cat needs breathing room (y={min_y}..={max_y})"
        );

        // Top rows (ears & forehead, above the eyes at y=21) stay identical across states.
        let top_rows = (SIZE * 20 * 4) as usize;
        assert_eq!(
            &on[..top_rows],
            &connected[..top_rows],
            "connected eyes must not shift the cat"
        );
        assert_eq!(
            &on[..top_rows],
            &error[..top_rows],
            "error badge must not shift the cat"
        );

        // Connected has no bottom-right corner dot (corner stays identical to On).
        assert_eq!(
            pixel(&on, 35, 35),
            pixel(&connected, 35, 35),
            "connected state should not draw a bottom-right dot"
        );

        // Eyes are transparent in On and lit green in Connected (OnDark / OnLight).
        let on_dark = render(IconKind::On, Style::OnDark, SIZE);
        let conn_dark = render(IconKind::Connected, Style::OnDark, SIZE);
        let left_eye = pixel(&on_dark, 16, 22);
        let right_eye = pixel(&on_dark, 27, 22);
        assert!(
            left_eye.3 < 30,
            "expected hollow left eye in On, got {left_eye:?}"
        );
        assert!(
            right_eye.3 < 30,
            "expected hollow right eye in On, got {right_eye:?}"
        );

        let left_eye_c = pixel(&conn_dark, 16, 22);
        let right_eye_c = pixel(&conn_dark, 27, 22);
        assert!(
            left_eye_c.3 > 200 && left_eye_c.1 > 150 && left_eye_c.0 < 120,
            "expected green left eye in Connected, got {left_eye_c:?}"
        );
        assert!(
            right_eye_c.3 > 200 && right_eye_c.1 > 150 && right_eye_c.0 < 120,
            "expected green right eye in Connected, got {right_eye_c:?}"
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
