//! The shared color-variant tutorial routes, exercised through the Stone tab.

use super::{Mute, Scenario, drive, run_titled};
use crate::{
    scenarios::{color_intent::stone_tab, existing_install},
    support::{Ctx, driving},
};
use pleochroma_cut::{
    BodyColorEditorModel, ColorEditorHost, EditorModel, MainWindow,
    harness_routes::{control::Control, materials::SAVED_VARIANT, stone, table::Key},
    harness_support,
};
use pleochroma_cut_core::material::{CUSTOM_VARIANT_KEY, VariantChoice};
use pleochroma_editor::material::BODY_COLOR_CUSTOM_LABEL;
use pleochroma_vault::db::sqlite::Database;
use slint::ComponentHandle;
use uiprobe::AccessibleRole;

const LESSON: &str = "materials-color-variants";
const CHECK: &str = "color-variant-route";
const APPLY: Key = Key::Goal("a Custom Color applied");
const APPLY_TITLE: &str = "Set the Along color yourself";

fn chosen() -> Option<VariantChoice> {
    harness_support::editor_design()?.material.color_variant_override
}

fn yellow_sapphire(ctx: &mut Ctx<'_>) -> Option<MainWindow> {
    let ui = stone_tab(ctx)?;
    let sapphire = drive::with_hands(ctx, LESSON, |op| stone::choose_material(op, "Sapphire"));
    if !ctx.expect(sapphire.is_ok(), CHECK, format!("Sapphire: {sapphire:?}")) {
        return None;
    }
    let (yellow, _) = run_titled(
        ctx,
        Key::Goal("a color variant chosen"),
        LESSON,
        "Pick a built-in variant",
        None,
    );
    let choice = chosen();
    ctx.expect(
        yellow.is_ok()
            && choice.as_ref().is_some_and(|choice| choice.key == "sapphire.yellow"),
        CHECK,
        format!("Yellow: {yellow:?}, chosen {choice:?}"),
    )
    .then_some(ui)
}

fn custom_color_is_applied_and_saved(ctx: &mut Ctx<'_>) {
    let Some(ui) = yellow_sapphire(ctx) else {
        return;
    };
    let editor = ui.global::<BodyColorEditorModel>();
    let (applied, _) = run_titled(ctx, APPLY, LESSON, APPLY_TITLE, None);
    let custom = chosen();
    if !ctx.expect(
        applied.is_ok() && editor.get_open_host() != ColorEditorHost::StoneTab
            && custom.as_ref().is_some_and(|choice| choice.key == CUSTOM_VARIANT_KEY),
        CHECK,
        format!("Apply Color: {applied:?}, chosen {custom:?}"),
    ) {
        return;
    }
    let (saved, _) = run_titled(
        ctx,
        Key::Goal("a saved variant on the design"),
        LESSON,
        "Save it as a variant",
        None,
    );
    let choice = chosen();
    let stored = Database::new(harness_support::database_path().to_str())
        .and_then(|db| db.load_color_variants_of_material("Sapphire"));
    ctx.expect(
        saved.is_ok()
            && editor.get_open_host() != ColorEditorHost::StoneTab
            && choice.as_ref().is_some_and(|choice| {
                choice.key.starts_with("user.") && choice.label == SAVED_VARIANT
                    && stored.as_ref().is_ok_and(|rows| rows.iter().any(|row| {
                        row.key == choice.key && row.label == SAVED_VARIANT
                    }))
            }),
        CHECK,
        format!("Save: {saved:?}, chosen {choice:?}, saved rows {stored:?}"),
    );
    ctx.check_health("after applying and saving the color");
}

fn uncommitted_custom_color_is_not_applied(ctx: &mut Ctx<'_>) {
    let Some(ui) = yellow_sapphire(ctx) else {
        return;
    };
    let model = ui.global::<EditorModel>();
    let editor = ui.global::<BodyColorEditorModel>();
    let before = harness_support::editor_design_dump();
    let row = model.get_body_color_index();
    let (unopened, missed) = run_titled(
        ctx, APPLY, LESSON, APPLY_TITLE, Some(Mute::Press(BODY_COLOR_CUSTOM_LABEL)),
    );
    if !ctx.expect(
        unopened.as_ref().is_err_and(|error| error.contains("color editor did not open"))
            && missed == 1
            && editor.get_open_host() != ColorEditorHost::StoneTab
            && model.get_body_color_index() == row
            && harness_support::editor_design_dump() == before,
        CHECK,
        format!("muted Custom: {unopened:?}, missed waits {missed}, host {:?}", editor.get_open_host()),
    ) {
        return;
    }
    let (staged, missed) = run_titled(
        ctx, APPLY, LESSON, APPLY_TITLE, Some(Mute::Press("Apply Color")),
    );
    let unchanged = || {
        model.get_body_color_index() == row && harness_support::editor_design_dump() == before
    };
    if !ctx.expect(
        staged.as_ref().is_err_and(|error| error.contains("Apply Color did not put Custom"))
            && missed == 1
            && editor.get_open_host() == ColorEditorHost::StoneTab
            && editor.get_has_solution()
            && !editor.get_busy()
            && unchanged(),
        CHECK,
        format!("muted Apply: {staged:?}, missed waits {missed}, host {:?}", editor.get_open_host()),
    ) {
        return;
    }
    let cancel = Control::named("Cancel")
        .role(AccessibleRole::Button)
        .inside_component("LchEditor");
    let cancelled = driving::press(ctx.app, cancel);
    let kept = editor.get_open_host() != ColorEditorHost::StoneTab && unchanged();
    match cancelled {
        Ok(credit) => credit.judge(kept),
        Err(error) => {
            ctx.expect(false, CHECK, error);
            return;
        }
    }
    ctx.expect(kept, CHECK, "Cancel did not keep the original Yellow color");
    ctx.check_health("after cancelling the staged color");
}

pub(super) fn scenarios() -> [Scenario; 2] {
    [
        Scenario {
            name: "tutorial:route_check_color_variant_apply_and_save",
            seed: existing_install,
            run: custom_color_is_applied_and_saved,
        },
        Scenario {
            name: "tutorial:route_check_color_variant_uncommitted",
            seed: existing_install,
            run: uncommitted_custom_color_is_not_applied,
        },
    ]
}
