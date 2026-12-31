//! A companion's picture, drawn once per look: the face the other clients
//! draw (`CompanionPainter.swift`), resting.

use std::cell::RefCell;
use std::collections::HashMap;
use std::fmt::Write as _;

use domovoi_core::companion::CompanionLook;
use domovoi_desktop_host::palette::project_rgb;
use raven::*;

const INK: [f32; 3] = [0.06, 0.08, 0.15];
const WHITE: [f32; 3] = [1.0; 3];
const BLACK: [f32; 3] = [0.0; 3];
const ASLEEP: [f32; 3] = [0.52, 0.53, 0.55];

fn mix(a: [f32; 3], b: [f32; 3], by: f32) -> [f32; 3] {
    [0, 1, 2].map(|n| a[n] + (b[n] - a[n]) * by)
}

fn hex(color: [f32; 3]) -> String {
    let [r, g, b] = color.map(|part| (part.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02x}{g:02x}{b:02x}")
}

fn palette(key: &str, dark: bool) -> [f32; 3] {
    let rgb = project_rgb(key, dark);
    [16, 8, 0].map(|shift| ((rgb >> shift) & 255) as f32 / 255.0)
}

/// The picture, 100 units wide. A paused one is gray with its eyes closed.
fn svg(look: &CompanionLook, paused: bool, dark: bool) -> String {
    let body = if paused {
        ASLEEP
    } else {
        palette(&look.body, dark)
    };
    let tint = hex(mix(body, BLACK, 0.18));
    let mut out = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 100 100\" width=\"100\" height=\"100\">\
         <defs><radialGradient id=\"body\" gradientUnits=\"userSpaceOnUse\" cx=\"-16\" cy=\"-24\" r=\"68\">\
         <stop offset=\"0\" stop-color=\"{}\"/><stop offset=\"0.71\" stop-color=\"{}\"/>\
         <stop offset=\"1\" stop-color=\"{}\"/></radialGradient></defs>\
         <g transform=\"translate(50 55)\" stroke-linecap=\"round\" stroke-linejoin=\"round\" opacity=\"{}\">",
        hex(mix(body, WHITE, if dark { 0.36 } else { 0.5 })),
        hex(body),
        hex(mix(body, BLACK, 0.27)),
        if paused { 0.66 } else { 1.0 },
    );
    let mut draw = |shape: std::fmt::Arguments<'_>| {
        let _ = out.write_fmt(shape);
    };
    for side in [-1.0_f32, 1.0] {
        match look.ears.as_str() {
            "round" => {
                let light = hex(mix(body, WHITE, 0.39));
                let x = side * 28.0;
                draw(format_args!(
                    "<circle cx=\"{x}\" cy=\"-24\" r=\"11.5\" fill=\"{tint}\"/>\
                     <circle cx=\"{x}\" cy=\"-24\" r=\"7\" fill=\"{light}\"/>"
                ));
            }
            "pointy" => draw(format_args!(
                "<path d=\"M{} -27Q{} -48 {} -40Q{} -29 {} -17Z\" fill=\"{tint}\"/>",
                side * 14.0,
                side * 29.0,
                side * 34.0,
                side * 39.0,
                side * 36.0,
            )),
            _ => {}
        }
    }
    if look.antenna {
        let light = hex(mix(body, WHITE, 0.43));
        draw(format_args!(
            "<path d=\"M0 -32Q3 -38 -3 -43\" fill=\"none\" stroke=\"{tint}\" stroke-width=\"3.8\"/>\
             <circle cx=\"-3\" cy=\"-43\" r=\"5.5\" fill=\"{tint}\"/>\
             <circle cx=\"-3\" cy=\"-43.6\" r=\"4\" fill=\"{light}\"/>"
        ));
    }
    draw(format_args!(
        "<circle r=\"38.5\" fill=\"url(#body)\"/>\
         <circle r=\"38.5\" fill=\"none\" stroke=\"#ffffff\" stroke-opacity=\"0.33\" stroke-width=\"1.5\"/>\
         <path d=\"M-27 -17Q-19 -30 -7 -32\" fill=\"none\" stroke=\"#ffffff\" stroke-opacity=\"0.33\" stroke-width=\"2.5\"/>"
    ));
    let (width, height) = match look.eye_shape.as_str() {
        "oval" => (17.0_f32, 23.0_f32),
        "pill" => (13.0, 24.0),
        "sleepy" => (22.0, 12.0),
        _ => (20.0, 20.0),
    };
    let ink = hex(INK);
    let pupil = if look.pupil == "ink" {
        ink.clone()
    } else {
        hex(palette(&look.pupil, dark))
    };
    let pupil_scale = match look.pupil_size.as_str() {
        "small" => 0.46,
        "large" => 0.79,
        _ => 0.62,
    };
    for x in [-14.0_f32, 14.0] {
        if paused {
            draw(format_args!(
                "<path d=\"M{} 1H{}\" stroke=\"{ink}\" stroke-width=\"3.2\"/>",
                x - 7.0,
                x + 7.0
            ));
            continue;
        }
        let across = width.min(height) * pupil_scale;
        draw(format_args!(
            "<rect x=\"{}\" y=\"{}\" width=\"{width}\" height=\"{height}\" rx=\"{}\" fill=\"#ffffff\"/>\
             <circle cx=\"{x}\" cy=\"1\" r=\"{}\" fill=\"{pupil}\"/>\
             <circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"#ffffff\"/>",
            x - width / 2.0,
            1.0 - height / 2.0,
            width.min(height) / 2.0,
            across / 2.0,
            x - across * 0.17,
            1.0 - across * 0.19,
            across * 0.14,
        ));
        if look.eyebrows {
            let level = 1.0 - height / 2.0 - 5.0;
            draw(format_args!(
                "<path d=\"M{} {level}Q{x} {} {} {level}\" fill=\"none\" stroke=\"{ink}\" stroke-opacity=\"0.72\" stroke-width=\"2\"/>",
                x - 4.0,
                level - 2.8,
                x + 4.0,
            ));
        }
    }
    out.push_str("</g></svg>");
    out
}

/// The picture's texture, kept for as long as the app runs: there are as many
/// as there are bots.
pub fn picture(look: &CompanionLook, paused: bool, dark: bool) -> Rid {
    thread_local! {
        static DRAWN: RefCell<HashMap<String, Rid>> = RefCell::default();
    }
    let drawing = svg(look, paused, dark);
    DRAWN.with(|drawn| {
        *drawn
            .borrow_mut()
            .entry(drawing)
            .or_insert_with_key(|svg| unsafe {
                Rtexture_create_from_svg(svg.as_ptr().cast(), svg.len(), 2.0)
            })
    })
}
