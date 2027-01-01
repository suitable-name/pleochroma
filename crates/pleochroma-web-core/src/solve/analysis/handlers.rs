//! The handlers of the Optimize and Retarget requests: they run the desktop's own search on a
//! design and answer with the plain-data types of the parent module (`analysis.rs`, which holds
//! the wire types; see its module doc comment for what the two handlers share with the
//! desktop).

use std::sync::atomic::Ordering;

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    Design, DesignSolveError, MaterialSelection, OptimizeConfig, SearchHooks,
    optimize::{OptimizeOptions, OptimizeResult, SearchStage, inclusive_max_evaluations_for},
};
use pleochroma_editor::{
    material_lookup::StoneMaterial,
    optimize_view::{
        look_badge, look_lines, optimize_availability, prepare_anchor_hinges,
        prepare_optimize_material,
    },
    retarget::{
        self, CrownShift, RetargetError,
        check::{CheckInputs, MetricsRequest, run_check},
        search::{SearchError, SearchInputs, SearchSettings, run_search},
        view::resolved_material_from_selection_for_design,
    },
};

use super::{
    AnchorChangeData, OptimizeParams, OptimizeResultData, ProgressReport, RetargetModeData,
    RetargetParams, RetargetResultData, RetargetRowData, SolveHooks, optimize_options,
};
use crate::solve::SolveResponse;

/// Runs Optimize on `design` -- see the parent module's doc comment. Refuses with the
/// availability reason the tab shows (`optimize_availability`).
#[must_use]
pub fn run_optimize(
    design: &Design,
    params: &OptimizeParams,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> SolveResponse {
    let budget = usize::try_from(params.max_evaluations).unwrap_or(usize::MAX);
    let mut options = optimize_options(params);
    let only = options.only_tiers.clone();
    if let Err(message) = prepare_anchor_hinges(design, &mut options, only.as_ref()) {
        return SolveResponse::AnalysisFailed {
            message,
            missing_anchor: false,
        };
    }
    // The desktop's up-front refusal: the panel disables the button, so this only guards
    // a race with a concurrent edit.
    let (available, reason) = optimize_availability(design, budget, &options);
    if !available {
        return SolveResponse::AnalysisFailed {
            message: reason,
            missing_anchor: false,
        };
    }
    let free = pleochroma_cut_core::free_tier_indices_with(design, &options).len();
    let config = params.config();
    // The design's own material, resolved once against the catalog and rated on the starting
    // stone in the orientation the design gives it, as the desktop does. A design that names
    // none and matches none is refused with the catalog's sentence.
    let solved = match design.solve() {
        Ok(solved) => solved,
        Err(error) => return analysis_failed(&error),
    };
    let material = match prepare_optimize_material(design, &solved, custom) {
        Ok(material) => material,
        Err(message) => {
            return SolveResponse::AnalysisFailed {
                message,
                missing_anchor: false,
            };
        }
    };
    match search_result(design, &material.gem, &config, &options, free, hooks) {
        Ok(result) => {
            let mut data = OptimizeResultData::from_outcome(&result.outcome, material.source_note);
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
/// carrying the run's inclusive budget. The whole result comes back: the candidates and the
/// keep-look flag stay readable.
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
    // An unusable target is refused with the catalog's sentence, never rated as another one.
    // The new material is rated in the orientation the design already has.
    let target = match resolved_material_from_selection_for_design(&selection, custom, design) {
        Ok(target) => target,
        Err(problem) => {
            return SolveResponse::Retargeted(RetargetResultData {
                solve_error: problem.sentence(),
                ..RetargetResultData::default()
            });
        }
    };
    let crown = CrownShift {
        fraction: params.crown_fraction,
        scale_by_ratio: params.scale_crown_by_ratio,
        follow_pavilion: params.crown_follows_pavilion,
    };
    let result = match params.mode {
        RetargetModeData::Shift => shift_result(design, &target, crown, custom, hooks),
        RetargetModeData::Optimize => {
            optimize_mode_result(design, &target, crown, &params.optimize, custom, hooks)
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
    target: &StoneMaterial,
    crown: CrownShift,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> RetargetResultData {
    let plan = match retarget::build_shift_plan(design, target, crown, custom) {
        Ok(plan) => plan,
        Err(problem) => return error_result(&RetargetError::Material(problem)),
    };
    // The answer carries no optical columns, so the check skips tracing them.
    let inputs = CheckInputs {
        girdle: None,
        design,
        plan: &plan,
        current_gem: None,
        metrics: MetricsRequest::Skip,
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
    RetargetResultData {
        solve_error: error.to_string(),
        ..RetargetResultData::default()
    }
}

/// The settings of the Retarget search: the Optimize tab's weights, budget, seed and Keep the
/// Design's Look, and no girdle allowance.
pub(super) fn search_settings(tab: &OptimizeParams) -> SearchSettings {
    SearchSettings {
        weights: Some(tab.config().weights),
        seed: tab.seed,
        evaluations: usize::try_from(tab.max_evaluations).unwrap_or(usize::MAX),
        keep_look: tab.keep_look,
        girdle: None,
        ..SearchSettings::default()
    }
}

/// Retarget Optimize: the desktop's search from the Shift result, which turns pinned facets
/// about their hinges and keeps every original meet; the answer is its best option.
///
/// The search takes the Optimize tab's weights, budget, seed and Keep the Design's Look. The
/// browser has no girdle allowance, so the band stays as it is, as in Shift mode.
fn optimize_mode_result(
    design: &Design,
    target: &StoneMaterial,
    crown: CrownShift,
    tab: &OptimizeParams,
    custom: &[GemMaterial],
    hooks: &SolveHooks<'_>,
) -> RetargetResultData {
    let plan = match retarget::build_shift_plan(design, target, crown, custom) {
        Ok(plan) => plan,
        Err(problem) => return error_result(&RetargetError::Material(problem)),
    };
    let settings = search_settings(tab);
    let inputs = SearchInputs {
        design,
        plan: &plan,
        current_gem: None,
        settings: &settings,
        checked: None,
    };
    // The ceiling of the progress bar: every tier a retarget reaches, over every run.
    let (scope, _blocks) = retarget::retarget_scope(design);
    let max_evaluations = settings.search_budget(scope.len(), plan.part).most_steps();
    let on_progress = |evaluations: usize, stage: SearchStage| {
        (hooks.on_progress)(ProgressReport {
            stage,
            evaluations,
            max_evaluations,
        });
    };
    let report = match run_search(&inputs, hooks.cancel, &on_progress) {
        Ok(report) => report,
        Err(SearchError::Cancelled) => {
            return RetargetResultData {
                solve_error: "The retarget search was cancelled.".to_string(),
                ..RetargetResultData::default()
            };
        }
        Err(error) => {
            return RetargetResultData {
                solve_error: error.to_string(),
                ..RetargetResultData::default()
            };
        }
    };
    match report.best().filter(|best| best.validity.allows_apply()) {
        Some(best) => {
            let shown = plan.with_angles(design, &best.angles).proposal();
            let mut notes = plan.notes.clone();
            notes.extend(report.notes());
            RetargetResultData {
                rows: shown.rows.iter().map(RetargetRowData::from).collect(),
                notes,
                anchors: best.anchors.iter().map(AnchorChangeData::from).collect(),
                validity_headline: best.validity.headline(),
                ..RetargetResultData::default()
            }
        }
        // The Shift changes no angle and the search found nothing better: the design keeps
        // its angles and takes the new material, as the Shift alone has it.
        None if report.shift_changes_nothing() => {
            let mut data = shift_result(design, target, crown, custom, hooks);
            data.notes.extend(report.notes());
            data
        }
        None => RetargetResultData {
            solve_error: report.notes().join(" "),
            ..RetargetResultData::default()
        },
    }
}
