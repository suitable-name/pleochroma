//! Scenarios: the shortcuts with Caps Lock on and inside text fields, and the guide card's key.

use std::{cell::RefCell, fs, path::Path, rc::Rc, time::Duration};

use pleochroma_cut::{
    ColorPatternModel, CommandModel, EditorModel, GuideModel, KeyboardHolder, KeyboardModel,
    LibraryModel, MainWindow, PathsModel, PreferencesModel, RoughPlanModel, ViewportModel,
    harness_routes::{control::Control, operator::HeldKey},
    harness_support::{self, SecondaryWindow, editor_design_dump, keyboard_holder},
};
use pleochroma_cut_core::native::design_from_str;
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

use super::super::{
    design_helpers::{raise_inspector, tier_row},
    dialogs::{edit_design, press_last_or_report},
    editor::{Card, show_edit_tab, template_design},
    library::ensure_library_open,
    secondary_windows::wait_open,
};
use super::{LOCKING_LESSON, focus_is_within};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
    driving::{click_at, focus_field, pointer_press, press, scroll_to, send_held, stroke},
    fixtures::template_designs,
};

type Log = Rc<RefCell<Vec<&'static str>>>;

/// A handler that records `name`.
fn record(log: &Log, name: &'static str) -> impl Fn() + 'static {
    let log = Rc::clone(log);
    move || log.borrow_mut().push(name)
}

const CTRL: &[HeldKey] = &[HeldKey::Control];
const CTRL_SHIFT: &[HeldKey] = &[HeldKey::Control, HeldKey::Shift];

/// Presses `text` while `held` are down. The letter's case is the caller's: a chord string
/// would choose it from Shift, and Caps Lock does not.
fn chord(window: &slint::Window, held: &[HeldKey], text: &str) {
    for &key in held {
        send_held(window, key, true);
    }
    stroke(window, text);
    for &key in held {
        send_held(window, key, false);
    }
}

/// Undo and both Redo keys as Caps Lock sends them: the letter in the other case.
fn undo_and_redo_with_caps_lock(window: &slint::Window) {
    chord(window, CTRL, "Z");
    chord(window, CTRL_SHIFT, "z");
    chord(window, CTRL, "Y");
}

/// No window compares a shortcut's letter with its case.
pub(super) fn caps_lock_does_not_switch_a_shortcut_off(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    main_window_caps_lock(ctx, &ui);
    check_filter_key(ctx);
    check_color_pattern(ctx);
    check_planner(ctx);
}

/// The real Save As, Save and history commands act on one named document.
fn main_window_caps_lock(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    const FIRST: &str = "Caps Lock saved design";
    const EDITED: &str = "Caps Lock edited design";
    let editor = ui.global::<EditorModel>();
    if !name_dirty_document(ctx, ui, FIRST) {
        return;
    }
    ui.global::<KeyboardModel>().invoke_call_home();
    let path = ctx.scratch_file("caps_lock.psdd");
    harness_support::queue_picker_path(path.clone());
    chord(ui.window(), CTRL_SHIFT, "s");
    if !ctx.wait_for("Caps Lock Save As writes the first design", Duration::from_secs(15), || {
        !editor.get_is_dirty()
            && Path::new(editor.get_last_saved_path().as_str()) == path
            && harness_support::pending_picker_answers() == 0
            && saved_title_is(&path, FIRST)
    }) || !name_dirty_document(ctx, ui, EDITED) {
        return;
    }
    chord(ui.window(), CTRL, "S");
    if !ctx.wait_for("Caps Lock Save updates the existing design", Duration::from_secs(15), || {
        !editor.get_is_dirty()
            && Path::new(editor.get_last_saved_path().as_str()) == path
            && harness_support::pending_picker_answers() == 0
            && saved_title_is(&path, EDITED)
    }) {
        return;
    }
    for (held, letter) in [(CTRL_SHIFT, "z"), (CTRL, "Y")] {
        chord(ui.window(), CTRL, "Z");
        if !ctx.expect(
            editor.get_can_redo() && editor.get_design_title() == FIRST,
            "caps-lock-undo",
            format!("Ctrl+Z left {:?}, redo available {}", editor.get_design_title(), editor.get_can_redo()),
        ) {
            return;
        }
        chord(ui.window(), held, letter);
        ctx.expect(
            !editor.get_can_redo() && editor.get_design_title() == EDITED,
            "caps-lock-redo",
            format!("the Redo key {letter:?} left title {:?}", editor.get_design_title()),
        );
    }
}

fn saved_title_is(path: &Path, title: &str) -> bool {
    fs::read_to_string(path)
        .ok()
        .and_then(|text| design_from_str(&text).ok())
        .is_some_and(|loaded| pleochroma_editor::files::split_title(&loaded.design.meta.headers).0 == title)
}

/// The title creates a real unsaved edit without changing the solved stone.
fn name_dirty_document(ctx: &mut Ctx<'_>, ui: &MainWindow, title: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    let answer = editor.invoke_commit_design_title(title.into());
    ctx.expect(
        answer.is_empty() && editor.get_is_dirty() && editor.get_design_title() == title,
        "shortcut-edit-fixture",
        format!("the title {:?} is dirty: {}, answer {answer:?}", editor.get_design_title(), editor.get_is_dirty()),
    )
}

/// Ctrl+Shift+F with Caps Lock on goes to the tier filter, not to the library search.
fn check_filter_key(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<PreferencesModel>().set_simple_mode(false);
    let editor = ui.global::<EditorModel>();
    editor.set_tier_table_collapsed(false);
    pump(200);
    let pulse = editor.get_filter_focus_pulse();
    chord(ui.window(), CTRL_SHIFT, "f");
    pump(200);
    stroke(ui.window(), "q");
    pump(200);
    let search = ctx
        .app
        .main_view()
        .try_find("Search the Library")
        .and_then(|field| field.accessible_value())
        .map_or_default(|value| value.to_string());
    ctx.expect(
        editor.get_filter_focus_pulse() == pulse + 1 && !search.contains('q'),
        "caps-lock-filter-key",
        format!("Ctrl+Shift+F left the library search holding {search:?}"),
    );
}

fn check_color_pattern(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    harness_support::open_color_pattern_window(&ui);
    let opened = wait_open(SecondaryWindow::ColorPattern, true, 10);
    let Some(window) = harness_support::color_pattern_window().filter(|_| opened) else {
        ctx.expect(false, "pattern-opens", "the Color Pattern window did not open");
        return;
    };
    let log = Log::default();
    let model = window.global::<ColorPatternModel>();
    model.on_undo(record(&log, "undo"));
    model.on_redo(record(&log, "redo"));
    pump(150);
    undo_and_redo_with_caps_lock(window.window());
    let ran = log.take();
    ctx.expect(
        ran == ["undo", "redo", "redo"],
        "caps-lock-color-pattern",
        format!("the Color Pattern window ran {ran:?}"),
    );
}

fn check_planner(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<RoughPlanModel>().invoke_open();
    let opened = wait_open(SecondaryWindow::RoughPlanner, true, 10);
    let Some(window) = harness_support::rough_planner_window().filter(|_| opened) else {
        ctx.expect(false, "planner-opens", "the Rough Planner did not open");
        return;
    };
    pump(300);
    let log = Log::default();
    let model = window.global::<RoughPlanModel>();
    model.on_undo_shape(record(&log, "undo"));
    model.on_redo_shape(record(&log, "redo"));
    model.set_can_undo(true);
    model.set_can_redo(true);
    undo_and_redo_with_caps_lock(window.window());
    let ran = log.take();
    ctx.expect(
        ran == ["undo", "redo", "redo"],
        "caps-lock-planner",
        format!("the Rough Planner ran {ran:?}"),
    );
}

/// Both Redo keys and Ctrl+, with the caret in the field: the undone step stays undone and
/// Preferences stays closed.
fn redo_leaves_the_design(ctx: &mut Ctx<'_>, control: Control<'_>) {
    let label = control.label();
    if let Err(why) = focus_shortcut_field(ctx, control) {
        ctx.expect(false, "field-takes-the-keyboard", format!("{label}: {why}"));
        return;
    }
    let before = editor_design_dump();
    ctx.press("Ctrl+Shift+Z");
    ctx.press("Ctrl+Y");
    chord(ctx.app.ui().window(), CTRL, ",");
    pump(150);
    let ui = ctx.app.ui().clone_strong();
    let can_redo = ui.global::<EditorModel>().get_can_redo();
    ctx.expect(
        can_redo && editor_design_dump() == before,
        "redo-in-a-field",
        format!("{label}: Redo changed the design"),
    );
    let preferences = ui.global::<PreferencesModel>();
    ctx.expect(
        !preferences.get_dialog_open(),
        "preferences-in-a-field",
        format!("{label}: Ctrl+, opened Preferences"),
    );
    preferences.set_dialog_open(false);
}

/// Focuses the actual text input or the editable part of its labelled spin box.
fn focus_shortcut_field(ctx: &Ctx<'_>, control: Control<'_>) -> Result<(), String> {
    let matches = control.find_all(&ctx.app.main_view());
    let [field] = matches.as_slice() else {
        return Err(format!("expected one field, found {}", matches.len()));
    };
    if field.accessible_role() != Some(AccessibleRole::Spinbox) {
        return focus_field(ctx.app, control);
    }
    let credit = pointer_press(ctx.app, control)?;
    let window = ctx.app.ui().window();
    let typing = matches!(keyboard_holder(window), KeyboardHolder::Line | KeyboardHolder::Text)
        && harness_support::focus_is_in(window, field);
    credit.judge(typing);
    if typing {
        Ok(())
    } else {
        Err(format!("keyboard focus after the click: {:?}", harness_support::focus_path(window)))
    }
}

/// Opens the New Tag field of the first library design through its row menu.
fn open_new_tag(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    if let Some(row) = library.get_diagram_list().row_data(0) {
        library.invoke_select_diagram(row.id);
        pump(300);
    }
    let check = "new-tag-prompt";
    let Some(menu) = press_last_or_report(ctx, &["More Actions for"], check) else {
        return;
    };
    pump(200);
    let Some(add) = press_last_or_report(ctx, &["Add Tag"], check) else {
        menu.failed();
        return;
    };
    pump(200);
    let shown = ctx.app.main_view().has("New Tag");
    ctx.expect(shown, check, "the card menu did not open the New Tag field");
    menu.judge(shown);
    add.judge(shown);
}

/// Selects the first library design and presses its pencil; `false` after a finding.
fn open_rename(ctx: &mut Ctx<'_>) -> bool {
    ensure_library_open(ctx);
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let viewport = ui.global::<ViewportModel>();
    let Some(row) = library.get_diagram_list().row_data(0) else {
        return ctx.expect(false, "library-titles", "the library is empty");
    };
    library.invoke_select_diagram(row.id);
    if !ctx.wait_for("the editable local row owns the full detail", Duration::from_secs(30), || {
        let detail = library.get_current_detail();
        detail.id == row.id && detail.is_local && detail.title == row.title
            && library.get_selected_entry_id() == row.id && library.get_requested_entry_id() == row.id
            && library.get_edit_reason().is_empty()
            && viewport.get_view_owner() == 2 && viewport.get_view_only_reason() == 1
    }) {
        return false;
    }
    let pencil = Control::named("Rename This Design").role(AccessibleRole::Button)
        .inside_component("DetailHeaderView");
    let rename = match pointer_press(ctx.app, pencil) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "rename-pencil", why),
    };
    let field = Control::named("Design Title").role(AccessibleRole::TextInput)
        .inside_component("DetailHeaderView");
    let app = &*ctx.app;
    let shown = crate::support::reach("the pencil opens the chosen row's title field", Duration::from_secs(5), || {
        library.get_renaming_id() == row.id && library.get_rename_text() == row.title
            && field.find_all(&app.main_view()).iter().any(|entry| harness_support::focus_is_in(ui.window(), entry))
    });
    rename.judge(shown.is_ok());
    ctx.expect(shown.is_ok(), "rename-pencil", format!("{shown:?}"))
}

const fn paths_to_show() -> Control<'static> {
    Control::named("Paths to Show").role(AccessibleRole::Spinbox).inside_component("PathsView")
}

const fn candidates_to_keep() -> Control<'static> {
    Control::named("Number of Candidates to Keep")
        .role(AccessibleRole::Spinbox)
        .inside_component("OptimizeRunCard")
}

/// Hands the picture back to the editor and opens the real Optimize inspector.
fn open_candidate_settings(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let viewport = ui.global::<ViewportModel>();
    ui.invoke_edit_view_entered();
    if !ctx.wait_for("the own design is back in the picture", Duration::from_secs(30), || {
        viewport.get_view_owner() == 1 && !viewport.get_view_only()
    }) {
        return false;
    }
    raise_inspector(ctx.app);
    ui.global::<CommandModel>().invoke_run("view.inspector_optimize".into());
    let settings = Control::named("Run Settings")
        .role(AccessibleRole::Button)
        .inside_component("OptimizeRunCard");
    let opened = scroll_to(ctx.app, "EditorView", settings).and_then(|()| press(ctx.app, settings));
    match opened {
        Ok(credit) => {
            let reached = scroll_to(ctx.app, "EditorView", candidates_to_keep());
            credit.judge(reached.is_ok());
            ctx.expect(reached.is_ok(), "run-settings", format!("Candidates field: {reached:?}"))
        }
        Err(why) => ctx.expect(false, "run-settings", why),
    }
}

/// The Paths view of the Optimize tab with its Run card open and "Paths to Show" in view.
fn open_paths_to_show(ctx: &mut Ctx<'_>) -> bool {
    let ui = ctx.app.ui().clone_strong();
    let paths = ui.global::<PathsModel>();
    let segment = Control::named("Paths")
        .role(AccessibleRole::RadioButton)
        .inside_component("OptimizeTab");
    let credit = match scroll_to(ctx.app, "EditorView", segment).and_then(|()| press(ctx.app, segment)) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "paths-mode", why),
    };
    let opened = paths.get_active();
    credit.judge(opened);
    if !ctx.expect(opened, "paths-mode", "the Paths segment opened nothing") {
        return false;
    }
    paths.set_run_card_open(true);
    pump(30);
    let reached = scroll_to(ctx.app, "EditorView", paths_to_show());
    ctx.expect(reached.is_ok(), "paths-to-show", format!("{reached:?}"))
}

/// The control: with the keyboard on the tier table Ctrl+Y redoes the step.
fn redo_on_the_tier_table(ctx: &mut Ctx<'_>, edited: &str) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    ui.global::<CommandModel>().invoke_run("view.inspector_tier".into());
    editor.set_tier_table_collapsed(false);
    editor.set_inspector_collapsed(true);
    pump(300);
    let Some(row) = tier_row(ctx.app, 1) else {
        ctx.expect(false, "first-row", "the first tier row is not shown");
        return;
    };
    // Click the tier number, away from the row's angle field and action buttons.
    let (at, size) = (row.absolute_position(), row.size());
    click_at(ui.window(), at.x + 12.0_f32.min(size.width / 2.0), at.y + size.height / 2.0);
    if !ctx.expect(
        editor.get_can_redo() && editor.get_selected_tier_index() == 0
            && focus_is_within(&ui, "EditorTierTable"),
        "redo-table-ready",
        format!("can redo {}, focus {:?}", editor.get_can_redo(), harness_support::focus_path(ui.window())),
    ) {
        return;
    }
    ctx.press("Ctrl+Y");
    ctx.wait_for("Ctrl+Y on the tier table restores the authored edit", Duration::from_secs(5), || {
        !editor.get_can_redo() && editor_design_dump().as_deref() == Some(edited)
    });
}

/// The five fields that claim nothing: the header's search box, the rename field, New Tag, the
/// Candidates box and "Paths to Show".
pub(super) fn redo_in_a_text_field_leaves_the_design_alone(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_with_library(&template_designs()) {
        return;
    }
    ctx.app.set_size(2560, 1440);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    if !name_dirty_document(ctx, &ui, "Own design for keyboard shortcuts") || !edit_design(ctx) {
        return;
    }
    let Some(edited) = editor_design_dump() else {
        ctx.expect(false, "shortcut-edit-fixture", "the edited design is missing");
        return;
    };
    editor.invoke_undo();
    if !ctx.expect(
        wait_until(Duration::from_secs(5), || {
            editor.get_can_redo() && editor.get_is_dirty()
                && editor_design_dump().is_some_and(|undone| undone != edited)
        }),
        "one-undone-step",
        "Undo did not leave the own design dirty with its tier edit available to redo",
    ) {
        return;
    }
    redo_leaves_the_design(ctx, Control::named("Search the Library").role(AccessibleRole::TextInput));
    ui.set_active_tab(0);
    if open_rename(ctx) {
        redo_leaves_the_design(ctx, Control::named("Design Title").role(AccessibleRole::TextInput));
        ctx.press("Escape");
        pump(200);
    }
    open_new_tag(ctx);
    redo_leaves_the_design(ctx, Control::named("New Tag").role(AccessibleRole::TextInput));
    ctx.press("Escape");
    pump(200);
    if open_candidate_settings(ctx, &ui) {
        redo_leaves_the_design(ctx, candidates_to_keep());
    }
    if open_paths_to_show(ctx) {
        redo_leaves_the_design(ctx, paths_to_show());
    }
    redo_on_the_tier_table(ctx, &edited);
}

/// The lifted guide card is reachable in the wired window, and F6 leads back.
pub(super) fn f6_moves_between_the_dialog_and_the_guide(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let guide = ui.global::<GuideModel>();
    guide.invoke_start_guide(LOCKING_LESSON.into());
    if !ctx.expect(
        wait_until(Duration::from_secs(20), || guide.get_open()),
        "lesson-starts",
        "the lesson did not start",
    ) {
        return;
    }
    ui.global::<PreferencesModel>().set_dialog_open(true);
    pump(300);
    for (component, step) in [
        ("GuideOverlayLayer", "the first F6"),
        ("PreferencesDialog", "the second F6"),
    ] {
        ctx.press("F6");
        pump(150);
        ctx.expect(
            focus_is_within(&ui, component),
            "f6-moves",
            format!(
                "{step} did not reach {component}: {:?}",
                harness_support::focus_path(ui.window())
            ),
        );
    }
}
