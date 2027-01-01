//! Scenario: the Material Editor reports a changed per-axis curve only for a curve the cutter
//! changed, with the fields filled by the dialog itself.

use super::{Scenario, color_intent::stone_tab, existing_install};
use crate::support::{
    Ctx, ElementHandle, HarnessApp,
    app::pump,
    material_editor::{Values, save_new},
};
use pleochroma_cut::{AxisCurvesModel, MainWindow, ViewportModel, harness_support};
use pleochroma_editor::guide::viewing_events::AXIS_CURVE_SAVED;
use slint::{ComponentHandle, Model};

/// The uniaxial material whose curves are switched on.
const MATERIAL: &str = "Curve Probe";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "axis_curve_event_needs_a_changed_coefficient",
        seed: existing_install,
        run: event_needs_a_changed_coefficient,
    }]
}

/// Saves [`MATERIAL`] through the editor's Save callback with these slider values. With the
/// editor open it first does what the Save button does: it has the destination recorded. With
/// the editor closed it saves through the blank form.
fn save(ui: &MainWindow, ri: f32, dispersion: f32, birefringence: f32) -> bool {
    let viewport = ui.global::<ViewportModel>();
    if !viewport.get_material_editor_open() {
        let values = Values {
            ri,
            dispersion,
            birefringence,
            system: 3,
            character: 2,
            gravity: 3.5,
            ..Values::default()
        };
        let saved = save_new(ui, MATERIAL, &values);
        pump(500);
        return saved;
    }
    viewport.invoke_material_name_edited(MATERIAL.into());
    let saved = crate::support::save_over(ui, |viewport| {
        viewport.invoke_save_custom_material(
            MATERIAL.into(),
            ri,
            dispersion,
            birefringence,
            0,
            3,
            2,
            0.0,
            3.5,
            false,
        );
    });
    pump(500);
    saved
}

/// Opens the editor on [`MATERIAL`].
fn open_editor(ui: &MainWindow) {
    let opened = crate::support::material_editor::open_on(ui, MATERIAL);
    assert!(opened, "the Material Editor did not open");
    pump(200);
}

/// The Curves switch of the dialog, while it lies in the visible clip.
fn curves_switch(app: &HarnessApp) -> Option<ElementHandle> {
    app.main_view()
        .root
        .query_descendants()
        .match_inherits("MaterialAxisCurves")
        .find_first()?
        .query_descendants()
        .match_accessible_label("Curves")
        .find_first()
}

/// Scrolls the dialog's body until the Curves switch shows, then presses it.
fn press_curves(app: &HarnessApp) -> bool {
    for _ in 0..40 {
        if let Some(switch) = curves_switch(app) {
            switch.invoke_accessible_default_action();
            pump(300);
            return true;
        }
        let Some(area) = app
            .main_view()
            .root
            .query_descendants()
            .match_inherits("MaterialEditorDialog")
            .find_first()
            .and_then(|dialog| {
                dialog
                    .query_descendants()
                    .match_inherits("ScrollView")
                    .find_first()
            })
        else {
            return false;
        };
        area.scroll(0.0, -200.0);
        pump(200);
    }
    false
}

/// How often the save has reported a changed curve.
fn reported() -> usize {
    harness_support::tutorial_events()
        .iter()
        .filter(|name| name.as_str() == AXIS_CURVE_SAVED)
        .count()
}

/// Raises the constant term of the first curve's field by 0.0005.
fn nudge_first_coefficient(ui: &MainWindow) -> bool {
    let texts = ui.global::<AxisCurvesModel>().get_texts();
    let Some(value) = texts.row_data(0).and_then(|text| text.parse::<f32>().ok()) else {
        return false;
    };
    texts.set_row_data(0, format!("{:.7}", value + 0.0005).into());
    pump(200);
    true
}

/// Fails when a curve that still holds its seed counts as changed after the sliders
/// moved, or a changed coefficient does not count.
fn event_needs_a_changed_coefficient(ctx: &mut Ctx<'_>) {
    let Some(ui) = stone_tab(ctx) else {
        return;
    };
    if !ctx.expect(
        save(&ui, 1.77, 0.018, -0.008),
        "probe-saved",
        "the uniaxial material did not save",
    ) {
        return;
    }
    open_editor(&ui);
    let curves = ui.global::<AxisCurvesModel>();
    if !ctx.expect(
        press_curves(ctx.app) && curves.get_mode() == 1,
        "curves-on",
        "the Curves switch was not pressed",
    ) {
        return;
    }
    let before = reported();
    let saved = save(&ui, 1.80, 0.02, -0.009);
    ctx.expect(
        saved && reported() == before,
        "untouched-curve-not-reported",
        format!("saved {saved}, reported {} then {}", before, reported()),
    );
    // The stored save closed the editor.
    open_editor(&ui);
    let curves_on = curves.get_mode() == 1 || press_curves(ctx.app);
    let saved = curves_on && nudge_first_coefficient(&ui) && save(&ui, 1.80, 0.02, -0.009);
    ctx.expect(
        saved && reported() == before + 1,
        "changed-coefficient-reported",
        format!("saved {saved}, reported {} then {}", before, reported()),
    );
    ctx.check_health("axis curve event");
}
