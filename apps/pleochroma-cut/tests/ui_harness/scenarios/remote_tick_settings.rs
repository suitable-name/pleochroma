//! Scenarios: what the running window shows while the remote tick and the startup settings
//! drive it. The stored sample count and the served compute mode, the
//! offline coordinator, Undo's recipient and the shortcuts after a field is removed
//! and the note a refused live dispatch gives.

mod suspend;

use super::{
    Scenario,
    dialogs::{click_center, edit_design},
    existing_install,
    design_helpers::open_tier_form,
    editor::{Card, open_new_design_dialog, show_edit_tab, template_design},
};
use crate::support::{
    Ctx, HarnessApp, SettingsSeed,
    app::{pump, wait_until},
    driving,
};
use pleochroma_cut::{
    CommandPaletteModel, EditorModel, ExportModel, GuideAllow, GuideModel,
    GuideStepData, KeyboardHolder, MainWindow, ParametersModel, PathBuilderModel, PathsModel,
    RemoteWorkerModel, SettingsModel,
    TiltModel, VariantsModel,
    harness_effects::judges::app_windows::{KeyboardReturn, keyboard_problem},
    harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, ModelRc, VecModel};
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle};

const WAIT: Duration = Duration::from_secs(10);
/// Tab presses that walk the whole window more than once.
const MAX_TABS: usize = 200;
/// `Key.Tab`, `Key.Return` and `Key.Escape` as the window receives them.
const TAB: &str = "\t";
const RETURN: &str = "\n";
const ESCAPE: &str = "\u{1b}";

/// What a step does to the window, with the words that name it in a finding.
type NamedStep = (&'static str, fn(&MainWindow));

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "remote_settings_samples_compute_and_launch_locks",
            seed: offline_coordinator,
            run: samples_compute_and_launch_locks,
        },
        Scenario {
            name: "remote_settings_offline_availability_and_undo_recipients",
            seed: offline_coordinator,
            run: offline_availability_and_undo_recipients,
        },
        Scenario {
            name: "remote_dispatch_refusal_note",
            seed: existing_install,
            run: dispatch_refusal_note,
        },
    ]
}

/// An existing install with 384 target samples, local live rendering and a coordinator that
/// cannot be reached (nothing listens and the certificate folder does not exist).
pub(super) fn offline_coordinator() -> SettingsSeed {
    SettingsSeed::Raw(
        "[settings]\ntarget_samples = 384\nlive_compute_target = \"LocalOnly\"\n\n\
         [settings.update_check]\nenabled = false\n\n\
         [settings.remote.connection]\naddress = \"127.0.0.1:1\"\n\
         cert_dir = \"harness-offline-certs\"\n"
            .to_owned(),
    )
}

/// The first element labelled `label` that reports whether it is enabled: a control, not a
/// plain text of the same words.
fn control(app: &HarnessApp, label: &str) -> Option<ElementHandle> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_enabled().is_some())
}

/// The text box labelled `label`.
fn field(app: &HarnessApp, label: &str) -> Option<ElementHandle> {
    app.main_view()
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::TextInput))
}

fn field_value(app: &HarnessApp, label: &str) -> Option<String> {
    field(app, label)
        .and_then(|element| element.accessible_value())
        .map(|value| value.to_string())
}

/// Whether the field got the keyboard; the finding `check` when it did not.
fn reached_field(ctx: &mut Ctx<'_>, check: &str, focused: Result<(), String>) -> bool {
    match focused {
        Ok(()) => true,
        Err(why) => ctx.expect(false, check, why),
    }
}

/// Opens a guide whose one step leaves file operations and the advanced tools as given.
fn lock_step(ui: &MainWindow, file_ops: bool, advanced: bool) {
    let step = GuideStepData {
        completion: "manual".into(),
        allow: GuideAllow {
            file_ops,
            advanced,
            view_tabs: true,
            history: true,
            ..GuideAllow::default()
        },
        ..GuideStepData::default()
    };
    let guide = ui.global::<GuideModel>();
    guide.set_steps(ModelRc::new(VecModel::from(vec![step])));
    guide.set_step_index(0);
    guide.set_collapsed(true);
    guide.set_open(true);
    pump(200);
}

/// Picks the command titled `title` in the command palette with the keyboard alone.
pub(super) fn run_from_palette(ctx: &mut Ctx<'_>, title: &str) {
    ctx.press("Ctrl+K");
    pump(200);
    let focused = driving::focus_field(ctx.app, Control::named("Search Commands"));
    if reached_field(ctx, "field-shows", focused) {
        if let Some(search) = field(ctx.app, "Search Commands") {
            search.set_accessible_value(title);
        }
        pump(200);
        ctx.press("Return");
        pump(300);
    }
    ctx.app
        .ui()
        .global::<CommandPaletteModel>()
        .invoke_close_palette();
    pump(150);
}

/// Whether the still export and the tilt window are open, closing both.
fn take_opened(ui: &MainWindow) -> (bool, bool) {
    let export = ui.global::<ExportModel>();
    let tilt = ui.global::<TiltModel>();
    let opened = (export.get_is_open(), tilt.get_dialog_open());
    export.set_is_open(false);
    tilt.set_dialog_open(false);
    pump(200);
    opened
}

/// Each launch lock on its own, through every route to the two windows: the Render tab's
/// buttons by mouse, the command palette by keyboard, the picture's Export menu and the
/// Files place. Fails when a route stays open under its lock, or when the other lock shuts it.
fn check_launch_locks(ctx: &mut Ctx<'_>, ui: &MainWindow, file_ops: bool, advanced: bool) {
    let locks = format!("file_ops {file_ops}, advanced {advanced}");
    lock_step(ui, file_ops, advanced);
    ui.set_active_tab(0);
    ui.global::<ParametersModel>().invoke_show_panel(3);
    pump(300);
    for (label, open, expected) in [
        ("Open Export Dialog...", file_ops, (true, false)),
        ("Open Tilt Video...", advanced, (false, true)),
    ] {
        let Some(button) = control(ctx.app, label) else {
            ctx.expect(
                false,
                "launch-button",
                format!("{label}: not shown ({locks})"),
            );
            continue;
        };
        ctx.expect(
            button.accessible_enabled() == Some(open),
            "launch-button-lock",
            format!("{label}: enabled should be {open} ({locks})"),
        );
        click_center(ui, &button);
        pump(200);
        let opened = take_opened(ui);
        ctx.expect(
            opened == if open { expected } else { (false, false) },
            "launch-mouse",
            format!("{label}: opened {opened:?} ({locks})"),
        );
    }
    for (title, open, expected) in [
        ("Export Render Image...", file_ops, (true, false)),
        ("Tilt Chart", advanced, (false, true)),
    ] {
        run_from_palette(ctx, title);
        let opened = take_opened(ui);
        ctx.expect(
            opened == if open { expected } else { (false, false) },
            "launch-keyboard",
            format!("{title}: opened {opened:?} ({locks})"),
        );
    }
    check_tab_route(ctx, ui, file_ops, advanced);
    check_menu_and_files_routes(ctx, ui, file_ops, advanced);
}

/// Presses Tab until the control labelled `label` holds the keyboard; `false` after a whole
/// round without it. Tab activates nothing on the way.
fn tab_to(app: &HarnessApp, ui: &MainWindow, label: &str) -> bool {
    (0..MAX_TABS).any(|_| {
        driving::stroke(ui.window(), TAB);
        control(app, label).and_then(|element| element.accessible_item_selected()) == Some(true)
    })
}

/// The Render tab's two buttons reached with Tab and pressed with Space. An open one opens its
/// window. A locked one takes no press, not even when the lock lands while it holds the
/// focus, and Tab does not reach it again.
fn check_tab_route(ctx: &mut Ctx<'_>, ui: &MainWindow, file_ops: bool, advanced: bool) {
    let locks = format!("file_ops {file_ops}, advanced {advanced}");
    for (label, open, expected) in [
        ("Open Export Dialog...", file_ops, (true, false)),
        ("Open Tilt Video...", advanced, (false, true)),
    ] {
        lock_step(ui, true, true);
        let reached = tab_to(ctx.app, ui, label);
        if !ctx.expect(
            reached,
            "launch-tab",
            format!("{label}: Tab does not reach it unlocked ({locks})"),
        ) {
            continue;
        }
        lock_step(ui, file_ops, advanced);
        driving::stroke(ui.window(), " ");
        pump(200);
        let opened = take_opened(ui);
        ctx.expect(
            opened == if open { expected } else { (false, false) },
            "launch-space",
            format!("{label}: Space opened {opened:?} ({locks})"),
        );
        if !open {
            // Leave the button, then look for it again.
            driving::stroke(ui.window(), TAB);
            let reached = tab_to(ctx.app, ui, label);
            ctx.expect(
                !reached,
                "launch-tab-locked",
                format!("{label}: Tab reaches the locked button ({locks})"),
            );
        }
    }
    lock_step(ui, file_ops, advanced);
}

fn check_menu_and_files_routes(ctx: &mut Ctx<'_>, ui: &MainWindow, file_ops: bool, advanced: bool) {
    let menu = driving::press(ctx.app, Control::named("Export"));
    pump(250);
    let row = control(ctx.app, "Picture...").and_then(|row| row.accessible_enabled());
    let why = menu.as_ref().err().cloned();
    ctx.expect(
        why.is_none() && row == Some(file_ops),
        "export-menu-lock",
        format!("Export menu {why:?}, Picture row enabled {row:?}, file_ops {file_ops}"),
    );
    if let Ok(credit) = menu {
        credit.judge(row.is_some());
    }
    ctx.press("Escape");
    pump(150);
    ui.set_active_tab(2);
    pump(300);
    for (label, open) in [
        ("Picture...", file_ops),
        ("Tilt Video...", advanced),
    ] {
        let enabled = control(ctx.app, label).and_then(|button| button.accessible_enabled());
        ctx.expect(
            enabled == Some(open),
            "files-button-lock",
            format!("Files place {label}: enabled {enabled:?}, expected {open}"),
        );
    }
    ui.set_active_tab(0);
    pump(300);
}

/// The 384 stored samples stay 384 on screen and on disk, the two launch locks
/// hold each on its own, and the labels follow the compute mode that serves the view.
fn samples_compute_and_launch_locks(ctx: &mut Ctx<'_>) {
    ctx.app.set_size(1366, 2200);
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    ui.set_active_tab(0);
    ui.global::<ParametersModel>().invoke_show_panel(3);
    pump(300);
    let samples = ui.global::<SettingsModel>().get_target_samples_count();
    let labelled = ctx
        .app
        .main_view()
        .labels()
        .iter()
        .any(|label| label.starts_with("384 samples"));
    ctx.expect(
        samples == 384 && labelled,
        "stored-samples-shown",
        format!("published {samples}, label shown: {labelled}"),
    );
    check_launch_locks(ctx, &ui, false, true);
    check_launch_locks(ctx, &ui, true, false);
    check_launch_locks(ctx, &ui, true, true);
    ui.global::<GuideModel>().set_open(false);
    pump(200);
    suspend::check_served_mode(ctx, &ui);
    drop(ui);
    if !ctx.restart("restart after the settings journey", || Ok(())) {
        return;
    }
    let samples = ctx
        .app
        .ui()
        .global::<SettingsModel>()
        .get_target_samples_count();
    let stored = std::fs::read_to_string(harness_support::settings_path()).unwrap_or_default();
    ctx.expect(
        samples == 384 && stored.lines().any(|line| line == "target_samples = 384"),
        "stored-samples-kept",
        format!("after a restart the window shows {samples}"),
    );
}

/// A coordinator that is configured but not reached: the still export offers no remote.
fn check_offline_export(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let remote = ui.global::<RemoteWorkerModel>();
    ctx.wait_for("the offline coordinator is published", WAIT, || {
        remote.get_availability().configured
    });
    ctx.expect(
        !remote.get_availability().reachable_render_capable,
        "offline-not-reachable",
        "a configured coordinator nobody answers for counts as reachable",
    );
    ui.global::<ExportModel>().set_is_open(true);
    pump(300);
    for (label, offered) in [
        ("Local Only", true),
        ("Remote Only", false),
        ("Local + Remote", false),
    ] {
        let enabled = control(ctx.app, label).and_then(|pill| pill.accessible_enabled());
        ctx.expect(
            enabled == Some(offered),
            "offline-export-choice",
            format!("{label}: enabled {enabled:?}, expected {offered}"),
        );
    }
    ui.global::<ExportModel>().set_is_open(false);
    pump(200);
}

/// Types into `label` and undoes it: the field alone changes back, the other field and the
/// design stay as they are.
fn check_field_undo(ctx: &mut Ctx<'_>, ui: &MainWindow, label: &str, other: &str) {
    let focused = driving::focus_field(ctx.app, Control::named(label));
    if !reached_field(ctx, "field-shows", focused) {
        return;
    }
    let before = field_value(ctx.app, label);
    let untouched = field_value(ctx.app, other);
    let design = harness_support::editor_design_dump();
    if !ctx.expect(design.is_some(), "field-undo-design", "no design is open") {
        return;
    }
    driving::stroke(ui.window(), "1");
    ctx.expect(
        field_value(ctx.app, label) != before,
        "typed",
        format!("typing into {label:?} changed nothing"),
    );
    for _ in 0..3 {
        if field_value(ctx.app, label) != before {
            ctx.press("Ctrl+Z");
        }
    }
    ctx.expect(
        field_value(ctx.app, label) == before,
        "field-undo",
        format!("Ctrl+Z did not restore {label:?}"),
    );
    ctx.expect(
        field_value(ctx.app, other) == untouched
            && harness_support::editor_design_dump() == design,
        "undo-recipient",
        format!("Ctrl+Z in {label:?} changed {other:?} or the design"),
    );
}

/// The design without and with its one edit.
type Designs<'a> = (Option<&'a str>, Option<&'a str>);

/// Whether a text field holds the keyboard, as the shortcuts ask it.
fn typing(ui: &MainWindow) -> bool {
    matches!(
        harness_support::keyboard_holder(ui.window()),
        KeyboardHolder::Line | KeyboardHolder::Text
    )
}

/// Whether the keyboard is back with a control that takes no text.
fn at_a_control(ui: &MainWindow) -> bool {
    harness_support::keyboard_holder(ui.window()) == KeyboardHolder::Control
}

/// Presses Ctrl+Z and Ctrl+Y: whether each reached the design, as `(undone, redone)`.
fn undo_and_redo_reach_the_design(ctx: &mut Ctx<'_>, (original, edited): Designs<'_>) -> (bool, bool) {
    ctx.press("Ctrl+Z");
    let undone = wait_until(WAIT, || {
        harness_support::editor_design_dump().as_deref() == original
    });
    ctx.press("Ctrl+Y");
    let redone = wait_until(WAIT, || {
        harness_support::editor_design_dump().as_deref() == edited
    });
    (undone, redone)
}

/// With `label` focused, `remove` takes its field off the window: the keyboard is released and
/// Ctrl+Z and Ctrl+Y reach the design again. `edited` and `original` are the design with and
/// without its one edit.
fn check_removed_field(
    ctx: &mut Ctx<'_>,
    ui: &MainWindow,
    label: &str,
    (what, remove): NamedStep,
    designs: Designs<'_>,
) {
    let focused = driving::focus_field(ctx.app, Control::named(label));
    if !reached_field(ctx, "field-shows", focused) {
        return;
    }
    ctx.expect(
        typing(ui),
        "field-claims",
        format!("{what}: the focused {label:?} does not have the keyboard"),
    );
    remove(ui);
    let released = wait_until(WAIT, || at_a_control(ui));
    ctx.expect(
        released,
        "removed-field-releases",
        format!("{what}: the removed field still owns the keyboard"),
    );
    let (undone, redone) = undo_and_redo_reach_the_design(ctx, designs);
    ctx.expect(
        undone,
        "shortcuts-recover",
        format!("{what}: Ctrl+Z did not undo the design"),
    );
    ctx.expect(
        redone,
        "shortcuts-recover",
        format!("{what}: Ctrl+Y did not redo the design"),
    );
}

/// The ways a focused field leaves the window, each with the field it removes.
fn check_every_removal(ctx: &mut Ctx<'_>, ui: &MainWindow, designs: Designs<'_>) {
    let editor = ui.global::<EditorModel>();
    let panel = ui.global::<ParametersModel>();
    let tier_form = |ui: &MainWindow| {
        ui.set_active_tab(0);
        ui.global::<ParametersModel>().invoke_show_panel(0);
        let editor = ui.global::<EditorModel>();
        editor.set_inspector_collapsed(false);
        editor.set_inspector_tab(0);
        pump(400);
    };
    let removals: [NamedStep; 3] = [
        ("another inspector tab", |ui| {
            ui.global::<EditorModel>().set_inspector_tab(1);
        }),
        ("a folded inspector", |ui| {
            ui.global::<EditorModel>().set_inspector_collapsed(true);
        }),
        ("another place", |ui| ui.set_active_tab(1)),
    ];
    for removal in removals {
        check_removed_field(ctx, ui, "Facet Name", removal, designs);
        tier_form(ui);
    }
    // A new flat tier's form is replaced by the concave one.
    editor.set_selected_tier_index(-1);
    pump(400);
    check_removed_field(
        ctx,
        ui,
        "Facet Name",
        ("the concave form", |ui| {
            ui.global::<EditorModel>().set_inspector_concave_mode(true);
        }),
        designs,
    );
    editor.set_inspector_concave_mode(false);
    editor.set_selected_tier_index(0);
    pump(400);
    let lighting: [NamedStep; 2] = [
        ("another panel tab", |ui| {
            ui.global::<ParametersModel>().invoke_show_panel(1);
        }),
        ("a folded panel", |ui| {
            ui.global::<ParametersModel>().set_open(false);
        }),
    ];
    for removal in lighting {
        panel.invoke_show_panel(2);
        pump(400);
        check_removed_field(ctx, ui, "Light Azimuth in Degrees", removal, designs);
    }
    tier_form(ui);
}

/// Fields inside forms and folds that go while they hold the keyboard: the variant form by
/// Return (Save) and by Escape (Cancel), the Run card of Paths folding, and Paths giving way
/// to Search.
fn check_forms_and_folds(ctx: &mut Ctx<'_>, ui: &MainWindow, designs: Designs<'_>) {
    let editor = ui.global::<EditorModel>();
    let variants = ui.global::<VariantsModel>();
    editor.set_inspector_tab(4);
    variants.set_view(1);
    variants.invoke_refresh();
    pump(400);
    let forms: [NamedStep; 2] = [
        ("the saved variant form", |ui| {
            let variants = ui.global::<VariantsModel>();
            variants.set_form_name("Kept".into());
            driving::stroke(ui.window(), RETURN);
        }),
        ("the cancelled variant form", |ui| {
            driving::stroke(ui.window(), ESCAPE);
        }),
    ];
    for form in forms {
        variants.invoke_begin_save(-1);
        pump(300);
        check_removed_field(ctx, ui, "Variant Name", form, designs);
        let closes = format!("{}: the variant form closes", form.0);
        if !ctx.wait_for(&closes, WAIT, || variants.get_form_mode() == 0) {
            return;
        }
    }
    let paths = ui.global::<PathsModel>();
    let folds: [NamedStep; 2] = [
        ("a folded Run card", |ui| {
            ui.global::<PathsModel>().set_run_card_open(false);
        }),
        ("Paths giving way to Search", |ui| {
            ui.global::<PathsModel>().set_active(false);
        }),
    ];
    editor.set_inspector_tab(2);
    for fold in folds {
        paths.set_active(true);
        paths.set_run_card_open(true);
        pump(400);
        check_removed_field(ctx, ui, "Seeds per Move", fold, designs);
    }
    editor.set_inspector_tab(0);
    pump(400);
}

/// The New Design dialog closes by its Cancel button under a focused field: the keyboard is
/// back with a control and Undo and Redo reach the design.
fn check_closed_dialog(ctx: &mut Ctx<'_>, ui: &MainWindow, designs: Designs<'_>) {
    if let Err(why) = open_new_design_dialog(ctx.app) {
        ctx.expect(false, "dialog-field", why);
        return;
    }
    let editor = ui.global::<EditorModel>();
    // The form of a template has the width field; the Stone tab has one with the same label.
    editor.set_new_template_index(1);
    pump(200);
    let width = Control::named("Girdle Width in Millimeters").inside_component("NewDesignDialog");
    let focused = driving::focus_field(ctx.app, width);
    if !reached_field(ctx, "dialog-field", focused) {
        return;
    }
    let field_held = harness_support::keyboard_holder(ui.window()) == KeyboardHolder::Line;
    let cancel = Control::named("Cancel").inside_component("NewDesignDialog");
    let credit = match driving::press(ctx.app, cancel) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "closed-dialog-releases", why);
            return;
        }
    };
    ctx.expect(
        !editor.get_new_dialog_open(),
        "dialog-closes",
        "Cancel left the New Design dialog open",
    );
    let home_after = wait_until(WAIT, || at_a_control(ui));
    let undo_redo = undo_and_redo_reach_the_design(ctx, designs);
    let problem = keyboard_problem(KeyboardReturn {
        field_held,
        home_after,
        undo_redo,
    });
    let held = problem.is_none();
    ctx.expect(held, "closed-dialog-releases", problem.unwrap_or_default());
    credit.judge(held);
}

/// The Add Culet Facets window closes under its focused angle field: the keyboard is released
/// and Undo reaches the design.
fn check_closed_builder(ctx: &mut Ctx<'_>, ui: &MainWindow, designs: Designs<'_>) {
    let builder = ui.global::<PathBuilderModel>();
    match driving::press(ctx.app, Control::named("More Ways to Add a Tier")) {
        Ok(menu) => menu.judge(ctx.app.main_view().has("Add Culet Facets")),
        Err(why) => {
            ctx.expect(false, "builder-angle-field", why);
            return;
        }
    }
    let picked = driving::press(ctx.app, Control::named("Add Culet Facets"));
    pump(400);
    if !ctx.wait_for(
        "the builder has read the stone",
        Duration::from_secs(30),
        || !matches!(builder.get_builder_status(), 1 | 4),
    ) {
        return;
    }
    let why = picked.as_ref().err().cloned();
    // 1: the builder of Add Culet Facets.
    let opened = why.is_none() && builder.get_builder_kind() == 1;
    if let Ok(credit) = picked {
        credit.judge(opened);
    }
    if !ctx.expect(
        opened,
        "builder-angle-field",
        why.unwrap_or_else(|| "the builder did not open".to_owned()),
    ) {
        return;
    }
    // The builder's own field: the Tier form has one with the same label.
    let angle = Control::named("Angle in Degrees").inside_component("TierBuilderPanel");
    let focused = driving::focus_field(ctx.app, angle);
    if !reached_field(ctx, "builder-angle-field", focused) {
        return;
    }
    builder.invoke_builder_cancel();
    let released = wait_until(WAIT, || at_a_control(ui));
    ctx.expect(
        released,
        "removed-field-releases",
        "the closed builder still owns the keyboard",
    );
    let (undone, redone) = undo_and_redo_reach_the_design(ctx, designs);
    ctx.expect(
        undone && redone,
        "shortcuts-recover",
        format!("after the builder closed: undone {undone}, redone {redone}"),
    );
}

/// An offline coordinator is offered nowhere it is needed, Undo goes to the
/// focused field alone, and after a focused field is removed Undo and Redo reach the design.
fn offline_availability_and_undo_recipients(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_tier_form(ctx) else {
        return;
    };
    check_offline_export(ctx, &ui);
    let original = harness_support::editor_design_dump();
    if !edit_design(ctx) {
        return;
    }
    pump(400);
    let edited = harness_support::editor_design_dump();
    if !ctx.expect(
        original.is_some() && edited.is_some(),
        "undo-designs",
        "no design is open",
    ) {
        return;
    }
    let designs = (original.as_deref(), edited.as_deref());
    check_field_undo(ctx, &ui, "Angle in Degrees", "Facet Name");
    check_field_undo(ctx, &ui, "Facet Name", "Angle in Degrees");
    check_every_removal(ctx, &ui, designs);
    check_forms_and_folds(ctx, &ui, designs);
    check_closed_builder(ctx, &ui, designs);
    check_closed_dialog(ctx, &ui, designs);
}

/// A live dispatch of a frame too large to travel tells the cutter once,
/// with the size; a frame that fits goes out without a note. Fails when the dispatch stops
/// showing the refusal.
fn dispatch_refusal_note(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let mark = harness_support::message_mark();
    let sent = harness_support::probe_live_dispatch(&ui, 8192);
    let said = harness_support::messages_since(mark);
    let after_refusal = harness_support::message_mark();
    ctx.expect(
        sent == Some(false),
        "refused-not-sent",
        format!("the oversized frame: sent {sent:?}"),
    );
    ctx.expect(
        said.len() == 1,
        "refusal-note",
        format!("these messages followed the refusal: {said:?}"),
    );
    ctx.expect_message(mark, "info", "A picture of 8192x8192 pixels is too large");
    pump(500);
    ctx.expect(
        harness_support::messages_since(after_refusal).is_empty(),
        "refusal-note-once",
        "the refusal was shown again",
    );
    let sent = harness_support::probe_live_dispatch(&ui, 64);
    ctx.expect(
        sent == Some(true) && harness_support::messages_since(after_refusal).is_empty(),
        "accepted-without-note",
        format!(
            "a frame that fits: sent {sent:?}, message {:?}",
            ui.get_toast_message()
        ),
    );
}
