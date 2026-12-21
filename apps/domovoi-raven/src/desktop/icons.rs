//! Small monochrome icon set shared by the desktop chrome.
//!
//! Each Lucide SVG is rendered once to a white mask texture; widgets tint it
//! with `Rimage_set_tint_text`, so icons follow the active theme and disabled state.

use std::cell::RefCell;
use std::collections::HashMap;

use raven::*;

pub const LOADER_FRAMES: usize = 6;

thread_local! {
    static TEXTURES: RefCell<HashMap<&'static str, Rid>> = RefCell::new(HashMap::new());
    static LOADER_TEXTURES: RefCell<Vec<Rid>> = const { RefCell::new(Vec::new()) };
}

pub fn loader_frame(frame: usize) -> Rid {
    LOADER_TEXTURES.with(|cache| {
        let mut frames = cache.borrow_mut();
        if frames.is_empty() {
            let source = svg("loader")
                .replace("currentColor", "#ffffff")
                .replace("#000000", "#ffffff")
                .replace("#fff", "#ffffff");
            let step = 45.0 / LOADER_FRAMES as f32;
            for i in 0..LOADER_FRAMES {
                let angle = i as f32 * step;
                let rotated = if i == 0 {
                    source.clone()
                } else if let (Some(open_end), Some(close_start)) =
                    (source.find('>'), source.rfind("</svg>"))
                {
                    format!(
                        "{}<g transform=\"rotate({angle} 12 12)\">{}</g></svg>",
                        &source[..=open_end],
                        &source[open_end + 1..close_start]
                    )
                } else {
                    source.clone()
                };
                let texture = unsafe {
                    Rtexture_create_from_svg(rotated.as_ptr().cast(), rotated.len(), 2.0)
                };
                frames.push(texture);
            }
        }
        frames[frame % frames.len()]
    })
}

pub fn texture(name: &'static str) -> Rid {
    TEXTURES.with(|cache| {
        if let Some(&texture) = cache.borrow().get(name) {
            return texture;
        }
        let source = svg(name);
        let mask = source
            .replace("currentColor", "#ffffff")
            .replace("#000000", "#ffffff")
            .replace("#fff", "#ffffff");
        let texture = unsafe { Rtexture_create_from_svg(mask.as_ptr().cast(), mask.len(), 2.0) };
        cache.borrow_mut().insert(name, texture);
        texture
    })
}

fn svg(name: &str) -> &'static str {
    macro_rules! icon {
        ($file:literal) => {
            include_str!(concat!("../../assets/icons/", $file, ".svg"))
        };
    }
    match name {
        "arrow-left" => icon!("arrow-left"),
        "arrow-up" => icon!("arrow-up"),
        "arrow-right" => icon!("arrow-right"),
        "arrow-down" => icon!("arrow-down"),
        "archive" => icon!("archive"),
        "bar-chart" => icon!("bar-chart-2"),
        "bell-off" => icon!("bell-off"),
        "bot" => icon!("bot"),
        "check" => icon!("check"),
        "chevron-down" => icon!("chevron-down"),
        "chevron-right" => icon!("chevron-right"),
        "chevron-up" => icon!("chevron-up"),
        "circle-alert" => icon!("circle-alert"),
        "circle-check" => icon!("circle-check"),
        "circle-dot" => icon!("circle-dot"),
        "clipboard-list" => icon!("clipboard-list"),
        "clock" => icon!("clock"),
        "code" => icon!("code"),
        "copy" => icon!("copy"),
        "cpu" => icon!("cpu"),
        "diff" => icon!("diff"),
        "ellipsis" => icon!("ellipsis"),
        "eye" => icon!("eye"),
        "eye-off" => icon!("eye-off"),
        "file-text" => icon!("file-text"),
        "folder" => icon!("folder"),
        "git-branch" => icon!("git-branch"),
        "git-pull-request" => icon!("git-pull-request"),
        "globe" => icon!("globe"),
        "hash" => icon!("hash"),
        "image" => icon!("image"),
        "inbox" => icon!("inbox"),
        "info" => icon!("info"),
        "layers" => icon!("layers"),
        "list-todo" => icon!("list-todo"),
        "loader" => icon!("loader"),
        "message-square" => icon!("message-square"),
        "panel-left" => icon!("panel-left"),
        "paperclip" => icon!("paperclip"),
        "pencil" => icon!("pencil"),
        "pin" => icon!("pin"),
        "plus" => icon!("plus"),
        "rotate-ccw" => icon!("rotate-ccw"),
        "search" => icon!("search"),
        "send" => icon!("send"),
        "server" => icon!("server"),
        "settings" => icon!("settings"),
        "shield" => icon!("shield"),
        "sparkles" => icon!("sparkles"),
        "square" => icon!("square"),
        "square-pen" => icon!("square-pen"),
        "star" => icon!("star"),
        "star-filled" => icon!("star-filled"),
        "terminal" => icon!("terminal"),
        "triangle-alert" => icon!("triangle-alert"),
        "undo" => icon!("undo-2"),
        "wrench" => icon!("wrench"),
        "x" => icon!("x"),
        "bell" => icon!("bell"),
        "book-open" => icon!("book-open"),
        "calendar-clock" => icon!("calendar-clock"),
        "circle-x" => icon!("circle-x"),
        "command" => icon!("command"),
        "database" => icon!("database"),
        "download" => icon!("download"),
        "external-link" => icon!("external-link"),
        "file" => icon!("file"),
        "flame" => icon!("flame"),
        "folder-open" => icon!("folder-open"),
        "git-commit" => icon!("git-commit"),
        "git-merge" => icon!("git-merge"),
        "key" => icon!("key"),
        "keyboard" => icon!("keyboard"),
        "link" => icon!("link"),
        "list-tree" => icon!("list-tree"),
        "play" => icon!("play"),
        "refresh-cw" => icon!("refresh-cw"),
        "tag" => icon!("tag"),
        "trash-2" => icon!("trash-2"),
        "upload" => icon!("upload"),
        "zap" => icon!("zap"),
        _ => icon!("file-text"),
    }
}
