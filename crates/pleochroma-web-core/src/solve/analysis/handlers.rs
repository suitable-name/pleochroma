//! The handlers of the Optimize and Retarget requests: they run the desktop's own search on a
//! design and answer with the plain-data types of the parent module (`analysis.rs`, which holds
//! the wire types; see its module doc comment for what the two handlers share with the
//! desktop).

use std::sync::atomic::Ordering;

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design, DesignSolveError, MaterialSelection, OptimizeConfig, OptimizeOutcome, ResolvedMaterial,
    SearchHooks, free_tier_indices,
    optimize::{OptimizeOptions, OptimizeResult, SearchStage, inclusive_max_evaluations_for},
};
use pleochroma_editor::{
    material_lookup::{EditorMaterialLookup, resolved_gem_material_for_design},
    optimize_view::{default_optimize_material_ri, look_badge, look_lines},
    retarget::{
        self, CrownShift, RetargetError, RetargetMode,
        check::{CheckInputs, run_check},
        view::resolved_material_from_selection_for_design,
    },
};

use super::{
    AnchorChangeData, OptimizeParams, OptimizeResultData, ProgressReport, RetargetModeData,
    RetargetParams, RetargetResultData, RetargetRowData, SolveHooks, optimize_options,
};
use crate::solve::SolveResponse;

/// Runs Optimize on `design` -- see the parent module's doc comment. The design must have at
/// least one free tier; otherwise the answer is [`SolveResponse::AnalysisFailed`] with the
/// desktop's message.
#[must_use]
pub fn run_optimize(
    design: &Design,
    params: &OptimizeParams,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> SolveResponse {
    // The desktop's up-front refusal: the panel disables the button, so this only guards
    // a race with a concurrent edit.
    if free_tier_indices(design).is_empty() {
        return SolveResponse::AnalysisFailed {
            message: "Optimize has nothing free to move on this design right now.".to_string(),
            missing_anchor: false,
        };
    }
    let mut selection = design.material.clone();
    let defaulted_ri = default_optimize_material_ri(design, &mut selection, custom);
    let options = optimize_options(params);
    let free = pleochroma_cut_core::free_tier_indices_with(design, &options).len();
    let config = params.config();
    // Scored in the orientation the design gives the stone, as the desktop does.
    let material = resolved_gem_material_for_design(
        &selection,
        &EditorMaterialLookup::new(custom),
        &design.render_effects,
    );
    match search_result(design, &material, &config, &options, free, hooks) {
        Ok(result) => {
            let mut data = OptimizeResultData::from_outcome(&result.outcome, defaulted_ri);
            // The look report is read before the candidates are dropped: the best candidate
            // of a free run carries one.
            data.keep_look = result.keep_look;
            if let Some(report) = result.candidates.first().and_then(|c| c.look.as_ref()) {
                let names = retarget::plan::tier_display_names(design);
                let badge = look_badge(report, &names);
                data.look_label = Some(badge.label);
                data.look_lines = look_lines(report, &names);
            }
            SolveResponse::Optimized(data)
        }
        Err(error) => analysis_failed(&error),
    }
}

/// Constrained optimization with `hooks` translated to the search's own, and progress reports
/// carrying the run's inclusive budget.
fn search(
    design: &Design,
    material: &GemMaterial,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
    free_tier_count: usize,
    hooks: &SolveHooks<'_>,
) -> Result<OptimizeOutcome, DesignSolveError> {
    search_result(design, material, config, options, free_tier_count, hooks)
        .map(|result| result.outcome)
}

/// [`search`] with the whole result: the candidates and the keep-look flag stay readable.
fn search_result(
    design: &Design,
    material: &GemMaterial,
    config: &OptimizeConfig,
    options: &OptimizeOptions,
    free_tier_count: usize,
    hooks: &SolveHooks<'_>,
) -> Result<OptimizeResult, DesignSolveError> {
    // Include screening and polishing for the requested candidate count.
    let max_evaluations =
        inclusive_max_evaluations_for(config, options.keep_candidates, free_tier_count);
    let on_progress = |evaluations: usize, stage: SearchStage| {
        (hooks.on_progress)(ProgressReport {
            stage,
            evaluations,
            max_evaluations,
        });
    };
    let search_hooks = SearchHooks {
        cancel: Some(hooks.cancel),
        on_progress: Some(&on_progress),
        on_start: None,
    };
    pleochroma_cut_core::optimize_design_with(design, material, config, options, &search_hooks)
}

fn analysis_failed(error: &DesignSolveError) -> SolveResponse {
    SolveResponse::AnalysisFailed {
        message: error.to_string(),
        missing_anchor: matches!(error, DesignSolveError::MissingAnchor(_)),
    }
}

/// Runs Retarget on `design` -- see the parent module's doc comment.
#[must_use]
pub fn run_retarget(
    design: &Design,
    params: &RetargetParams,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> SolveResponse {
    let selection: MaterialSelection = params.target.clone().into();
    // The new material keeps the orientation the design already has.
    let target =
        resolved_material_from_selection_for_design(&selection, custom, &design.render_effects);
    let crown = CrownShift {
        fraction: params.crown_fraction,
        scale_by_ratio: params.scale_crown_by_ratio,
        follow_pavilion: params.crown_follows_pavilion,
    };
    let result = match params.mode {
        RetargetModeData::Shift => shift_result(design, &target, crown, custom, hooks),
        RetargetModeData::Optimize => {
            optimize_mode_result(design, &target, crown, params, custom, hooks)
        }
    };
    SolveResponse::Retargeted(result)
}

/// Shift mode: the desktop's check of the plan, as plain data.
///
/// The plan's angles are projected onto the original meet network (`retarget::check`), so a
/// pinned design works: the masts of the facets that turn move with them. A valid check
/// answers with the checked candidate's angles as rows, the masts it moved, and its verdict;
/// anything else answers with the verdict as `solve_error` and no rows, so the page can never
/// offer a change that would detach a meet.
fn shift_result(
    design: &Design,
    target: &ResolvedMaterial,
    crown: CrownShift,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> RetargetResultData {
    let plan = retarget::build_shift_plan(design, target, crown, custom);
    let inputs = CheckInputs {
        girdle: None,
        design,
        plan: &plan,
        current_gem: None,
        lighting: pleochroma_cut_core::CANONICAL_LIGHTING_PRESET,
    };
    let stopped = || hooks.cancel.load(Ordering::Relaxed);
    let Some((_, check)) = run_check(&inputs, None, &stopped) else {
        return RetargetResultData {
            solve_error: "The retarget check was cancelled.".to_string(),
            ..RetargetResultData::default()
        };
    };
    let headline = check.validity.headline();
    let Some(candidate) = check.candidate.as_ref().filter(|_| check.allows_apply()) else {
        let mut message = headline.clone();
        for line in check.validity.detail_lines() {
            message.push_str("\n- ");
            message.push_str(&line);
        }
        return RetargetResultData {
            solve_error: message,
            validity_headline: headline,
            ..RetargetResultData::default()
        };
    };
    // When the projection left every planned angle where the plan put it, the plan's own rows
    // and notes are the answer; otherwise the rows carry the checked angles, with the plan's
    // notes and the note that the check turned a facet (`RetargetPlan::with_checked`).
    let planned_angles_kept = plan
        .moving_angles()
        .iter()
        .all(|&(index, angle)| candidate.tiers[index].angle_deg.to_bits() == angle.to_bits());
    let shown = if planned_angles_kept {
        plan.proposal()
    } else {
        plan.with_checked(design, candidate).proposal()
    };
    RetargetResultData {
        rows: shown.rows.iter().map(RetargetRowData::from).collect(),
        notes: shown.notes,
        anchors: check.anchors.iter().map(AnchorChangeData::from).collect(),
        validity_headline: headline,
        ..RetargetResultData::default()
    }
}

fn error_result(error: &RetargetError) -> RetargetResultData {
    match error {
        RetargetError::AnchoredTiers(tiers) => RetargetResultData {
            anchored_errors: tiers
                .iter()
                .map(|(index, name)| format!("#{index} \"{name}\""))
                .collect(),
            ..RetargetResultData::default()
        },
        RetargetError::Solve(err) => RetargetResultData {
            solve_error: err.to_string(),
            ..RetargetResultData::default()
        },
    }
}

/// Retarget Optimize: refuse pinned tiers, then search from the original geometry against
/// the target material with the Retarget preservation policy.
fn optimize_mode_result(
    design: &Design,
    target: &ResolvedMaterial,
    crown: CrownShift,
    params: &RetargetParams,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> RetargetResultData {
    let (scope, blocks) = retarget::retarget_scope(design);
    let anchored = retarget::anchored_tiers_in(design, &scope);
    if !anchored.is_empty() {
        return error_result(&RetargetError::AnchoredTiers(anchored));
    }
    let n_from = design.effective_refractive_index_with(custom);
    let n_to = target.n_d;
    // The original stone is the immutable reference. This angle-only path cannot carry
    // projected pinned depths, which is why pinned tiers were refused above.
    let options = OptimizeOptions {
        only_tiers: Some(scope.iter().copied().collect()),
        preservation_policy: pleochroma_cut_core::meet_preservation::PreservationPolicy::RETARGET,
        ..Default::default()
    };
    let config = params.optimize.config();
    let free = pleochroma_cut_core::free_tier_indices_with(design, &options).len();
    match search(design, &target.gem, &config, &options, free, hooks) {
        Ok(outcome) => {
            let rows = retarget::rows_from_outcome(
                design,
                design,
                &scope,
                &blocks,
                n_to,
                &outcome.changes,
            );
            RetargetResultData {
                rows: rows.iter().map(RetargetRowData::from).collect(),
                // The search scales no crown, so no stretch is passed (see
                // `retarget::build_proposal`'s Optimize arm, whose notes these are).
                notes: retarget::build_notes(
                    RetargetMode::Optimize(config),
                    n_from,
                    n_to,
                    crown,
                    1.0,
                ),
                ..RetargetResultData::default()
            }
        }
        Err(error) => error_result(&RetargetError::Solve(error)),
    }
}
