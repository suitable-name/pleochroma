//! Scenarios: controls used from the keyboard in the wired main window.

mod controls;
mod dialog_keys;
mod form_dialogs;
mod menus;
mod new_design;
mod own_dialogs;
mod palette;
mod panel_focus;
mod prompts;
mod search_boxes;
mod shortcuts;
mod wheel;

use super::{
    Scenario,
    drag_gestures::{
        angle_thumb, design, free_pavilion, press_at, release_at, slider, step_count,
    },
    editor::{Card, show_edit_tab, signed_angles, template_design},
    dialogs::keyboard_questions,
    existing_install, raw_text_design_changes::open_text, raw_text_dialog::with_moved_first_angle,
    render_queue::queue_small_still,
};
use dialog_keys::{
    a_dialog_that_opens_under_a_question_takes_no_key,
    a_question_gives_the_keyboard_back_to_its_dialog, enter_in_a_dialog_field_confirms_once,
    start_up_questions_wait_for_every_dialog, tab_stays_in_the_dialog,
    the_welcome_dialog_opens_when_preferences_close,
};
use crate::support::{
    Ctx, ElementHandle,
    app::pump,
};
use crate::support::driving::{self, stroke, type_text};
use pleochroma_cut::{
    CommandModel, EditorModel, ExportModel, GuideModel, HelpModel, JobEditModel, KeyboardHolder,
    KeyboardModel, MainWindow, RawTextModel, RenderJobsModel, SliderModel, SliderPreset,
    harness_routes::control::Control,
    harness_support::{self, focus_path, holder_questions, keyboard_holder},
};
use slint::{ComponentHandle, Model, platform::Key};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    let mut all = dialog_scenarios();
    all.extend(shortcut_and_menu_scenarios());
    all.extend(prompts::scenarios());
    all.extend(own_dialogs::scenarios());
    all.extend(form_dialogs::scenarios());
    all.extend(panel_focus::scenarios());
    all.extend(search_boxes::scenarios());
    all.extend(wheel::scenarios());
    all
}

/// The keyboard inside dialogs and the start-up questions.
fn dialog_scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_typical_menu_is_used_from_the_keyboard",
            seed: existing_install,
            run: typical_menu,
        },
        Scenario {
            name: "a_pressed_button_that_goes_away_leaves_the_dialog_its_keys",
            seed: existing_install,
            run: a_pressed_button_that_goes_away_leaves_the_dialog_its_keys,
        },
        Scenario {
            name: "a_lost_keyboard_comes_home",
            seed: existing_install,
            run: a_lost_keyboard_comes_home,
        },
        Scenario {
            name: "a_question_gives_the_keyboard_back_to_its_dialog",
            seed: existing_install,
            run: a_question_gives_the_keyboard_back_to_its_dialog,
        },
        Scenario {
            name: "tab_stays_in_the_dialog",
            seed: existing_install,
            run: tab_stays_in_the_dialog,
        },
        Scenario {
            name: "enter_in_a_dialog_field_confirms_once",
            seed: existing_install,
            run: enter_in_a_dialog_field_confirms_once,
        },
        Scenario {
            name: "new_design_creates_on_enter_in_the_app",
            seed: existing_install,
            run: new_design::new_design_creates_on_enter_in_the_app,
        },
        Scenario {
            name: "a_dialog_that_opens_under_a_question_takes_no_key",
            seed: existing_install,
            run: a_dialog_that_opens_under_a_question_takes_no_key,
        },
        Scenario {
            name: "start_up_questions_wait_for_every_dialog",
            seed: existing_install,
            run: start_up_questions_wait_for_every_dialog,
        },
        Scenario {
            name: "an_idle_window_does_not_poll",
            seed: existing_install,
            run: an_idle_window_does_not_poll,
        },
        Scenario {
            name: "the_export_dialog_keeps_the_keyboard_when_an_export_starts_and_ends",
            seed: existing_install,
            run: the_export_dialog_keeps_the_keyboard,
        },
        Scenario {
            name: "tab_stays_in_the_export_dialog",
            seed: existing_install,
            run: tab_stays_in_the_export_dialog,
        },
        Scenario {
            name: "the_welcome_dialog_opens_when_preferences_close",
            seed: existing_install,
            run: the_welcome_dialog_opens_when_preferences_close,
        },
    ]
}

/// The shortcuts, the menus and the greyed controls.
fn shortcut_and_menu_scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "caps_lock_does_not_switch_a_shortcut_off",
            seed: existing_install,
            run: shortcuts::caps_lock_does_not_switch_a_shortcut_off,
        },
        Scenario {
            name: "redo_in_a_text_field_leaves_the_design_alone",
            seed: existing_install,
            run: shortcuts::redo_in_a_text_field_leaves_the_design_alone,
        },
        Scenario {
            name: "the_f6_key_moves_between_the_dialog_and_the_guide",
            seed: existing_install,
            run: shortcuts::f6_moves_between_the_dialog_and_the_guide,
        },
        Scenario {
            name: "a_menu_works_from_the_keyboard",
            seed: existing_install,
            run: menus::a_menu_works_from_the_keyboard,
        },
        Scenario {
            name: "a_press_outside_closes_the_menu_and_nothing_else",
            seed: existing_install,
            run: menus::a_press_outside_closes_the_menu_and_nothing_else,
        },
        Scenario {
            name: "a_menu_closes_with_its_window",
            seed: existing_install,
            run: menus::a_menu_closes_with_its_window,
        },
        Scenario {
            name: "a_screen_reader_choice_closes_the_menu",
            seed: existing_install,
            run: menus::a_screen_reader_choice_closes_the_menu,
        },
        Scenario {
            name: "the_toolbars_menus_work_from_the_keyboard",
            seed: existing_install,
            run: menus::the_toolbars_menus_work_from_the_keyboard,
        },
        Scenario {
            name: "a_menu_goes_with_its_button",
            seed: existing_install,
            run: menus::a_menu_goes_with_its_button,
        },
        Scenario {
            name: "pick_meet_in_the_menu_says_why_it_is_off",
            seed: existing_install,
            run: menus::pick_meet_in_the_menu_says_why_it_is_off,
        },
        Scenario {
            name: "a_greyed_control_says_why",
            seed: existing_install,
            run: controls::a_greyed_control_says_why,
        },
    ]
}

/// Whether something inside the export dialog has the keyboard.
fn export_dialog_holds_keyboard(ui: &MainWindow) -> bool {
    harness_support::keyboard_holder(ui.window()) != KeyboardHolder::Nothing
        && harness_support::focus_path(ui.window())
            .iter()
            .any(|name| name.as_str() == "ExportDialog")
}

/// Starting and ending an export removes the pressed button; the dialog keeps the keyboard.
fn the_export_dialog_keeps_the_keyboard(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let export = ui.global::<ExportModel>();
    export.set_is_open(true);
    pump(500);
    // The last control is "Start Export".
    ctx.press("Shift+Tab");
    export.set_is_exporting(true);
    pump(150);
    ctx.expect(
        export_dialog_holds_keyboard(&ui),
        "export-keyboard-lost",
        "the export started and nothing in the dialog has the keyboard",
    );
    // "Run in Background", then "Cancel Export".
    ctx.press("Shift+Tab");
    ctx.press("Shift+Tab");
    export.set_is_exporting(false);
    pump(150);
    ctx.expect(
        export_dialog_holds_keyboard(&ui),
        "export-keyboard-lost",
        "the export ended and nothing in the dialog has the keyboard",
    );
    ctx.press("Escape");
    pump(150);
    ctx.expect(
        !export.get_is_open(),
        "export-escape-closes",
        "Escape did not close the export dialog",
    );
}

/// Tab, Shift+Tab and Backtab never leave the export dialog.
fn tab_stays_in_the_export_dialog(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let export = ui.global::<ExportModel>();
    export.set_is_open(true);
    pump(500);
    for key in ["Tab", "Shift+Tab", "Backtab"] {
        for press in 0..60 {
            ctx.press(key);
            pump(0);
            if !ctx.expect(
                export_dialog_holds_keyboard(&ui),
                "export-tab-leaves",
                format!("{key} {press}: the focus left the export dialog"),
            ) {
                break;
            }
        }
    }
    export.set_is_open(false);
    pump(300);
}

/// A lesson that locks every group of controls but the History tab.
const LOCKING_LESSON: &str = "viewing-solid-picking";

/// More than the controls of any of these dialogs.
const MAX_TABS: usize = 80;

/// Whether the focused item is the element itself or one of its descendants.
fn holds_keyboard(ui: &MainWindow, element: &ElementHandle) -> bool {
    harness_support::focus_is_in(ui.window(), element)
}

/// Finds the actual focused button inside its dialog and activates it with Space.
pub(super) fn press_scoped_by_keys(ctx: &mut Ctx<'_>, scope: &str, label: &str) -> bool {
    let control = Control::named(label).role(AccessibleRole::Button).inside_component(scope);
    let focused = |ctx: &Ctx<'_>| {
        control.find_all(&ctx.app.main_view()).iter().any(|button| {
            holds_keyboard(ctx.app.ui(), button)
        })
    };
    let reached = focused(ctx) || (0..MAX_TABS).any(|_| {
        ctx.press("Tab");
        focused(ctx)
    });
    if !ctx.expect(
        reached,
        "button-reached",
        format!("Tab never reached {}: {:?}", control.label(), focus_path(ctx.app.ui().window())),
    ) {
        return false;
    }
    ctx.press("Space");
    true
}

fn escape_steps(ctx: &mut Ctx<'_>, label: &str, done: impl FnMut() -> bool) -> bool {
    ctx.press("Escape");
    ctx.wait_for(&format!("Escape after {label} takes the next step"), Duration::from_secs(10), done)
}

fn expect_focus_in_dialog(ctx: &mut Ctx<'_>, scope: &str, after: &str) {
    let focused = crate::support::reach("focus returns to the dialog", Duration::from_secs(10), || {
        Control::component(scope).find_all(&ctx.app.main_view()).iter().any(|dialog| {
            harness_support::focus_is_in(ctx.app.ui().window(), dialog)
        })
    });
    ctx.expect(
        focused.is_ok(),
        "keyboard-kept",
        format!("after {after}, focus was outside {scope}: {:?}", focus_path(ctx.app.ui().window())),
    );
}

const RAW_DIALOG: &str = "RawTextDialog";
const JOB_DIALOG: &str = "JobEditDialog";
const JOBS_PANEL: &str = "RenderJobsPanel";

/// Starts each question from freshly opened text and goes through the real dirty-text route.
fn raw_question_keys(ctx: &mut Ctx<'_>, ui: &MainWindow, ask_revert: bool, revert: bool) -> bool {
    let Some(original) = open_text(ctx, ui) else {
        return false;
    };
    let Some((edited, _)) = with_moved_first_angle(&original) else {
        return ctx.expect(false, "raw-keyboard-fixture", "the instructions have no tier angle");
    };
    let raw = ui.global::<RawTextModel>();
    raw.set_text(edited.as_str().into());
    raw.invoke_text_edited(edited.as_str().into());
    let bound = Duration::from_secs(10);
    if !ctx.wait_for("Edit as Text has an unapplied change", bound, || raw.get_text_differs()) {
        return false;
    }
    if ask_revert {
        if !press_scoped_by_keys(ctx, RAW_DIALOG, "Revert") {
            return false;
        }
    } else {
        ctx.press("Escape");
    }
    if !ctx.wait_for("the intended raw-text question opens", bound, || {
        raw.get_is_open() && raw.get_confirm_revert() == ask_revert
            && raw.get_confirm_discard() != ask_revert
    }) {
        return false;
    }
    let label = if revert { "Revert" } else { "Keep Editing" };
    let wanted = if revert { &original } else { &edited };
    if !press_scoped_by_keys(ctx, RAW_DIALOG, label)
        || !ctx.wait_for("the answer returns to the text", bound, || {
            raw.get_is_open() && !raw.get_busy() && !raw.get_confirm_revert()
                && !raw.get_confirm_discard() && raw.get_text().as_str() == wanted.as_str()
        })
    {
        return false;
    }
    expect_focus_in_dialog(ctx, RAW_DIALOG, label);
    if revert {
        escape_steps(ctx, label, || !raw.get_is_open())
    } else {
        escape_steps(ctx, label, || raw.get_is_open() && raw.get_confirm_discard())
            && press_scoped_by_keys(ctx, RAW_DIALOG, "Discard Edits")
            && ctx.wait_for("Discard Edits closes Edit as Text", bound, || !raw.get_is_open())
    }
}

fn raw_source_keys(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    let Some(original) = open_text(ctx, ui) else {
        return false;
    };
    let raw = ui.global::<RawTextModel>();
    let bound = Duration::from_secs(10);
    for cancel_by_button in [false, true] {
        if !press_scoped_by_keys(ctx, RAW_DIALOG, "Compare With...")
            || !ctx.wait_for("Compare With reveals its source choices", bound, || raw.get_choosing_source())
        {
            return false;
        }
        let editor_is_back = || {
            raw.get_is_open() && !raw.get_choosing_source() && !raw.get_compare_open()
                && raw.get_text() == original.as_str()
        };
        let back = if cancel_by_button {
            press_scoped_by_keys(ctx, RAW_DIALOG, "Cancel")
                && ctx.wait_for("Cancel leaves only the source choices", bound, editor_is_back)
        } else {
            escape_steps(ctx, "Compare With...", editor_is_back)
        };
        if !back {
            return false;
        }
        expect_focus_in_dialog(ctx, RAW_DIALOG, "leaving the comparison source choices");
    }
    escape_steps(ctx, "Cancel of Compare With...", || !raw.get_is_open())
}

/// A real queued job and a staged stale editor. Reload must restore its saved label and keep focus.
fn reload_job_keys(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let Some(id) = queue_small_still(ctx, Duration::from_secs(30)) else {
        return;
    };
    let jobs = ui.global::<RenderJobsModel>();
    let edit = ui.global::<JobEditModel>();
    let bound = Duration::from_secs(10);
    ui.global::<CommandModel>().invoke_run("jobs.open".into());
    jobs.invoke_edit_job(id);
    if !ctx.wait_for("the queued job editor opens", bound, || {
        jobs.get_panel_open() && edit.get_open() && !edit.get_refused()
    }) {
        return;
    }
    let saved_label = edit.get_label();
    edit.set_label("Uncommitted keyboard-test label".into());
    edit.invoke_edited();
    edit.set_refused(true);
    if press_scoped_by_keys(ctx, JOB_DIALOG, "Load the Job Again")
        && ctx.wait_for("reload restores the queued job's saved label", bound, || {
            edit.get_open() && !edit.get_refused() && edit.get_label() == saved_label
        })
    {
        expect_focus_in_dialog(ctx, JOB_DIALOG, "Load the Job Again");
        escape_steps(ctx, "Load the Job Again", || !edit.get_open() && jobs.get_panel_open());
    }
    if edit.get_open() {
        edit.invoke_cancel();
    }
}

fn render_job_panel_keys(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let jobs = ui.global::<RenderJobsModel>();
    let commands = ui.global::<CommandModel>();
    let bound = Duration::from_secs(10);
    commands.invoke_run("jobs.load_view".into());
    if ctx.wait_for("Load Job View opens the picker", bound, || {
        jobs.get_panel_open() && jobs.get_pick_view_mode()
    }) && press_scoped_by_keys(ctx, JOBS_PANEL, "Cancel")
        && ctx.wait_for("Cancel ends pick mode and keeps Render Jobs open", bound, || {
            jobs.get_panel_open() && !jobs.get_pick_view_mode()
        })
    {
        expect_focus_in_dialog(ctx, JOBS_PANEL, "Cancel of pick mode");
        escape_steps(ctx, "Cancel of pick mode", || !jobs.get_panel_open());
    }

    commands.invoke_run("jobs.open".into());
    if !ctx.wait_for("Render Jobs opens outside pick mode", bound, || {
        jobs.get_panel_open() && !jobs.get_pick_view_mode()
    }) || !press_scoped_by_keys(ctx, JOBS_PANEL, "Export Script...")
        || !ctx.wait_for("Export Script opens its section", bound, || jobs.get_script_open())
        || !press_scoped_by_keys(ctx, "ScriptExportSection", "Cancel")
        || !ctx.wait_for("Cancel closes only the script section", bound, || {
            jobs.get_panel_open() && !jobs.get_script_open()
        })
    {
        return;
    }
    expect_focus_in_dialog(ctx, JOBS_PANEL, "Cancel of Export Script");
    escape_steps(ctx, "Cancel of Export Script", || !jobs.get_panel_open());
}

fn a_pressed_button_that_goes_away_leaves_the_dialog_its_keys(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let raw = ui.global::<RawTextModel>();
    for (ask_revert, revert) in [(false, false), (true, false), (true, true)] {
        if !raw_question_keys(ctx, &ui, ask_revert, revert) && raw.get_is_open() {
            raw.invoke_close();
        }
    }
    if !raw_source_keys(ctx, &ui) && raw.get_is_open() {
        raw.invoke_close();
    }
    reload_job_keys(ctx, &ui);
    render_job_panel_keys(ctx, &ui);
    ctx.check_health("keyboard after a button disappears");
}

/// Whether every text of the menu entry lies inside the entry.
fn texts_lie_inside(entry: &ElementHandle) -> bool {
    let (at, size) = (entry.absolute_position(), entry.size());
    let texts = entry.query_descendants().match_inherits("Text").find_all();
    texts.len() >= 2
        && texts.iter().all(|text| {
            let (from, extent) = (text.absolute_position(), text.size());
            from.x >= at.x - 0.5
                && from.y >= at.y - 0.5
                && from.x + extent.width <= at.x + size.width + 0.5
                && from.y + extent.height <= at.y + size.height + 0.5
        })
}

/// The reason of every entry lies inside its entry, in the real font. Opens the menu from the
/// focused button and closes it again.
fn every_reason_fits(ctx: &mut Ctx<'_>, ui: &MainWindow, presets: &[SliderPreset]) {
    stroke(ui.window(), Key::Space);
    pump(300);
    for preset in presets {
        let name = format!("{}, {}. {}", preset.label, preset.value_text, preset.reason);
        let entry = ctx
            .app
            .main_view()
            .by_label(&name)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::Button));
        ctx.expect(
            entry.as_ref().is_some_and(texts_lie_inside),
            "typical-reason-fits",
            name,
        );
    }
    stroke(ui.window(), Key::Escape);
}

/// Selects the free pavilion tier in the Tier form; `false` without one.
fn show_pavilion_tier(ui: &MainWindow) -> bool {
    let editor = ui.global::<EditorModel>();
    let Some(pavilion) = free_pavilion(&editor) else {
        return false;
    };
    editor.set_inspector_tab(0);
    editor.set_inspector_height(700.0);
    editor.set_selected_tier_index(pavilion);
    pump(500);
    true
}

/// The presets the Tier form lists for the pavilion angle.
fn pavilion_presets(ui: &MainWindow) -> Vec<SliderPreset> {
    let editor = ui.global::<EditorModel>();
    let material = usize::try_from(editor.get_material_combo_index())
        .ok()
        .and_then(|at| editor.get_material_combo_options().row_data(at))
        .unwrap_or_default();
    ui.global::<SliderModel>()
        .invoke_angle_presets("Pavilion".into(), editor.get_effective_ri_text(), material)
        .iter()
        .collect()
}

/// Starts a template lesson over an edited design through its real unsaved-changes guard.
pub(super) fn start_locking_lesson(ctx: &mut Ctx<'_>, ui: &MainWindow, id: &str) -> bool {
    let editor = ui.global::<EditorModel>();
    let guide = ui.global::<GuideModel>();
    let bound = Duration::from_secs(20);
    if !ctx.expect(editor.get_is_dirty(), "lesson-dirty-design", "the lesson needs an unsaved design") {
        return false;
    }
    guide.invoke_start_guide(id.into());
    if !ctx.wait_for("the lesson asks about unsaved changes", bound, || {
        editor.get_unsaved_dialog_open() && !guide.get_open()
    }) {
        return false;
    }
    let discard = Control::named("Discard").inside_component("ConfirmActionDialog");
    match driving::press(ctx.app, discard) {
        Ok(credit) => {
            let opened = ctx.wait_for("the requested lesson opens on its first step", bound, || {
                guide.get_open() && guide.get_guide_id() == id && guide.get_step_index() == 0
                    && !editor.get_unsaved_dialog_open()
            });
            credit.judge(opened);
            opened
        }
        Err(why) => ctx.expect(false, "lesson-discard", why),
    }
}

/// With the guide lock on, the button reads why it is greyed out.
fn the_guide_lock_is_read_out(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    if !start_locking_lesson(ctx, ui, LOCKING_LESSON) {
        return;
    }
    let guide = ui.global::<GuideModel>();
    if !ctx.expect(!guide.invoke_allows_tier_form(), "typical-lock", "the lesson allows tier edits") {
        return;
    }
    show_edit_tab(ctx.app);
    if !ctx.expect(show_pavilion_tier(ui), "locked-pavilion", "the guided design has no free pavilion tier") {
        return;
    }
    let hint = guide.get_locked_hint();
    let typical = ctx.app.main_view().by_label("Typical Values").into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::Button));
    let said = typical.as_ref().and_then(ElementHandle::accessible_description);
    ctx.expect(
        !hint.is_empty() && said == Some(hint)
            && typical.is_some_and(|button| button.accessible_enabled() == Some(false)),
        "typical-locked",
        format!("the disabled Typical button reads {said:?}"),
    );
}

/// The "Typical" menu of the Tier form sets the pavilion angle from the keyboard.
fn typical_menu(ctx: &mut Ctx<'_>) {
    if !design(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    if !ctx.expect(
        show_pavilion_tier(&ui),
        "typical-tier",
        "no free pavilion tier",
    ) {
        return;
    }
    let presets = pavilion_presets(&ui);
    let Some(second) = presets.get(1).map(|preset| preset.value) else {
        ctx.expect(false, "typical-presets", "no second preset");
        return;
    };
    let steps = step_count(&ui);
    if slider(ctx.app, "Pavilion Angle").is_none() {
        ctx.expect(false, "typical-slider", "the angle slider is not on screen");
        return;
    }
    // A press on the thumb gives the slider the keyboard and changes nothing.
    let Some((x, y)) = angle_thumb(ctx.app, &ui) else {
        ctx.expect(false, "typical-slider", "the angle slider has no thumb");
        return;
    };
    press_at(&ui, x, y);
    release_at(&ui, x, y);
    for key in [Key::Tab, Key::Space, Key::DownArrow, Key::Return] {
        stroke(ui.window(), key);
    }
    pump(500);
    ctx.expect(
        signed_angles()
            .iter()
            .any(|a| (a.abs() - f64::from(second)).abs() < 0.01),
        "typical-chosen",
        format!("no tier has {second}"),
    );
    let path = pleochroma_cut_ui_units::focus_path(&ui);
    ctx.expect(
        path.iter().any(|id| id.starts_with("PresetMenu::")),
        "typical-focus",
        format!("{path:?}"),
    );
    every_reason_fits(ctx, &ui, &pavilion_presets(&ui));
    let now = step_count(&ui);
    ctx.expect(
        now == steps + 1,
        "typical-one-step",
        format!("{steps} steps, then {now}"),
    );
    the_guide_lock_is_read_out(ctx, &ui);
    ctx.check_health("typical menu");
}

fn a_lost_keyboard_comes_home(ctx: &mut Ctx<'_>) {
    keyboard_questions(ctx);
    let ui = ctx.app.ui().clone_strong();
    let help = ui.global::<HelpModel>();
    help.invoke_open_glossary("".into());
    pump(150);
    type_text(ui.window(), "table");
    ctx.expect(help.get_glossary_query() == "table", "glossary-query", "The search did not get the text.");
    ctx.press("Tab");
    ctx.press("Space");
    ctx.expect(help.get_glossary_query().is_empty(), "glossary-clear", "Space did not clear the search.");
    pump(150);
    ctx.press("Escape");
    ctx.expect(!help.get_glossary_open(), "glossary-closes", "Escape did not reach the glossary after its clear button went away.");
}

fn focus_is_within(ui: &MainWindow, component: &str) -> bool {
    focus_path(ui.window()).iter().any(|name| name == component)
}

fn an_idle_window_does_not_poll(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<KeyboardModel>().invoke_call_home();
    pump(150);
    let before = holder_questions();
    pump(300);
    ctx.expect(holder_questions() == before, "idle-does-not-poll", "The base scope is focused but the watcher still asks.");
    ctx.press("Tab");
    pump(100);
    let before = holder_questions();
    for _ in 0..3 {
        pump(100);
    }
    ctx.expect(
        holder_questions().saturating_sub(before) >= 2 && keyboard_holder(ui.window()) != KeyboardHolder::Nothing,
        "control-focus-is-watched",
        "The watcher should ask while a live control holds the keyboard.",
    );
}
