//! The Carat field and Fit to Weight: the field follows the model (rewritten with the model's
//! carat for the picked material) while it holds the text the page wrote last; text typed over
//! it is a weighed carat that the weight check compares with the model. Fit to Weight scales
//! every length of the model by the cube root of the carat ratio, as one undo step, on the
//! planner Worker for a mesh rough or one with inclusions.

use super::{
    super::{push_history_flags, settle::settle_inputs, with_state},
    MeshJob, begin_mesh_job, busy, end_mesh_job, material_choice, mesh_progress_hook, readout,
    readout_inputs_changed, resync,
};
use crate::{AppWindow, RoughPlanModel, app::Ctx, planner::mailbox};
use pleochroma_cut_core::{
    rough_plan::{
        RoughBase, RoughMeasure, RoughModel, readout::scaled_model, shape::hull::SourceFrame,
    },
    yield_metrics::carat_weight,
};
use pleochroma_editor::rough_planner::{
    carat::{self as rules, NO_WEIGHING_MESSAGE},
    inputs::MODEL_CHANGED_MESSAGE,
};
use pleochroma_web_core::solve::rough::{RoughAnswer, RoughJob};
use slint::ComponentHandle;

/// The busy line while a mesh rough or a rough with inclusions is scaled on the Worker.
const SCALING_TEXT: &str = "Scaling the mesh...";

/// Shown when the scaled scan coordinates would leave the supported range.
const SCAN_RANGE_TEXT: &str = "The scaled scan coordinates are outside the supported range.";

/// The text typed over the model's own carat, empty while the field holds the carat the page
/// wrote itself: a display that is rounded and may read "0.00", never a weighing.
pub(super) fn typed_text(shown: Option<&str>, model: &RoughPlanModel<'_>) -> String {
    rules::typed_of(shown, model.get_weighed_ct().as_str()).to_owned()
}

/// The weighed carat typed into the field: `None` while it holds the model's own carat.
pub(super) fn typed_carat_of(shown: Option<&str>, text: &str) -> Option<f64> {
    rules::typed_carat(shown, text).ok().flatten()
}

/// Writes the carat field and the display mark together.
fn write_field(model: &RoughPlanModel<'_>, text: &str, shown: Option<&str>) {
    with_state(|state| state.shown_carat = shown.map(str::to_owned));
    model.set_weighed_ct(text.into());
}

/// Shows the carat field after a readout: a typed weight stays; otherwise the field follows the
/// model's carat for the picked material.
pub(super) fn show_field(model: &RoughPlanModel<'_>, volume_mm3: f64, specific_gravity: f64) {
    let shown = with_state(|state| state.shown_carat.clone());
    let text = model.get_weighed_ct();
    if rules::is_typed_text(shown.as_deref(), text.as_str()) {
        return;
    }
    if specific_gravity > 0.0 {
        let carat = rules::model_carat_text(volume_mm3, specific_gravity);
        with_state(|state| state.shown_carat = Some(carat.clone()));
        model.set_weighed_ct(carat.into());
    }
}

/// Whether scaling `model` rebuilds a mesh and takes the planner Worker: an imported mesh and a
/// rough with inclusions (each shell with its search tree).
fn scales_in_background(model: &RoughModel) -> bool {
    !model.inclusions.is_empty()
        || (matches!(model.base, RoughBase::Hull { .. }) && model.mesh().is_some())
}

/// What a Fit to Weight was computed for besides the model: the typed weight and the
/// material's specific gravity.
struct FitInputs {
    text: String,
    specific_gravity: f64,
}

impl FitInputs {
    /// Whether the window still holds the target `typed` and gravity `gravity` the fit was
    /// computed for.
    fn still_current(&self, typed: &str, gravity: f64) -> bool {
        self.text == typed && self.specific_gravity.to_bits() == gravity.to_bits()
    }
}

/// What a Fit to Weight does with the model's measurement.
enum FitStep {
    /// Fit against this measurement of the current model.
    Run(RoughMeasure),
    /// There is no readout of the current model yet: the Fit is queued for it.
    Queued,
}

/// Decides the step of a Fit to Weight from the last readout and queues it when there is none
/// of the current model. A rough without a size or an impossible one never gets here.
fn fit_step() -> FitStep {
    with_state(|state| match state.shape.readout.as_ref() {
        Some((revision, readout)) if *revision == state.history.revision => {
            FitStep::Run(readout.measure)
        }
        _ => {
            state.shape.fit_pending = true;
            FitStep::Queued
        }
    })
}

/// The Fit to Weight button: scales every length of the model so that its carat equals the
/// typed weight, as one undo step. A typed weight that already matches the model only hands the
/// field back to the model.
pub(super) fn fit_to_weight(ctx: &Ctx) {
    if busy() {
        return;
    }
    if settle_inputs(ctx).is_err() {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<RoughPlanModel>();
    let shown = with_state(|state| state.shown_carat.clone());
    let Ok(Some(target)) = rules::typed_carat(shown.as_deref(), model.get_weighed_ct().as_str())
    else {
        // A text that is no weight was refused above, so nothing is typed here.
        model.set_error_text(NO_WEIGHING_MESSAGE.into());
        return;
    };
    if let Some(why) = super::plan_refusal_now() {
        model.set_error_text(why.into());
        return;
    }
    let measure = match fit_step() {
        FitStep::Run(measure) => measure,
        FitStep::Queued => {
            super::invalidate_readout();
            readout::after_change(ctx);
            return;
        }
    };
    let text = typed_text(shown.as_deref(), &model);
    let specific_gravity = material_choice(&model).map_or(0.0, |(_, gravity)| gravity);
    let current = carat_weight(measure.volume_mm3, specific_gravity);
    let Some(factor) = rules::fit_factor(current, target) else {
        write_field(&model, &text, Some(&text));
        readout_inputs_changed(ctx, &ui);
        return;
    };
    let fitted = FitInputs {
        text,
        specific_gravity,
    };
    model.set_error_text("".into());
    let (original, source) =
        with_state(|state| (state.history.model.clone(), state.history.source_frame));
    if !scales_in_background(&original) {
        match scaled_model(&original, factor) {
            Ok(scaled) => apply_fitted(ctx, &ui, &original, source, scaled, factor, fitted),
            Err(message) => model.set_error_text(rules::failure_text(&message).into()),
        }
        return;
    }
    let epoch = begin_mesh_job(&ui, MeshJob::Scale, SCALING_TEXT);
    let hook = mesh_progress_hook(ctx, epoch);
    mailbox::send(
        ctx,
        RoughJob::Scale {
            model: original.clone(),
            factor,
        },
        Some(hook),
        move |ctx, answer| {
            let Some(ui) = ctx.ui.upgrade() else {
                return;
            };
            if !end_mesh_job(&ui, epoch) {
                return;
            }
            let model = ui.global::<RoughPlanModel>();
            match answer {
                Ok(RoughAnswer::Scaled(Ok(scaled))) => {
                    apply_fitted(ctx, &ui, &original, source, scaled, factor, fitted);
                }
                Ok(RoughAnswer::Scaled(Err(message))) => {
                    model.set_error_text(rules::failure_text(&message).into());
                }
                Ok(_) => model.set_error_text(
                    rules::failure_text("the planner worker answered a different request.").into(),
                ),
                Err(error) => {
                    model.set_error_text(rules::failure_text(&error.to_string()).into());
                }
            }
        },
    );
}

/// Makes `scaled` the model, as one undo step, when the model and the typed target are still the
/// ones the fit was computed for. A refusal shows on the error line: the model on screen is
/// unchanged and valid, so Plan stays available.
fn apply_fitted(
    ctx: &Ctx,
    ui: &AppWindow,
    original: &RoughModel,
    source: Option<SourceFrame>,
    scaled: RoughModel,
    factor: f64,
    fitted: FitInputs,
) {
    let model = ui.global::<RoughPlanModel>();
    let shown = with_state(|state| state.shown_carat.clone());
    let typed = typed_text(shown.as_deref(), &model);
    let gravity = material_choice(&model).map_or(0.0, |(_, gravity)| gravity);
    let unchanged = with_state(|state| {
        state.history.model == *original && state.history.source_frame == source
    }) && fitted.still_current(&typed, gravity);
    let text = fitted.text;
    if !unchanged {
        model.set_error_text(MODEL_CHANGED_MESSAGE.into());
        return;
    }
    let scaled_source = source.map(|source| SourceFrame {
        scale: source.scale * factor,
        offset: source.offset * factor,
    });
    if scaled_source.is_some_and(|frame| {
        !frame.scale.is_finite() || frame.scale <= 0.0 || !frame.offset.is_finite()
    }) {
        model.set_error_text(SCAN_RANGE_TEXT.into());
        return;
    }
    let recorded = with_state(|state| {
        state.history.model = scaled;
        state.history.source_frame = scaled_source;
        state.history.commit()
    });
    write_field(&model, &text, Some(&text));
    if recorded {
        push_history_flags(ui);
    }
    resync(ctx, ui, true);
}
