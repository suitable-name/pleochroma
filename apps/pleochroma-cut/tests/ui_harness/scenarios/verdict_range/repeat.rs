//! Scenario: a question about an unchanged design is asked once, so a click on a tier leaves the
//! verdict badge and the RI range as they are.

use super::{Scenario, WORKER, existing_install, open_template, wait_for_verdict};
use crate::support::{Ctx, app::pump};
use pleochroma_cut::{
    EditorModel, MainWindow, RiRangeModel, VerdictModel, harness_support,
};
use slint::ComponentHandle;

/// The custom material whose dispersion is edited.
const MATERIAL: &str = "Repeat Probe";
/// `RiRangeModel.chip_state` once the range is traced.
const TRACED: i32 = 2;

/// The scenarios of this file.
pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_click_on_a_tier_leaves_the_badge_and_the_range_alone",
        seed: existing_install,
        run: click_leaves_the_badge_alone,
    }]
}

/// Saves [`MATERIAL`] with `dispersion` through the material editor's callback.
fn save_material(ui: &MainWindow, dispersion: f32) -> bool {
    let values = crate::support::material_editor::Values {
        dispersion,
        gravity: 3.5,
        ..Default::default()
    };
    let saved = crate::support::material_editor::save_new(ui, MATERIAL, &values);
    pump(500);
    saved
}

/// Waits until the checks describe the design and its range is traced.
fn settle(ctx: &mut Ctx<'_>, ui: &MainWindow) -> bool {
    pump(400);
    let range = ui.global::<RiRangeModel>();
    wait_for_verdict(ctx, ui)
        && ctx.wait_for("the range is traced", WORKER, || {
            range.get_chip_state() == TRACED
        })
}

/// Selecting another tier asks nothing new: no verdict is worked out, the badge stays current and
/// the range text stays. A save of the material with another dispersion asks a new question by
/// itself.
fn click_leaves_the_badge_alone(ctx: &mut Ctx<'_>) {
    let Some(ui) = open_template(ctx) else {
        return;
    };
    let editor = ui.global::<EditorModel>();
    let saved = save_material(&ui, 0.01);
    let used = editor.invoke_apply_named_material(MATERIAL.into(), 0.0) == 0;
    if !ctx.expect(
        saved && used,
        "custom-material",
        format!("saved {saved}, applied {used}"),
    ) || !settle(ctx, &ui)
    {
        return;
    }
    let verdict = ui.global::<VerdictModel>();
    let range = ui.global::<RiRangeModel>();
    let text = range.get_chip_text();
    let verdicts = harness_support::VERDICT_LANDINGS.hold_next();
    editor.set_selected_tier_index(1);
    let mut was_stale = false;
    for _ in 0..10 {
        pump(100);
        was_stale |= verdict.get_stale();
    }
    ctx.expect(
        !was_stale && verdicts.parked() == 0,
        "badge-left-alone",
        format!(
            "after a tier click: stale {was_stale}, {} new verdicts",
            verdicts.parked()
        ),
    );
    ctx.expect(
        range.get_chip_state() == TRACED && range.get_chip_text() == text,
        "range-left-alone",
        format!("the range read {text:?}, now {:?}", range.get_chip_text()),
    );
    ctx.expect(
        save_material(&ui, 0.03),
        "dispersion-edited",
        "the material was not saved",
    );
    ctx.wait_for("the edited material is checked", WORKER, || {
        verdicts.parked() >= 1
    });
    verdicts.release();
    ctx.wait_for("that verdict lands", WORKER, || {
        !verdicts.kept().is_empty()
    });
    ctx.expect(
        verdicts.kept() == [true],
        "one-new-verdict",
        format!("landings: {:?}", verdicts.kept()),
    );
}
