//! What a Retarget comparison opens on and what "Keep After" would commit: the held
//! proposal, the masts its check re-anchored, the design generation it was built against and
//! the target material the dialog's picker names, plus the candidate design the Apply
//! handler would leave behind.

use pleochroma_cut_core::{Design, MaterialSelection};
use pleochroma_editor::retarget::{
    self, AnchorChange, RetargetProposal,
    view::{TargetForm, resolve_target_selection, target_display_name},
};
use slint::ComponentHandle;

use super::{RUNTIME, shown_options};
use crate::{RetargetModel, app::Ctx};

/// Resolves the dialog's target material for `design`, exactly as Apply does: the stored
/// selection comes from the list the cutter saw, so a list that changed since refuses with
/// the sentence Apply shows instead of storing another material.
fn resolve_shown_target(
    ctx: &Ctx,
    model: &RetargetModel<'_>,
    design: &Design,
) -> Result<MaterialSelection, String> {
    let options = shown_options(model);
    let ri_text = model.get_target_ri_override_text();
    let custom = ctx.state.borrow().custom_materials.clone();
    resolve_target_selection(
        design,
        &custom,
        TargetForm {
            options: &options,
            combo_index: model.get_target_material_index(),
            ri_override_text: ri_text.as_str(),
        },
    )
}

/// What a keep of the held retarget proposal would commit right now: the proposal, the
/// masts the check re-anchored, the design generation it was built against and the target
/// material the dialog's picker names. The compare surface keeps the value it opened with
/// and refuses Keep After unless this still equals it, so the cutter can never keep
/// something other than what they inspected.
#[derive(Clone, PartialEq)]
pub struct RetargetGuard {
    pub(crate) proposal: RetargetProposal,
    pub(crate) anchors: Vec<AnchorChange>,
    pub(crate) generation: u64,
    pub(crate) material: MaterialSelection,
}

/// What a Retarget comparison opens on: the guard Keep After checks and the candidate
/// design the Apply handler would commit on the after side.
pub struct RetargetSides {
    pub(crate) guard: RetargetGuard,
    pub(crate) candidate: Design,
    pub(crate) after_label: String,
}

/// What `RetargetModel.apply()` would commit if pressed right now, or `None` when no
/// proposal is held, the design moved on since it was built, or the target picker names
/// an unusable material.
#[must_use]
pub fn current_guard(ctx: &Ctx) -> Option<RetargetGuard> {
    let ui = ctx.ui.upgrade()?;
    let (proposal, anchors, generation) = RUNTIME.with(|rt| {
        let rt = rt.try_borrow().ok()?;
        let held = rt.held.as_ref()?;
        Some((held.proposal.clone(), held.anchors.clone(), held.generation))
    })?;
    let (design, current) = {
        let app = ctx.state.borrow();
        let state = app.design.as_ref()?;
        (
            state.session.design.clone(),
            state.session.current_generation(),
        )
    };
    if generation != current || !super::stands(ctx) {
        return None;
    }
    let model = ui.global::<RetargetModel>();
    let material = resolve_shown_target(ctx, &model, &design).ok()?;
    Some(RetargetGuard {
        proposal,
        anchors,
        generation,
        material,
    })
}

/// The Retarget comparison for the held proposal: before is the live design, after is the
/// candidate Apply would leave behind (the angles, the re-anchored masts and the target
/// material). An error is the cutter-facing sentence when there is nothing to compare.
///
/// # Errors
///
/// When no proposal is held, it went stale, the target picker names an unusable material,
/// or its edit no longer applies to the live design.
pub fn request(ctx: &Ctx) -> Result<RetargetSides, String> {
    let guard =
        current_guard(ctx).ok_or_else(|| "No retarget proposal to compare yet.".to_string())?;
    let ui = ctx
        .ui
        .upgrade()
        .ok_or_else(|| "The window is closing.".to_string())?;
    let design = {
        let app = ctx.state.borrow();
        let Some(state) = app.design.as_ref() else {
            return Err("No design loaded.".to_string());
        };
        state.session.design.clone()
    };
    let angle_edit = retarget::apply_with_anchors(&design, &guard.proposal, &guard.anchors)
        .map_err(|error| error.to_string())?;
    let edit = retarget::retarget_edit(&design, angle_edit, Some(&guard.material));
    let mut candidate = design;
    candidate
        .apply_edit(edit)
        .map_err(|error| error.to_string())?;
    let mode = if ui.global::<RetargetModel>().get_mode_index() == 1 {
        "Optimize"
    } else {
        "Shift"
    };
    let after_label = format!(
        "Retarget to {} ({mode})",
        target_display_name(&guard.material)
    );
    Ok(RetargetSides {
        guard,
        candidate,
        after_label,
    })
}
