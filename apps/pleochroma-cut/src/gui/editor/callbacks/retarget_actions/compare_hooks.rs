//! The narrow, read-only surface the visual before/after comparison
//! (`gui::editor::compare`) reaches this dialog's pending proposal through.
//!
//! Nothing here commits an edit: Retarget commits through its own Apply only
//! ([`super::apply::setup_retarget_apply_callback`]).

use super::{
    apply::held_proposal,
    build_retarget_candidate,
    check_run::{candidate_anchors, is_invalid, verdict_headline},
    material::{TargetForm, resolve_target_selection, target_display_name},
    proposal_view::shown_target_options,
};
use crate::{
    MainWindow, RetargetModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            retarget::{AnchorChange, RetargetProposal},
            state::EditorState,
        },
    },
};
use pleochroma_cut_core::{Design, MaterialSelection};
use pleochroma_editor::{ResultBasis, retarget::take_target_material};
use slint::ComponentHandle;
use std::sync::{Arc, Mutex};

/// Everything that decides what `RetargetModel.apply()` would commit right now: the
/// held proposal, its basis, the masts the validity check re-anchored and the target
/// material the dialog's picker names.
#[derive(Debug, Clone, PartialEq)]
struct RetargetKeepGuard {
    proposal: RetargetProposal,
    basis: ResultBasis,
    anchors: Vec<AnchorChange>,
    material: MaterialSelection,
    candidate: Option<Design>,
}

/// What the comparison needs to open on the dialog's pending proposal.
pub(in crate::gui::editor) struct RetargetCompareInputs {
    /// The "before" side: the live design in Shift mode, the Shift candidate in Optimize
    /// mode; `None` while Shift has no geometry.
    pub(in crate::gui::editor) before: Option<Design>,
    /// [`build_retarget_candidate`]'s candidate with the dialog's TARGET material
    /// attached -- the "after" side, exactly what Apply would leave behind (Apply
    /// commits the angles and the material as one `Edit::Batch`).
    pub(in crate::gui::editor) candidate: Option<Design>,
    /// The validated Shift stage in Optimize mode; live source design in Shift mode.
    pub(in crate::gui::editor) before_label: String,
    /// The after side's header label, e.g. "Retarget to Ruby (Shift)".
    pub(in crate::gui::editor) after_label: String,
}

/// The dialog's target material, resolved exactly as the Apply handler resolves it. An
/// unusable pick is the error sentence, never the design's own material.
fn target_selection(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    design: &Design,
) -> Result<MaterialSelection, String> {
    let custom = RenderContext::custom_catalog(render_ctx);
    let model = ui.global::<RetargetModel>();
    let shown = shown_target_options(ui);
    resolve_target_selection(
        design,
        &custom,
        TargetForm {
            options: &shown,
            combo_index: model.get_target_material_index(),
            ri_override_text: &model.get_target_ri_override_text(),
        },
    )
}

/// Why there is nothing that `RetargetModel.apply()` would commit, so nothing to compare.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::gui::editor) enum NoComparison {
    /// The stage holds no proposal.
    NothingHeld,
    /// The design changed since the proposal was worked out.
    DesignMoved,
    /// The picked target cannot be used; the text is [`target_selection`]'s sentence.
    Target(String),
}

impl NoComparison {
    /// The sentence the cutter reads.
    fn sentence(self) -> String {
        match self {
            Self::NothingHeld => "There is no change to compare yet.".to_string(),
            Self::DesignMoved => "The design changed after this change was worked out. Press Recompute to work it out again."
                .to_string(),
            Self::Target(message) => message,
        }
    }
}

/// Why a held change has no stone to draw: the finished check's headline, when there is one.
fn no_stone_sentence(basis: &ResultBasis) -> String {
    verdict_headline(basis).unwrap_or_else(|| "This change gives no stone to compare.".to_string())
}

/// What `RetargetModel.apply()` would commit if pressed right now.
///
/// # Errors
///
/// Why there is no such change.
fn current_retarget_guard(
    ui: &MainWindow,
    st: &EditorState,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> Result<RetargetKeepGuard, NoComparison> {
    let optimize_stage = ui.global::<RetargetModel>().get_mode_index() == 1;
    let (proposal, basis) = held_proposal(st, optimize_stage).ok_or(NoComparison::NothingHeld)?;
    if !basis.describes(&st.current_design_id()) {
        return Err(NoComparison::DesignMoved);
    }
    // An unusable pick gives no guard: Apply would refuse it too.
    let material = target_selection(ui, render_ctx, &st.design).map_err(NoComparison::Target)?;
    // Still checking: no masts yet.
    let anchors = candidate_anchors(&basis).unwrap_or_default();
    let candidate = super::check_run::checked_candidate(&basis);
    Ok(RetargetKeepGuard {
        proposal,
        basis,
        anchors,
        material,
        candidate,
    })
}

/// The comparison's inputs for the held proposal.
///
/// # Errors
///
/// A cutter-facing sentence when there is nothing honest to compare: no proposal is
/// held, the design moved on since it was built (the same staleness Apply refuses), the
/// validity check is still running (the candidate needs its re-anchored masts), or its
/// retarget edit does not apply to the live design. An INVALID change is compared:
/// that is how the cutter sees what is wrong with it.
pub(in crate::gui::editor) fn retarget_compare_inputs(
    ui: &MainWindow,
    st: &EditorState,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> Result<RetargetCompareInputs, String> {
    if ui.global::<RetargetModel>().get_mode_index() == 1 {
        return optimized_compare_inputs(ui, st, render_ctx);
    }
    let guard = current_retarget_guard(ui, st, render_ctx).map_err(NoComparison::sentence)?;
    // Only the "still checking" refusal is wanted here: the candidate reads its masts from
    // the finished check itself.
    candidate_anchors(&guard.basis)?;
    let mut candidate = build_retarget_candidate(&st.design)
        .or_else(|| super::shift_seed::preview(&st.design)?.candidate)
        .ok_or_else(|| no_stone_sentence(&guard.basis))?;
    take_target_material(&mut candidate, &guard.material).map_err(|error| error.to_string())?;
    let verdict = if is_invalid(&guard.basis) {
        ", not valid"
    } else {
        ""
    };
    let after_label = format!(
        "Retarget to {} (Shift{verdict})",
        target_display_name(&guard.material)
    );
    Ok(RetargetCompareInputs {
        before: Some(st.design.clone()),
        candidate: Some(candidate),
        before_label: "Current Design".to_string(),
        after_label,
    })
}

/// Stage two is always measured against the certified Shift result. No original or
/// current-design fallback is meaningful here, even before a search has found a candidate.
fn optimized_compare_inputs(
    ui: &MainWindow,
    st: &EditorState,
    render_ctx: &Arc<Mutex<RenderContext>>,
) -> Result<RetargetCompareInputs, String> {
    let material = target_selection(ui, render_ctx, &st.design)?;
    let shift = super::shift_seed::preview(&st.design);
    let before_label = match shift.as_ref() {
        Some(shift) if shift.validated => {
            format!("Validated Shift · {}", target_display_name(&material))
        }
        Some(shift) if shift.candidate.is_some() => format!("Shift · {}", shift.headline),
        Some(shift) => format!("Shift unavailable · {}", shift.headline),
        None => "Shift unavailable · waiting for its geometry check".to_string(),
    };
    let mut shifted = shift.and_then(|shift| shift.candidate);
    if let Some(shifted) = shifted.as_mut() {
        take_target_material(shifted, &material).map_err(|error| error.to_string())?;
    }
    let selected = ui.global::<RetargetModel>().get_selected_candidate() >= 0;
    let guard = selected
        .then(|| current_retarget_guard(ui, st, render_ctx))
        .transpose()
        .map_err(NoComparison::sentence)?;
    let mut candidate = guard
        .as_ref()
        .and_then(|_| build_retarget_candidate(&st.design));
    if let Some(candidate) = candidate.as_mut() {
        take_target_material(candidate, &material).map_err(|error| error.to_string())?;
    }
    if let Some(held) = &guard
        && candidate.is_none()
    {
        return Err(no_stone_sentence(&held.basis));
    }
    Ok(RetargetCompareInputs {
        before: shifted,
        candidate,
        before_label,
        after_label: if selected {
            format!("Optimized · {}", target_display_name(&material))
        } else {
            "Waiting for an optimized candidate".to_string()
        },
    })
}

#[cfg(test)]
mod tests {
    use super::NoComparison;

    #[test]
    fn the_pane_says_why_there_is_nothing_to_compare() {
        assert_eq!(
            NoComparison::NothingHeld.sentence(),
            "There is no change to compare yet."
        );
        assert_eq!(
            NoComparison::DesignMoved.sentence(),
            "The design changed after this change was worked out. Press Recompute to work it out again."
        );
        assert_eq!(
            NoComparison::Target("No number.".into()).sentence(),
            "No number."
        );
    }
}
