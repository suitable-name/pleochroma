//! Scenario: a parameter-panel control changes the design through its real element.
//!
//! The static panel checks (`tests/parameter_panels.rs`) read sources as text. This scenario is the
//! behaviour half: it types arithmetic into the Stone tab's Girdle Width box, presses Enter, and
//! asserts the design's own girdle width (`EditorModel.design_girdle_diameter_text`, pushed from
//! the editor session) moved to the evaluated value. A binding that is wired in the text but
//! broken in the app leaves the design's value where it was and fails here.

mod high_tile;

use super::{
    Scenario,
    color_intent::{reveal_in_sidebar, stone_tab},
    existing_install,
    hdr_lighting::{Map, WAIT, load_and_wait, write_map},
    design_helpers::{text_field, type_into},
};
use crate::support::{
    Ctx, HarnessApp,
    app::pump,
    driving::{self, stroke},
};
use pleochroma::optics::raytracer::LightingPreset;
use pleochroma_cut::{
    EditorModel, ExportModel, MainWindow, ParametersModel, PreferencesModel, SettingsModel,
    ViewportModel, harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model, SharedString};
use uiprobe::AccessibleRole;

/// The accessible name of the Stone tab's girdle width box.
const GIRDLE_WIDTH: &str = "Girdle Width in Millimeters";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "parameter_panel_girdle_width_changes_the_design",
            seed: existing_install,
            run: girdle_width_changes_the_design,
        },
        Scenario {
            name: "the_head_shadow_reset_link_returns_sixteen_degrees",
            seed: existing_install,
            run: head_shadow_reset_returns_the_default,
        },
        Scenario {
            name: "the_stone_pose_hint_drops_the_tray_sentence_under_the_grading_tray",
            seed: existing_install,
            run: tray_texts_follow_the_effective_light,
        },
        Scenario {
            name: "product_shot_does_not_build_the_solid_on_the_window_thread",
            seed: existing_install,
            run: product_shot_measures_off_the_window_thread,
        },
        Scenario {
            name: "a_reset_of_no_tab_leaves_the_design_alone",
            seed: existing_install,
            run: reset_of_no_tab_leaves_the_design_alone,
        },
        Scenario {
            name: "saving_over_a_lighting_asks_and_keep_leaves_it_alone",
            seed: existing_install,
            run: saving_over_a_lighting_asks,
        },
        Scenario {
            name: "saved_lighting_actions_keep_the_keyboard",
            seed: existing_install,
            run: saved_lighting_actions_keep_the_keyboard,
        },
        Scenario {
            name: "the_save_row_saves_only_on_enter_or_its_button",
            seed: existing_install,
            run: save_row_saves_only_on_enter,
        },
        Scenario {
            name: "the_high_tile_raises_no_advanced_note",
            seed: existing_install,
            run: high_tile::the_high_tile_raises_no_advanced_note,
        },
        Scenario {
            name: "the_bounce_note_needs_a_graphics_card_in_the_app",
            seed: existing_install,
            run: bounce_note_needs_a_graphics_card,
        },
    ]
}

/// The Render tab in Advanced: the note under Ray Bounces shows from 64 bounces on, and only
/// where a graphics card can take part. No coordinator is set up.
fn bounce_note_needs_a_graphics_card(ctx: &mut Ctx<'_>) {
    const NOTE: &str = "On a graphics card this many bounces take much longer.";
    /// The row below the note: with it in view, the note's place is in view.
    const BELOW: &str = "Denoise Live View";
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    ui.global::<PreferencesModel>().set_simple_mode(false);
    ui.global::<ParametersModel>().invoke_show_panel(3);
    pump(300);
    let settings = ui.global::<SettingsModel>();
    for (gpu_build, count, shown) in [
        (false, 128, false),
        (true, 24, false),
        (true, 63, false),
        (true, 64, true),
        (true, 128, true),
    ] {
        settings.set_gpu_build(gpu_build);
        settings.set_local_compute_target_index(1);
        settings.set_bounce_count(count);
        pump(300);
        let below = reveal_in_sidebar(ctx.app, BELOW);
        let has = ctx.app.main_view().has(NOTE);
        ctx.expect(
            below && has == shown,
            "bounce-note",
            format!("gpu build {gpu_build}, {count} bounces: the note shows is {has}"),
        );
    }
    ctx.check_health("the bounce note");
}

const RENAME_STRIP: &str = "Rename this saved lighting";
const DELETE_STRIP: &str = "Delete this saved lighting";
/// The rename field of "Shop".
const SHOP_RENAME: &str = "New Name for Saved Lighting Shop";
/// The button that answers the Delete question of "Bench" with yes.
const CONFIRM_DELETE: &str = "Confirm deleting the saved lighting Bench";

/// Presses a key and lets the panel follow.
fn press_key(ui: &MainWindow, text: impl Into<SharedString>) {
    stroke(ui.window(), text);
    pump(300);
}

/// Presses the control labelled `label` in the side panel and judges the press by `seen`;
/// whether the control was there.
fn press_in_panel(
    ctx: &mut Ctx<'_>,
    label: &str,
    seen: impl FnOnce(&HarnessApp) -> bool,
) -> bool {
    reveal_in_sidebar(ctx.app, label);
    let pressed = driving::press(ctx.app, Control::named(label));
    pump(300);
    match pressed {
        Ok(credit) => {
            credit.judge(seen(ctx.app));
            true
        }
        Err(why) => ctx.expect(
            false,
            "control-showing",
            format!("{label} is not showing: {why}"),
        ),
    }
}

/// The keyboard is on the "..." button of `name`, whose options are open: Space closes them
/// and opens them again.
fn expect_on_options_button(ctx: &mut Ctx<'_>, ui: &MainWindow, name: &str, what: &str) {
    let chip = format!("Saved Lighting Options {name}");
    press_key(ui, " ");
    reveal_in_sidebar(ctx.app, &chip);
    let closed = !ctx.app.main_view().has(RENAME_STRIP);
    press_key(ui, " ");
    let open = reveal_in_sidebar(ctx.app, RENAME_STRIP);
    ctx.expect(
        closed && open,
        "keyboard-on-options",
        format!("after {what}: closed {closed}, opened again {open}"),
    );
}

/// The wired Lighting tab: after a rename, its Escape and both answers of the Delete question
/// the keyboard is where the cutter goes on.
fn saved_lighting_actions_keep_the_keyboard(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let saved = viewport.invoke_save_lighting("Shop".into(), false, true).saved;
    if !ctx.expect(saved, "preset-saved", "Shop was not saved") {
        return;
    }
    ui.global::<ParametersModel>().invoke_show_panel(2);
    pump(300);
    let renaming = |app: &HarnessApp| reveal_in_sidebar(app, SHOP_RENAME);
    if !(press_in_panel(ctx, "Saved Lighting Options Shop", |app| {
        reveal_in_sidebar(app, RENAME_STRIP)
    }) && press_in_panel(ctx, RENAME_STRIP, renaming))
    {
        return;
    }
    press_key(&ui, slint::platform::Key::Escape);
    expect_on_options_button(ctx, &ui, "Shop", "Escape in the rename");

    if !press_in_panel(ctx, RENAME_STRIP, renaming) {
        return;
    }
    let typed = type_into(ctx, text_field(SHOP_RENAME), "Bench");
    if !ctx.expect(typed, "rename-field", "the rename field is not showing") {
        return;
    }
    press_key(&ui, "\n");
    expect_on_options_button(ctx, &ui, "Bench", "the rename");

    let asking = |app: &HarnessApp| reveal_in_sidebar(app, CONFIRM_DELETE);
    if !press_in_panel(ctx, DELETE_STRIP, asking) {
        return;
    }
    press_key(&ui, " ");
    expect_on_options_button(ctx, &ui, "Bench", "Keep");

    let listed = || {
        viewport
            .get_lighting_presets()
            .iter()
            .any(|preset| preset.name.as_str() == "Bench")
    };
    if !(press_in_panel(ctx, DELETE_STRIP, asking)
        && press_in_panel(ctx, CONFIRM_DELETE, |_| !listed()))
    {
        return;
    }
    ctx.expect(!listed(), "deleted", "Bench is still listed");
    ctx.check_health("the actions of a saved lighting");
}

/// The wired save row: Escape closes it without saving, Enter saves, and the keyboard is on
/// "Save Current" both times.
fn save_row_saves_only_on_enter(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let count = viewport.get_lighting_presets().row_count();
    if !type_shop_into_the_save_row(ctx, &ui) {
        return;
    }
    press_key(&ui, slint::platform::Key::Escape);
    ctx.expect(
        !ctx.app.main_view().has(SAVE_NAME)
            && viewport.get_lighting_presets().row_count() == count,
        "escape",
        "after Escape the row shows or something was saved",
    );
    // The keyboard is on "Save Current": Space opens the row again, Enter saves.
    press_key(&ui, " ");
    let reopened = reveal_in_sidebar(ctx.app, SAVE_NAME);
    ctx.expect(reopened, "reopened", "Space did not open the row after Escape");
    press_key(&ui, "\n");
    ctx.expect(
        viewport.get_lighting_presets().row_count() == count + 1,
        "saved",
        "Enter did not save the suggested name",
    );
    press_key(&ui, " ");
    let again = reveal_in_sidebar(ctx.app, SAVE_NAME);
    ctx.expect(again, "after-save", "Space did not open the row after the save");
    ctx.check_health("the save row");
}

/// The name field of the row that "Save Current" opens.
const SAVE_NAME: &str = "Name for the Saved Lighting";
const REPLACE_SHOP: &str = "Replace the saved lighting Shop";
const KEEP_SHOP: &str = "Keep the old look of the saved lighting Shop";
/// The exposure on screen while "Shop" is saved again.
const NEW_EXPOSURE: f32 = 1.6;

/// Saving under the name of a saved lighting asks: Enter and "Keep" leave the old look,
/// "Replace" stores the new one, and the lighting stays in the export dialog's list.
fn saving_over_a_lighting_asks(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let viewport = ui.global::<ViewportModel>();
    let settings = ui.global::<SettingsModel>();
    let saved = viewport.invoke_save_lighting("Shop".into(), false, true).saved;
    let id = viewport
        .get_lighting_presets()
        .iter()
        .find(|preset| preset.name.as_str() == "Shop")
        .map(|preset| preset.id);
    let Some(id) = id.filter(|_| saved) else {
        ctx.expect(false, "preset-saved", "Shop was not saved");
        return;
    };
    viewport.invoke_toggle_preset_export_usable(id.clone(), true);
    let old_exposure = settings.get_exposure_val();
    set_exposure(&ui, NEW_EXPOSURE);

    if !type_shop_into_the_save_row(ctx, &ui) {
        return;
    }
    stroke(ui.window(), "\n");
    expect_asked(ctx, &ui, &id, old_exposure, "Enter");

    reveal_in_sidebar(ctx.app, KEEP_SHOP);
    let keep_press = driving::press(ctx.app, Control::named(KEEP_SHOP));
    pump(300);
    let kept = ctx.app.main_view().has(SAVE_NAME) && !ctx.app.main_view().has(REPLACE_SHOP);
    let said = keep_press.map(|credit| credit.judge(kept));
    ctx.expect(
        kept && said.is_ok(),
        "keep",
        format!("after Keep the question shows or the name field is gone: {said:?}"),
    );
    expect_exposure(ctx, &ui, &id, old_exposure, "Keep");

    // Applying restored the old exposure, so the new one is set again.
    reveal_in_sidebar(ctx.app, SAVE_NAME);
    type_into(ctx, text_field(SAVE_NAME), "Shop");
    stroke(ui.window(), "\n");
    expect_asked(ctx, &ui, &id, old_exposure, "the second Enter");
    reveal_in_sidebar(ctx.app, REPLACE_SHOP);
    let replace_press = driving::press(ctx.app, Control::named(REPLACE_SHOP));
    pump(300);
    let replaced = !ctx.app.main_view().has(SAVE_NAME);
    let said = replace_press.map(|credit| credit.judge(replaced));
    ctx.expect(
        replaced && said.is_ok(),
        "replace",
        format!("after Replace the name field still shows: {said:?}"),
    );
    expect_exposure(ctx, &ui, &id, NEW_EXPOSURE, "Replace");
    expect_shop_in_the_export_list(ctx, &ui);
    ctx.check_health("saving over a lighting");
}

/// Opens the Lighting tab's save row and types the name; `false` when it does not show.
fn type_shop_into_the_save_row(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    ui.global::<ParametersModel>().invoke_show_panel(2);
    pump(300);
    reveal_in_sidebar(ctx.app, "Save Current...");
    let pressed = driving::press(ctx.app, Control::named("Save Current..."));
    pump(300);
    let opened = reveal_in_sidebar(ctx.app, SAVE_NAME);
    let said = pressed.map(|credit| credit.judge(opened));
    if !ctx.expect(
        opened && said.is_ok(),
        "row-opened",
        format!("Save Current is not showing or opens no name row: {said:?}"),
    ) {
        return false;
    }
    let typed = type_into(ctx, text_field(SAVE_NAME), "Shop");
    ctx.expect(typed, "name-field", "the name field is not showing")
}

fn expect_shop_in_the_export_list(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let export = ui.global::<ExportModel>();
    export.set_is_open(true);
    pump(300);
    ctx.expect(
        export
            .get_fanout_presets()
            .iter()
            .any(|preset| preset.name.as_str() == "Shop"),
        "export-list",
        "the replaced lighting left the export dialog's list",
    );
    export.set_is_open(false);
}

fn set_exposure(ui: &MainWindow, value: f32) {
    let settings = ui.global::<SettingsModel>();
    settings.set_exposure_val(value);
    settings.invoke_exposure_changed(value);
    pump(200);
}

/// The view asks, and the saved lighting "Shop" still holds `stored`.
fn expect_asked(ctx: &mut Ctx<'_>, ui: &MainWindow, id: &SharedString, stored: f32, what: &str) {
    pump(300);
    reveal_in_sidebar(ctx.app, REPLACE_SHOP);
    ctx.expect(
        ctx.app.main_view().has(REPLACE_SHOP),
        "question",
        format!("after {what} nothing is asked"),
    );
    expect_exposure(ctx, ui, id, stored, what);
}

/// Applies the saved lighting on a changed exposure, compares with `stored`, and puts the
/// new exposure back on screen.
fn expect_exposure(ctx: &mut Ctx<'_>, ui: &MainWindow, id: &SharedString, stored: f32, what: &str) {
    set_exposure(ui, 0.7);
    ui.global::<ViewportModel>()
        .invoke_apply_lighting_preset(id.clone());
    pump(300);
    let shown = ui.global::<SettingsModel>().get_exposure_val();
    ctx.expect(
        (shown - stored).abs() < 0.001,
        "stored-exposure",
        format!("after {what} the saved lighting gives {shown}, not {stored}"),
    );
    set_exposure(ui, NEW_EXPOSURE);
}

/// "Reset this tab" with a number that names no tab leaves the open design as it is; with the
/// Stone tab's number it takes the frosted girdle off.
fn reset_of_no_tab_leaves_the_design_alone(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let settings = ui.global::<SettingsModel>();
    let plain = harness_support::editor_design_dump();
    settings.set_girdle_frosted(true);
    settings.invoke_stone_effects_edited();
    if !ctx.wait_for("the girdle is frosted", WAIT, || {
        !editor.get_live_effect_edit_pending() && harness_support::editor_design_dump() != plain
    }) {
        return;
    }
    let frosted = harness_support::editor_design_dump();
    let parameters = ui.global::<ParametersModel>();
    for tab in [-1, 3] {
        parameters.invoke_reset_tab(tab);
        pump(300);
        ctx.expect(
            harness_support::editor_design_dump() == frosted,
            "no-tab-reset",
            format!("a reset of tab {tab} changed the design"),
        );
    }
    parameters.invoke_reset_tab(0);
    pump(300);
    ctx.expect(
        !settings.get_girdle_frosted() && harness_support::editor_design_dump() != frosted,
        "stone-tab-reset",
        "the Stone tab's reset left the girdle frosted",
    );
    ctx.check_health("a reset of no tab");
}

/// "Reset to 16°" under the Head Shadow slider puts the slider back to
/// 16 degrees. Fails when the link is missing, or sets another angle.
fn head_shadow_reset_returns_the_default(ctx: &mut Ctx<'_>) {
    const RESET: &str = "Reset to 16\u{b0}";
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let settings = ui.global::<SettingsModel>();
    // Set before the Lighting tab mounts: its Viewer card opens itself for a value off the
    // default.
    settings.set_head_shadow_deg(8.0);
    settings.invoke_head_shadow_changed(8.0);
    ui.global::<ParametersModel>().invoke_show_panel(2);
    pump(300);
    let shown = reveal_in_sidebar(ctx.app, RESET);
    if !ctx.expect(shown, "reset-link-showing", "the reset link is not showing") {
        return;
    }
    let pressed = driving::press(ctx.app, Control::named(RESET));
    pump(200);
    let degrees = settings.get_head_shadow_deg();
    let reset = (degrees - 16.0).abs() < 0.001;
    let said = pressed.map(|credit| credit.judge(reset));
    ctx.expect(
        reset && said.is_ok(),
        "head-shadow-reset",
        format!("after the reset the head shadow reads {degrees} degrees (pressed: {said:?})"),
    );
    ctx.check_health("the head shadow reset");
}

/// Neither the Product Shot button nor the lighting "Presentation" builds the solid of the stone
/// inside the click, and both pose the stone.
fn product_shot_measures_off_the_window_thread(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    ui.global::<ParametersModel>().invoke_show_panel(2);
    pump(300);
    let _ = harness_support::take_window_thread_work();
    let mark = harness_support::message_mark();
    reveal_in_sidebar(ctx.app, "Product Shot");
    let credit = match driving::press(ctx.app, Control::named("Product Shot")) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(
                false,
                "product-shot-pressed",
                format!("Product Shot is not showing: {why}"),
            );
            return;
        }
    };
    let told = ctx.expect_message(mark, "info", "Product Shot set the pose and the camera.");
    credit.judge(told);
    if !told {
        return;
    }
    expect_posed_off_the_window_thread(ctx, &ui, "the button");

    ui.global::<SettingsModel>().invoke_stone_pose_reset();
    pump(300);
    let viewport = ui.global::<ViewportModel>();
    let presentation = viewport
        .get_lighting_presets()
        .iter()
        .find(|preset| preset.name.as_str() == "Presentation")
        .map(|preset| preset.id);
    let Some(id) = presentation else {
        ctx.expect(false, "preset-listed", "Presentation is not listed");
        return;
    };
    let _ = harness_support::take_window_thread_work();
    let mark = harness_support::message_mark();
    viewport.invoke_apply_lighting_preset(id);
    if !ctx.expect_message(mark, "info", "Applied lighting 'Presentation'") {
        return;
    }
    expect_posed_off_the_window_thread(ctx, &ui, "Presentation");
    ctx.check_health("product shots");
}

/// The stone is posed and the window thread built no solid since the record was emptied.
fn expect_posed_off_the_window_thread(ctx: &mut Ctx<'_>, ui: &MainWindow, what: &str) {
    let work = format!("{:?}", harness_support::take_window_thread_work());
    ctx.expect(
        !work.contains("the solid of the stone"),
        "solid-off-the-window-thread",
        format!("{what}: {work}"),
    );
    let tilt = ui.global::<SettingsModel>().get_stone_tilt_deg();
    ctx.expect(
        tilt > 60.0,
        "product-shot-posed",
        format!("{what}: the tilt reads {tilt}"),
    );
}

/// The Stone Pose line with the tray sentence, and without it.
const POSE_WITH_TRAY: &str = "The stone rests on the tray at its lowest point; the shadow and \
     the reflection follow. Design shows the posed stone too; the design, the Diagram, the \
     metrics and the Tilt views stay as designed.";
const POSE_ALONE: &str = "Design shows the posed stone too; the design, the Diagram, the metrics \
     and the Tilt views stay as designed.";

/// What the Lighting tab says about the tray in one state.
struct TrayTexts {
    /// The reason chip of both tray rows, "" when they work.
    reason: &'static str,
    pose: &'static str,
    /// The note of the Product Shot button.
    shot_note: &'static str,
    /// The message Product Shot ends with, the Tray Reflection being Off.
    shot_message: &'static str,
}

/// A studio light or lit model on a lit backdrop.
const TRAY_WORKS: TrayTexts = TrayTexts {
    reason: "",
    pose: POSE_WITH_TRAY,
    shot_note: "One click for a product picture: the camera drops to 15 degrees, the stone \
                faces it, and the view is framed with room for the mirror image under the \
                stone. Lighting stays as it is; turn the Tray Reflection on for the mirror.",
    shot_message: "Product Shot set the pose and the camera. Turn on the Tray Reflection for \
                   the mirror image.",
};

/// The note where the light stays with the viewer, and the note where the tray cannot work for
/// another reason.
const VIEWER_NOTE: &str = "One click for a product picture: the camera drops to 15 degrees, the \
     stone faces it, and the view is framed. Lighting stays as it is. This light stays with you, \
     and so does the tray: there is no mirror image.";
const NO_TRAY_NOTE: &str = "One click for a product picture: the camera drops to 15 degrees, the \
     stone faces it, and the view is framed. Lighting stays as it is. The Tray Reflection needs \
     a studio light with a backdrop.";
const NO_TRAY_MESSAGE: &str = "Product Shot set the pose and the camera. The Tray Reflection \
     needs a studio light with a backdrop.";

/// The texts of a light (`viewer`: it stays with the viewer), a backdrop (`lit`: not As Lit)
/// and an HDR map, written down from the rule: a map replaces the rig, then As Lit removes the
/// backdrop, then a viewer light has no tray.
const fn tray_texts(viewer: bool, lit: bool, map: bool) -> TrayTexts {
    if !map && lit && !viewer {
        return TRAY_WORKS;
    }
    let reason = if map {
        "not with HDR"
    } else if !lit {
        "needs a backdrop"
    } else {
        "not with this light"
    };
    TrayTexts {
        reason,
        pose: POSE_ALONE,
        shot_note: if viewer && !map {
            VIEWER_NOTE
        } else {
            NO_TRAY_NOTE
        },
        shot_message: NO_TRAY_MESSAGE,
    }
}

/// The Stone Pose line, both tray rows and the Product Shot guidance follow the light in
/// use: the Grading tray, the Contrast view and the Light Tent, each on white paper and As Lit,
/// with an HDR map loaded over each and removed again.
///
/// Fails when the tray sentence shows where there is no tray to follow, when a map keeps the
/// words of the viewer light underneath it, and when a text does not follow a load, a removal or
/// a backdrop change. The cutter's own choice of the shadow is left as it was.
fn tray_texts_follow_the_effective_light(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    ui.global::<ParametersModel>().invoke_show_panel(2);
    let Some(map) = write_map(ctx, "tray_texts.hdr", 0x40) else {
        return;
    };
    let settings = ui.global::<SettingsModel>();
    let off = settings.get_tray_reflection_pct();
    if !ctx.expect(
        off < 0.5,
        "reflection-off",
        format!("the reflection is {off} %"),
    ) {
        return;
    }
    let choice = settings.get_stone_shadow();
    let viewport = ui.global::<ViewportModel>();
    for (preset, viewer) in [
        (LightingPreset::IsoHemisphere, true),
        (LightingPreset::Aset, true),
        (LightingPreset::LightTent, false),
    ] {
        viewport.set_selected_lighting_index(preset.index());
        viewport.invoke_lighting_changed(preset.index());
        for (backdrop, lit) in [(2, true), (0, false)] {
            settings.set_backdrop_index(backdrop);
            settings.invoke_backdrop_changed(backdrop);
            pump(300);
            let state = format!("{preset:?}, backdrop {backdrop}");
            expect_tray_texts(ctx, &tray_texts(viewer, lit, false), &state);
            if !load_map(ctx, &ui, &map) {
                return;
            }
            let mapped = format!("{state}, HDR map");
            expect_tray_texts(ctx, &tray_texts(viewer, lit, true), &mapped);
            viewport.invoke_env_map_clear();
            if !ctx.wait_for("the map is removed", WAIT, || {
                !settings.get_env_map_loaded()
            }) {
                return;
            }
            pump(300);
            let removed = format!("{state}, map removed");
            expect_tray_texts(ctx, &tray_texts(viewer, lit, false), &removed);
        }
    }
    ctx.expect(
        settings.get_stone_shadow() == choice,
        "tray-choice-kept",
        "the change of light moved the Stone Shadow choice",
    );
    ctx.check_health("the tray texts under each light");
}

/// Loads `map` and waits until the tab knows of it.
fn load_map(ctx: &mut Ctx<'_>, ui: &MainWindow, map: &Map) -> bool {
    let settings = ui.global::<SettingsModel>();
    let loaded = load_and_wait(ctx, ui, map)
        && ctx.wait_for("the map is loaded", WAIT, || settings.get_env_map_loaded());
    pump(300);
    loaded
}

/// Compares what the tab shows with `wanted`: the two rows, the Stone Pose line, the note of
/// Product Shot and the message of a press.
fn expect_tray_texts(ctx: &mut Ctx<'_>, wanted: &TrayTexts, state: &str) {
    reveal_in_sidebar(ctx.app, "Product Shot");
    let view = ctx.app.main_view();
    let works = wanted.reason.is_empty();
    let switch = view
        .find_role(AccessibleRole::Checkbox, "Stone Shadow")
        .ok()
        .map(|e| (e.accessible_enabled(), e.accessible_description()));
    let switch_hint = if works {
        "The stone casts its shadow and colored light onto the backdrop, as a stone on paper does. Studio lights only."
    } else {
        wanted.reason
    };
    let switch_ok = switch.as_ref().is_some_and(|(enabled, description)| {
        enabled.unwrap_or(true) == works && description.as_deref() == Some(switch_hint)
    });
    let slider = view
        .find_role(AccessibleRole::Slider, "Tray Reflection")
        .is_ok();
    let chip = works || view.has(wanted.reason);
    let pose = (view.has(POSE_WITH_TRAY), view.has(POSE_ALONE));
    let button = view.find_role(AccessibleRole::Button, "Product Shot").ok();
    let note = button
        .as_ref()
        .and_then(uiprobe::ElementHandle::accessible_description)
        .unwrap_or_default();
    ctx.expect(
        switch_ok && slider == works && chip,
        "tray-rows",
        format!("{state}: switch {switch:?}, slider {slider}, chip showing {chip}"),
    );
    let with_tray = wanted.pose == POSE_WITH_TRAY;
    ctx.expect(
        pose == (with_tray, !with_tray),
        "pose-line",
        format!("{state}: (with the tray sentence, without it) shows {pose:?}"),
    );
    ctx.expect(
        note.as_str() == wanted.shot_note,
        "shot-note",
        format!("{state}: the note reads {note:?}"),
    );
    let mark = harness_support::message_mark();
    if let Some(button) = button {
        button.invoke_accessible_default_action();
    }
    let told = ctx.expect_message(mark, "info", wanted.shot_message);
    ctx.expect(
        told,
        "shot-message",
        format!("{state}: Product Shot does not say {:?}", wanted.shot_message),
    );
}

/// Types `6.5+0.25` into the Girdle Width box and presses Enter; the design's width becomes 6.75.
/// A real parameter-panel state change, asserted on the design.
fn girdle_width_changes_the_design(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let before = editor.get_design_girdle_diameter_text().to_string();
    // The Stone tab is taller than the panel: scroll it down to the SIZE section.
    reveal_in_sidebar(ctx.app, GIRDLE_WIDTH);
    let field = ctx
        .app
        .main_view()
        .by_label(GIRDLE_WIDTH)
        .into_iter()
        .find(|e| e.accessible_role() == Some(AccessibleRole::TextInput));
    let Some(field) = field else {
        ctx.expect(
            false,
            "girdle-box-showing",
            "the Girdle Width box is not showing",
        );
        return;
    };
    field.invoke_accessible_default_action();
    pump(150);
    field.set_accessible_value("6.5+0.25");
    pump(200);
    stroke(ui.window(), "\n");
    pump(200);
    let after = editor.get_design_girdle_diameter_text().to_string();
    let moved = after
        .trim()
        .parse::<f32>()
        .is_ok_and(|width| (width - 6.75).abs() < 0.001);
    ctx.expect(
        moved && after != before,
        "girdle-width-applied",
        format!("the design's girdle width was `{before}`, after typing 6.5+0.25 it is `{after}`"),
    );
}
