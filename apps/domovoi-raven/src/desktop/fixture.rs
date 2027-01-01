use std::path::Path;

use domovoi_core::{Event, client::DiffChangeKind, view::*};
use domovoi_raven::Changes;
use raven::*;

use super::{
    Raven, set_look,
    theme::ThemeConfig,
    ui::{Action, Ui},
};
use domovoi_desktop_host::prefs::ThemeLook;

fn set_fixture_look(ui: &mut Ui, dark: bool) {
    let config = ThemeConfig {
        look: ThemeLook::Macos,
        dark,
        glass_enabled: false,
    };
    set_look(config);
    ui.set_glass(config.glass_active());
}

/// Renders every built-in Raven look (8 looks × dark/light = 16 PNGs) plus
/// the Appearance settings tab in Raven Glass mode for visual inspection.
pub fn run_theme_audit(output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(output)?;
    if unsafe { Rinit(R_BACKEND_METAL) } == 0 {
        return Err("Metal initialization failed".into());
    }
    let _raven = Raven;
    unsafe { Rset_animations_enabled(0) };
    let mut ui = Ui::new(Default::default())?;
    ui.notice("", false);
    let view = fixture();
    let changes = Changes {
        connection: true,
        sidebar: true,
        composer: true,
        thread_header: true,
        thread_order: true,
        ..Default::default()
    };
    unsafe { Rwindow_set_size(ui.window, 1180, 760) };
    for look in ThemeLook::ALL {
        for dark in [true, false] {
            let config = ThemeConfig {
                look,
                dark,
                glass_enabled: true,
            };
            set_look(config);
            ui.set_glass(config.glass_active());
            ui.update(&view, &changes, false, dark);
            for _ in 0..3 {
                unsafe { Rdraw_frame() };
            }
            let mode = if dark { "dark" } else { "light" };
            let file = format!("{}-{mode}.png", look.name().replace('_', "-"));
            save(&output.join(file), ui.window)?;
        }
    }
    // Render Settings -> Appearance in Raven Glass Dark.
    let mut prefs = domovoi_desktop_host::prefs::Prefs::default();
    prefs.theme_look = ThemeLook::RavenGlass;
    let config = ThemeConfig {
        look: ThemeLook::RavenGlass,
        dark: true,
        glass_enabled: true,
    };
    set_look(config);
    ui.set_glass(true);
    ui.workspace
        .select(super::workspace::Pane::Settings, &view, true);
    ui.workspace.set_settings_tab(5, &view, true);
    ui.workspace.update_appearance(&prefs, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("settings-appearance-glass.png"), ui.window)?;
    Ok(())
}

/// Runs on the main thread and uses an in-memory view with no host or account.
pub fn run(output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(output)?;
    if unsafe { Rinit(R_BACKEND_METAL) } == 0 {
        return Err("Metal initialization failed".into());
    }
    let _raven = Raven;
    unsafe { Rset_animations_enabled(0) };
    let mut ui = Ui::new(Default::default())?;
    ui.set_glass(true);
    ui.notice("", false);
    let mut view = fixture();
    let changes = Changes {
        connection: true,
        sidebar: true,
        composer: true,
        thread_header: true,
        thread_order: true,
        ..Default::default()
    };
    for (name, width, height, dark) in [
        ("wide-light", 1280, 800, false),
        ("wide-dark", 1280, 800, true),
        ("compact-breakpoint", 790, 650, false),
        ("minimum-light", 760, 550, false),
        ("minimum-dark", 760, 550, true),
    ] {
        set_fixture_look(&mut ui, dark);
        unsafe { Rwindow_set_size(ui.window, width, height) };
        ui.update(&view, &changes, false, dark);
        unsafe { Rdraw_frame() };
        for _ in 0..3 {
            ui.update(&view, &Changes::default(), false, dark);
            unsafe { Rdraw_frame() };
        }
        let scroll = unsafe { Rwidget_find(ui.window, c"transcript-scroll".as_ptr()) };
        let content = unsafe { Rwidget_find(ui.window, c"transcript-content".as_ptr()) };
        if name.starts_with("minimum") {
            let scroll_height = super::widgets::rect(scroll).1;
            let content_height = super::widgets::rect(content).1;
            let offset = super::widgets::offset(scroll);
            if content_height <= scroll_height
                || (content_height - scroll_height - offset).abs() > 2.0
            {
                return Err("The narrow transcript did not follow its latest reply".into());
            }
        }
        verify_column(ui.window)?;
        save(&output.join(format!("{name}.png")), ui.window)?;
    }

    let root = unsafe { Rwindow_get_content(ui.window) };
    let search = unsafe { Rwidget_find(root, c"sidebar-search".as_ptr()) };
    let row = unsafe { Rwidget_find(root, c"fixture-thread".as_ptr()) };
    if search == R_INVALID_ID || row == R_INVALID_ID {
        return Err("Fixture navigation widgets were not created".into());
    }
    unsafe { Rwidget_focus(row) };
    view.sidebar.projects[0].threads[0].status_label = "Working 2m".into();
    ui.update(
        &view,
        &Changes {
            sidebar: true,
            ..Default::default()
        },
        false,
        true,
    );
    if unsafe { Rwindow_get_focused_widget(ui.window) } != row {
        return Err("A background sidebar update changed row focus".into());
    }
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
        Rdraw_frame();
    }
    if !ui.actions().iter().any(|action| matches!(action, Action::Core(event) if matches!(&**event, Event::SelectThread { thread_id } if thread_id == "fixture-thread"))) {
        return Err("Keyboard activation targeted the wrong conversation".into());
    }
    verify_sidebar_search(&mut ui, &mut view, search, output)?;
    verify_grouping_menu(&mut ui, &view.sidebar)?;
    verify_quote(&ui)?;
    verify_icon_editor(&mut ui, &view, output)?;
    verify_settings_projects(&mut ui, &view, output)?;
    verify_model_services(&mut ui, &view, output)?;
    verify_models_pane(&mut ui, &view, output)?;
    verify_tools(&mut ui, &view, output)?;
    verify_git_diffs(&mut ui, &view, output)?;
    verify_panes_redraw(&mut ui, &view)?;
    verify_git_work(&mut ui, &view, output)?;
    verify_files(&mut ui, &view, output)?;
    verify_pull_requests(&mut ui, &view, output)?;
    verify_palette(&mut ui, &view, output)?;
    verify_sidebar_marks(&mut ui, &view, output)?;
    verify_server_menu(&mut ui, &view)?;
    verify_transcript_extras(&mut ui, &view, output)?;
    verify_artifact_file(&mut ui, &view)?;
    verify_usage(&mut ui, &view, output)?;
    verify_issues(&mut ui, &view, output)?;
    verify_scheduled(&mut ui, &view, output)?;
    verify_bots(&mut ui, &view, output)?;
    verify_server_settings(&mut ui, &view, output)?;
    verify_prompt_suggestion(&mut ui, output)?;
    verify_transcript(&mut ui, &mut view, output)?;
    verify_composers(&mut ui, &mut view)?;
    verify_model_picker(&mut ui, output)?;
    verify_composer_gap(&mut ui, output)?;
    verify_project_icons(&mut ui, output)?;
    verify_edit_diff(&mut ui, &mut view, output)?;
    verify_sidebar_footer(&mut ui, &view)?;
    verify_machine_warning(&mut ui, &view)?;
    verify_thread_move(&mut ui, &view)?;
    verify_long_transcript(&mut ui)?;
    verify_held_message(&mut ui)?;
    ui.clear_menu();
    unsafe { Rwindow_close(ui.window) };
    Ok(())
}

fn widget(window: Rid, name: &std::ffi::CStr) -> Result<Rid, Box<dyn std::error::Error>> {
    let widget = unsafe { Rwidget_find(window, name.as_ptr()) };
    if widget == R_INVALID_ID {
        return Err(format!("Missing fixture widget {}", name.to_string_lossy()).into());
    }
    Ok(widget)
}

fn widget_rect(widget: Rid) -> (f32, f32, f32, f32) {
    let (mut x, mut y, mut width, mut height) = (0.0, 0.0, 0.0, 0.0);
    unsafe { Rwidget_get_rect(widget, &mut x, &mut y, &mut width, &mut height) };
    (x, y, width, height)
}

fn horizontal_bounds(widget: Rid) -> (f32, f32) {
    let (mut x, mut width) = (0.0, 0.0);
    unsafe {
        Rwidget_get_rect(
            widget,
            &mut x,
            std::ptr::null_mut(),
            &mut width,
            std::ptr::null_mut(),
        );
    }
    (x, width)
}

fn verify_column(window: Rid) -> Result<(), Box<dyn std::error::Error>> {
    // The rows, not the scroll box: its scrollbar stands beside the column.
    let content = widget(window, c"transcript-content")?;
    let composer = widget(window, c"composer-surface")?;
    let (scroll_x, scroll_width) = horizontal_bounds(content);
    let (composer_x, composer_width) = horizontal_bounds(composer);
    if (scroll_x - composer_x).abs() > 1.0
        || (scroll_width - composer_width).abs() > 1.0
        || composer_width > super::widgets::CHAT_WIDTH
    {
        return Err("Transcript and composer did not share the reading column".into());
    }
    Ok(())
}

/// Chips, suggestions, results and their footer, as one searching sidebar.
fn verify_search_layout(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use domovoi_core::view::{QueryChipView, QuerySuggestionView};
    let changes = Changes {
        sidebar: true,
        ..Default::default()
    };
    let mut searching = view.clone();
    let chip = |token: &str, color: &str, is_default| QueryChipView {
        token: token.into(),
        label: token.into(),
        color: color.into(),
        is_default,
        ..Default::default()
    };
    let suggestion = |kind: &str, section: &str, label: &str| QuerySuggestionView {
        kind: kind.into(),
        section: section.into(),
        label: label.into(),
        value: label.into(),
        token: label.into(),
        ..Default::default()
    };
    let sidebar = &mut searching.sidebar;
    sidebar.search_active = true;
    sidebar.default_modified = true;
    sidebar.search_sort = "recent".into();
    sidebar.search_chips = vec![
        chip("is:unread", "", true),
        chip("tag:bug", "#e5484d", false),
    ];
    sidebar.search_suggestions = vec![
        suggestion("recent", "Recent", "status:failed"),
        suggestion("saved", "Saved", "Bugs to triage"),
        suggestion("key", "Filters", "status:"),
    ];
    sidebar.search_rows = sidebar.projects[0].threads.clone();
    sidebar.search_hidden_count = 12;
    ui.update(&searching, &changes, false, true);
    unsafe { Rdraw_frame() };
    widget(ui.window, c"search-chip:1")?;
    widget(ui.window, c"search-recent:status:failed")?;
    widget(ui.window, c"search-saved:Bugs to triage")?;
    ui.move_search_highlight(1, &searching.sidebar, false);
    unsafe { Rdraw_frame() };
    if !matches!(
        ui.highlighted_search(false),
        Some(Action::Core(event)) if matches!(&*event, Event::RunRecentSearch { .. })
    ) {
        return Err("Down did not highlight the recent search".into());
    }
    save(&output.join("sidebar-search.png"), ui.window)?;
    ui.update(view, &changes, false, true);
    Ok(())
}

fn verify_sidebar_search(
    ui: &mut Ui,
    view: &mut ViewModel,
    search: Rid,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::widgets::is_visible;
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_F, 1, (R_MOD_SUPER | R_MOD_SHIFT) as u32);
        Rwindow_inject_key(ui.window, R_KEY_F, 0, (R_MOD_SUPER | R_MOD_SHIFT) as u32);
        Rdraw_frame();
    }
    if !ui
        .actions()
        .iter()
        .any(|action| matches!(action, Action::FocusSidebarSearch))
    {
        return Err("Sidebar search shortcut did not queue focus".into());
    }
    ui.focus_sidebar_search();
    unsafe {
        Rwindow_inject_text(ui.window, c"no fixture matches".as_ptr());
        Rdraw_frame();
    }
    if unsafe { Rwindow_get_focused_widget(ui.window) } != search
        || ui.search_query() != "no fixture matches"
    {
        return Err("Search did not keep keyboard input".into());
    }
    let changes = Changes {
        sidebar: true,
        ..Default::default()
    };
    view.sidebar.search_text = ui.search_query();
    view.sidebar.search_active = true;
    view.sidebar.searching = true;
    ui.update(view, &changes, false, true);
    let pending = widget(ui.window, c"sidebar-search-pending")?;
    let empty = widget(ui.window, c"sidebar-empty")?;
    if !is_visible(pending) || is_visible(empty) {
        return Err("Search did not show the pending state while waiting for messages".into());
    }
    view.sidebar.searching = false;
    ui.update(view, &changes, false, true);
    if !is_visible(empty) {
        return Err("Completed search did not show the empty state".into());
    }
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_ESCAPE, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ESCAPE, 0, 0);
        Rdraw_frame();
    }
    if !ui
        .actions()
        .iter()
        .any(|action| matches!(action, Action::ClearSidebarSearch))
    {
        return Err("Escape did not queue search clearing".into());
    }
    ui.clear_sidebar_search();
    view.sidebar.search_text.clear();
    view.sidebar.search_active = false;
    ui.update(view, &changes, false, true);
    if unsafe { Rwindow_get_focused_widget(ui.window) } != search
        || !ui.search_query().is_empty()
        || is_visible(empty)
    {
        return Err("Clearing search did not restore the normal list and search focus".into());
    }
    widget(ui.window, c"fixture-thread")?;
    verify_search_layout(ui, view, output)?;
    Ok(())
}

fn verify_grouping_menu(
    ui: &mut Ui,
    sidebar: &SidebarView,
) -> Result<(), Box<dyn std::error::Error>> {
    let grouping = widget(ui.window, c"sidebar-grouping")?;
    unsafe {
        Rwidget_focus(grouping);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
        Rdraw_frame();
    }
    let Some(anchor) = ui.actions().into_iter().find_map(|action| match action {
        Action::AnchoredMenu(anchor, intent) if matches!(*intent, Action::SidebarGrouping) => {
            Some(anchor)
        }
        _ => None,
    }) else {
        return Err("The grouping button did not provide its menu anchor".into());
    };
    if anchor != grouping {
        return Err("The grouping menu was anchored to the wrong control".into());
    }
    ui.menu_anchor = anchor;
    ui.sidebar_grouping(sidebar);
    ui.menu_anchor = R_INVALID_ID;
    let popup = unsafe { Rwindow_get_popup(ui.window, 0) };
    if popup == R_INVALID_ID || unsafe { Rmenu_item_is_checked(Rwidget_get_child(popup, 1)) } == 0 {
        return Err("The grouping menu did not mark the active Project grouping".into());
    }
    ui.clear_menu();
    Ok(())
}

fn verify_quote(ui: &Ui) -> Result<(), Box<dyn std::error::Error>> {
    let scroll = unsafe { Rwidget_find(ui.window, c"transcript-scroll".as_ptr()) };
    let reply = unsafe { Rwidget_find(ui.window, c"quote-origin:answer".as_ptr()) };
    let (mut x, mut y, mut height) = (0.0, 0.0, 0.0);
    unsafe {
        Rwidget_get_rect(reply, &mut x, &mut y, std::ptr::null_mut(), &mut height);
    }
    let (top, visible_height) = super::widgets::rect(scroll);
    let at = (y.max(top) + (y + height).min(top + visible_height)) * 0.5;
    if at >= (y + height).min(top + visible_height) {
        return Err("The fixture reply is outside the visible transcript".into());
    }
    unsafe {
        Rwidget_focus(reply);
        Rlabel_select_all(reply);
        Rwindow_inject_mouse_move(ui.window, x + 12.0, at);
        Rwindow_inject_mouse_button(ui.window, R_MOUSE_RIGHT, 1);
        Rwindow_inject_mouse_button(ui.window, R_MOUSE_RIGHT, 0);
        Rdraw_frame();
    }
    if !ui.actions().iter().any(|action| matches!(action, Action::QuoteMenu { id, quote } if id == "answer" && quote.contains("Release checks"))) {
        return Err("Right-click did not retain the selected quote".into());
    }
    Ok(())
}

/// The predicted next prompt is offered on one line, and goes with its text.
fn verify_prompt_suggestion(ui: &mut Ui, output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use super::widgets::is_visible;
    let mut view = fixture();
    let changes = Changes {
        composer: true,
        ..Default::default()
    };
    view.composer.draft.clear();
    view.composer.draft_revision += 1;
    ui.update(&view, &changes, false, true);
    let predicted = widget(ui.window, c"composer-predicted")?;
    if is_visible(predicted) {
        return Err("A prompt suggestion showed with none to offer".into());
    }
    view.composer.prompt_suggestion = Some("Run the tests\nthen fix what fails".into());
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    ui.update(&view, &Changes::default(), false, true);
    let text = widget(ui.window, c"composer-predicted-text")?;
    if !is_visible(predicted)
        || unsafe { std::ffi::CStr::from_ptr(Rlabel_get_text(text)) }.to_string_lossy()
            != "Run the tests then fix what fails"
    {
        return Err("The composer did not offer the prompt suggestion".into());
    }
    for name in [c"composer-predicted-accept", c"composer-predicted-dismiss"] {
        if !is_visible(widget(ui.window, name)?) {
            return Err("A prompt suggestion button was hidden".into());
        }
    }
    save(&output.join("composer-suggestion.png"), ui.window)?;
    view.composer.prompt_suggestion = None;
    ui.update(&view, &changes, false, true);
    if is_visible(predicted) {
        return Err("The prompt suggestion stayed after it was gone".into());
    }
    Ok(())
}

fn verify_transcript(
    ui: &mut Ui,
    view: &mut ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::widgets::{offset, rect};
    let scroll = unsafe { Rwidget_find(ui.window, c"transcript-scroll".as_ptr()) };
    let anchor = unsafe { Rwidget_find(ui.window, c"transcript-row-question".as_ptr()) };
    // The reply grows by `text`, as it does while it streams.
    let grow = |ui: &mut Ui, view: &mut ViewModel, text: &str| {
        let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
        let answer = page.items.last_mut().ok_or("Missing fixture reply")?;
        let answer = std::sync::Arc::make_mut(answer);
        std::sync::Arc::make_mut(&mut answer.blocks).push(MarkdownBlock {
            kind: "paragraph".into(),
            text: text.repeat(15),
            ..Default::default()
        });
        let changes = Changes {
            rows: [answer.id.clone()].into(),
            ..Default::default()
        };
        ui.update(view, &changes, false, true);
        Ok::<_, &str>(())
    };
    // Long enough that its top is not also its end.
    grow(ui, view, "The conversation is longer than the window. ")?;
    unsafe { Rscroll_box_set_offset(scroll, 0.0, 0.0) };
    ui.update(view, &Changes::default(), false, true);
    let anchor_y = rect(anchor).0;
    grow(
        ui,
        view,
        "This later update should leave earlier messages alone. ",
    )?;
    if offset(scroll) > 2.0 || (rect(anchor).0 - anchor_y).abs() > 2.0 {
        return Err(format!(
            "A streaming reply moved a reader who had scrolled up (offset {}, anchor moved {})",
            offset(scroll),
            rect(anchor).0 - anchor_y
        )
        .into());
    }
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.items.insert(
        0,
        std::sync::Arc::new(ItemView {
            id: "older".into(),
            kind: "user".into(),
            text: "An earlier question loaded from history.".repeat(12),
            ..Default::default()
        }),
    );
    ui.update(
        view,
        &Changes {
            thread_order: true,
            ..Default::default()
        },
        false,
        true,
    );
    if offset(scroll) <= 2.0 || (rect(anchor).0 - anchor_y).abs() > 2.0 {
        return Err("Loading earlier messages failed to keep the visible anchor".into());
    }

    unsafe { Rwindow_set_size(ui.window, 845, 550) };
    ui.update(view, &Changes::default(), false, true);
    if (rect(anchor).0 - anchor_y).abs() > 2.0 {
        return Err("Resizing the transcript did not keep the visible anchor".into());
    }
    verify_glass(ui, output)?;

    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    let target = page
        .items
        .iter_mut()
        .find(|item| item.id == "activity-2")
        .ok_or("Missing grouped activity")?;
    std::sync::Arc::make_mut(target).find_active = true;
    page.find = Some(FindView {
        query: "tests".into(),
        active: 1,
        total: 1,
        active_item_id: Some(target.id.clone()),
    });
    let changes = Changes {
        thread_header: true,
        rows: [target.id.clone()].into(),
        ..Default::default()
    };
    ui.update(view, &changes, false, true);
    let matched = unsafe { Rwidget_find(ui.window, c"transcript-row-activity-2".as_ptr()) };
    let (top, height) = rect(matched);
    let (clip, available) = rect(scroll);
    if height <= 0.0 || top + height <= clip || top >= clip + available {
        return Err("Find did not reveal the match in a collapsed activity group".into());
    }
    Ok(())
}

/// A conversation far longer than the window: only the rows near the view have
/// widgets, and nothing a reader sees tells.
fn verify_long_transcript(ui: &mut Ui) -> Result<(), Box<dyn std::error::Error>> {
    use super::widgets::{offset, rect};
    const ROWS: usize = 400;
    let row = |n: usize| {
        let mut item = ItemView {
            id: format!("long-{n}"),
            ..Default::default()
        };
        if n.is_multiple_of(3) {
            item.kind = "tool".into();
            item.title = format!("Step {n}").into();
            item.collapsed = true;
        } else {
            item.kind = if n % 40 == 1 { "user" } else { "assistant" }.into();
            item.text = format!("Question {n}").into();
            item.blocks = std::sync::Arc::new(vec![MarkdownBlock {
                kind: "paragraph".into(),
                text: format!("Reply {n}. ").repeat(1 + n * 7 % 90),
                ..Default::default()
            }]);
        }
        std::sync::Arc::new(item)
    };
    let mut view = fixture();
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.id = "long-thread".into();
    page.items = (0..ROWS).map(row).collect();
    let opened = Changes {
        thread_header: true,
        thread_order: true,
        ..Default::default()
    };
    let still = Changes::default();
    unsafe { Rwindow_set_size(ui.window, 1000, 700) };
    ui.update(&view, &opened, false, true);
    ui.update(&view, &still, false, true);
    let scroll = widget(ui.window, c"transcript-scroll")?;
    let content = widget(ui.window, c"transcript-content")?;
    let window = ui.window;
    let find = |n: usize| {
        let name = super::widgets::string(&format!("transcript-row-long-{n}"));
        let row = unsafe { Rwidget_find(window, name.as_ptr()) };
        (row != R_INVALID_ID).then_some(row)
    };
    let live = || (0..ROWS).filter(|n| find(*n).is_some()).count();
    let end = || rect(content).1 - rect(scroll).1;
    if live() == 0 || live() > 80 {
        return Err(format!("{} of {ROWS} rows have widgets", live()).into());
    }
    if find(ROWS - 1).is_none() || (end() - offset(scroll)).abs() > 2.0 {
        return Err("A long conversation did not open at its latest row".into());
    }

    // Scrolled by any distance, the view is full of rows.
    let filled = |at: f32| {
        let (top, height) = rect(scroll);
        let rows: Vec<_> = (0..ROWS).filter_map(find).map(rect).collect();
        [0.1, 0.5, 0.9].iter().all(|part| {
            let y = top + height * part;
            rows.iter()
                .any(|(row, tall)| *row - 20.0 <= y && y <= row + tall + 20.0)
        }) || at <= 60.0
    };
    let steps = 60;
    for step in (0..=steps).rev() {
        let at = end() * step as f32 / steps as f32;
        unsafe { Rscroll_box_set_offset(scroll, 0.0, at) };
        ui.update(&view, &still, false, true);
        if !filled(offset(scroll)) {
            return Err(format!("Scrolling to {at} left the view empty").into());
        }
        if live() > 80 {
            return Err(format!("Scrolling left {} rows with widgets", live()).into());
        }
    }

    // From the end, back over two of your messages and on to the next.
    ui.transcript(false).jump_to_latest();
    ui.update(&view, &still, false, true);
    for (delta, message) in [(-1, 361), (-1, 281), (1, 361)] {
        ui.transcript(false).step_message(delta);
        ui.update(&view, &still, false, true);
        let at = find(message).map(|row| rect(row).0 - rect(scroll).0);
        if at.is_none_or(|at| at.abs() > 30.0) {
            return Err(format!("Stepping by {delta} left message {message} at {at:?}").into());
        }
    }

    // A reader in the middle is not moved by a reply growing at the end, nor
    // by earlier rows coming in.
    unsafe { Rscroll_box_set_offset(scroll, 0.0, end() / 2.0) };
    ui.update(&view, &still, false, true);
    let (top, height) = rect(scroll);
    let reading = (0..ROWS)
        .find(|n| find(*n).is_some_and(|row| rect(row).0 > top && rect(row).0 < top + height))
        .ok_or("No row starts in the middle of the view")?;
    let place = |n: usize| find(n).map(|row| rect(row).0);
    let before = place(reading).ok_or("The row being read is gone")?;
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.items[ROWS - 1] = row(ROWS * 2 + 1);
    std::sync::Arc::make_mut(&mut page.items[ROWS - 1]).id = format!("long-{}", ROWS - 1);
    let grown = Changes {
        rows: [format!("long-{}", ROWS - 1)].into(),
        ..Default::default()
    };
    ui.update(&view, &grown, false, true);
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    for n in 0..80 {
        let mut earlier = row(n);
        std::sync::Arc::make_mut(&mut earlier).id = format!("earlier-{n}");
        page.items.insert(n, earlier);
    }
    ui.update(&view, &opened, false, true);
    let after = place(reading).ok_or("The row being read lost its widgets")?;
    if (after - before).abs() > 2.0 {
        return Err(format!("The row being read moved by {}", after - before).into());
    }

    // The row with the keyboard keeps its widgets out of view.
    let held = find(reading).ok_or("The row being read is gone")?;
    let mut focus = held;
    unsafe {
        let mut inside = vec![held];
        while let Some(widget) = inside.pop() {
            if Rwidget_get_type(widget) == R_WIDGET_BUTTON && super::widgets::is_visible(widget) {
                focus = widget;
                break;
            }
            inside
                .extend((0..Rwidget_get_child_count(widget)).map(|n| Rwidget_get_child(widget, n)));
        }
        Rwidget_focus(focus);
    }
    if unsafe { Rwindow_get_focused_widget(ui.window) } == focus {
        unsafe { Rscroll_box_scroll_to_end(scroll) };
        ui.update(&view, &still, false, true);
        if find(reading) != Some(held) || unsafe { Rwindow_get_focused_widget(ui.window) } != focus
        {
            return Err("Scrolling away took the keyboard from its row".into());
        }
    }

    // Find reaches a row that had no widgets.
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    let found = page
        .items
        .iter_mut()
        .find(|item| item.id == "long-5")
        .ok_or("Missing row")?;
    std::sync::Arc::make_mut(found).find_active = true;
    page.find = Some(FindView {
        query: "Reply 5".into(),
        active: 1,
        total: 1,
        active_item_id: Some("long-5".into()),
    });
    let searched = Changes {
        thread_header: true,
        rows: ["long-5".to_owned()].into(),
        ..Default::default()
    };
    ui.update(&view, &searched, false, true);
    let (at, tall) = find(5).map(rect).ok_or("The match has no widgets")?;
    let (top, height) = rect(scroll);
    if at + tall <= top || at >= top + height {
        return Err("Find did not bring a far match into view".into());
    }
    ui.transcript(false).jump_to_latest();
    if (end() - offset(scroll)).abs() > 2.0 || find(ROWS - 1).is_none() {
        return Err("Jump to latest did not reach the last row".into());
    }
    Ok(())
}

/// A sent message is held at the top while its reply grows under it, and only
/// a reader who goes to the end is followed.
fn verify_held_message(ui: &mut Ui) -> Result<(), Box<dyn std::error::Error>> {
    use super::widgets::{offset, rect};
    let item = |id: &str, kind: &str, paragraphs: usize| {
        std::sync::Arc::new(ItemView {
            id: id.into(),
            kind: kind.into(),
            text: format!("Message {id}").into(),
            blocks: std::sync::Arc::new(vec![
                MarkdownBlock {
                    kind: "paragraph".into(),
                    text: "A line of the reply. ".repeat(6),
                    ..Default::default()
                };
                paragraphs
            ]),
            ..Default::default()
        })
    };
    let mut view = fixture();
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.id = "held-thread".into();
    page.items = (0..40)
        .map(|n| {
            let kind = if n % 2 == 0 { "user" } else { "assistant" };
            item(&format!("held-{n}"), kind, 1)
        })
        .collect();
    let all = Changes {
        thread_header: true,
        thread_order: true,
        ..Default::default()
    };
    let still = Changes::default();
    unsafe { Rwindow_set_size(ui.window, 1000, 700) };
    ui.update(&view, &all, false, true);
    ui.update(&view, &still, false, true);
    let scroll = widget(ui.window, c"transcript-scroll")?;
    let content = widget(ui.window, c"transcript-content")?;
    let window = ui.window;
    let end = || rect(content).1 - rect(scroll).1;
    let place = |id: &str| {
        let name = super::widgets::string(&format!("transcript-row-{id}"));
        let row = unsafe { Rwidget_find(window, name.as_ptr()) };
        (row != R_INVALID_ID).then(|| rect(row).0 - rect(scroll).0)
    };
    let held = |what: &str| match place("ask") {
        Some(at) if (at - 8.0).abs() <= 2.0 => Ok(()),
        at => Err(format!("{what}: the sent message is at {at:?}")),
    };

    // Sent: on its way, then a row with its reply.
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.pending_sends = vec![PendingSendView {
        id: "send".into(),
        text: "Message ask".into(),
        state: "sending".into(),
    }]
    .into();
    ui.update(&view, &all, false, true);
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.pending_sends = Default::default();
    page.items.push(item("ask", "user", 1));
    ui.update(&view, &all, false, true);
    ui.update(&view, &still, false, true);
    held("As it was sent")?;
    let asked = widget(ui.window, c"pinned-question")?;
    if super::widgets::is_visible(asked) {
        return Err("A message in view was named above it".into());
    }

    // Its reply grows past the window, shrinks, and rows above it go.
    for (paragraphs, rows_gone) in [(1, false), (4, false), (60, false), (1, false), (2, true)] {
        let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
        if page.items.last().is_some_and(|last| last.id == "reply") {
            page.items.pop();
        }
        page.items.push(item("reply", "assistant", paragraphs));
        if rows_gone {
            page.items.drain(30..38);
        }
        ui.update(&view, &all, false, true);
        ui.update(&view, &still, false, true);
        held(&format!("With a reply of {paragraphs} paragraphs"))?;
    }

    // A reader who scrolled up is left there.
    unsafe { Rscroll_box_set_offset(scroll, 0.0, (offset(scroll) - 300.0).max(0.0)) };
    ui.update(&view, &still, false, true);
    let before = place("held-27").ok_or("No row to watch")?;
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.items.pop();
    page.items.push(item("reply", "assistant", 40));
    ui.update(&view, &all, false, true);
    let after = place("held-27").ok_or("The row being read is gone")?;
    if (after - before).abs() > 2.0 {
        return Err(format!("A growing reply moved the reader by {}", after - before).into());
    }

    // One who goes to the end is followed.
    unsafe { Rscroll_box_scroll_to_end(scroll) };
    ui.update(&view, &still, false, true);
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.items.pop();
    page.items.push(item("reply", "assistant", 60));
    ui.update(&view, &all, false, true);
    if (end() - offset(scroll)).abs() > 2.0 {
        return Err(format!(
            "At the end, the view was left {} behind",
            end() - offset(scroll)
        )
        .into());
    }
    if !super::widgets::is_visible(asked) {
        return Err("A message scrolled off was not named above its reply".into());
    }

    // With "Follow output", a send goes to the end.
    ui.transcript(false).set_follow_output(true);
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.pending_sends = vec![PendingSendView {
        id: "again".into(),
        text: "Again".into(),
        state: "sending".into(),
    }]
    .into();
    ui.update(&view, &all, false, true);
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.pending_sends = Default::default();
    page.items.push(item("again", "user", 1));
    ui.update(&view, &all, false, true);
    ui.transcript(false).set_follow_output(false);
    if (end() - offset(scroll)).abs() > 2.0 {
        return Err("Follow output did not keep the end on a send".into());
    }
    Ok(())
}

fn verify_glass(ui: &mut Ui, output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    set_look(ThemeConfig {
        look: ThemeLook::RavenGlass,
        dark: true,
        glass_enabled: true,
    });
    ui.set_glass(true);
    let surfaces = [
        c"sidebar-surface",
        c"chat-toolbar-surface",
        c"composer-surface",
    ]
    .map(|name| widget(ui.window, name));
    let [sidebar, toolbar, composer] = surfaces;
    let surfaces = [sidebar?, toolbar?, composer?];
    let jump = widget(ui.window, c"jump-to-latest")?;
    if !super::widgets::is_visible(jump)
        || unsafe { Rwidget_get_material(jump) } != R_MATERIAL_TINTED_GLASS
        || surfaces
            .iter()
            .any(|surface| unsafe { Rwidget_get_material(*surface) } != R_MATERIAL_FROSTED_GLASS)
    {
        return Err(
            "The sidebar, composer, toolbar and floating control did not use their glass materials"
                .into(),
        );
    }
    let bounds = surfaces.map(horizontal_bounds);
    unsafe { Rdraw_frame() };
    save(&output.join("transcript-glass.png"), ui.window)?;
    set_look(ThemeConfig {
        look: ThemeLook::RavenGlass,
        dark: true,
        glass_enabled: false,
    });
    ui.set_glass(false);
    unsafe { Rdraw_frame() };
    if surfaces.map(horizontal_bounds) != bounds
        || surfaces
            .into_iter()
            .chain([jump])
            .any(|surface| unsafe { Rwidget_get_material(surface) } != R_MATERIAL_SOLID)
    {
        return Err(
            "Reducing transparency did not keep geometry and switch the surfaces to solid".into(),
        );
    }
    save(&output.join("transcript-solid.png"), ui.window)?;
    set_look(ThemeConfig {
        look: ThemeLook::RavenGlass,
        dark: true,
        glass_enabled: true,
    });
    ui.set_glass(true);
    Ok(())
}

fn verify_composers(ui: &mut Ui, view: &mut ViewModel) -> Result<(), Box<dyn std::error::Error>> {
    use super::widgets::{editor_text, is_visible, rect};
    let editor = widget(ui.window, c"main-composer")?;
    unsafe {
        Rwidget_focus(editor);
        Rtext_editor_set_text(
            editor,
            c"one
two
three
four
five
six
seven
eight
nine
ten
eleven
twelve
thirteen
fourteen"
                .as_ptr(),
        );
        Rtext_editor_set_cursor(editor, 2, 1);
    }
    ui.update(view, &Changes::default(), false, true);
    if (rect(editor).1 - super::widgets::EDITOR_MAX).abs() > 1.0 {
        return Err("Multiline composer exceeded or failed to reach its new height limit".into());
    }
    unsafe { Rwindow_set_size(ui.window, 760, 550) };
    ui.update(view, &Changes::default(), false, true);
    let (mut line, mut column) = (0, 0);
    unsafe { Rtext_editor_get_cursor(editor, &mut line, &mut column) };
    if (line, column) != (2, 1)
        || !editor_text(editor).ends_with(
            "thirteen
fourteen",
        )
        || unsafe { Rwindow_get_focused_widget(ui.window) } != editor
    {
        return Err("Composer reflow changed the draft, cursor, or focus".into());
    }
    if let Some(thread) = view.thread.as_mut() {
        thread.find = None;
    }
    view.side_chat = Some(SideChatView {
        title: "Fixture side chat".into(),
        can_send: true,
        can_stop: true,
        can_add_to_chat: true,
        can_delete: true,
        ..Default::default()
    });
    let changes = Changes {
        side_chat: true,
        thread_header: true,
        ..Default::default()
    };
    ui.update(view, &changes, false, true);
    let side = widget(ui.window, c"side-chat-pane")?;
    if !is_visible(side) || is_visible(editor) {
        return Err("Side chat did not take over the narrow pane".into());
    }
    ui.focus_find();
    ui.update(view, &Changes::default(), false, true);
    let find = widget(ui.window, c"thread-find")?;
    if is_visible(side)
        || !is_visible(find)
        || unsafe { Rwindow_get_focused_widget(ui.window) } != find
    {
        return Err(
            "Opening find from a narrow side chat did not reveal the main transcript".into(),
        );
    }
    ui.update(view, &changes, false, true);
    unsafe { Rwindow_set_size(ui.window, 1280, 800) };
    ui.update(view, &Changes::default(), false, true);
    if !is_visible(side) || !is_visible(editor) {
        return Err("Side chat and main chat did not fit side by side".into());
    }
    view.side_chat = None;
    ui.update(view, &changes, false, true);
    if is_visible(side) || !is_visible(editor) {
        return Err("Closing side chat did not return to the main conversation".into());
    }
    Ok(())
}

fn verify_model_picker(mut ui: &mut Ui, output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use super::forms::FormKind;
    use super::widgets::is_visible;

    let mut view = fixture();
    let changes = Changes {
        composer: true,
        ..Default::default()
    };
    view.composer.favorite_models = vec![ModelRowView {
        option: ModelOption {
            instance_id: "fixture-cloud".into(),
            model: "cloud-large".into(),
            label: "Cloud Large".into(),
            model_service_id: None,
            model_service_revision: None,
        },
        name: "Cloud Large".into(),
        detail: "Fixture Cloud".into(),
        favorite: true,
        chosen: true,
        ..Default::default()
    }];
    view.composer.model_groups = vec![
        ModelGroupView {
            key: "fixture-cloud".into(),
            instance_id: "fixture-cloud".into(),
            provider: "Fixture Cloud".into(),
            status: "ready".into(),
            models: vec![
                ModelRowView {
                    option: ModelOption {
                        instance_id: "fixture-cloud".into(),
                        model: "cloud-small".into(),
                        label: "Cloud Small".into(),
                        model_service_id: None,
                        model_service_revision: None,
                    },
                    name: "Cloud Small".into(),
                    detail: "Fixture Cloud".into(),
                    ..Default::default()
                },
                ModelRowView {
                    option: ModelOption {
                        instance_id: "fixture-cloud".into(),
                        model: "cloud-secret".into(),
                        label: "Cloud Secret".into(),
                        model_service_id: None,
                        model_service_revision: None,
                    },
                    name: "Cloud Secret".into(),
                    detail: "Fixture Cloud".into(),
                    hidden: true,
                    ..Default::default()
                },
            ],
            hidden_count: 1,
            ..Default::default()
        },
        ModelGroupView {
            key: "fixture-local".into(),
            instance_id: "fixture-local".into(),
            provider: "Local models".into(),
            status: "ready".into(),
            models: vec![ModelRowView {
                option: ModelOption {
                    instance_id: "fixture-local".into(),
                    model: "local-fast".into(),
                    label: "Local Fast".into(),
                    model_service_id: None,
                    model_service_revision: None,
                },
                name: "Local Fast".into(),
                ..Default::default()
            }],
            ..Default::default()
        },
    ];
    view.composer.selected_model = Some(view.composer.favorite_models[0].option.clone());
    view.composer.model_count = 9;
    ui.actions();
    ui.update(&view, &changes, false, true);
    ui.forms
        .show(FormKind::Models, ui.window, &view, &ui.action_queue());
    unsafe { Rdraw_frame() };
    let form_root = ui
        .forms
        .root()
        .ok_or("The model picker dialog did not open")?;

    // Favorites lead, the chosen model carries a checkmark, and only the
    // favorite's star is marked.
    let favorite_row = widget(form_root, c"model-row:fixture-cloud:cloud-large")?;
    let other_row = widget(form_root, c"model-row:fixture-cloud:cloud-small")?;
    let (mut x, mut y, mut width, mut height) = (0.0, 0.0, 0.0, 0.0);
    unsafe { Rwidget_get_rect(favorite_row, &mut x, &mut y, &mut width, &mut height) };
    let favorite_y = y;
    unsafe { Rwidget_get_rect(other_row, &mut x, &mut y, &mut width, &mut height) };
    if favorite_y >= y {
        return Err("The favorite model was not listed first".into());
    }
    widget(form_root, c"model-check:fixture-cloud:cloud-large")?;
    let star = widget(form_root, c"model-star:fixture-cloud:cloud-large")?;
    if unsafe { Rwidget_has_class(star, c"favorite-on".as_ptr()) } == 0 {
        return Err("The favorite model's star was not marked".into());
    }
    let star = widget(form_root, c"model-star:fixture-cloud:cloud-small")?;
    if unsafe { Rwidget_has_class(star, c"favorite-on".as_ptr()) } != 0
        || unsafe { std::ffi::CStr::from_ptr(Rwidget_get_accessible_name(star)) }
            != c"Add Cloud Small to Favorites"
    {
        return Err("An unmarked model showed a favorite star or misnamed it".into());
    }

    // Pressing the star asks to mark the model and keeps the picker open.
    unsafe {
        Rwidget_focus(star);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
        Rdraw_frame();
    }
    if !ui.actions().iter().any(|action| {
        matches!(action, Action::Core(event) if matches!(&**event,
            Event::SetModelFavorite { instance_id, model, service_id: _, favorite: true }
            if instance_id == "fixture-cloud" && model == "cloud-small"))
    }) {
        return Err("Pressing a star did not ask to mark the model favorite".into());
    }
    if ui.forms.kind() != Some(FormKind::Models) {
        return Err("Marking a favorite closed the model picker".into());
    }

    // The server keeps the favorite; the star fills without a rebuild click.
    let mut small = view.composer.model_groups[0].models.remove(0);
    small.favorite = true;
    view.composer.favorite_models.push(small);
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    let star = widget(form_root, c"model-star:fixture-cloud:cloud-small")?;
    if unsafe { Rwidget_has_class(star, c"favorite-on".as_ptr()) } == 0 {
        return Err("A confirmed favorite kept its outline star".into());
    }
    unsafe {
        Rwidget_focus(star);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
        Rdraw_frame();
    }
    if !ui.actions().iter().any(|action| {
        matches!(action, Action::Core(event) if matches!(&**event,
            Event::SetModelFavorite { instance_id, model, service_id: _, favorite: false }
            if instance_id == "fixture-cloud" && model == "cloud-small"))
    }) {
        return Err("Pressing a favorite's star did not ask to unmark it".into());
    }
    let mut small = view
        .composer
        .favorite_models
        .pop()
        .ok_or("The fixture lost its favorite model")?;
    small.favorite = false;
    view.composer.model_groups[0].models.insert(0, small);
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    let star = widget(form_root, c"model-star:fixture-cloud:cloud-small")?;
    if unsafe { Rwidget_has_class(star, c"favorite-on".as_ptr()) } != 0 {
        return Err("An unmarked model kept its favorite star".into());
    }

    // The hidden model stays out until its group's toggle shows it, dimmed.
    let toggle = widget(form_root, c"model-hidden-toggle:fixture-cloud")?;
    unsafe {
        Rwidget_focus(toggle);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
        Rdraw_frame();
    }
    if !ui.actions().iter().any(|action| {
        matches!(action, Action::Core(event) if matches!(&**event,
            Event::SetShowHiddenModels { show: true }))
    }) {
        return Err("The hidden toggle did not ask to show hidden models".into());
    }
    view.composer.show_hidden_models = true;
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    let hidden_row = widget(form_root, c"model-row:fixture-cloud:cloud-secret")?;
    if !is_visible(hidden_row)
        || unsafe { Rwidget_has_class(hidden_row, c"row-hidden".as_ptr()) } == 0
    {
        return Err("Showing hidden models did not reveal the hidden row dimmed".into());
    }
    let toggle = widget(form_root, c"model-hidden-toggle:fixture-cloud")?;
    if unsafe { std::ffi::CStr::from_ptr(Rwidget_get_accessible_name(toggle)) }
        != c"Hide hidden models"
    {
        return Err("Showing hidden models did not relabel its toggle".into());
    }
    view.composer.show_hidden_models = false;
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    if unsafe { Rwidget_find(form_root, c"model-row:fixture-cloud:cloud-secret".as_ptr()) }
        != R_INVALID_ID
    {
        return Err("Hiding hidden models again did not remove the hidden row".into());
    }

    // Screenshots of the picker in both looks.
    for (name, dark) in [
        ("model-picker-dark.png", true),
        ("model-picker-light.png", false),
    ] {
        set_fixture_look(&mut ui, dark);
        ui.update(&view, &changes, false, dark);
        unsafe { Rdraw_frame() };
        for _ in 0..2 {
            ui.update(&view, &Changes::default(), false, dark);
            unsafe { Rdraw_frame() };
        }
        save(&output.join(name), ui.window)?;
    }

    // The core searches, hidden models too; the picker shows what it found.
    let search = widget(form_root, c"models-search")?;
    unsafe {
        Rwidget_focus(search);
        Rwindow_inject_text(ui.window, c"secret".as_ptr());
        Rdraw_frame();
    }
    let typed = ui.actions();
    if !sends(
        &typed,
        |event| matches!(event, Event::SetModelQuery { query } if query == "secret"),
    ) {
        return Err("The picker's search was not sent".into());
    }
    let listed = view.composer.clone();
    view.composer.model_query = "secret".into();
    view.composer.favorite_models.clear();
    view.composer.model_groups.truncate(1);
    view.composer.model_groups[0]
        .models
        .retain(|model| model.name == "Cloud Secret");
    ui.forms.update(&view, &ui.action_queue());
    unsafe { Rdraw_frame() };
    let found =
        unsafe { Rwidget_find(form_root, c"model-row:fixture-cloud:cloud-secret".as_ptr()) };
    if found == R_INVALID_ID || !is_visible(found) {
        return Err("Searching did not reveal a hidden model matching the query".into());
    }
    view.composer = listed;
    ui.forms.update(&view, &ui.action_queue());
    unsafe { Rdraw_frame() };
    if unsafe { Rwidget_find(form_root, c"model-row:fixture-cloud:cloud-secret".as_ptr()) }
        != R_INVALID_ID
    {
        return Err("Clearing the search did not hide the hidden model again".into());
    }
    ui.forms.close();
    set_fixture_look(&mut ui, false);
    Ok(())
}

fn verify_composer_gap(mut ui: &mut Ui, output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use super::composer_chips::{ChipPanel, panel_rows};
    use super::widgets::is_visible;
    use std::io::Cursor;

    let mut view = fixture();
    view.composer.shows_interaction_mode = true;
    view.composer.interaction_mode = "plan".into();
    view.composer.efforts = vec![
        ChoiceView {
            value: "low".into(),
            label: "Low".into(),
        },
        ChoiceView {
            value: "medium".into(),
            label: "Medium".into(),
        },
        ChoiceView {
            value: "high".into(),
            label: "High".into(),
        },
    ];
    view.composer.selected_effort = Some("medium".into());
    view.composer.effort_label = "Effort".into();
    view.composer.runtime_modes = vec![
        ChoiceView {
            value: "approval-required".into(),
            label: "Ask".into(),
        },
        ChoiceView {
            value: "full-access".into(),
            label: "Full access".into(),
        },
    ];
    view.composer.runtime_mode = "approval-required".into();
    view.composer.limits_chip = "Weekly 92%".into();
    view.composer.limits = vec![LimitWindowView {
        label: "Weekly".into(),
        percent: 92,
        resets: "in 2d".into(),
        ..Default::default()
    }];
    let changes = Changes {
        composer: true,
        ..Default::default()
    };
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    ui.update(&view, &Changes::default(), false, true);

    let chips = widget(ui.window, c"composer-chips")?;
    if !is_visible(chips) {
        return Err("The composer chips row was not rendered".into());
    }
    for name in [
        c"composer-chip-plan",
        c"composer-chip-effort",
        c"composer-chip-permissions",
        c"composer-chip-model",
        c"composer-chip-limits",
    ] {
        let chip = widget(ui.window, name)?;
        if !is_visible(chip) {
            return Err(format!("Composer chip {} was hidden", name.to_string_lossy()).into());
        }
    }
    let surface = widget(ui.window, c"composer-surface")?;
    let material = unsafe { Rwidget_get_material(surface) };
    let plan_chip = widget(ui.window, c"composer-chip-plan")?;
    if unsafe { Rwidget_has_class(plan_chip, c"chip-plan".as_ptr()) } == 0 {
        return Err("Plan mode did not style its chip".into());
    }
    view.composer.interaction_mode = "default".into();
    ui.update(&view, &changes, false, true);
    if unsafe { Rwidget_get_material(surface) } != material
        || unsafe { Rwidget_has_class(plan_chip, c"chip-plan".as_ptr()) } != 0
    {
        return Err("Leaving plan mode did not restore the composer and its chip".into());
    }

    // Inline expand panel opens, highlights, and closes.
    let rows = panel_rows(ChipPanel::Effort, &view.composer, &view.sidebar);
    if rows.len() != 3 {
        return Err("The effort panel did not list the model's efforts".into());
    }
    ui.open_chip_panel(ChipPanel::Effort, rows);
    unsafe { Rdraw_frame() };
    let panel = widget(ui.window, c"composer-panel")?;
    if !is_visible(panel) || !is_visible(widget(ui.window, c"composer-panel-row-0")?) {
        return Err("The inline chip panel did not open".into());
    }
    if ui.panel_open() != Some(ChipPanel::Effort)
        || ui.panel_row_count() != 3
        || !ui.panel_row_label(0).unwrap_or_default().contains("Effort")
    {
        return Err("The inline chip panel did not carry its rows".into());
    }
    let editor = widget(ui.window, c"main-composer")?;
    unsafe {
        Rwidget_focus(editor);
        Rwindow_inject_key(ui.window, R_KEY_DOWN, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_DOWN, 0, 0);
        Rdraw_frame();
    }
    if !ui
        .actions()
        .iter()
        .any(|action| matches!(action, Action::PanelMove(1)))
    {
        return Err("Arrow keys did not move the inline panel highlight".into());
    }
    ui.move_panel(1);
    if ui.panel_highlight() != 1 {
        return Err("The inline panel highlight did not move".into());
    }
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_ESCAPE, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ESCAPE, 0, 0);
        Rdraw_frame();
    }
    if !ui
        .actions()
        .iter()
        .any(|action| matches!(action, Action::ClosePanel))
    {
        return Err("Escape did not close the inline chip panel".into());
    }
    ui.close_chip_panel();
    ui.update(&view, &changes, false, true);
    if is_visible(panel) {
        return Err("Closing the chip panel did not hide it".into());
    }

    // An attachment with prepared bytes shows a thumbnail texture.
    let mut png = Cursor::new(Vec::new());
    let preview = image::RgbaImage::from_fn(16, 16, |x, y| {
        if (x + y) % 8 < 4 {
            image::Rgba([26, 108, 239, 255])
        } else {
            image::Rgba([83, 215, 187, 255])
        }
    });
    preview.write_to(&mut png, image::ImageFormat::Png)?;
    view.composer.attachments = vec![AttachmentView {
        id: "att-1".into(),
        name: "shot.png".into(),
        size_label: "24 KB".into(),
        uploading: false,
    }];
    ui.add_thumbnail("shot.png", png.get_ref());
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    let thumb = widget(ui.window, c"attachment-thumb-att-1")?;
    if !is_visible(thumb) || unsafe { Rwidget_get_type(thumb) } != R_WIDGET_IMAGE {
        return Err("The attachment row did not carry a thumbnail texture".into());
    }
    view.composer.attachments.clear();
    ui.update(&view, &changes, false, true);
    if is_visible(thumb) {
        return Err("Removing the attachment did not clear its thumbnail".into());
    }

    // Suggestion rows show a primary label and a secondary path/description.
    view.composer.mention = Some(MentionView {
        query: "ui".into(),
        items: vec![MentionItemView {
            id: "file:apps/domovoi-raven/src/desktop/ui.rs".into(),
            kind: "file".into(),
            label: "ui.rs".into(),
            detail: "apps/domovoi-raven/src/desktop".into(),
            ..Default::default()
        }],
        highlighted: 0,
    });
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    ui.update(&view, &Changes::default(), false, true);
    let primary = widget(ui.window, c"suggestion-primary-0")?;
    let secondary = widget(ui.window, c"suggestion-secondary-0")?;
    if !is_visible(widget(ui.window, c"composer-suggestions")?)
        || unsafe { Rwidget_get_type(primary) } != R_WIDGET_BUTTON
        || unsafe { Rwidget_get_type(secondary) } != R_WIDGET_LABEL
        || unsafe { std::ffi::CStr::from_ptr(Rlabel_get_text(secondary)) }
            .to_string_lossy()
            .is_empty()
    {
        return Err("Suggestion rows did not show their two labels".into());
    }
    let footer = widget(ui.window, c"composer-suggestions-footer")?;
    if !is_visible(footer) {
        return Err("The suggestion panel did not show its keyboard footer".into());
    }
    view.composer.mention = None;
    view.composer.slash_commands = vec![SlashCommandView {
        name: "plan".into(),
        description: "Plan first, then act".into(),
        kind: "builtin".into(),
        hint: String::new(),
    }];
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    ui.update(&view, &Changes::default(), false, true);
    if !is_visible(
        widget(ui.window, c"suggestion-row-0")
            .or_else(|_| widget(ui.window, c"suggestion-primary-0"))?,
    ) {
        return Err("Slash command suggestions did not render".into());
    }
    view.composer.slash_commands.clear();
    ui.update(&view, &changes, false, true);

    // New-thread chips: project and workspace open their own panels.
    view.composer.is_new_thread = true;
    view.composer.workspace_mode = "worktree".into();
    view.composer.base_branch = Some("main".into());
    view.composer.branches = vec!["main".into(), "release".into()];
    view.sidebar.projects.push(SidebarProjectView {
        id: "fixture-second".into(),
        title: "Another project".into(),
        ..Default::default()
    });
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    ui.update(&view, &Changes::default(), false, true);
    for name in [c"composer-chip-project", c"composer-chip-workspace"] {
        if !is_visible(widget(ui.window, name)?) {
            return Err("A new-thread composer chip was hidden".into());
        }
    }
    let workspace_rows = panel_rows(ChipPanel::Workspace, &view.composer, &view.sidebar);
    if workspace_rows.len() != 4 {
        return Err("The workspace panel did not list both modes and the branches".into());
    }
    ui.open_chip_panel(ChipPanel::Workspace, workspace_rows);
    unsafe { Rdraw_frame() };
    if !is_visible(widget(ui.window, c"composer-panel-row-1")?) {
        return Err("The workspace panel did not render its rows".into());
    }
    ui.close_chip_panel();
    for index in 0..30 {
        view.sidebar.projects.push(SidebarProjectView {
            id: format!("bulk-{index}"),
            title: format!("Bulk project {index}"),
            workspace_root: format!("/tmp/bulk-{index}"),
            icon: ProjectIconView {
                kind: "monogram".into(),
                text: "BP".into(),
                color: "blue".into(),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    let project_rows = panel_rows(ChipPanel::Project, &view.composer, &view.sidebar);
    if project_rows.len() != 32 {
        return Err("The project panel did not list the projects".into());
    }
    ui.open_chip_panel(ChipPanel::Project, project_rows);
    unsafe { Rdraw_frame() };
    let panel_search = widget(ui.window, c"composer-panel-search")?;
    if unsafe { Rwindow_get_focused_widget(ui.window) } != panel_search {
        return Err("Opening the project picker did not focus its search field".into());
    }
    let panel_scroll = widget(ui.window, c"composer-panel-scroll")?;
    let scroll_height = super::widgets::rect(panel_scroll).1;
    if scroll_height <= 0.0 || scroll_height > 241.0 {
        return Err("The project picker was not capped to a compact scrolling list".into());
    }
    if !is_visible(widget(ui.window, c"composer-panel-row-1")?)
        || !is_visible(widget(ui.window, c"composer-panel-icon-0")?)
    {
        return Err("The project panel did not render its rows with icons".into());
    }
    set_fixture_look(&mut ui, false);
    ui.update(&view, &changes, false, false);
    unsafe { Rdraw_frame() };
    for _ in 0..2 {
        ui.update(&view, &Changes::default(), false, false);
        unsafe { Rdraw_frame() };
    }
    save(&output.join("project-picker.png"), ui.window)?;
    ui.set_panel_query("Another");
    unsafe { Rdraw_frame() };
    if ui.panel_row_count() != 1
        || ui.panel_row_label(0).as_deref() != Some("Another project")
        || !is_visible(widget(ui.window, c"composer-panel-icon-0")?)
    {
        return Err("Filtering the project picker did not narrow its rows".into());
    }
    ui.set_panel_query("zzz-no-match");
    unsafe { Rdraw_frame() };
    if ui.panel_row_count() != 0 || !is_visible(widget(ui.window, c"composer-panel")?) {
        return Err("The project picker did not show its empty state".into());
    }
    ui.set_panel_query("");
    unsafe { Rdraw_frame() };
    if ui.panel_row_count() != 32 {
        return Err("Clearing the project search did not restore every project".into());
    }
    ui.close_chip_panel();
    view.sidebar.projects.truncate(2);
    ui.update(
        &view,
        &Changes {
            sidebar: true,
            composer: true,
            ..Default::default()
        },
        false,
        true,
    );

    // Screenshots: plan tint in light and dark, and the narrow layout.
    view.composer.interaction_mode = "plan".into();
    for (name, dark, width, height) in [
        ("composer-plan-light.png", false, 1280, 800),
        ("composer-plan-dark.png", true, 1280, 800),
        ("composer-plan-narrow.png", false, 760, 550),
    ] {
        set_fixture_look(&mut ui, dark);
        unsafe { Rwindow_set_size(ui.window, width, height) };
        ui.update(&view, &changes, false, dark);
        unsafe { Rdraw_frame() };
        for _ in 0..2 {
            ui.update(&view, &Changes::default(), false, dark);
            unsafe { Rdraw_frame() };
        }
        if !is_visible(widget(ui.window, c"composer-chip-plan")?) {
            return Err("The plan chip was hidden in a composer screenshot layout".into());
        }
        save(&output.join(name), ui.window)?;
    }
    set_fixture_look(&mut ui, false);
    Ok(())
}

fn verify_project_icons(mut ui: &mut Ui, output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    use super::{project_icons::IconRequest, widgets::is_visible};
    use std::ffi::CStr;
    use std::io::Cursor;

    let mut view = fixture();
    let delta = Changes {
        sidebar: true,
        ..Default::default()
    };
    let project = &mut view.sidebar.projects[0];
    project.icon.load_key = Some("fixture-icon-revision".into());
    project.icon.project_id = project.id.clone();
    ui.update(&view, &delta, false, true);

    let tile = widget(ui.window, c"project-icon-fixture-project")?;
    let glyph = widget(tile, c"project-icon-glyph")?;
    let image = widget(tile, c"project-icon-image")?;
    if !is_visible(glyph)
        || is_visible(image)
        || unsafe { CStr::from_ptr(Rlabel_get_text(glyph)) } != c"DC"
    {
        return Err("The project monogram was missing while its favicon was being resolved".into());
    }
    let mut resolved = 0;
    ui.prefetch_project_icons(|_| false);
    for _ in 0..2 {
        ui.prefetch_project_icons(|request| {
            if matches!(request, IconRequest::Resolve("fixture-project")) {
                resolved += 1;
            }
            true
        });
    }
    if resolved != 1 {
        return Err("A project icon resolution was lost or duplicated".into());
    }

    let url = "https://fixture.invalid/api/assets/fixture-icon";
    let icon = &mut view.sidebar.projects[0].icon;
    icon.load_key = None;
    icon.image_url = Some(url.into());
    ui.update(&view, &delta, false, true);
    let mut fetched = 0;
    for _ in 0..2 {
        ui.prefetch_project_icons(|request| {
            if matches!(request, IconRequest::Fetch(address) if address == url) {
                fetched += 1;
            }
            true
        });
    }
    if fetched != 1 {
        return Err("A project favicon download was lost or duplicated".into());
    }
    let focused = widget(ui.window, c"fixture-thread")?;
    unsafe { Rwidget_focus(focused) };
    let bounds = horizontal_bounds(tile);
    let mut bytes = Cursor::new(Vec::new());
    let preview = image::RgbaImage::from_fn(24, 24, |x, y| {
        if (x + y) % 12 < 6 {
            image::Rgba([26, 108, 239, 255])
        } else {
            image::Rgba([83, 215, 187, 255])
        }
    });
    preview.write_to(&mut bytes, image::ImageFormat::Png)?;
    if !ui.project_icon_result(url, Some(bytes.get_ref())) {
        return Err("The favicon was ignored while awaiting its image".into());
    }
    ui.update(&view, &delta, false, true);
    if !is_visible(image)
        || is_visible(glyph)
        || horizontal_bounds(tile) != bounds
        || unsafe { Rwindow_get_focused_widget(ui.window) } != focused
    {
        return Err(
            "Loading a favicon changed row layout or focus, or did not replace the monogram".into(),
        );
    }

    for (id, name, kind, text, symbol, color) in [
        ("monogram", "Monogram", "monogram", "DR", "", "green"),
        ("symbol", "Rocket symbol", "symbol", "", "rocket", "rose"),
        ("emoji", "Bee emoji", "emoji", "🐝", "", "orange"),
    ] {
        view.sidebar.projects.push(SidebarProjectView {
            id: id.into(),
            title: name.into(),
            icon: ProjectIconView {
                kind: kind.into(),
                text: text.into(),
                symbol: symbol.into(),
                color: color.into(),
                ..Default::default()
            },
            ..Default::default()
        });
    }
    for (name, dark) in [
        ("project-icons-dark.png", true),
        ("project-icons-light.png", false),
    ] {
        set_fixture_look(&mut ui, dark);
        ui.update(&view, &delta, false, dark);
        unsafe { Rdraw_frame() };
        save(&output.join(name), ui.window)?;
    }
    let failed = "https://fixture.invalid/api/assets/failed-icon";
    view.sidebar.projects[0].icon.image_url = Some(failed.into());
    ui.update(&view, &delta, false, false);
    ui.prefetch_project_icons(|_| true);
    if ui.project_icon_result(url, Some(bytes.get_ref())) || !ui.project_icon_result(failed, None) {
        return Err("A stale project icon was accepted or the failed request was lost".into());
    }
    ui.update(&view, &delta, false, false);
    if !is_visible(glyph) || is_visible(image) {
        return Err("A failed favicon download did not fall back to the monogram".into());
    }

    view.sidebar.grouping = "status".into();
    let mut row = view.sidebar.projects[0].threads[0].clone();
    row.project_icon = view.sidebar.projects[2].icon.clone();
    view.sidebar.sections = vec![SidebarSectionView {
        kind: "running".into(),
        title: "Running".into(),
        count: 1,
        expanded: true,
        rows: vec![row],
        ..Default::default()
    }];
    ui.update(&view, &delta, false, false);
    let thread = widget(ui.window, c"fixture-thread")?;
    if !is_visible(widget(thread, c"project-icon-image")?) {
        return Err("Status-grouped conversations did not show their project icon".into());
    }
    Ok(())
}

fn save(path: &Path, window: Rid) -> Result<(), Box<dyn std::error::Error>> {
    let (mut width, mut height) = (0, 0);
    let pixels = unsafe { Rwindow_capture(window, &mut width, &mut height) };
    if pixels.is_null() || width <= 0 || height <= 0 {
        return Err("Raven returned no frame pixels".into());
    }
    let len = width as usize * height as usize * 4;
    let rgba = unsafe { std::slice::from_raw_parts(pixels, len) };
    let uniform = rgba
        .chunks_exact(4)
        .skip(1)
        .all(|pixel| pixel == &rgba[..4]);
    let result = if uniform {
        Err("Raven returned a uniform frame".into())
    } else {
        image::save_buffer(
            path,
            rgba,
            width as u32,
            height as u32,
            image::ColorType::Rgba8,
        )
        .map_err(Into::into)
    };
    unsafe { Rpixels_free(pixels) };
    result
}

fn verify_settings_projects(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut view = view.clone();
    if view.settings.projects.is_empty() {
        for project in &view.sidebar.projects {
            view.settings
                .projects
                .push(domovoi_core::view::ProjectSettingsView {
                    id: project.id.clone(),
                    title: project.title.clone(),
                    workspace_root: project.workspace_root.clone(),
                    thread_count: project.threads.len() as u32,
                    is_scratch: project.is_scratch,
                    icon: project.icon.clone(),
                    automatic_icon: project.automatic_icon.clone(),
                    ..Default::default()
                });
        }
    }
    ui.workspace
        .select(super::workspace::Pane::Settings, &view, false);
    ui.workspace.set_settings_tab(1, &view, false);
    let changes = Changes {
        settings: true,
        ..Default::default()
    };
    ui.update(&view, &changes, false, false);
    unsafe { Rdraw_frame() };
    save(&output.join("settings-projects.png"), ui.window)?;
    ui.workspace
        .select(super::workspace::Pane::Chat, &view, false);
    ui.update(&view, &changes, false, false);
    Ok(())
}

/// The Bots page: the list with what waits on the owner, then one bot.
fn verify_bots(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::workspace::Pane;
    use domovoi_core::view::{
        BotDetailView, BotItemView, BotRevisionView, BotRowView, BotSuggestionView, BotTaskView,
    };
    let mut view = view.clone();
    let look = domovoi_core::companion::derive("fixture-bot");
    let item = BotItemView {
        item_id: "item".into(),
        number_label: "#3".into(),
        bot_name: "Maintainer".into(),
        item_title: "Flaky test in the release job".into(),
        status_label: "Needs you".into(),
        needs_answer: true,
        question: "Retry it, or quarantine the test until it is fixed?".into(),
        answer_options: vec!["Retry".into(), "Quarantine".into()],
        unseen: true,
        ..Default::default()
    };
    view.bots.rows = vec![BotRowView {
        bot_id: "bot".into(),
        bot_name: "Maintainer".into(),
        look: look.clone(),
        project_name: "raven".into(),
        agent_label: "Claude · Opus 5.6".into(),
        row_line: "Needs you: retry or quarantine?".into(),
        row_tone: "needs_you".into(),
        waiting_on_you: 1,
        ..Default::default()
    }];
    view.bots.inbox = vec![item.clone()];
    ui.workspace.select(Pane::Bots, &view, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    widget(ui.window, c"bot:bot")?;
    save(&output.join("bots.png"), ui.window)?;
    view.bots.detail = Some(BotDetailView {
        bot_id: "bot".into(),
        bot_name: "Maintainer".into(),
        look,
        permission_mode: "full-access".into(),
        home_path: "~/.domovoi/bots/maintainer".into(),
        agent_label: "Claude · Opus 5.6".into(),
        soul_blocks: domovoi_core::markdown::parse("You keep the repository healthy.").into(),
        memory_facts: vec!["- The release job runs on Fridays.".into()],
        revisions: vec![BotRevisionView {
            revision_id: "r1".into(),
            revision_summary: "Added a fact · the bot · 2h".into(),
            diff: "+ - The release job runs on Fridays.".into(),
        }],
        work_items: vec![item],
        bot_suggestions: vec![BotSuggestionView {
            suggestion_id: "s1".into(),
            suggestion_title: "Update the lockfile".into(),
            why: "Two advisories have fixes.".into(),
            suggested_ask: "Run the update and open a pull request.".into(),
            ..Default::default()
        }],
        automations: vec![BotTaskView {
            task_id: "t1".into(),
            task_title: "Morning CI check".into(),
            task_schedule: "Weekdays at 09:00".into(),
            task_enabled: true,
            task_next: "Next Mon 09:00".into(),
            task_last: "Last run done · 2h".into(),
            ..Default::default()
        }],
        past: vec![domovoi_core::view::BotPastView {
            past_thread_id: "old".into(),
            past_title: "Morning CI check".into(),
            past_said: "All green.".into(),
            past_state: "Done".into(),
            past_age: "2h".into(),
        }],
        look_every: "mornings".into(),
        ..Default::default()
    });
    ui.update(
        &view,
        &Changes {
            bots: true,
            ..Default::default()
        },
        false,
        true,
    );
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    widget(ui.window, c"bot-back")?;
    save(&output.join("bot.png"), ui.window)?;
    // The form opens and closes as the core says.
    let choice = |value: &str, label: &str| domovoi_core::view::ChoiceView {
        value: value.into(),
        label: label.into(),
    };
    let only_bots = Changes {
        bots: true,
        ..Default::default()
    };
    view.bots.form = Some(domovoi_core::view::BotFormView {
        form_look: domovoi_core::companion::derive("new-bot"),
        form_permissions: vec![choice("full-access", "Full access")],
        form_permission: "full-access".into(),
        form_projects: vec![choice("", "None"), choice("raven", "raven")],
        form_project: "raven".into(),
        form_blocked: "Claude isn't signed in.".into(),
        ..Default::default()
    });
    ui.update(&view, &only_bots, false, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    let form = ui.bot_dialogs.root().ok_or("The bot form did not open")?;
    save(&output.join("bot-form.png"), ui.window)?;
    let (_, top, _, height) = widget_rect(form);
    let (_, button, _, tall) = widget_rect(widget(form, c"bot-save")?);
    if button + tall > top + height {
        return Err("The bot form's button is outside of it".into());
    }
    if ui.bot_dialogs.save().is_some() {
        return Err("A bot without a name was saved".into());
    }
    super::widgets::set_input(widget(form, c"bot-name")?, "Andrzej");
    match ui.bot_dialogs.save() {
        Some(domovoi_core::Event::Bots {
            action:
                domovoi_core::bots::BotAction::SaveForm {
                    name, project_id, ..
                },
        }) if name == "Andrzej" && project_id == "raven" => {}
        _ => return Err("The bot form did not send what it holds".into()),
    }
    view.bots.form = None;
    ui.update(&view, &only_bots, false, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    if ui.bot_dialogs.root().is_some() {
        return Err("The bot form stayed open".into());
    }
    ui.workspace.select(Pane::Chat, &view, true);
    Ok(())
}

fn model_services_fixture() -> ModelServicesView {
    let agent =
        |driver: &str, name: &str, status: &str, message: &str, default: bool| ServiceAgentView {
            driver: driver.into(),
            agent: name.into(),
            available: true,
            status: status.into(),
            message: message.into(),
            is_default: default,
            ..Default::default()
        };
    let model = |id: &str, label: &str| ServiceModelRowView {
        id: id.into(),
        label: label.into(),
        in_draft: true,
        ..Default::default()
    };
    let choice = |id: &str, label: &str, enabled: bool| ServiceDefaultChoiceView {
        service_id: id.into(),
        label: label.into(),
        enabled,
        reason: if enabled {
            String::new()
        } else {
            "Test it first.".into()
        },
    };
    ModelServicesView {
        loaded: true,
        detected: vec![],
        detecting: false,
        detect_message: String::new(),
        services: vec![
            ServiceRowView {
                id: "deepseek".into(),
                label: "DeepSeek".into(),
                preset_label: "DeepSeek".into(),
                agents: vec![
                    agent("claudeAgent", "Claude Code", "ready", "", true),
                    agent(
                        "codex",
                        "Codex",
                        "failed",
                        "DeepSeek rejected the API key.",
                        false,
                    ),
                ],
                key_saved: true,
                key_required: true,
                models: vec![
                    model("deepseek-flash", "Flash"),
                    model("deepseek-v4-pro", "V4 Pro"),
                ],
                balance: Some(ProviderBalanceView {
                    service_id: "deepseek".into(),
                    provider: "DeepSeek".into(),
                    observed: true,
                    usable: true,
                    amounts: vec![ProviderBalanceAmountView {
                        currency: "USD".into(),
                        total: "12.40".into(),
                        ..Default::default()
                    }],
                    checked: "2 min ago".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
            ServiceRowView {
                id: "lab".into(),
                label: "Lab vLLM".into(),
                preset_label: "Self-hosted (Responses API)".into(),
                agents: vec![agent("codex", "Codex", "untested", "", false)],
                models: vec![model("qwen3-coder", "qwen3-coder")],
                preset_updated: true,
                ..Default::default()
            },
            ServiceRowView {
                id: "zai".into(),
                label: "Z.ai (GLM)".into(),
                preset_label: "Z.ai (GLM)".into(),
                agents: vec![agent("claudeAgent", "Claude Code", "ready", "", false)],
                key_saved: true,
                key_required: true,
                models: vec![model("glm-5.4", "GLM-5.4")],
                usage: Some(ProviderPlanUsageView {
                    service_id: "zai".into(),
                    provider: "Z.ai (GLM)".into(),
                    plan: "max".into(),
                    observed: true,
                    windows: vec![
                        ProviderPlanUsageWindowView {
                            label: "5-hour quota".into(),
                            percent: "42.5%".into(),
                            resets: "in 2h".into(),
                        },
                        ProviderPlanUsageWindowView {
                            label: "Weekly quota".into(),
                            percent: "0%".into(),
                            resets: "in 4d".into(),
                        },
                    ],
                    mcp_tools: Some(ProviderPlanUsageAllowanceView {
                        label: "MCP tool allowance".into(),
                        percent: "28%".into(),
                    }),
                    checked: "5m".into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
            ServiceRowView {
                id: "zai-team".into(),
                label: "Z.ai (team key)".into(),
                preset_label: "Z.ai (GLM)".into(),
                agents: vec![agent("codex", "Codex", "ready", "", false)],
                key_saved: true,
                key_required: true,
                models: vec![model("glm-5.4", "GLM-5.4")],
                usage: Some(ProviderPlanUsageView {
                    service_id: "zai-team".into(),
                    provider: "Z.ai (team key)".into(),
                    observed: true,
                    checked: "12m".into(),
                    issue: "Could not refresh the plan usage. The report shown is out of date."
                        .into(),
                    ..Default::default()
                }),
                ..Default::default()
            },
        ],
        presets: [
            "DeepSeek",
            "Z.ai (GLM)",
            "Self-hosted (Anthropic API)",
            "Self-hosted (Responses API)",
            "Custom",
        ]
        .iter()
        .map(|label| ServicePresetView {
            id: label.to_lowercase(),
            label: (*label).into(),
            ..Default::default()
        })
        .collect(),
        defaults: vec![
            ServiceDefaultView {
                driver: "claudeAgent".into(),
                agent: "Claude Code".into(),
                service_id: "deepseek".into(),
                choices: vec![
                    choice("", "Claude Code's own", true),
                    choice("deepseek", "DeepSeek", true),
                ],
            },
            ServiceDefaultView {
                driver: "codex".into(),
                agent: "Codex".into(),
                service_id: String::new(),
                choices: vec![
                    choice("", "Codex's own", true),
                    choice("deepseek", "DeepSeek", false),
                    choice("lab", "Lab vLLM", false),
                ],
            },
        ],
        editor: None,
    }
}

/// The Providers pane with model services, then the service editor with a
/// failed check and listed models.
fn verify_model_services(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut view = view.clone();
    view.settings.services = model_services_fixture();
    let changes = Changes {
        settings: true,
        ..Default::default()
    };
    ui.workspace
        .select(super::workspace::Pane::Providers, &view, false);
    ui.update(&view, &changes, false, false);
    unsafe { Rdraw_frame() };
    save(&output.join("providers-model-services.png"), ui.window)?;
    let list = widget(ui.window, c"providers-scroll")?;
    unsafe { Rscroll_box_set_offset(list, 0.0, 480.0) };
    unsafe { Rdraw_frame() };
    save(
        &output.join("providers-model-services-lower.png"),
        ui.window,
    )?;

    view.settings.services.editor = Some(ServiceEditorView {
        title: "Add Z.ai (GLM)".into(),
        preset_label: "Z.ai (GLM)".into(),
        description: "GLM models through Z.ai's Anthropic and Responses APIs.".into(),
        key_url: "https://z.ai/manage-apikey/apikey-list".into(),
        label: "Z.ai (GLM)".into(),
        use_claude: true,
        claude_url: "https://api.z.ai/api/anthropic".into(),
        claude_auth: "bearer".into(),
        claude_model: "glm-5.4".into(),
        claude_small_model: "glm-5.4-air".into(),
        use_codex: true,
        codex_url: "https://api.z.ai/api/v1".into(),
        models: vec![ServiceModelRowView {
            id: "glm-5.4".into(),
            label: "GLM 5.4".into(),
            in_draft: true,
            ..Default::default()
        }],
        credential_policy: "required".into(),
        note: "The key is sent to the server once and kept there.".into(),
        problems: vec!["Enter the API key.".into()],
        checks: vec![ServiceCheckView {
            driver: "codex".into(),
            agent: "Codex".into(),
            ok: false,
            message: "Z.ai rejected the API key.".into(),
        }],
        discovered: vec![
            ServiceModelRowView {
                id: "glm-5.4".into(),
                in_draft: true,
                ..Default::default()
            },
            ServiceModelRowView {
                id: "glm-5.4-air".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    ui.update(&view, &changes, false, false);
    unsafe { Rdraw_frame() };
    save(&output.join("providers-service-editor.png"), ui.window)?;
    let editor = widget(ui.window, c"service-editor-scroll")?;
    unsafe { Rscroll_box_set_offset(editor, 0.0, 5000.0) };
    unsafe { Rdraw_frame() };
    save(
        &output.join("providers-service-editor-lower.png"),
        ui.window,
    )?;

    view.settings.services.editor = None;
    ui.update(&view, &changes, false, false);
    ui.workspace
        .select(super::workspace::Pane::Chat, &view, false);
    ui.update(&view, &changes, false, false);
    Ok(())
}

/// The Models pane: a section per provider and service, with a button for
/// each change and a place kept by the focused button as its row moves.
fn verify_models_pane(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let row = |instance: &str, service: &str, model: &str, name: &str| ModelRowView {
        option: ModelOption {
            instance_id: instance.into(),
            model: model.into(),
            label: name.into(),
            model_service_id: Some(service.into()),
            model_service_revision: Some(1),
        },
        name: name.into(),
        ..Default::default()
    };
    let group = |service: &str, title: &str, models: Vec<ModelRowView>| ModelPrefGroupView {
        key: format!("claudeAgent{service}"),
        instance_id: "claudeAgent".into(),
        service_id: service.trim_start_matches('@').into(),
        title: title.into(),
        status: "ready".into(),
        hidden_count: models.iter().filter(|m| m.hidden).count() as u32,
        models,
        ..Default::default()
    };
    let mut opus = row("claudeAgent", "native", "claude-opus-5-5", "Opus 5.5");
    opus.favorite = true;
    let mut starred = opus.clone();
    starred.detail = "Claude Code".into();
    let mut air = row("claudeAgent", "zai", "glm-5.4-air", "GLM 5.4 Air");
    air.hidden = true;
    let mut view = view.clone();
    view.settings.models = ModelsSettingsView {
        favorites: vec![starred],
        custom_group_order: true,
        groups: vec![
            group(
                "",
                "Claude Code",
                vec![
                    opus,
                    row("claudeAgent", "native", "claude-haiku-5-5", "Haiku 5.5"),
                ],
            ),
            group(
                "@zai",
                "Claude Code · Z.ai (GLM)",
                vec![row("claudeAgent", "zai", "glm-5.4", "GLM 5.4"), air],
            ),
            ModelPrefGroupView {
                key: "antigravity".into(),
                instance_id: "antigravity".into(),
                title: "Antigravity".into(),
                status: "warning".into(),
                message: "Sign in to list its models.".into(),
                ..Default::default()
            },
        ],
        ..Default::default()
    };
    let changes = Changes {
        settings: true,
        ..Default::default()
    };
    ui.workspace
        .select(super::workspace::Pane::Models, &view, false);
    ui.update(&view, &changes, false, false);
    unsafe { Rdraw_frame() };
    save(&output.join("models.png"), ui.window)?;

    ui.actions();
    let down = c"models-down:claudeAgent@zai:claudeAgent:zai:glm-5.4";
    unsafe {
        Rwidget_focus(widget(ui.window, down)?);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
        Rdraw_frame();
    }
    if !ui.actions().iter().any(|action| {
        matches!(action, Action::Core(event) if matches!(&**event,
            Event::MoveModel { service_id, model, to: 1, .. }
            if service_id == "zai" && model == "glm-5.4"))
    }) {
        return Err("Move down did not ask to move the model".into());
    }
    view.settings.models.groups[1].models.swap(0, 1);
    view.settings.models.groups[1].custom_order = true;
    ui.update(&view, &changes, false, false);
    unsafe { Rdraw_frame() };
    // Last now, so the button is off; the eye of the same row still works.
    if unsafe { Rwidget_is_enabled(widget(ui.window, down)?) } != 0 {
        return Err("The last model can still be moved down".into());
    }

    ui.workspace.toggle_model_section("claudeAgent");
    unsafe { Rdraw_frame() };
    let eye = c"models-eye:claudeAgent:claudeAgent:native:claude-haiku-5-5";
    if unsafe { Rwidget_find(ui.window, eye.as_ptr()) } != R_INVALID_ID {
        return Err("A folded section kept its models".into());
    }
    save(&output.join("models-folded.png"), ui.window)?;
    ui.workspace.toggle_model_section("claudeAgent");
    ui.workspace
        .select(super::workspace::Pane::Chat, &view, false);
    ui.update(&view, &changes, false, false);
    Ok(())
}

fn verify_icon_editor(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let Some(project) = view.sidebar.projects.first() else {
        return Ok(());
    };
    let actions = ui.action_queue();
    ui.icon_editor.open(
        ui.window,
        &project.id,
        &project.title,
        &project.icon,
        &project.automatic_icon,
        &view.connection.active_environment_id,
        true,
        false,
        &actions,
    );
    let changes = Changes::default();
    ui.update(view, &changes, false, false);
    unsafe { Rdraw_frame() };
    ui.icon_editor.set_kind("symbol", &actions, view);
    ui.icon_editor.pick_symbol("rocket", &actions);
    ui.icon_editor.pick_color("blue", &actions);
    ui.update(view, &changes, false, false);
    unsafe { Rdraw_frame() };
    save(&output.join("icon-editor.png"), ui.window)?;
    ui.icon_editor.set_kind("emoji", &actions, view);
    ui.icon_editor.pick_emoji("🚀", &actions);
    ui.update(view, &changes, false, false);
    unsafe { Rdraw_frame() };
    ui.icon_editor.dismiss(true);
    ui.update(view, &changes, false, false);
    Ok(())
}

fn verify_edit_diff(
    ui: &mut Ui,
    view: &mut ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::widgets::{is_visible, rect};
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.items.retain(|item| item.id != "fixture-edit");
    page.items.push(std::sync::Arc::new(ItemView {
        id: "fixture-edit".into(),
        kind: "file_change".into(),
        verb: "Edited".into(),
        title: "main.rs".into(),
        subtitle: "src".into(),
        badge: "+2 −1".into(),
        collapsed: true,
        expandable: true,
        icon: "edit".into(),
        diff: Some(std::sync::Arc::new(DiffFileView {
            path: "src/main.rs".into(),
            additions: 2,
            deletions: 1,
            hunks: vec![DiffHunkView {
                header: "@@ -1,3 +1,4 @@".into(),
                lines: vec![
                    DiffLineView {
                        kind: DiffLineKind::Del,
                        text: "let old = 1;".into(),
                        ..Default::default()
                    },
                    DiffLineView {
                        kind: DiffLineKind::Add,
                        text: "let new = 2;".into(),
                        ..Default::default()
                    },
                    DiffLineView {
                        kind: DiffLineKind::Ctx,
                        text: "let kept = 3;".into(),
                        ..Default::default()
                    },
                    DiffLineView {
                        kind: DiffLineKind::Add,
                        text: ("let very_long_line = \"".to_owned() + &"wrap ".repeat(40) + "\";")
                            .into(),
                        ..Default::default()
                    },
                ],
            }],
            ..Default::default()
        })),
        ..Default::default()
    }));
    let changes = Changes {
        thread_order: true,
        ..Default::default()
    };
    ui.update(view, &changes, false, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
        ui.update(view, &Changes::default(), false, true);
    }
    let diff = widget(ui.window, c"transcript-diff-fixture-edit")?;
    if is_visible(diff) {
        return Err("A folded edit showed its diff before it was opened".into());
    }
    if ui
        .transcript(false)
        .toggle("fixture-edit".into())
        .as_deref()
        != Some("fixture-edit")
    {
        return Err("Opening an edit did not ask the core for its full diff".into());
    }
    ui.update(view, &Changes::default(), false, true);
    for _ in 0..2 {
        unsafe { Rdraw_frame() };
        ui.update(view, &Changes::default(), false, true);
    }
    if !is_visible(diff) {
        return Err("Opening an edit did not show its inline diff".into());
    }
    let (_, height) = rect(diff);
    if height < 60.0 {
        return Err("The inline diff did not render its wrapped lines".into());
    }
    let (scroll_x, scroll_width) = horizontal_bounds(widget(ui.window, c"transcript-scroll")?);
    let (diff_x, diff_width) = horizontal_bounds(diff);
    if diff_x < scroll_x - 1.0 || diff_x + diff_width > scroll_x + scroll_width + 1.0 {
        return Err("The inline diff widened the transcript".into());
    }
    if ui.transcript(false).toggle("fixture-edit".into()).is_some() {
        return Err("Closing an edit asked for its diff again".into());
    }
    if ui.transcript(false).toggle("fixture-edit".into()).is_some() {
        return Err("Reopening an edit asked for its diff again".into());
    }
    unsafe { Rdraw_frame() };
    save(&output.join("edit-diff.png"), ui.window)?;
    let copied = press(ui, c"copy-lines:fixture-edit")?;
    if !sends(
        &copied,
        |event| matches!(event, Event::CopyChangedLines { item_id } if item_id == "fixture-edit"),
    ) {
        return Err("An edit's changed lines were not copied".into());
    }
    // A row asked for before it loaded opens once it is there.
    ui.transcript(false).reveal("late".into());
    ui.update(view, &Changes::default(), false, true);
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    let mut late = ItemView::clone(page.items.last().ok_or("The fixture has no rows")?);
    late.id = "late".into();
    page.items.push(std::sync::Arc::new(late));
    ui.update(view, &changes, false, true);
    unsafe { Rdraw_frame() };
    let opened = is_visible(widget(ui.window, c"transcript-diff-late")?);
    let page = view.thread.as_mut().ok_or("Missing fixture thread")?;
    page.items.retain(|item| item.id != "late");
    ui.update(view, &changes, false, true);
    unsafe { Rdraw_frame() };
    if !opened {
        return Err("A row asked for before it loaded did not open".into());
    }
    Ok(())
}

fn verify_git_diffs(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::workspace::Pane;
    let mut view = view.clone();
    let changed = |path: &str, insertions| ChangedFileView {
        path: path.into(),
        insertions,
        deletions: 1,
    };
    let state = |path: &str| GitFileDiffView {
        path: path.into(),
        expanded: true,
        ..Default::default()
    };
    view.panel.git = GitPanelView {
        is_repo: true,
        branch: Some("main".into()),
        changed_files: vec![
            changed("src/main.rs", 1),
            changed("src/lib.rs", 1),
            changed("logo.png", 0),
        ],
        ..Default::default()
    };
    ui.workspace.select(Pane::Git, &view, true);
    unsafe { Rdraw_frame() };
    if widget(ui.window, c"git-diff:src/main.rs").is_ok() {
        return Err("A changed file showed its diff before it was opened".into());
    }
    let toggle = widget(ui.window, c"git-file:src/main.rs")?;
    unsafe {
        Rwidget_focus(toggle);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
        Rdraw_frame();
    }
    if !ui.actions().iter().any(|action| {
        matches!(action, Action::Core(event) if matches!(&**event,
            Event::SetGitFileExpanded { path, expanded: true } if path == "src/main.rs"))
    }) {
        return Err("Opening a changed file did not ask the core for its diff".into());
    }

    // The number of files stays the same: the pane has to redraw all the same.
    view.panel.git.file_diffs = vec![
        GitFileDiffView {
            file: Some(DiffFileView {
                path: "src/main.rs".into(),
                additions: 1,
                deletions: 1,
                hunks: vec![DiffHunkView {
                    header: "@@ -1 +1 @@".into(),
                    lines: vec![
                        DiffLineView {
                            kind: DiffLineKind::Del,
                            text: "let old = 1;".into(),
                            ..Default::default()
                        },
                        DiffLineView {
                            kind: DiffLineKind::Add,
                            text: "let new = 2;".into(),
                            ..Default::default()
                        },
                    ],
                }],
                ..Default::default()
            }),
            truncated: true,
            ..state("src/main.rs")
        },
        GitFileDiffView {
            error: Some("The server could not read this file.".into()),
            ..state("src/lib.rs")
        },
        GitFileDiffView {
            file: Some(DiffFileView {
                path: "logo.png".into(),
                change: DiffChangeKind::Binary,
                ..Default::default()
            }),
            ..state("logo.png")
        },
    ];
    let changes = Changes {
        panel: true,
        ..Default::default()
    };
    ui.update(&view, &changes, false, true);
    for _ in 0..2 {
        unsafe { Rdraw_frame() };
    }
    widget(ui.window, c"git-diff:src/main.rs")?;
    if unsafe { Rwindow_get_focused_widget(ui.window) }
        != widget(ui.window, c"git-file:src/main.rs")?
    {
        return Err("Opening a changed file lost the keyboard focus".into());
    }
    save(&output.join("git-diffs.png"), ui.window)?;
    let retry = widget(ui.window, c"git-retry:src/lib.rs")?;
    unsafe {
        Rwidget_focus(retry);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
        Rdraw_frame();
    }
    if !ui.actions().iter().any(|action| {
        matches!(action, Action::Core(event) if matches!(&**event,
            Event::ReloadGitFileDiff { path } if path == "src/lib.rs"))
    }) {
        return Err("Retry did not ask for the file's diff again".into());
    }
    ui.workspace.select(Pane::Chat, &view, true);
    unsafe { Rdraw_frame() };
    Ok(())
}

/// Presses Enter on a widget and returns the actions that queued.
fn press(ui: &mut Ui, name: &std::ffi::CStr) -> Result<Vec<Action>, Box<dyn std::error::Error>> {
    ui.actions();
    let target = widget(ui.window, name).or_else(|missing| {
        // A dialog isn't part of the window's own content.
        let target = ui
            .pull_request
            .root()
            .or_else(|| ui.palette.root())
            .or_else(|| ui.usage_details.root())
            .map_or(R_INVALID_ID, |root| unsafe {
                Rwidget_find(root, name.as_ptr())
            });
        if target == R_INVALID_ID {
            Err(missing)
        } else {
            Ok(target)
        }
    })?;
    unsafe {
        Rwidget_focus(target);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
        Rdraw_frame();
    }
    Ok(ui.actions())
}

/// The palette's list, its keys, and that a new mode starts a new search.
fn verify_palette(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut view = view.clone();
    let none = Changes::default();
    let item =
        |id: &str, kind: &str, title: &str, subtitle: &str, shortcut: &str| PaletteItemView {
            item_look: None,
            id: id.into(),
            kind: kind.into(),
            title: title.into(),
            subtitle: subtitle.into(),
            shortcut: shortcut.into(),
        };
    view.palette = Some(PaletteView {
        items: vec![
            item("action:new-thread", "action", "New thread", "", "⌘N"),
            item("action:git", "action", "Show Git", "", "⌥⌘G"),
            item(
                "thread:fixture-thread",
                "thread",
                "Review Raven navigation",
                "Desktop client",
                "",
            ),
        ],
        highlighted: 1,
        mode: "commands".into(),
        placeholder: "Search commands and threads".into(),
        ..Default::default()
    });
    ui.update(&view, &none, false, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("palette.png"), ui.window)?;
    let root = ui.palette.root().ok_or("The palette did not open")?;
    let field = widget(root, super::palette::FIELD)?;
    if unsafe { Rwindow_get_focused_widget(ui.window) } != field {
        return Err("The palette's search field did not take the keyboard".into());
    }
    let key = |ui: &mut Ui, key| {
        ui.actions();
        unsafe {
            Rwindow_inject_key(ui.window, key, 1, 0);
            Rwindow_inject_key(ui.window, key, 0, 0);
            Rdraw_frame();
        }
        ui.actions()
    };
    if !sends(&key(ui, R_KEY_DOWN), |event| {
        matches!(event, Event::MovePalette { delta: 1 })
    }) || !sends(&key(ui, R_KEY_UP), |event| {
        matches!(event, Event::MovePalette { delta: -1 })
    }) {
        return Err("The arrow keys did not move through the palette".into());
    }
    if !key(ui, R_KEY_ENTER)
        .iter()
        .any(|action| matches!(action, Action::RunPaletteItem(id) if id.is_empty()))
    {
        return Err("Enter did not run the highlighted command".into());
    }
    if !key(ui, R_KEY_ESCAPE)
        .iter()
        .any(|action| matches!(action, Action::PaletteBack))
        || ui
            .palette
            .root()
            .is_none_or(|root| !super::widgets::valid(root))
    {
        return Err("Escape bypassed the palette's own way back".into());
    }
    ui.actions();
    unsafe {
        Rwindow_inject_text(ui.window, c"gi".as_ptr());
        Rdraw_frame();
    }
    if !sends(
        &ui.actions(),
        |event| matches!(event, Event::SetPaletteQuery { query } if query == "gi"),
    ) {
        return Err("Typing did not search the palette".into());
    }
    let palette = view.palette.as_mut().expect("the palette is open");
    palette.mode = "files".into();
    palette.placeholder = "Go to file".into();
    palette.items.clear();
    ui.update(&view, &none, false, true);
    unsafe { Rdraw_frame() };
    if !super::widgets::input_text(field).is_empty() {
        return Err("Going to files kept the command search".into());
    }
    if !says(root, "Type to search this project.") {
        return Err("An empty file search did not say what to do".into());
    }
    view.palette = None;
    ui.update(&view, &none, false, true);
    unsafe { Rdraw_frame() };
    if ui.palette.root().is_some() {
        return Err("The palette stayed open after the core closed it".into());
    }
    ui.actions();
    Ok(())
}

/// What a thread's row shows beside its title, and the terminals that wait.
fn verify_sidebar_marks(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut view = view.clone();
    let row = &mut view.sidebar.projects[0].threads[0];
    row.status_label.clear();
    row.status = "idle".into();
    row.age = "5m".into();
    row.scheduled_task_count = 2;
    row.in_worktree = true;
    row.issue_badge = Some("ENG-4".into());
    row.pull_request = "#12".into();
    row.pull_request_state = "open".into();
    view.sidebar.terminal_attention = vec![TerminalDetailView {
        instance_id: "terminal-instance".into(),
        thread_id: "fixture-thread".into(),
        terminal_id: "terminal-1".into(),
        label: "Shell".into(),
        cwd: "/work/desktop/client".into(),
        ..Default::default()
    }];
    let changes = Changes {
        sidebar: true,
        ..Default::default()
    };
    ui.update(&view, &changes, false, true);
    for _ in 0..3 {
        ui.update(&view, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    save(&output.join("sidebar-marks.png"), ui.window)?;
    let content = unsafe { Rwindow_get_content(ui.window) };
    for text in ["ENG-4", "#12", "Terminal activity", "Shell"] {
        if !says(content, text) {
            return Err(format!("The sidebar did not show {text}").into());
        }
    }
    Ok(())
}

/// Where a connection stands, and the count to the next attempt.
fn verify_server_menu(ui: &mut Ui, view: &ViewModel) -> Result<(), Box<dyn std::error::Error>> {
    let mut view = view.clone();
    view.connection.state = "reconnecting".into();
    view.connection.server_changed = true;
    view.connection.showing_saved = true;
    ui.update(
        &view,
        &Changes {
            connection: true,
            ..Default::default()
        },
        false,
        true,
    );
    ui.retry_in(7);
    unsafe { Rdraw_frame() };
    let content = unsafe { Rwindow_get_content(ui.window) };
    if !says(content, "Reconnecting in 7 s") {
        return Err("The next connection attempt was not counted down".into());
    }
    widget(ui.window, c"connection-menu")?;
    Ok(())
}

/// Background work, the running step, subagents, issues, matches and diagrams.
fn verify_transcript_extras(
    ui: &mut Ui,
    before: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let mut view = before.clone();
    let thread = view.thread.as_mut().ok_or("The fixture has no thread")?;
    thread.working = true;
    thread.working_since_ms = jiff::Timestamp::now().as_millisecond() - 125_000;
    thread.working_activity = Some(WorkingActivityView {
        kind: Some("command".into()),
        step_item_id: Some("subagent".into()),
    });
    thread.background_tasks = vec![BackgroundTaskView {
        id: "background".into(),
        label: "Watch the build".into(),
        status: "running".into(),
        child_thread_id: Some("child".into()),
        kind: "subagent".into(),
        progress: None,
        running: true,
        ..Default::default()
    }];
    let source = "graph TD; A-->B";
    let reply = |id: &str, text: &str, checkpoint: CheckpointView| {
        std::sync::Arc::new(ItemView {
            id: id.into(),
            kind: "assistant".into(),
            blocks: std::sync::Arc::new(vec![MarkdownBlock {
                kind: "paragraph".into(),
                text: text.into(),
                ..Default::default()
            }]),
            turn_end: Some(Box::new(TurnEndView {
                reply_id: id.into(),
                can_fork: true,
                started_ms: 0,
                duration_ms: 65_000,
                checkpoint: Some(checkpoint),
            })),
            ..Default::default()
        })
    };
    thread.items = vec![
        std::sync::Arc::new(ItemView {
            id: "worked".into(),
            kind: "command".into(),
            verb: "Ran".into(),
            title: "cargo test".into(),
            mono: true,
            collapsed: true,
            fold: "work-r1".into(),
            fold_summary: "Worked for 1m 05s".into(),
            ..Default::default()
        }),
        reply(
            "changed",
            "The tests pass.",
            CheckpointView {
                id: "cp1".into(),
                label: "Turn 1".into(),
                files_changed: 2,
                additions: 12,
                deletions: 3,
                can_revert: true,
                files: vec![
                    ChangedFileView {
                        path: "src/lib.rs".into(),
                        insertions: 10,
                        deletions: 3,
                    },
                    ChangedFileView {
                        path: "tests/turns.rs".into(),
                        insertions: 2,
                        deletions: 0,
                    },
                ],
                diff_source: "turn:1".into(),
                ..Default::default()
            },
        ),
        reply(
            "unchanged",
            "Nothing left to change.",
            CheckpointView {
                id: "cp2".into(),
                label: "Turn 2".into(),
                can_revert: true,
                ..Default::default()
            },
        ),
        std::sync::Arc::new(ItemView {
            id: "asked".into(),
            kind: "user".into(),
            text: "Work on this issue".into(),
            find_matches: 2,
            issue_card: Some(Box::new(IssueCardView {
                issue_label: "owner/repo#4".into(),
                issue_url: "https://example.com/4".into(),
            })),
            ..Default::default()
        }),
        std::sync::Arc::new(ItemView {
            id: "drawn".into(),
            kind: "assistant".into(),
            blocks: std::sync::Arc::new(vec![MarkdownBlock {
                kind: "code".into(),
                language: "mermaid".into(),
                text: source.into(),
                fence_closed: true,
                ..Default::default()
            }]),
            ..Default::default()
        }),
        std::sync::Arc::new(ItemView {
            id: "failed-command".into(),
            kind: "command".into(),
            verb: "Ran".into(),
            title: "just check".into(),
            mono: true,
            exit_code: Some(2),
            collapsed: true,
            ..Default::default()
        }),
        std::sync::Arc::new(ItemView {
            id: "subagent".into(),
            kind: "subagent".into(),
            title: "Read the docs".into(),
            can_stop: true,
            child_thread_id: "child".into(),
            ..Default::default()
        }),
    ];
    ui.actions();
    let changes = Changes {
        thread_header: true,
        thread_order: true,
        ..Default::default()
    };
    ui.update(&view, &changes, true, true);
    let asked = ui.actions();
    let key = asked.iter().find_map(|action| match action {
        Action::Core(event) => match &**event {
            Event::LoadDiagram {
                key,
                source: sent,
                dark: true,
            } if sent == source => Some(key.clone()),
            _ => None,
        },
        _ => None,
    });
    let key = key.ok_or("A Mermaid block was not sent to be drawn")?;
    view.diagrams = vec![DiagramView {
        key,
        failed: true,
        ..Default::default()
    }];
    for _ in 0..4 {
        ui.update(&view, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    save(&output.join("transcript-extras.png"), ui.window)?;
    if sends(&ui.actions(), |event| {
        matches!(event, Event::LoadDiagram { .. })
    }) {
        return Err("A diagram that failed was asked for again".into());
    }
    let content = unsafe { Rwindow_get_content(ui.window) };
    for text in [
        "owner/repo#4",
        "2 matches",
        "The server couldn't draw this diagram",
        "exit 2",
        "Tasks · 1 running · Inspect",
        "Watch the build · running",
    ] {
        if !says(content, text) {
            return Err(format!("The transcript did not show “{text}”").into());
        }
    }
    verify_turn_end(ui, &view, output)?;
    let stopped = press(ui, c"row-chip:Stop")?;
    if !sends(
        &stopped,
        |event| matches!(event, Event::StopSubagent { subagent_id } if subagent_id == "subagent"),
    ) {
        return Err("Stop did not reach the subagent".into());
    }
    let shown = press(ui, c"working-activity")?;
    if !shown
        .iter()
        .any(|action| matches!(action, Action::RevealWorkingStep(false)))
    {
        return Err("The running step could not be shown".into());
    }
    ui.transcript(false).reveal_working_step();
    ui.update(&view, &Changes::default(), false, true);
    unsafe { Rdraw_frame() };
    // The next checks start from the plain conversation.
    ui.update(before, &changes, true, true);
    for _ in 0..4 {
        ui.update(before, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    ui.actions();
    Ok(())
}

/// A finished turn: its work under one line, and the line that closes it.
fn verify_turn_end(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    let content = unsafe { Rwindow_get_content(ui.window) };
    let settle = |ui: &mut Ui| {
        for _ in 0..3 {
            ui.update(view, &Changes::default(), false, true);
            unsafe { Rdraw_frame() };
        }
    };
    if !says(content, "Worked for 1m 05s") || says(content, "cargo test") {
        return Err("A finished turn's work was not folded".into());
    }
    let opened = press(ui, c"fold:work-r1")?;
    let Some(Action::ToggleActivityGroup { id, .. }) = opened
        .iter()
        .find(|action| matches!(action, Action::ToggleActivityGroup { .. }))
    else {
        return Err("The fold does not open".into());
    };
    ui.transcript(false).toggle_group(id.clone());
    settle(ui);
    if !says(content, "cargo test") {
        return Err("Opening the fold did not show the work".into());
    }
    if !says(content, "2 files") || !says(content, "+12") || !says(content, "−3") {
        return Err("The turn's end does not say what it changed".into());
    }
    let listed = press(ui, c"turn-files:changed")?;
    let Some(Action::ToggleTurnFiles { id, .. }) = listed
        .iter()
        .find(|action| matches!(action, Action::ToggleTurnFiles { .. }))
    else {
        return Err("The turn's files cannot be listed".into());
    };
    ui.transcript(false).toggle_files(id.clone());
    settle(ui);
    if !says(content, "src/lib.rs") || !says(content, "tests/turns.rs") {
        return Err("The turn's files were not listed".into());
    }
    let scroll = widget(ui.window, c"transcript-scroll")?;
    unsafe { Rscroll_box_set_offset(scroll, 0.0, 0.0) };
    settle(ui);
    save(&output.join("turn-end.png"), ui.window)?;
    let copied = press(ui, c"turn-copy:changed")?;
    if !copied
        .iter()
        .any(|action| matches!(action, Action::CopyMessage { id, .. } if id == "changed"))
    {
        return Err("The turn's end does not copy its reply".into());
    }
    let forked = press(ui, c"turn-git-branch:changed")?;
    if !sends(
        &forked,
        |event| matches!(event, Event::ForkFromItem { item_id } if item_id == "changed"),
    ) {
        return Err("The turn's end does not fork from its reply".into());
    }
    // A turn that changed no files can still be gone back to.
    widget(ui.window, c"turn-more:unchanged")?;
    if widget(ui.window, c"turn-files:unchanged").is_ok() {
        return Err("A turn without changes lists files".into());
    }
    Ok(())
}

/// An artifact's file opens as text and leads back to the list.
fn verify_artifact_file(ui: &mut Ui, view: &ViewModel) -> Result<(), Box<dyn std::error::Error>> {
    use super::workspace::Pane;
    let mut view = view.clone();
    let panel = Changes {
        panel: true,
        ..Default::default()
    };
    view.panel.files.artifact_preview = Some(FilePreviewView {
        path: "web/report.html".into(),
        text: "<h1>Report</h1>".into(),
        ..Default::default()
    });
    ui.workspace.select(Pane::Artifacts, &view, true);
    ui.update(&view, &panel, false, true);
    unsafe { Rdraw_frame() };
    let root = ui.workspace.artifacts.root;
    if !says(root, "web/report.html") || !says(root, "<h1>Report</h1>") {
        return Err("The artifact's file was not shown".into());
    }
    view.panel.files.artifact_preview = None;
    ui.update(&view, &panel, false, true);
    unsafe { Rdraw_frame() };
    if says(root, "web/report.html") {
        return Err("The artifact's file stayed after it was closed".into());
    }
    view.panel.artifacts = ArtifactsPanelView {
        items: vec![ArtifactSummaryView {
            id: "report".into(),
            title: "Report".into(),
            kind: "html".into(),
            item_id: "answer".into(),
            ..Default::default()
        }],
        total: 12,
        has_more: true,
        ..Default::default()
    };
    ui.update(&view, &panel, false, true);
    unsafe { Rdraw_frame() };
    let more = press(ui, c"artifacts-more")?;
    let jump = press(ui, c"artifact-jump:report")?;
    if !says(root, "Artifacts (12)")
        || !sends(&more, |event| matches!(event, Event::LoadMoreArtifacts))
        || !jump
            .iter()
            .any(|action| matches!(action, Action::RevealItem(id) if id == "answer"))
    {
        return Err("The artifact gallery's buttons were not sent".into());
    }
    view.panel.artifacts.has_more = false;
    view.panel.artifacts.error = Some("The server did not answer.".into());
    ui.update(&view, &panel, false, true);
    unsafe { Rdraw_frame() };
    if !sends(&press(ui, c"artifacts-more")?, |event| {
        matches!(event, Event::LoadArtifactGallery)
    }) {
        return Err("The artifact gallery was not tried again".into());
    }
    ui.workspace.select(Pane::Chat, &view, true);
    ui.actions();
    Ok(())
}

/// The Usage page's figures and filters, and the open thread's own usage.
fn verify_usage(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::workspace::Pane;
    let mut view = view.clone();
    let row = |day: &str, key: &str, provider: &str, model: &str| UsageRowView {
        day: day.into(),
        provider_key: key.into(),
        provider: provider.into(),
        model: model.into(),
        input: "1.1M".into(),
        cached: "900k".into(),
        cache_write: "40k".into(),
        output: "60k".into(),
        reasoning: "12k".into(),
        total: "1.2M".into(),
        total_tokens: 1_200_000,
        share_percent: 60,
        cache_hit_percent: 82,
        sessions: 3,
        cost: "$1.24".into(),
        ..Default::default()
    };
    let window = LimitWindowView {
        id: "claude:weekly".into(),
        label: "Weekly".into(),
        percent: 78,
        remaining_percent: 22,
        resets: "in 2d".into(),
        high: true,
        elapsed_percent: 60,
        pace: "ahead".into(),
        ..Default::default()
    };
    let limits = ProviderLimitsView {
        instance_id: "claude".into(),
        provider_key: "claude".into(),
        kind: "provider".into(),
        status: "caution".into(),
        provider: "Claude".into(),
        windows: vec![window.clone()],
        external_label: "Usage on claude.ai".into(),
        external_url: "https://example.com/usage".into(),
        checked: "5m".into(),
        ..Default::default()
    };
    view.limits = LimitsView {
        overall_status: "danger".into(),
        status_label: "Balance unavailable".into(),
        total_accounts: 2,
        attention_count: 2,
        last_checked: "5m".into(),
        tightest_provider: "Claude".into(),
        tightest: Some(window.clone()),
        providers: vec![limits.clone()],
        balances: vec![ProviderBalanceView {
            service_id: "deepseek".into(),
            provider: "DeepSeek".into(),
            observed: true,
            amounts: vec![ProviderBalanceAmountView {
                currency: "USD".into(),
                total: "4.20".into(),
                granted: "1.00".into(),
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    view.usage = UsageView {
        days: 7,
        range_label: "14–20 Dec".into(),
        total_tokens: "2.0M".into(),
        total_tokens_exact: "2,000,000".into(),
        total_cost: "$2.10".into(),
        cache_hit_percent: 82,
        cache_hit_label: "82%".into(),
        daily_avg_tokens: "285k/day".into(),
        active_days: 7,
        sessions: 5,
        turns: 31,
        token_mix: [
            ("input", 200_000),
            ("cached", 1_600_000),
            ("output", 200_000),
        ]
        .map(|(kind, tokens)| UsageSliceView {
            kind: kind.into(),
            label: kind.into(),
            tokens,
            tokens_label: format!("{}k", tokens / 1000),
            percent: u32::try_from(tokens / 20_000).unwrap_or_default(),
        })
        .to_vec(),
        providers: [("claude", "Claude", 60), ("codex", "Codex", 40)]
            .map(|(key, label, percent)| UsageProviderSummaryView {
                key: key.into(),
                label: label.into(),
                tokens: u64::from(percent) * 20_000,
                tokens_label: format!("{}k", percent * 20),
                share_percent: percent,
                cost: "$1.05".into(),
            })
            .to_vec(),
        series: (14..=20)
            .map(|day| UsageSeriesPointView {
                key: format!("2026-12-{day}"),
                label: format!("Dec {day}"),
                detail_label: format!("Dec {day}, 2026"),
                total_tokens: day * 20_000,
                total_label: format!("{}k", day * 20),
                cost: "$0.30".into(),
                by_provider: vec![
                    UsageProviderPointView {
                        provider_key: "claude".into(),
                        provider: "Claude".into(),
                        tokens: day * 12_000,
                    },
                    UsageProviderPointView {
                        provider_key: "codex".into(),
                        provider: "Codex".into(),
                        tokens: day * 8_000,
                    },
                ],
            })
            .collect(),
        rows: vec![row("2026-12-20", "claude", "Claude", "opus")],
        by_model: vec![row("", "claude", "Claude", "opus")],
        source_notices: vec!["Some Codex logs could not be read.".into()],
        ..Default::default()
    };
    ui.workspace.select(Pane::Limits, &view, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("limits.png"), ui.window)?;
    let limits_content = unsafe { Rwindow_get_content(ui.window) };
    for text in [
        "Limits & Credits",
        "$4.20",
        "remaining",
        "DeepSeek says this account cannot currently make requests.",
        "22% Remaining",
        "78% used · Resets in 2d · Ahead of pace · 60% of the time has passed",
    ] {
        if !says(limits_content, text) {
            return Err(format!("The Limits page did not show “{text}”").into());
        }
    }
    let refresh_limits = press(ui, c"limits-refresh")?;
    if !sends(&refresh_limits, |event| matches!(event, Event::RefreshLimits)) {
        return Err("The Limits page's refresh button did not send RefreshLimits".into());
    }
    ui.workspace.select(Pane::Usage, &view, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("usage.png"), ui.window)?;
    unsafe {
        Rscroll_box_set_offset(widget(ui.window, c"usage-scroll")?, 0.0, 480.0);
        Rdraw_frame();
        Rdraw_frame();
    }
    save(&output.join("usage-chart.png"), ui.window)?;
    let content = unsafe { Rwindow_get_content(ui.window) };
    for text in [
        "Claude · 1200k · 60%",
        "$2.10",
        "Some Codex logs could not be read.",
    ] {
        if !says(content, text) {
            return Err(format!("The Usage page did not show “{text}”").into());
        }
    }
    let longer = press(ui, c"usage-days:30")?;
    let only = press(ui, c"usage-provider:codex")?;
    if !sends(&longer, |event| {
        matches!(event, Event::LoadUsage { days: 30 })
    }) || !sends(
        &only,
        |event| matches!(event, Event::FilterUsageProvider { provider } if provider == "codex"),
    ) {
        return Err("The Usage page's filters were not sent".into());
    }
    ui.workspace.select(Pane::Chat, &view, true);

    let thread = view.thread.as_mut().ok_or("The fixture has no thread")?;
    let mut usage = SessionUsageView {
        context: Some(ContextUsageView {
            used_tokens: 170_000,
            max_tokens: 200_000,
            percent: 85,
            label: "170k of 200k tokens".into(),
            remaining_label: "30k left".into(),
            cache_hit_percent: 78,
            cache_hit_label: "78%".into(),
            high: true,
            compact_at_percent: 92,
            can_compact: true,
            ..Default::default()
        }),
        limits: Some(limits),
        fullest: Some(window),
        limit_alert: "caution".into(),
        limits_checked: "5m".into(),
        can_inspect_context: true,
        ..Default::default()
    };
    thread.usage = Some(usage.clone());
    let header = Changes {
        thread_header: true,
        ..Default::default()
    };
    ui.update(&view, &header, false, true);
    unsafe { Rdraw_frame() };
    if !press(ui, c"header-context-pill")?
        .iter()
        .any(|action| matches!(action, Action::UsageDetails))
    {
        return Err("The usage pill did not open its details".into());
    }
    let actions = ui.action_queue();
    ui.usage_details.open(ui.window, &usage, &actions);
    unsafe { Rdraw_frame() };
    if !sends(&press(ui, c"usage-inspect-context")?, |event| {
        matches!(event, Event::InspectOpenCodeContext)
    }) {
        return Err("OpenCode's context was not asked for".into());
    }
    usage.context_inspection = Some(ContextInspectionView {
        history: vec![StatLineView {
            label: "User".into(),
            value: "The first message".into(),
        }],
        ..Default::default()
    });
    view.thread.as_mut().expect("the thread is open").usage = Some(usage);
    ui.update(&view, &header, false, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("usage-details.png"), ui.window)?;
    let root = ui.usage_details.root().ok_or("The usage details closed")?;
    if !says(root, "Compacts at 92%") || !says(root, "The first message") {
        return Err("The usage details did not follow the thread".into());
    }
    if !press(ui, c"usage-details-done")?
        .iter()
        .any(|action| matches!(action, Action::UsageDetailsDone(None)))
    {
        return Err("The usage details could not be closed".into());
    }
    ui.usage_details.close();
    ui.actions();
    Ok(())
}

/// A project's issues, their filters, one issue's page and the way back.
fn verify_issues(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::workspace::Pane;
    let mut view = view.clone();
    let issue = IssueRowView {
        issue_id: "issue-4".into(),
        issue_source: "GitHub".into(),
        issue_label: "#4 Draw the issue page".into(),
        issue_url: "https://github.com/owner/repo/issues/4".into(),
        issue_state: "open".into(),
        issue_assignees: "ada".into(),
        ..Default::default()
    };
    view.issues = IssuesView {
        issue_project: Some("fixture-project".into()),
        issue_filter: "open".into(),
        issue_rows: vec![issue.clone()],
        more_issues: true,
        ..Default::default()
    };
    ui.workspace.select(Pane::Issues, &view, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("issues.png"), ui.window)?;
    let closed = press(ui, c"issues-filter:closed")?;
    let started = press(ui, c"issue-thread:issue-4")?;
    let opened = press(ui, c"issue:issue-4")?;
    if !sends(
        &closed,
        |event| matches!(event, Event::SetIssueFilter { filter } if filter == "closed"),
    ) || !sends(
        &started,
        |event| matches!(event, Event::StartIssueThread { issue_id } if issue_id == "issue-4"),
    ) || !opened
        .iter()
        .any(|action| matches!(action, Action::OpenIssue(id) if id == "issue-4"))
    {
        return Err("The issue list's buttons were not sent".into());
    }
    view.issues.issue_selected = Some(issue);
    view.issues.issue_detail = Some(IssueDetailView {
        related: vec![IssueRelatedPullRequestView {
            title: "Draw it".into(),
            state: "open".into(),
            url: "https://github.com/owner/repo/pull/7".into(),
            key: None,
        }],
        comments: vec![WorkCommentView {
            author: "ada".into(),
            time: "2h".into(),
            ..Default::default()
        }],
        older_comments: true,
        ..Default::default()
    });
    ui.update(&view, &Changes::default(), false, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("issue.png"), ui.window)?;
    let root = ui.workspace.issues.root;
    for text in ["No description", "Draw it · Open", "Load older comments"] {
        if !says(root, text) {
            return Err(format!("The issue did not show “{text}”").into());
        }
    }
    if !press(ui, c"issue-back")?
        .iter()
        .any(|action| matches!(action, Action::IssueList))
    {
        return Err("The issue had no way back to the list".into());
    }
    let actions = ui.action_queue();
    ui.workspace.issues.show(false, &actions);
    unsafe { Rdraw_frame() };
    if says(root, "No description") {
        return Err("The issue stayed over the list".into());
    }
    ui.workspace.select(Pane::Chat, &view, true);
    ui.actions();
    Ok(())
}

/// The scheduled tasks, their filters, runs and webhook, and the editor.
fn verify_scheduled(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::{schedule, settings::SCHEDULED, workspace::Pane};
    let mut view = view.clone();
    view.connection.state = "connected".into();
    let thread = view.thread.clone().ok_or("The fixture has no thread")?;
    let task = |id: &str, name: &str| ScheduledTaskView {
        id: id.into(),
        name: name.into(),
        prompt: "Summarize what changed yesterday.".into(),
        schedule: "Weekdays at 09:00".into(),
        enabled: true,
        next_run: "in 3h".into(),
        last_run_status: "succeeded".into(),
        last_run_age: "2h".into(),
        run_count: 4,
        project_title: "Desktop client".into(),
        project_id: "fixture-project".into(),
        schedule_kind: "fixed_time".into(),
        time_of_day: "09:00".into(),
        weekdays: vec![1, 2, 3, 4, 5],
        thread_mode: "continue".into(),
        thread_id: thread.id.clone(),
        thread_title: thread.title.clone(),
        workspace: "root".into(),
        runtime_mode: "full-access".into(),
        ..Default::default()
    };
    let mut paused = task("paused", "Nightly checks");
    paused.enabled = false;
    let mut failed = task("failed", "Dependency updates");
    failed.last_run_status = "failed".into();
    failed.last_error = "The worktree could not be made.".into();
    let mut hook = task("hook", "Deploy notes");
    hook.schedule_kind = "webhook".into();
    hook.schedule = "Webhook".into();
    hook.webhook_url = "https://example.com/hooks/abc".into();
    let settings = &mut view.settings;
    settings.scheduled_time_zone = "Europe/Warsaw".into();
    settings.scheduled_tasks = vec![task("standup", "Weekday standup"), hook, paused, failed];
    settings.projects = vec![ProjectSettingsView {
        id: "fixture-project".into(),
        title: "Desktop client".into(),
        ..Default::default()
    }];
    settings.scheduled_thread_choices = vec![ScheduledThreadChoiceView {
        id: thread.id.clone(),
        project_id: "fixture-project".into(),
        title: thread.title.clone(),
        model_label: "Opus".into(),
        runtime_mode: "approval-required".into(),
        ..Default::default()
    }];
    settings.scheduled_runs_task = "standup".into();
    settings.scheduled_runs = vec![ScheduledRunView {
        started: "2h ago".into(),
        trigger: "On schedule".into(),
        status: "Finished".into(),
        thread_id: thread.id.clone(),
        thread_title: thread.title.clone(),
        ..Default::default()
    }];
    settings.webhook_deliveries_task = "hook".into();
    settings.webhook_deliveries = vec![WebhookDeliveryView {
        id: "delivery".into(),
        received: "5m ago".into(),
        method: "POST".into(),
        outcome: "Accepted".into(),
        detail: "Started a run".into(),
    }];
    ui.workspace.select(Pane::Settings, &view, true);
    ui.workspace.set_settings_tab(SCHEDULED, &view, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("settings-scheduled.png"), ui.window)?;
    let content = unsafe { Rwindow_get_content(ui.window) };
    for text in [
        "Tasks (Europe/Warsaw)",
        "Last run failed",
        "The worktree could not be made.",
        "Accepted",
        "Finished",
    ] {
        if !says(content, text) {
            return Err(format!("The scheduled tasks did not show “{text}”").into());
        }
    }
    let paused = press(ui, c"scheduled-enabled:paused")?;
    let runs = press(ui, c"scheduled-runs:standup")?;
    let deliveries = press(ui, c"scheduled-deliveries:hook")?;
    if !sends(
        &paused,
        |event| matches!(event, Event::SetScheduledEnabled { id, enabled: true } if id == "paused"),
    ) || !sends(
        &runs,
        |event| matches!(event, Event::LoadScheduledRuns { id } if id.is_empty()),
    ) || !sends(
        &deliveries,
        |event| matches!(event, Event::LoadWebhookDeliveries { id } if id == "hook"),
    ) {
        return Err("The scheduled tasks' controls were not sent".into());
    }
    ui.workspace.filter_scheduled("paused", &view, true);
    unsafe { Rdraw_frame() };
    if says(content, "Weekday standup") || !says(content, "Nightly checks") {
        return Err("The scheduled tasks were not filtered".into());
    }
    ui.workspace.filter_scheduled("all", &view, true);

    let first = view.settings.scheduled_tasks[0].clone();
    ui.forms.schedule_draft = Some(schedule::from_task(&first));
    let actions = ui.action_queue();
    ui.forms
        .show(super::forms::FormKind::Schedule, ui.window, &view, &actions);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("schedule-editor.png"), ui.window)?;
    let root = ui.forms.root().ok_or("The task editor did not open")?;
    let summary = format!(
        "Runs on weekdays at 09:00 (Europe/Warsaw) in “{}”.",
        thread.title
    );
    if !says(root, &summary) {
        return Err("The task editor did not sum the task up".into());
    }
    // The thread's permissions are its own: changing them changes the thread.
    let permissions = unsafe { Rwidget_find(root, c"schedule-permissions".as_ptr()) };
    if unsafe { Rcombo_box_get_selected(permissions) } != 0 {
        return Err("The task editor did not show the thread's permissions".into());
    }
    if ui.forms.schedule(&view).len() != 1 {
        return Err("Saving an unchanged task changed its thread".into());
    }
    unsafe { Rcombo_box_set_selected(permissions, 2) };
    ui.forms.update(&view, &actions);
    let events = ui.forms.schedule(&view);
    if !matches!(
        events.as_slice(),
        [Event::SetThreadRuntimeMode { mode, .. }, Event::SaveScheduled { task }]
            if mode == "full-access" && task.weekdays == [1, 2, 3, 4, 5] && task.thread_id == thread.id
    ) {
        return Err(format!("Saving the task sent {events:?}").into());
    }
    unsafe {
        Rcombo_box_set_selected(Rwidget_find(root, c"schedule-mode".as_ptr()), 0);
        Rcombo_box_set_selected(Rwidget_find(root, c"schedule-kind".as_ptr()), 4);
    }
    ui.forms.update(&view, &actions);
    ui.forms.insert_schedule_token("{{body.path}}");
    unsafe { Rdraw_frame() };
    let events = ui.forms.schedule(&view);
    if !matches!(
        events.as_slice(),
        [Event::SaveScheduled { task }]
            if task.thread_mode == "new_thread" && task.thread_id.is_empty()
                && task.schedule_kind == "webhook" && task.prompt.ends_with("yesterday. {{body.path}}")
    ) {
        return Err(format!("Saving a webhook task sent {events:?}").into());
    }
    ui.forms.close();
    ui.workspace.select(Pane::Chat, &view, true);
    ui.actions();
    Ok(())
}

/// Shortcuts, access, Linear, failover pools and imported sessions.
fn verify_server_settings(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::workspace::Pane;
    let mut view = view.clone();
    view.connection.state = "connected".into();
    view.connection.remote = false;
    let settings = &mut view.settings;
    settings.keybindings = vec![KeybindingView {
        command: "Toggle terminal".into(),
        shortcut: "mod+j".into(),
        condition: "!editorFocus".into(),
    }];
    settings.remote = RemoteAccessView {
        available: true,
        enabled: true,
        running: true,
        endpoint_id: "0123456789abcdef".into(),
        relays: vec!["relay.example.com".into()],
        link: "https://example.com/pair#0123456789abcdef0123456789abcdef".into(),
        code: "ABCD-1234".into(),
        link_expires_at: "2026-12-20T12:00:00Z".into(),
        state: "error".into(),
        error: Some("The relay did not answer.".into()),
        ..Default::default()
    };
    settings.access = vec![AccessEntryView {
        id: "phone".into(),
        kind: "session".into(),
        label: "Pixel".into(),
        detail: "Signed in 2d ago".into(),
        device_type: "mobile".into(),
        connected: true,
        ..Default::default()
    }];
    settings.linear_settings = Some(LinearSettingsView {
        linear_account: Some("Ada".into()),
        linear_connected: true,
        linear_teams: vec![LinearTeamView {
            linear_team_key: "ENG".into(),
            linear_team_name: "Engineering".into(),
        }],
        ..Default::default()
    });
    settings.projects = vec![ProjectSettingsView {
        id: "fixture-project".into(),
        title: "Desktop client".into(),
        linear_scope: Some("ENG".into()),
        index: ProjectIndexView {
            status: "ready".into(),
            file_count: 12,
            package_count: 2,
            edge_count: 30,
            symbol_count: 400,
            commit_sha: "0123456789abcdef".into(),
            convention_paths: vec!["AGENTS.md".into()],
            ..Default::default()
        },
        ..Default::default()
    }];
    let choice = |key: &str, label: &str, value: &str| NotificationChoiceView {
        key: key.into(),
        label: label.into(),
        value: value.into(),
    };
    settings.notifications = NotificationSettingsView {
        kinds: vec![choice("approvals", "Approvals", "passive")],
        modes: vec![
            choice("", "Standard", "active"),
            choice("", "Quiet", "passive"),
        ],
        min_turn_choices: vec![choice("", "Every turn", "0")],
        muted_threads: vec![NotificationThreadView {
            id: "fixture-thread".into(),
            title: "A noisy conversation".into(),
        }],
        ..Default::default()
    };
    settings.failover_instances = vec![FailoverInstanceView {
        instance_id: "claude".into(),
        driver: "claudeAgent".into(),
        display_name: "Claude".into(),
        active_jobs: 2,
        ..Default::default()
    }];
    settings.failover_pools = vec![FailoverPoolView {
        id: "default".into(),
        name: "Default Pool".into(),
        instance_ids: vec!["claude".into(), "codex".into()],
        same_driver_first: true,
        allow_cross_provider: false,
    }];
    settings.providers = vec![ProviderView {
        instance_id: "claude".into(),
        name: "Claude".into(),
        has_session_import: true,
        imports_sessions: true,
        enabled: true,
        model_count: 3,
        imported: ImportedSessionsView {
            counted: true,
            removable: 2,
            continued: 1,
            ..Default::default()
        },
        ..Default::default()
    }];
    let content = unsafe { Rwindow_get_content(ui.window) };
    ui.workspace.select(Pane::Settings, &view, true);
    let show = |ui: &mut Ui, tab: usize, file: &str, texts: &[&str]| {
        ui.workspace.set_settings_tab(tab, &view, true);
        for _ in 0..3 {
            unsafe { Rdraw_frame() };
        }
        save(&output.join(file), ui.window)?;
        for text in texts {
            if !says(content, text) {
                return Err::<(), Box<dyn std::error::Error>>(
                    format!("{file} did not show “{text}”").into(),
                );
            }
        }
        Ok(())
    };
    show(
        ui,
        7,
        "settings-shortcuts.png",
        &["Toggle terminal", "mod+j", "when !editorFocus"],
    )?;
    if !press(ui, c"shortcut-remove:0")?.iter().any(|action| {
        matches!(action, Action::Confirm { event, .. }
            if matches!(&**event, Event::RemoveKeybinding { shortcut, .. } if shortcut == "mod+j"))
    }) {
        return Err("Removing a shortcut was not asked about".into());
    }
    show(
        ui,
        8,
        "settings-notifications.png",
        &["Approvals", "Pause notifications", "A noisy conversation"],
    )?;
    let approvals = widget(ui.window, c"notify:approvals")?;
    if unsafe { Rcombo_box_get_selected(approvals) } != 1 {
        return Err("How loud approvals are was not shown".into());
    }
    if !sends(
        &press(ui, c"notify-pause:1 hour")?,
        |event| matches!(event, Event::SetNotificationPreference { key, .. } if key == "pausedUntilMs"),
    ) {
        return Err("Notifications were not paused".into());
    }
    show(
        ui,
        4,
        "settings-access.png",
        &[
            "relay.example.com",
            "The relay did not answer.",
            "Signed in 2d ago · connected",
        ],
    )?;
    widget(ui.window, c"access-code")?;
    if !sends(&press(ui, c"access-retry")?, |event| {
        matches!(event, Event::LoadRemoteAccess)
    }) {
        return Err("Remote access was not tried again".into());
    }
    show(
        ui,
        1,
        "settings-linear.png",
        &["Connected as Ada", "Conventions: AGENTS.md"],
    )?;
    if !press(ui, c"linear-disconnect")?.iter().any(|action| {
        matches!(action, Action::Confirm { event, .. }
            if matches!(**event, Event::ConnectIssueTracker { token: None }))
    }) {
        return Err("Disconnecting Linear was not asked about".into());
    }
    let team = widget(ui.window, c"linear-team:fixture-project")?;
    if unsafe { Rcombo_box_get_selected(team) } != 1 {
        return Err("The project's Linear team was not shown".into());
    }

    ui.workspace.select(Pane::Providers, &view, true);
    for _ in 0..3 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("providers-failover.png"), ui.window)?;
    for text in [
        "Remove 2 imported sessions? 1 more that you continued here can be kept. Removed sessions can't be brought back.",
        "claudeAgent · rate-limited · 2 active",
        "claude → codex",
    ] {
        if !says(content, text) {
            return Err(format!("The Providers page did not show “{text}”").into());
        }
    }
    let all = press(ui, c"imported-remove-all:claude")?;
    let rotated = press(ui, c"failover-rotate:default")?;
    if !sends(&all, |event| {
        matches!(
            event,
            Event::RemoveImportedSessions {
                include_continued: true,
                ..
            }
        )
    }) || !sends(&rotated, |event| {
        matches!(event, Event::SaveFailoverPool { instance_ids, same_driver_first: true, .. }
            if instance_ids == &["codex", "claude"])
    }) {
        return Err("The Providers page's buttons were not sent".into());
    }
    ui.workspace.select(Pane::Chat, &view, true);
    ui.actions();
    Ok(())
}

/// Whether one of the actions sends an event that `wanted` accepts.
fn sends(actions: &[Action], wanted: impl Fn(&Event) -> bool) -> bool {
    actions
        .iter()
        .any(|action| matches!(action, Action::Core(event) if wanted(event)))
}

fn verify_git_work(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::widgets::is_visible;
    use super::workspace::Pane;
    let mut view = view.clone();
    let panel = Changes {
        panel: true,
        ..Default::default()
    };
    view.panel.git = GitPanelView {
        is_repo: true,
        branch: Some("feature".into()),
        has_upstream: true,
        has_remote: true,
        ahead: 2,
        branches: vec!["main".into(), "feature".into()],
        changed_files: vec![ChangedFileView {
            path: "src/main.rs".into(),
            insertions: 3,
            deletions: 1,
        }],
        insertions: 3,
        deletions: 1,
        pull_request: Some(PullRequestRowView {
            key: "project#owner/repo#7".into(),
            number: 7,
            title: "Teach the parser about tabs".into(),
            state: "open".into(),
            ..Default::default()
        }),
        worktrees: vec![
            WorktreeView {
                path: "/work/repo".into(),
                branch: "feature".into(),
                current: true,
                ..Default::default()
            },
            WorktreeView {
                path: "/work/repo-fix".into(),
                branch: "fix".into(),
                threads: vec!["Fix the build".into()],
                ..Default::default()
            },
        ],
        scripts: vec![ScriptView {
            id: "test".into(),
            name: "Test".into(),
            command: "cargo test".into(),
            icon: "test".into(),
        }],
        commit: CommitDraftView {
            commit_workspace: "/work/repo".into(),
            commit_revision: 1,
            commit_subject: "Parse tabs".into(),
            can_commit: true,
            commit_generate_offered: true,
            can_generate_commit: true,
            ..Default::default()
        },
        ..Default::default()
    };
    ui.workspace.select(Pane::Git, &view, true);
    for _ in 0..2 {
        unsafe { Rdraw_frame() };
    }
    save(&output.join("git-work.png"), ui.window)?;
    let subject = widget(ui.window, c"commit-subject")?;
    if super::widgets::input_text(subject) != "Parse tabs" {
        return Err("The commit's subject was not loaded".into());
    }
    ui.actions();
    unsafe {
        Rwidget_focus(subject);
        Rtext_input_set_text(subject, c"Parse tabs and spaces".as_ptr());
    }
    // The core hasn't taken the text yet: drawing again must not undo it.
    view.panel.git.ahead = 3;
    ui.update(&view, &panel, false, true);
    if super::widgets::input_text(subject) != "Parse tabs and spaces"
        || unsafe { Rwindow_get_focused_widget(ui.window) } != subject
    {
        return Err("Drawing the Git pane again lost what was being typed".into());
    }
    if !sends(
        &press(ui, c"git-commit")?,
        |event| matches!(event, Event::GitAction { action } if action == "commit"),
    ) {
        return Err("Commit did not ask the core to commit".into());
    }
    if !sends(&press(ui, c"commit-generate")?, |event| {
        matches!(event, Event::GenerateCommitMessage)
    }) {
        return Err("Generate did not ask for a commit message".into());
    }
    view.panel.git.commit.commit_confirming = true;
    ui.update(&view, &panel, false, true);
    if !ui
        .actions()
        .iter()
        .any(|action| matches!(action, Action::ReplaceCommitMessage))
    {
        return Err("Replacing a commit message did not ask first".into());
    }
    view.panel.git.commit.commit_confirming = false;
    view.panel.git.commit.commit_locked = true;
    view.panel.git.commit.can_commit = false;
    ui.update(&view, &panel, false, true);
    if unsafe { Rwidget_is_enabled(widget(ui.window, c"git-commit")?) } != 0
        || unsafe { Rtext_input_is_read_only(subject) } == 0
    {
        return Err("A commit under way did not lock the draft".into());
    }
    ui.workspace.select(Pane::Chat, &view, true);

    let thread = view.thread.as_mut().ok_or("Missing fixture thread")?;
    thread.pull_request_status = Some(PullRequestStatusView {
        pr_status_key: "project#owner/repo#7".into(),
        pr_status_number: 7,
        pr_status_title: "Teach the parser about tabs".into(),
        pr_status_state: "open".into(),
        pr_status_checks: Some("failing".into()),
        pr_status_review: Some("changes-requested".into()),
        pr_status_unresolved_count: 2,
        ..Default::default()
    });
    thread.pull_request_sheet = Some(PullRequestSheetView {
        pr_sheet_title: "Parse tabs".into(),
        pr_sheet_branch: Some("feature".into()),
        pr_sheet_base: "main".into(),
        pr_sheet_bases: vec!["main".into(), "release".into()],
        pr_sheet_supports_draft: true,
        pr_sheet_ticket: Some(String::new()),
        pr_sheet_can_create: true,
        pr_sheet_files: vec![PullRequestFileView {
            pr_file_path: "src/main.rs".into(),
            pr_file_selected: true,
        }],
        ..Default::default()
    });
    let header = Changes {
        thread_header: true,
        ..Default::default()
    };
    ui.update(&view, &header, false, true);
    for _ in 0..2 {
        unsafe { Rdraw_frame() };
    }
    if !is_visible(widget(ui.window, c"work-strip")?) {
        return Err("The conversation's pull request was not shown".into());
    }
    save(&output.join("pull-request-sheet.png"), ui.window)?;
    let sheet = ui.pull_request.root().ok_or("The sheet did not open")?;
    let title = unsafe { Rwidget_find(sheet, c"pull-request-title".as_ptr()) };
    unsafe { Rtext_input_set_text(title, c"Parse tabs everywhere".as_ptr()) };
    if !sends(&press(ui, c"pull-request-create")?, |event| {
        matches!(event, Event::CreatePullRequest)
    }) {
        return Err("The sheet did not create the pull request".into());
    }
    if let Some(sheet) = view
        .thread
        .as_mut()
        .and_then(|thread| thread.pull_request_sheet.as_mut())
    {
        sheet.pr_sheet_progress = Some("Pushing…".into());
    }
    ui.update(&view, &header, false, true);
    if super::widgets::input_text(title) != "Parse tabs everywhere" {
        return Err("The sheet's progress undid the title being typed".into());
    }
    if let Some(thread) = view.thread.as_mut() {
        thread.pull_request_sheet = None;
        thread.pull_request_status = None;
    }
    ui.update(&view, &header, false, true);
    unsafe { Rdraw_frame() };
    if ui.pull_request.dismissed() || super::widgets::valid(title) {
        return Err("The sheet stayed open after the core closed it".into());
    }
    ui.actions();
    Ok(())
}

fn verify_files(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::files::FileOp;
    use super::widgets::is_visible;
    use super::workspace::Pane;
    let mut view = view.clone();
    let panel = Changes {
        panel: true,
        ..Default::default()
    };
    view.panel.files = FilesPanelView {
        root: "/work/repo".into(),
        entries: vec![FileEntryView {
            path: "README.md".into(),
            name: "README.md".into(),
            ..Default::default()
        }],
        preview: Some(FilePreviewView {
            path: "README.md".into(),
            text: "Hello".into(),
            editable: true,
            size_label: Some("5 B".into()),
            ..Default::default()
        }),
        ..Default::default()
    };
    ui.workspace.select(Pane::Files, &view, true);
    let actions = ui.action_queue();
    ui.workspace.files.op(FileOp::Edit, &actions);
    let editor = widget(ui.window, c"file-text")?;
    unsafe { Rtext_editor_set_text(editor, c"Hello there".as_ptr()) };
    ui.workspace.files.op(FileOp::Changed, &actions);
    unsafe { Rdraw_frame() };
    save(&output.join("file-edit.png"), ui.window)?;

    // Another file and back keeps the edit.
    let first = view.panel.files.preview.clone();
    view.panel.files.preview = Some(FilePreviewView {
        path: "LICENSE".into(),
        text: "MIT".into(),
        lfs: Some(LfsView {
            oid: "abc".into(),
            oid_short: "abc".into(),
            state: "missing".into(),
            state_label: "Not downloaded".into(),
            can_fetch: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    ui.update(&view, &panel, false, true);
    if super::widgets::editor_text(editor) != "MIT" || ui.workspace.files.dirty() {
        return Err("Another file did not replace the one being edited".into());
    }
    view.panel.files.preview = first;
    ui.update(&view, &panel, false, true);
    if super::widgets::editor_text(editor) != "Hello there" || !ui.workspace.files.dirty() {
        return Err("Coming back to a file lost its unsaved changes".into());
    }
    let saved = ui.workspace.files.op(FileOp::Save, &actions);
    if !matches!(saved, Some(Event::SaveFile { path, text, base: Some(base) }) if path == "README.md" && text == "Hello there" && base == "Hello")
    {
        return Err("Save did not send the changed text".into());
    }
    if let Some(preview) = &mut view.panel.files.preview {
        preview.text = "Hello there".into();
    }
    ui.update(&view, &panel, false, true);
    if ui.workspace.files.dirty() || is_visible(widget(ui.window, c"file-save")?) {
        return Err("A saved file was still being edited".into());
    }
    ui.actions();
    ui.workspace.select(Pane::Chat, &view, true);
    unsafe { Rdraw_frame() };
    Ok(())
}

/// Whether a label under `root` says exactly `text`.
fn says(root: Rid, text: &str) -> bool {
    unsafe {
        let kind = Rwidget_get_type(root);
        if kind == R_WIDGET_LABEL || kind == R_WIDGET_BUTTON {
            let label = if kind == R_WIDGET_LABEL {
                Rlabel_get_text(root)
            } else {
                Rwidget_get_accessible_name(root)
            };
            if !label.is_null() && std::ffi::CStr::from_ptr(label).to_bytes() == text.as_bytes() {
                return true;
            }
        }
        (0..Rwidget_get_child_count(root)).any(|index| says(Rwidget_get_child(root, index), text))
    }
}

/// Filters, a pull request's sections, and what its buttons send.
fn verify_pull_requests(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::pull_request::Section;
    use super::pull_requests::PullRequestOp;
    use super::workspace::Pane;
    let mut view = view.clone();
    let panel = Changes {
        panel: true,
        ..Default::default()
    };
    let key = "project#owner/repo#7".to_owned();
    view.pull_requests = PullRequestsView {
        items: vec![PullRequestRowView {
            key: key.clone(),
            repository: "owner/repo".into(),
            number: 7,
            title: "Draw the pull request page".into(),
            author: "ada".into(),
            state: "open".into(),
            head: "page".into(),
            base: "main".into(),
            age: "2h".into(),
            checks: "failing".into(),
            review_requested: true,
            additions: 120,
            deletions: 8,
            ..Default::default()
        }],
        state_filter: "open".into(),
        checks_filter: "failing".into(),
        viewers: vec!["ada".into()],
        ..Default::default()
    };
    ui.workspace.select(Pane::PullRequests, &view, true);
    unsafe { Rdraw_frame() };
    save(&output.join("pull-requests.png"), ui.window)?;
    let searched = ui.workspace.pull_requests.search("page".into());
    if !matches!(
        searched,
        Some(Event::FilterPullRequests { query, state, checks, .. })
            if query == "page" && state == "open" && checks == "failing"
    ) {
        return Err("Searching pull requests dropped the other filters".into());
    }
    let opened = press(ui, c"pull-request:project#owner/repo#7")?;
    if !sends(
        &opened,
        |event| matches!(event, Event::SelectPullRequest { key: sent } if *sent == key),
    ) {
        return Err("A pull request's title did not open it".into());
    }

    let words = |text: &str| {
        vec![MarkdownBlock {
            kind: "paragraph".into(),
            text: text.into(),
            ..Default::default()
        }]
    };
    let said = |text: &str| WorkCommentView {
        author: "grace".into(),
        time: "1h".into(),
        body: words(text),
        url: String::new(),
    };
    view.pull_requests.selected = Some(PullRequestDetailView {
        key: key.clone(),
        title: "Draw the pull request page".into(),
        repository: "owner/repo".into(),
        number: 7,
        state: "open".into(),
        provider: "github".into(),
        url: "https://github.com/owner/repo/pull/7".into(),
        head: "page".into(),
        base: "main".into(),
        author: "ada".into(),
        additions: 120,
        deletions: 8,
        changed_files: 1,
        behind_by: 2,
        update_methods: vec!["merge".into(), "rebase".into()],
        reviewers: vec!["grace".into()],
        labels: vec!["client".into()],
        body: words("What the page does."),
        breakdown_summary: "Source 100 · Tests 20".into(),
        checks: vec![
            CheckView {
                name: "lint".into(),
                status: "success".into(),
                ..Default::default()
            },
            CheckView {
                name: "test".into(),
                status: "failure".into(),
                required: true,
                url: "https://example.com/1".into(),
                ..Default::default()
            },
        ],
        allowed_actions: ["merge", "enable-auto-merge", "close", "draft"]
            .map(str::to_owned)
            .to_vec(),
        merge_methods: vec!["squash".into()],
        review_verdicts: vec!["approve".into(), "request-changes".into()],
        can_comment: true,
        conversation: vec![said("Looks close.")],
        review_threads: vec![PullRequestReviewThreadView {
            id: "thread-1".into(),
            path: "src/page.rs".into(),
            line: 12,
            can_resolve: true,
            comments: vec![said("Why a list?")],
            ..Default::default()
        }],
        files_loaded: true,
        files: vec![DiffFileView {
            path: "src/page.rs".into(),
            additions: 120,
            deletions: 8,
            ..Default::default()
        }],
        ai_review: Some(PrReviewView {
            run_id: "run".into(),
            status: "validated".into(),
            risk_score: 45,
            summary: "One thing to look at.".into(),
            findings: vec![PrReviewFindingView {
                id: "one".into(),
                kind: "finding".into(),
                severity: "high".into(),
                title: "A list is rebuilt twice".into(),
                detail: "The second pass does nothing.".into(),
                path: "src/page.rs".into(),
                line: 12,
                side: "RIGHT".into(),
                evidence_quotes: vec!["list.clear();".into()],
                selected: true,
                ..Default::default()
            }],
            selected_count: 1,
            can_publish: true,
            ..Default::default()
        }),
        ..Default::default()
    });
    ui.update(&view, &panel, false, true);
    let actions = ui.action_queue();
    let shows = |ui: &Ui, text: &str| says(ui.workspace.pull_requests.root, text);
    for (section, file, text) in [
        (
            Section::Overview,
            "pull-request-overview.png",
            "Source 100 · Tests 20",
        ),
        (
            Section::Conversation,
            "pull-request-conversation.png",
            "src/page.rs:12",
        ),
        (
            Section::Checks,
            "pull-request-checks.png",
            "test · Required",
        ),
        (Section::Files, "pull-request-files.png", "src/page.rs"),
        (
            Section::AiReview,
            "pull-request-ai-review.png",
            "A list is rebuilt twice",
        ),
    ] {
        ui.workspace
            .pull_requests
            .op(PullRequestOp::Section(section), ui.window, &actions);
        unsafe { Rdraw_frame() };
        save(&output.join(file), ui.window)?;
        if !shows(ui, text) {
            return Err(format!("{file} does not show {text}").into());
        }
    }
    if !sends(&press(ui, c"finding:one")?, |event| {
        matches!(
            event,
            Event::TogglePrFinding {
                selected: false,
                ..
            }
        )
    }) {
        return Err("A finding could not be left out".into());
    }
    ui.workspace.pull_requests.op(
        PullRequestOp::Section(Section::Conversation),
        ui.window,
        &actions,
    );
    if !sends(&press(ui, c"review-thread:thread-1")?, |event| {
        matches!(
            event,
            Event::SetPullRequestThreadResolved { resolved: true, .. }
        )
    }) {
        return Err("A review thread could not be resolved".into());
    }

    // New comments arrive without leaving the section being read.
    if let Some(pr) = &mut view.pull_requests.selected {
        pr.review_threads[0].resolved = true;
    }
    ui.update(&view, &panel, false, true);
    if !shows(ui, "Resolved") {
        return Err("A change to the pull request left its section".into());
    }
    press(ui, c"pull-request-back")?;
    ui.workspace
        .pull_requests
        .op(PullRequestOp::Close, ui.window, &actions);
    if !super::widgets::is_visible(widget(ui.window, c"pull-requests-search")?) {
        return Err("The list did not come back".into());
    }
    ui.workspace.select(Pane::Chat, &view, true);
    Ok(())
}

/// A list whose length stays the same still shows what changed in it.
fn verify_panes_redraw(ui: &mut Ui, view: &ViewModel) -> Result<(), Box<dyn std::error::Error>> {
    use super::workspace::Pane;
    let mut view = view.clone();
    let panel = Changes {
        panel: true,
        ..Default::default()
    };
    view.pull_requests.items = vec![PullRequestRowView {
        key: "project#owner/repo#7".into(),
        number: 7,
        title: "The first title".into(),
        ..Default::default()
    }];
    ui.workspace.select(Pane::PullRequests, &view, true);
    unsafe { Rdraw_frame() };
    view.pull_requests.items[0].title = "The second title".into();
    ui.update(&view, &panel, false, true);
    if !says(
        widget(ui.window, c"pull-requests-pane")?,
        "The second title",
    ) {
        return Err("A pull request's new title was not drawn".into());
    }

    view.panel.files.entries = vec![FileEntryView {
        path: "src".into(),
        name: "src".into(),
        directory: true,
        ..Default::default()
    }];
    ui.workspace.select(Pane::Files, &view, true);
    unsafe { Rdraw_frame() };
    view.panel.files.entries[0].name = "lib".into();
    ui.update(&view, &panel, false, true);
    if !says(widget(ui.window, c"files-pane")?, "lib") {
        return Err("A file's new name was not drawn".into());
    }
    ui.workspace.select(Pane::Chat, &view, true);
    unsafe { Rdraw_frame() };
    Ok(())
}

/// The form that moves a thread opens, says why it was refused, and closes.
fn verify_thread_move(ui: &mut Ui, view: &ViewModel) -> Result<(), Box<dyn std::error::Error>> {
    let mut moving = view.clone();
    let thread = moving.thread.as_mut().ok_or("The fixture has no thread")?;
    thread.thread_move = Some(ThreadMoveView {
        picker: true,
        projects: vec![ChoiceView {
            value: "other".into(),
            label: "Other".into(),
        }],
        error: Some("There is no folder /gone.".into()),
        ..Default::default()
    });
    let changes = Changes {
        thread_header: true,
        ..Default::default()
    };
    ui.update(&moving, &changes, false, true);
    let form = widget(ui.window, c"thread-move")?;
    if !super::widgets::is_visible(form) || !says(form, "There is no folder /gone.") {
        return Err("The form that moves a thread is not shown".into());
    }
    widget(ui.window, c"thread-move-project")?;
    let moved = press(ui, c"thread-move-confirm")?;
    if !moved
        .iter()
        .any(|action| matches!(action, Action::ThreadMoveConfirm(_)))
    {
        return Err("The thread cannot be moved".into());
    }
    let closed = press(ui, c"thread-move-cancel")?;
    if !sends(
        &closed,
        |event| matches!(event, Event::ThreadMove { action, .. } if action == "close"),
    ) {
        return Err("The form that moves a thread cannot be closed".into());
    }
    ui.update(view, &changes, false, true);
    if super::widgets::is_visible(form) {
        return Err("The form that moves a thread stayed".into());
    }
    Ok(())
}

/// The Tools pane switches and edits a server, its editor gives back what was
/// typed, and the thread's own form switches one.
fn verify_tools(
    ui: &mut Ui,
    view: &ViewModel,
    output: &Path,
) -> Result<(), Box<dyn std::error::Error>> {
    use super::workspace::Pane;
    let mut view = view.clone();
    let changes = Changes {
        settings: true,
        thread_header: true,
        ..Default::default()
    };
    view.settings.tools = ToolsView {
        supported: true,
        loaded: true,
        scopes: vec![ChoiceView {
            value: String::new(),
            label: "All projects".into(),
        }],
        servers: vec![ToolServerRowView {
            name: "files".into(),
            detail: "npx -y @example/files".into(),
            enabled: true,
            editable: true,
            ..Default::default()
        }],
        skills: vec![ToolSkillRowView {
            name: "deploy".into(),
            detail: "Ships the current branch.".into(),
            ..Default::default()
        }],
        ..Default::default()
    };
    ui.workspace.select(Pane::Tools, &view, false);
    ui.update(&view, &changes, false, false);
    unsafe { Rdraw_frame() };
    save(&output.join("tools.png"), ui.window)?;
    let edit = press(ui, c"tools-edit:files")?;
    if !sends(
        &edit,
        |event| matches!(event, Event::AgentTools { action, name, .. } if action == "edit" && name == "files"),
    ) {
        return Err("An MCP server cannot be edited".into());
    }
    let removed = press(ui, c"tools-remove:files")?;
    if !removed
        .iter()
        .any(|action| matches!(action, Action::Confirm { .. }))
    {
        return Err("An MCP server is removed without asking".into());
    }

    view.settings.tools.editor = Some(ToolEditorView {
        id: "1".into(),
        title: "Edit files".into(),
        name: "files".into(),
        kind: "stdio".into(),
        command: "npx".into(),
        args: "-y\n@example/files".into(),
        variables: vec![ToolVariableView {
            name: "API_KEY".into(),
            sensitive: true,
            saved: true,
            ..Default::default()
        }],
        values_note: "Sensitive values stay on the server.".into(),
        error: "That name is taken.".into(),
        ..Default::default()
    });
    ui.update(&view, &changes, false, false);
    unsafe { Rdraw_frame() };
    save(&output.join("tools-editor.png"), ui.window)?;
    let editor = widget(ui.window, c"tool-editor-scroll")?;
    unsafe { Rscroll_box_set_offset(editor, 0.0, 5000.0) };
    unsafe { Rdraw_frame() };
    save(&output.join("tools-editor-lower.png"), ui.window)?;
    if !says(editor, "That name is taken.") {
        return Err("The editor does not say why a server was refused".into());
    }
    let added = press(ui, c"tool-add-variable")?;
    for action in added {
        if let Action::Tool(op) = action {
            ui.workspace.tool_op(op);
        }
    }
    let saved = press(ui, c"tool-save")?;
    let draft = saved
        .into_iter()
        .find_map(|action| match action {
            Action::Tool(op) => ui.workspace.tool_op(op),
            _ => None,
        })
        .ok_or("The editor does not save")?;
    let Event::SaveToolServer { draft } = draft else {
        return Err("The editor saves something else".into());
    };
    if draft.args != "-y\n@example/files"
        || draft.kind != "stdio"
        || draft.variables.len() != 2
        || !draft.variables[0].saved
    {
        return Err(format!("The editor lost what was typed: {draft:?}").into());
    }
    view.settings.tools.editor = None;
    ui.workspace.select(Pane::Chat, &view, false);

    let thread = view.thread.as_mut().ok_or("The fixture has no thread")?;
    thread.tools = Some(ThreadToolsView {
        open: true,
        loaded: true,
        servers: vec![ThreadToolRowView {
            name: "files".into(),
            choice: "off".into(),
            default_label: "Default (on)".into(),
            ..Default::default()
        }],
        ..Default::default()
    });
    ui.update(&view, &changes, false, false);
    unsafe { Rdraw_frame() };
    save(&output.join("thread-tools.png"), ui.window)?;
    let form = widget(ui.window, c"thread-tools")?;
    if !super::widgets::is_visible(form) {
        return Err("The thread's tools are not shown".into());
    }
    widget(ui.window, c"thread-server:files")?;
    let closed = press(ui, c"thread-tools-close")?;
    if !sends(
        &closed,
        |event| matches!(event, Event::ThreadTools { action, .. } if action == "close"),
    ) {
        return Err("The thread's tools cannot be closed".into());
    }
    if let Some(thread) = view.thread.as_mut() {
        thread.tools = None;
    }
    ui.update(&view, &changes, false, false);
    if super::widgets::is_visible(form) {
        return Err("The thread's tools stayed".into());
    }
    Ok(())
}

/// The warning about the server's machine shows, says which, and can be hidden.
fn verify_machine_warning(ui: &mut Ui, view: &ViewModel) -> Result<(), Box<dyn std::error::Error>> {
    let mut low = view.clone();
    low.connection.machine_warning = Some(MachineWarningView {
        title: "This Mac is low on memory".into(),
        detail: "Agents may slow down.".into(),
    });
    let changes = Changes {
        connection: true,
        ..Default::default()
    };
    ui.update(&low, &changes, false, true);
    let banner = widget(ui.window, c"machine-warning")?;
    if !super::widgets::is_visible(banner)
        || !says(banner, "This Mac is low on memory. Agents may slow down.")
    {
        return Err("The machine's warning is not shown".into());
    }
    let hidden = press(ui, c"machine-warning-hide")?;
    if !sends(&hidden, |event| matches!(event, Event::HideMachineWarning)) {
        return Err("The machine's warning cannot be hidden".into());
    }
    ui.update(view, &changes, false, true);
    if super::widgets::is_visible(banner) {
        return Err("The machine's warning stayed".into());
    }
    Ok(())
}

fn verify_sidebar_footer(ui: &mut Ui, view: &ViewModel) -> Result<(), Box<dyn std::error::Error>> {
    use domovoi_desktop_host::prefs::SIDEBAR_MIN;
    let changes = Changes {
        sidebar: true,
        ..Default::default()
    };
    ui.set_sidebar_width_for_fixture(SIDEBAR_MIN);
    ui.update(view, &changes, false, false);
    for _ in 0..3 {
        ui.update(view, &Changes::default(), false, false);
        unsafe { Rdraw_frame() };
    }
    let sidebar = widget(ui.window, c"sidebar-surface")?;
    let (sidebar_x, sidebar_width) = horizontal_bounds(sidebar);
    for name in [
        c"sidebar-add" as &std::ffi::CStr,
        c"sidebar-grouping",
        c"sidebar-settings",
        c"sidebar-connection-status",
    ] {
        let (x, width) = horizontal_bounds(widget(ui.window, name)?);
        if x < sidebar_x - 1.0 || x + width > sidebar_x + sidebar_width + 1.0 {
            return Err(format!(
                "Footer widget {} escaped the narrow sidebar",
                name.to_string_lossy()
            )
            .into());
        }
    }
    Ok(())
}

fn gallery_pixels(width: u32, height: u32, seed: u32) -> Vec<u8> {
    let image = image::RgbaImage::from_fn(width, height, |x, y| {
        let fx = x as f32 / width as f32;
        let fy = y as f32 / height as f32;
        let wave = ((fx * 18.0 + seed as f32).sin() * 0.5 + 0.5) * 90.0;
        let panel = if x > width / 6 && x < width / 3 && y > height / 5 && y < height * 4 / 5 {
            70.0
        } else {
            0.0
        };
        let mut pixel = image::Rgba([
            (36.0 + fy * 130.0 + seed as f32 * 17.0) as u8,
            (62.0 + wave + panel) as u8,
            (108.0 + fx * 110.0 + panel) as u8,
            255,
        ]);
        if seed == 3 {
            if x < width / 8 && y < height / 8 {
                pixel = image::Rgba([240, 60, 60, 255]);
            } else if x > width * 7 / 8 && y > height * 7 / 8 {
                pixel = image::Rgba([80, 230, 110, 255]);
            }
        }
        pixel
    });
    let mut bytes = Vec::new();
    let _ = image::DynamicImage::ImageRgba8(image).write_to(
        &mut std::io::Cursor::new(&mut bytes),
        image::ImageFormat::Png,
    );
    bytes
}

fn gallery_view() -> (ViewModel, Vec<(ImageView, Vec<u8>)>) {
    let mut view = fixture();
    let mut loaded = Vec::new();
    let mut images = Vec::new();
    for index in 0..6u32 {
        let (width, height) = if index == 4 { (820, 1100) } else { (1280, 800) };
        let bytes = gallery_pixels(width, height, index);
        let image = ImageView {
            name: format!("capture-{}.png", index + 1),
            url: format!("fixture://gallery/{index}/full"),
            thumb_url: format!("fixture://gallery/{index}/thumb"),
            cache_key: format!("fixture-gallery-{index}"),
            width,
            height,
        };
        images.push(image.clone());
        loaded.push((image, bytes));
    }
    let group_images = images[..5].to_vec();
    if let Some(thread) = view.thread.as_mut() {
        thread.items = vec![
            std::sync::Arc::new(ItemView {
                id: "gallery-question".into(),
                kind: "user".into(),
                text: "Show me the six screenshots from the menu shader run.".into(),
                ..Default::default()
            }),
            std::sync::Arc::new(ItemView {
                id: "gallery-shots".into(),
                kind: "tool".into(),
                text: "Captured six frames".into(),
                images,
                ..Default::default()
            }),
            std::sync::Arc::new(ItemView {
                id: "gallery-group-summary".into(),
                kind: "tool".into(),
                group: "gallery-work".into(),
                group_summary: "Inspected five more frames".into(),
                group_images,
                text: "Viewed the remaining frames".into(),
                ..Default::default()
            }),
            std::sync::Arc::new(ItemView {
                id: "gallery-group-step".into(),
                kind: "tool".into(),
                group: "gallery-work".into(),
                text: "Compared the highlights".into(),
                ..Default::default()
            }),
        ];
    }
    (view, loaded)
}

fn gallery_load(ui: &mut Ui, loaded: &[(ImageView, Vec<u8>)]) {
    for (image, bytes) in loaded {
        for url in [image.tile_url(), image.url.as_str()] {
            ui.image_loaded(url, Some(bytes));
            let _ = ui.workspace.image_loaded(url, bytes);
        }
    }
}

/// Pictures of a view the core's tests wrote (`tools/chat-gallery.sh`), to
/// compare with the other clients'.
pub fn run_chat_gallery(recorded: &Path, output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(output)?;
    let mut view = ViewModel::default();
    domovoi_core::delta::ViewDelta::read(&std::fs::read(recorded)?)
        .ok_or("The recorded view is of another version")?
        .apply(&mut view);
    if unsafe { Rinit(R_BACKEND_METAL) } == 0 {
        return Err("Metal initialization failed".into());
    }
    let _raven = Raven;
    unsafe { Rset_animations_enabled(0) };
    let mut ui = Ui::new(Default::default())?;
    let changes = Changes {
        connection: true,
        sidebar: true,
        composer: true,
        thread_header: true,
        thread_order: true,
        ..Default::default()
    };
    for (name, width, height, dark) in [
        ("light", 1280, 1400, false),
        ("dark", 1280, 1400, true),
        ("narrow", 760, 1000, false),
    ] {
        set_fixture_look(&mut ui, dark);
        unsafe { Rwindow_set_size(ui.window, width, height) };
        ui.update(&view, &changes, false, dark);
        for _ in 0..4 {
            unsafe { Rdraw_frame() };
            ui.update(&view, &Changes::default(), false, dark);
        }
        unsafe { Rdraw_frame() };
        save(&output.join(format!("raven-{name}.png")), ui.window)?;
        let scroll = widget(ui.window, c"transcript-scroll")?;
        unsafe { Rscroll_box_set_offset(scroll, 0.0, 0.0) };
        for _ in 0..4 {
            ui.update(&view, &Changes::default(), false, dark);
            unsafe { Rdraw_frame() };
        }
        save(&output.join(format!("raven-{name}-start.png")), ui.window)?;
        ui.transcript(false).jump_to_latest();
    }
    Ok(())
}

/// Renders the adaptive gallery and the full-pane viewer for visual checks.
pub fn run_gallery_audit(output: &Path) -> Result<(), Box<dyn std::error::Error>> {
    std::fs::create_dir_all(output)?;
    if unsafe { Rinit(R_BACKEND_METAL) } == 0 {
        return Err("Metal initialization failed".into());
    }
    let _raven = Raven;
    unsafe { Rset_animations_enabled(0) };
    let mut ui = Ui::new(Default::default())?;
    set_fixture_look(&mut ui, true);
    let (view, loaded) = gallery_view();
    let changes = Changes {
        connection: true,
        sidebar: true,
        composer: true,
        thread_header: true,
        thread_order: true,
        rows: ["gallery-question".into(), "gallery-shots".into()].into(),
        ..Default::default()
    };
    unsafe { Rwindow_set_size(ui.window, 1280, 800) };
    ui.update(&view, &changes, false, true);
    unsafe { Rdraw_frame() };
    ui.update(&view, &Changes::default(), false, true);
    gallery_load(&mut ui, &loaded);
    for _ in 0..3 {
        ui.update(&view, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    save(&output.join("gallery-inline.png"), ui.window)?;

    // Arrow keys move between visible previews without queueing an action.
    let row_gallery = widget(ui.window, c"gallery-row:gallery-shots")?;
    let control = |index: usize| {
        let name = super::widgets::string(&format!("image-focus-{index}"));
        unsafe { Rwidget_find(row_gallery, name.as_ptr()) }
    };
    if control(0) == R_INVALID_ID || control(1) == R_INVALID_ID {
        return Err("Inline image controls were not named for keyboard focus".into());
    }
    unsafe { Rwidget_focus(control(0)) };
    if unsafe { Rwindow_get_focused_widget(ui.window) } != control(0) {
        return Err("The first inline image could not take focus".into());
    }
    unsafe { Rdraw_frame() };
    save(&output.join("gallery-inline-focus.png"), ui.window)?;
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_RIGHT, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_RIGHT, 0, 0);
    }
    if unsafe { Rwindow_get_focused_widget(ui.window) } != control(1) {
        return Err("Right did not move focus to the next inline image".into());
    }
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_DOWN, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_DOWN, 0, 0);
    }
    if unsafe { Rwindow_get_focused_widget(ui.window) } != control(4) {
        return Err("Down did not follow the gallery onto its second row".into());
    }
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_HOME, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_HOME, 0, 0);
    }
    if unsafe { Rwindow_get_focused_widget(ui.window) } != control(0) {
        return Err("Home did not return to the first inline image".into());
    }
    ui.actions();
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_ENTER, 0, 0);
    }
    if !ui.actions().iter().any(|action| {
        matches!(action, Action::OpenGallery { gallery, index: 0, .. } if gallery == "row:gallery-shots")
    }) {
        return Err("Enter did not open the focused inline image".into());
    }
    if !ui.transcript(false).focus_gallery("row:gallery-shots", 4)
        || unsafe { Rwindow_get_focused_widget(ui.window) } != control(4)
    {
        return Err("Returning from the viewer did not restore the opening preview".into());
    }

    // Compact activity previews use the same controls, with an overflow tile.
    let scroll = widget(ui.window, c"transcript-scroll")?;
    unsafe { Rscroll_box_set_offset(scroll, 0.0, 600.0) };
    for _ in 0..2 {
        ui.update(&view, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    let group_gallery = widget(ui.window, c"gallery-group:gallery-work")?;
    let group_control = |index: usize| {
        let name = super::widgets::string(&format!("image-focus-{index}"));
        unsafe { Rwidget_find(group_gallery, name.as_ptr()) }
    };
    let first = group_control(0);
    let overflow = group_control(3);
    if first == R_INVALID_ID || overflow == R_INVALID_ID || group_control(4) != R_INVALID_ID {
        return Err(
            "Activity previews did not collapse to three images and an overflow tile".into(),
        );
    }
    let (_, _, _, first_height) = widget_rect(first);
    if first_height < 80.0 || first_height > 128.0 {
        return Err(
            format!("Activity preview is not on the compact shelf: {first_height}px").into(),
        );
    }
    save(&output.join("gallery-group.png"), ui.window)?;
    unsafe { Rwidget_focus(first) };
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_END, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_END, 0, 0);
        Rdraw_frame();
    }
    if unsafe { Rwindow_get_focused_widget(ui.window) } != overflow {
        return Err("End did not reach the activity gallery's overflow control".into());
    }
    save(&output.join("gallery-group-focus.png"), ui.window)?;
    ui.transcript(false)
        .toggle_gallery("group:gallery-work".into());
    for _ in 0..2 {
        ui.update(&view, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    if group_control(4) == R_INVALID_ID
        || group_control(5) == R_INVALID_ID
        || group_control(6) != R_INVALID_ID
    {
        return Err(
            "Expanding an activity preview did not reveal all images and a collapse control".into(),
        );
    }
    save(&output.join("gallery-group-expanded.png"), ui.window)?;
    unsafe { Rscroll_box_set_offset(scroll, 0.0, 0.0) };

    let images: Vec<_> = loaded.iter().map(|(image, _)| image.clone()).collect();
    let _ = ui
        .workspace
        .show_gallery("row:gallery-shots".into(), images, 2, false, &view, true);
    ui.workspace.gallery_focus();
    for (image, bytes) in &loaded {
        let _ = ui.workspace.image_loaded(&image.url, bytes);
        let _ = ui.workspace.image_loaded(image.tile_url(), bytes);
    }
    for _ in 0..3 {
        ui.update(&view, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    let count = widget(ui.window, c"gallery-count")?;
    let count_text = unsafe { std::ffi::CStr::from_ptr(Rlabel_get_text(count)) }
        .to_string_lossy()
        .into_owned();
    if count_text != "3 of 6" {
        return Err(format!("Image viewer opened at the wrong image: {count_text}").into());
    }
    save(&output.join("gallery-viewer.png"), ui.window)?;

    // Viewer shortcuts are scoped to the open pane, not a particular widget.
    ui.actions();
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_RIGHT, 1, 0);
        Rwindow_inject_key(ui.window, R_KEY_RIGHT, 0, 0);
    }
    if !ui
        .actions()
        .iter()
        .any(|action| matches!(action, Action::GalleryStep(1)))
    {
        return Err("Right did not ask the open viewer to advance".into());
    }
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_RIGHT, 1, R_MOD_SHIFT as u32);
        Rwindow_inject_key(ui.window, R_KEY_RIGHT, 0, R_MOD_SHIFT as u32);
    }
    if !ui
        .actions()
        .iter()
        .any(|action| matches!(action, Action::GalleryPan(10.0, 0.0)))
    {
        return Err("Shift+Right did not pan the open viewer".into());
    }
    unsafe {
        Rwindow_inject_key(ui.window, R_KEY_EQUAL, 1, R_MOD_SHIFT as u32);
        Rwindow_inject_key(ui.window, R_KEY_EQUAL, 0, R_MOD_SHIFT as u32);
    }
    if !ui
        .actions()
        .iter()
        .any(|action| matches!(action, Action::GalleryZoomStep(1)))
    {
        return Err("Plus did not zoom the open viewer".into());
    }
    ui.actions();

    let zoom = widget(ui.window, c"gallery-zoom")?;
    ui.workspace.gallery_zoom_step(1);
    ui.update(&view, &Changes::default(), false, true);
    unsafe { Rdraw_frame() };
    let zoom_text = unsafe { std::ffi::CStr::from_ptr(Rlabel_get_text(zoom)) }
        .to_string_lossy()
        .into_owned();
    if zoom_text != "75%" {
        return Err(format!("Viewer stepped to the wrong zoom: {zoom_text}").into());
    }
    ui.workspace.gallery_zoom(false);
    ui.update(&view, &Changes::default(), false, true);
    unsafe { Rdraw_frame() };

    ui.workspace.gallery_step(1);
    ui.update(&view, &Changes::default(), false, true);
    unsafe { Rdraw_frame() };
    let count_text = unsafe { std::ffi::CStr::from_ptr(Rlabel_get_text(count)) }
        .to_string_lossy()
        .into_owned();
    if count_text != "4 of 6" {
        return Err(format!("Image viewer did not step forward: {count_text}").into());
    }
    save(&output.join("gallery-viewer-step.png"), ui.window)?;
    ui.workspace.gallery_zoom(true);
    for _ in 0..2 {
        ui.update(&view, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    save(&output.join("gallery-viewer-actual.png"), ui.window)?;

    // Enlarged images pan instead of switching when swiped.
    ui.workspace.gallery_drag(-120.0, 0.0);
    let _ = ui.workspace.gallery_swipe(-240.0);
    for _ in 0..2 {
        ui.update(&view, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    let count_text = unsafe { std::ffi::CStr::from_ptr(Rlabel_get_text(count)) }
        .to_string_lossy()
        .into_owned();
    if count_text != "4 of 6" {
        return Err(format!("Swiping an enlarged image changed selection: {count_text}").into());
    }
    save(&output.join("gallery-viewer-panned.png"), ui.window)?;

    // Navigation stops at the last image and closing remembers its origin.
    let _ = ui.workspace.gallery_step(100);
    let last = ui.workspace.gallery_step(100);
    if !last.is_empty() || unsafe { std::ffi::CStr::from_ptr(Rlabel_get_text(count)) } != c"6 of 6"
    {
        return Err("Image navigation did not stop at the last image".into());
    }
    if ui.workspace.gallery_opener() != Some(("row:gallery-shots".into(), 2, false)) {
        return Err("Image viewer forgot which thumbnail opened it".into());
    }

    unsafe { Rwindow_set_size(ui.window, 780, 620) };
    ui.workspace.gallery_zoom(false);
    for _ in 0..2 {
        ui.update(&view, &Changes::default(), false, true);
        unsafe { Rdraw_frame() };
    }
    save(&output.join("gallery-viewer-narrow.png"), ui.window)?;
    Ok(())
}

fn fixture() -> ViewModel {
    let thread = ThreadRowView {
        id: "fixture-thread".into(),
        project_id: "fixture-project".into(),
        project_title: "Desktop client".into(),
        project_icon: ProjectIconView {
            kind: "monogram".into(),
            text: "DC".into(),
            color: "blue".into(),
            ..Default::default()
        },
        title: "Review Raven navigation and a long conversation title".into(),
        status_label: "Working 1m".into(),
        status: "working".into(),
        unread: true,
        ..Default::default()
    };
    let mut items = vec![
        std::sync::Arc::new(ItemView {
            id: "question".into(),
            kind: "user".into(),
            text: "What should we verify before releasing the desktop client?".into(),
            ..Default::default()
        }),
        std::sync::Arc::new(ItemView {
            id: "activity".into(),
            kind: "tool".into(),
            group: "steps".into(),
            group_summary: "Read 2 files".into(),
            text: "Checked the layout".into(),
            collapsed: true,
            ..Default::default()
        }),
        std::sync::Arc::new(ItemView {
            id: "activity-2".into(),
            kind: "tool".into(),
            group: "steps".into(),
            text: "Checked the tests".into(),
            collapsed: true,
            ..Default::default()
        }),
    ];
    items.push(std::sync::Arc::new(ItemView {
        id: "answer".into(),
        kind: "assistant".into(),
        blocks: std::sync::Arc::new(vec![
            MarkdownBlock {
                kind: "heading".into(),
                text: "Release checks".into(),
                level: 2,
                ..Default::default()
            },
            MarkdownBlock {
                kind: "paragraph".into(),
                runs: vec![
                    MarkdownRun {
                        text: "Verify keyboard navigation".into(),
                        bold: true,
                        ..Default::default()
                    },
                    MarkdownRun {
                        text: " and preserve scroll position when the conversation updates ("
                            .into(),
                        ..Default::default()
                    },
                    MarkdownRun {
                        text: "transcript.rs".into(),
                        code: true,
                        ..Default::default()
                    },
                    MarkdownRun {
                        text: ").".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            },
            MarkdownBlock {
                kind: "table_row".into(),
                cells: vec!["Window".into(), "Coverage".into()],
                header: true,
                ..Default::default()
            },
            MarkdownBlock {
                kind: "table_row".into(),
                cells: vec!["Minimum size".into(), "Light and dark".into()],
                ..Default::default()
            },
            MarkdownBlock {
                kind: "code".into(),
                language: "sh".into(),
                text: "just raven-test".into(),
                ..Default::default()
            },
            MarkdownBlock {
                kind: "list_item".into(),
                text: "Open a long conversation and scroll through it".into(),
                ..Default::default()
            },
            MarkdownBlock {
                kind: "list_item".into(),
                text: "Send a message while a turn runs".into(),
                ..Default::default()
            },
            MarkdownBlock {
                kind: "list_item".into(),
                text: "Resize the window to its smallest".into(),
                ..Default::default()
            },
        ]),
        ..Default::default()
    }));
    let model = ModelOption {
        instance_id: "fixture-provider".into(),
        model: "fixture-model".into(),
        label: "Example model".into(),
        model_service_id: None,
        model_service_revision: None,
    };
    ViewModel {
        route: "thread".into(),
        connection: ConnectionView {
            state: "connected".into(),
            active_environment_id: "fixture-environment".into(),
            ..Default::default()
        },
        sidebar: SidebarView {
            grouping: "project".into(),
            selected_thread_id: Some(thread.id.clone()),
            projects: vec![SidebarProjectView {
                id: thread.project_id.clone(),
                title: thread.project_title.clone(),
                icon: thread.project_icon.clone(),
                expanded: true,
                threads: vec![
                    thread.clone(),
                    ThreadRowView {
                        id: "previous".into(),
                        title: "Review the previous release".into(),
                        age: "2h".into(),
                        ..Default::default()
                    },
                ],
                ..Default::default()
            }],
            ..Default::default()
        },
        thread: Some(ThreadPageView {
            id: thread.id,
            title: thread.title,
            project_title: thread.project_title,
            model_label: model.label.clone(),
            items,
            can_ask_side_chat: true,
            has_earlier: true,
            ..Default::default()
        }),
        composer: ComposerView {
            placeholder: "Reply…".into(),
            selected_model: Some(model),
            ..Default::default()
        },
        ..Default::default()
    }
}
