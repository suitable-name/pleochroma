//! Scenarios: "Save as Variant" keeps the color editor until a color is stored.
//!
//! `a_taken_variant_name_keeps_the_color_editor_open` saves under a name the material has, and
//! `the_color_editor_waits_while_the_library_is_held` saves while another thread holds the
//! library.

use super::{
    super::{Scenario, existing_install, vault_held_save::event_loop_marker},
    enabled_of, matched, move_tone, open_color_editor, open_editor_with_name_row, press_role,
    reveal_in_sidebar, save_variant, stored,
};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
};
use pleochroma_cut::{BodyColorEditorModel, harness_support};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::AccessibleRole;

/// How long the library is held at the longest; only reached when something is wrong.
const HOLD_LIMIT: Duration = Duration::from_secs(20);

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "a_taken_variant_name_keeps_the_color_editor_open",
            seed: existing_install,
            run: a_taken_variant_name_keeps_the_color_editor_open,
        },
        Scenario {
            name: "the_color_editor_waits_while_the_library_is_held",
            seed: existing_install,
            run: the_color_editor_waits_while_the_library_is_held,
        },
    ]
}

/// A save under a name the material has already leaves the editor, the name row, the name and
/// the sliders as they were; another name stores the color and closes the editor.
fn a_taken_variant_name_keeps_the_color_editor_open(ctx: &mut Ctx<'_>) {
    const TAKEN: &str = "A variant named 'Harness Taken' already exists for Sapphire. Choose \
                         another name";
    let Some(ui) = open_color_editor(ctx) else {
        return;
    };
    let editor = ui.global::<BodyColorEditorModel>();
    if !ctx.expect(
        save_variant(&ui, "Harness Taken"),
        "first-variant-saved",
        "the first variant was not saved",
    ) {
        return;
    }
    pump(400);
    if !open_editor_with_name_row(ctx, &ui) {
        return;
    }
    move_tone(&editor, 35.0);
    let solved = matched(&editor);
    editor.set_variant_name("Harness Taken".into());
    let before = stored();
    let mark = harness_support::message_mark();
    let pressed =
        reveal_in_sidebar(ctx.app, "Save") && press_role(ctx.app, "Save", AccessibleRole::Button);
    let answered = wait_until(Duration::from_secs(30), || !editor.get_saving_variant());
    pump(300);
    ctx.expect(
        solved && pressed && answered,
        "taken-name-refused",
        format!("solved {solved}, pressed {pressed}, answered {answered}"),
    );
    ctx.expect_message(mark, "error", TAKEN);
    let shown = reveal_in_sidebar(ctx.app, "Apply Color");
    ctx.expect(
        shown
            && editor.get_naming()
            && editor.get_variant_name().as_str() == "Harness Taken"
            && (editor.get_tone() - 35.0).abs() < f32::EPSILON,
        "refusal-keeps-the-editor",
        format!(
            "editor shown {shown}, naming {}, name {:?}, tone {}",
            editor.get_naming(),
            editor.get_variant_name(),
            editor.get_tone()
        ),
    );
    ctx.expect(
        stored() == before,
        "refusal-changes-nothing",
        "the design or a library color changed",
    );
    editor.set_variant_name("Harness Free".into());
    pump(100);
    let pressed =
        reveal_in_sidebar(ctx.app, "Save") && press_role(ctx.app, "Save", AccessibleRole::Button);
    let answered = wait_until(Duration::from_secs(30), || !editor.get_saving_variant());
    pump(400);
    ctx.expect(
        pressed && answered && stored().design != before.design && !ctx.app.main_view().has("Apply Color"),
        "free-name-saves-and-closes",
        "the second save did not give the design the variant and close the editor",
    );
    ctx.check_health("a taken variant name");
}

/// The window goes on and the editor stays, locked, while the library is busy.
fn the_color_editor_waits_while_the_library_is_held(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_color_editor(ctx) else {
        return;
    };
    let editor = ui.global::<BodyColorEditorModel>();
    let count = || stored().variants.map(|rows| rows.len());
    let before = count();
    let Some(hold) = harness_support::hold_design_library(HOLD_LIMIT) else {
        ctx.expect(false, "library-hold", "the design library could not be held");
        return;
    };
    let pressed =
        reveal_in_sidebar(ctx.app, "Save") && press_role(ctx.app, "Save", AccessibleRole::Button);
    let marker = event_loop_marker(ctx);
    let saving = editor.get_saving_variant();
    let shown = reveal_in_sidebar(ctx.app, "Apply Color");
    let apply = enabled_of(ctx.app, "Apply Color", AccessibleRole::Button);
    let still_locked = hold.still_held();
    drop(hold);
    ctx.expect(
        pressed && marker && saving && shown && apply == Some(false) && still_locked,
        "editor-waits-for-the-library",
        format!(
            "pressed {pressed}, marker {marker}, saving {saving}, shown {shown}, Apply Color \
             enabled {apply:?}, held {still_locked}"
        ),
    );
    let answered = wait_until(Duration::from_secs(30), || !editor.get_saving_variant());
    pump(400);
    ctx.expect(
        answered
            && count() == before.map(|count| count + 1)
            && !ctx.app.main_view().has("Apply Color"),
        "save-lands-after-the-release",
        "the released save did not store one variant and close the editor",
    );
    ctx.check_health("a held library and the color editor");
}
