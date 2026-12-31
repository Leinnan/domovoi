//! What an update costs Raven's UI thread, by the length of the open thread:
//! `domovoi-raven --ui-perf` (feature `ui-perf`). No host and no account; the
//! window is real, so layout and paint are too. Prints `PERF name value unit`
//! lines, as `tools/perf.py` reads them.

use std::sync::Arc;
use std::time::Instant;

use domovoi_core::view::*;
use domovoi_raven::Changes;
use raven::*;

use super::{Raven, set_look, theme::ThemeConfig, ui::Ui};
use domovoi_desktop_host::prefs::ThemeLook;

const THREADS: usize = 300;
const FLUSHES: usize = 200;

fn paragraph(text: &str) -> MarkdownBlock {
    MarkdownBlock {
        kind: "paragraph".into(),
        text: text.into(),
        runs: vec![MarkdownRun {
            text: text.into(),
            ..Default::default()
        }],
        ..Default::default()
    }
}

fn answer(id: &str, streaming: bool) -> ItemView {
    ItemView {
        id: id.into(),
        kind: "assistant".into(),
        streaming,
        blocks: Arc::new(vec![
            MarkdownBlock {
                kind: "heading".into(),
                text: "What changed".into(),
                level: 2,
                ..Default::default()
            },
            paragraph(&"The build passes and the tests cover the new path. ".repeat(6)),
            MarkdownBlock {
                kind: "code".into(),
                language: "rust".into(),
                text: "fn main() {\n    println!(\"hi\");\n}".into(),
                fence_closed: true,
                ..Default::default()
            },
            paragraph("Say so if you want the older behavior back."),
        ]),
        ..Default::default()
    }
}

/// A turn of four rows: a question, a command, an edit, an answer.
fn row(n: usize) -> Arc<ItemView> {
    let id = format!("row-{n}");
    Arc::new(match n % 4 {
        0 => ItemView {
            id,
            kind: "user".into(),
            text: "What should we do about the failing test?".into(),
            ..Default::default()
        },
        1 => ItemView {
            id,
            kind: "tool".into(),
            icon: "command".into(),
            verb: "Ran".into(),
            title: "cargo test --workspace".into(),
            status: "completed".into(),
            output: Some("ok\n".repeat(40).into()),
            collapsed: true,
            ..Default::default()
        },
        2 => ItemView {
            id,
            kind: "tool".into(),
            icon: "read".into(),
            verb: "Read".into(),
            title: "src/lib.rs".into(),
            status: "completed".into(),
            collapsed: true,
            ..Default::default()
        },
        _ => answer(&id, false),
    })
}

fn page(id: &str, rows: usize) -> ThreadPageView {
    let mut items: Vec<_> = (0..rows.saturating_sub(1)).map(row).collect();
    items.push(Arc::new(answer("live", true)));
    ThreadPageView {
        id: id.into(),
        title: "A long conversation".into(),
        project_id: "project-0".into(),
        project_title: "Project".into(),
        items,
        working: true,
        ..Default::default()
    }
}

fn view(rows: usize) -> ViewModel {
    let threads = |project: usize| {
        (0..THREADS / 10)
            .map(|n| ThreadRowView {
                id: format!("thread-{project}-{n}"),
                project_id: format!("project-{project}"),
                title: format!("Conversation {n} of project {project}"),
                status: "idle".into(),
                age: "2h".into(),
                ..Default::default()
            })
            .collect()
    };
    ViewModel {
        route: "thread".into(),
        connection: ConnectionView {
            state: "connected".into(),
            active_environment_id: "environment".into(),
            ..Default::default()
        },
        sidebar: SidebarView {
            grouping: "project".into(),
            selected_thread_id: Some("thread-0-0".into()),
            projects: (0..10)
                .map(|project| SidebarProjectView {
                    id: format!("project-{project}"),
                    title: format!("Project {project}"),
                    expanded: true,
                    threads: threads(project),
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        },
        thread: Some(page("thread-0-0", rows)),
        ..Default::default()
    }
}

/// One update and the frame after it. Milliseconds on the UI thread: the
/// update itself, then the frame's layout and paint (not the wait for the
/// display).
fn frame(ui: &mut Ui, view: &ViewModel, changes: &Changes) -> [f64; 3] {
    let started = Instant::now();
    ui.update(view, changes, false, true);
    let update = started.elapsed().as_secs_f64() * 1e3;
    unsafe { Rdraw_frame() };
    let stats = stats(ui);
    [update, stats.layout_ms, stats.paint_ms]
}

fn stats(ui: &Ui) -> RFrameStats {
    let mut stats: RFrameStats = unsafe { std::mem::zeroed() };
    unsafe { Rwindow_get_frame_stats(ui.window, &mut stats) };
    stats
}

fn report(name: &str, frames: Vec<[f64; 3]>) {
    for (part, at) in [("update", 0), ("layout", 1), ("paint", 2)] {
        let mut times: Vec<f64> = frames.iter().map(|frame| frame[at]).collect();
        times.sort_by(f64::total_cmp);
        println!("PERF raven.{name}.{part} {:.4} ms", times[times.len() / 2]);
    }
    let mut times: Vec<f64> = frames.iter().map(|frame| frame.iter().sum()).collect();
    times.sort_by(f64::total_cmp);
    let at = |share: f64| times[((times.len() - 1) as f64 * share) as usize];
    println!("PERF raven.{name}.median {:.4} ms", at(0.5));
    println!("PERF raven.{name}.p95 {:.4} ms", at(0.95));
}

fn live_row(view: &mut ViewModel) -> Result<&mut ItemView, &'static str> {
    let page = view.thread.as_mut().ok_or("no thread")?;
    let live = page.items.iter_mut().rev().find(|item| item.id == "live");
    Ok(Arc::make_mut(live.ok_or("no live row")?))
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    if unsafe { Rinit(R_BACKEND_METAL) } == 0 {
        return Err("Metal initialization failed".into());
    }
    let _raven = Raven;
    unsafe { Rset_animations_enabled(0) };
    let mut ui = Ui::new(Default::default())?;
    ui.notice("", false);
    set_look(ThemeConfig {
        look: ThemeLook::Macos,
        dark: true,
        glass_enabled: false,
    });
    unsafe { Rwindow_set_size(ui.window, 1280, 800) };
    let all = || Changes {
        connection: true,
        sidebar: true,
        composer: true,
        thread_header: true,
        thread_order: true,
        ..Default::default()
    };
    let opened = || Changes {
        thread_header: true,
        thread_order: true,
        ..Default::default()
    };
    frame(&mut ui, &view(4), &all());
    frame(&mut ui, &view(4), &Changes::default());
    for rows in [100, 500, 2000] {
        let mut long = view(rows);
        let mut short = view(4);
        if let Some(page) = &mut short.thread {
            page.id = "thread-0-1".into();
        }
        let (mut opens, mut leaves) = (vec![], vec![]);
        for _ in 0..5 {
            opens.push(frame(&mut ui, &long, &opened()));
            leaves.push(frame(&mut ui, &short, &opened()));
        }
        report(&format!("open.{rows}"), opens);
        report(&format!("leave.{rows}"), leaves);
        frame(&mut ui, &long, &opened());
        frame(&mut ui, &long, &Changes::default());
        println!(
            "PERF raven.widgets.{rows} {} count",
            stats(&ui).widget_count
        );

        let mut times = vec![];
        for n in 0..FLUSHES {
            let live = live_row(&mut long)?;
            let blocks = Arc::make_mut(&mut live.blocks);
            if n % 40 == 0 {
                blocks.push(paragraph(""));
            }
            if let Some(run) = blocks.last_mut().and_then(|block| block.runs.last_mut()) {
                run.text.push_str("more words ");
            }
            let changes = Changes {
                rows: ["live".to_owned()].into(),
                ..Default::default()
            };
            times.push(frame(&mut ui, &long, &changes));
        }
        report(&format!("token.{rows}"), times);

        let mut times = vec![];
        for n in 0..20 {
            if let Some(page) = &mut long.thread {
                let mut step = (*row(1)).clone();
                step.id = format!("step-{n}");
                let at = page.items.len() - 1;
                page.items.insert(at, Arc::new(step));
            }
            let changes = Changes {
                thread_order: true,
                rows: [format!("step-{n}")].into(),
                ..Default::default()
            };
            times.push(frame(&mut ui, &long, &changes));
        }
        report(&format!("step.{rows}"), times);

        let mut times = vec![];
        for n in 0..40 {
            if let Some(thread) = long
                .sidebar
                .projects
                .get_mut(3)
                .and_then(|project| project.threads.get_mut(4))
            {
                thread.status = if n % 2 == 0 { "working" } else { "idle" }.into();
            }
            let changes = Changes {
                sidebar: true,
                ..Default::default()
            };
            times.push(frame(&mut ui, &long, &changes));
        }
        report(&format!("other_thread.{rows}"), times);
    }
    Ok(())
}
