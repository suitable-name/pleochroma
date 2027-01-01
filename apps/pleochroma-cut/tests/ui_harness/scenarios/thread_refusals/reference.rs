//! A refused start of the worker behind the Material Reference's "Designs that work here".

use super::{Row, STEP_BOUND, run_row};
use crate::{
    scenarios::{Scenario, existing_install},
    support::Ctx,
};
use pleochroma_cut::{DesignsState, EditorModel, MaterialReferenceModel, harness_support};
use slint::ComponentHandle;

pub(super) fn scenarios() -> Vec<Scenario> {
    vec![Scenario {
        name: "a_refused_design_list_read_is_told_and_the_next_row_works",
        seed: existing_install,
        run: a_refused_design_list_read_is_told_and_the_next_row_works,
    }]
}

fn a_refused_design_list_read_is_told_and_the_next_row_works(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<EditorModel>()
        .invoke_open_material_reference("Diamond".into());
    if !ctx.wait_for("the Material Reference opens", STEP_BOUND, || {
        harness_support::material_reference_window().is_some()
    }) {
        return;
    }
    let Some(window) = harness_support::material_reference_window() else {
        ctx.expect(false, "reference-window", "the Material Reference disappeared");
        return;
    };
    let model = window.global::<MaterialReferenceModel>();
    run_row(
        ctx,
        &Row {
            thread: "material-reference-designs",
            start: &|| {
                model.invoke_back();
                model.invoke_row_opened(model.get_selected());
            },
            told: &|| model.get_design_state() == DesignsState::ReadFailed,
            free: &|| model.get_design_state() != DesignsState::Looking,
            again: &|| {
                !matches!(
                    model.get_design_state(),
                    DesignsState::ReadFailed | DesignsState::Looking
                )
            },
        },
    );
}
