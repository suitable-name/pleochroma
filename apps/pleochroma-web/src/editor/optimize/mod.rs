//! The Optimize tab's Search view: a coordinate search over the free tier angles for
//! windowing, extinction and tilt brilliance, applied as one undoable edit.
//!
//! The tab's other views are Tune (`crate::editor::tune`) and Paths, Design Paths
//! (`crate::editor::paths`). The segment and the guide's Optimize-view stage and recipes
//! switch views through `OptimizeModel.view-picked` (`view_picked`): 0 Search, 1 Tune,
//! 2 Paths. Simple reaches Paths by the "Explore Paths..." button under the Optimize button.
//!
//! # Flow
//!
//! Run sends the design (native TOML) and the settings to the solve Worker as
//! `SolveRequest::Optimize`; the Worker streams its stage line and evaluation count back
//! while it computes. The result is held until Apply (`EditorSession::apply_optimize_outcome`,
//! one `ModifyTier` per changed tier) and only while it is current: an edit since the run
//! started makes it stale, shown for reference but not appliable.
//!
//! Vary Anchored Tiers turns pinned tiers about their girdle edges, as on the desktop; the
//! tick follows the design until the cutter changes it.
//!
//! # What differs from the desktop
//!
//! - Cancel is cooperative: the Worker sees the request between tier decisions
//!   (`SolveClient::request_cancel`) and answers with the best result found so far, which is
//!   shown and can be applied. A search that has not answered within `GRACEFUL_CANCEL_MS`
//!   (30 s), or a second press ("Stop now"), is terminated and keeps no partial result.
//! - The Worker serves solves too: an edit's auto-solve supersedes a running search (which
//!   then reports that the design changed), and Run refuses while a solve is running.
//! - There is no viewport preview of a pending result. "Compare..." opens the Optimize
//!   comparison inline in the main view area (`crate::editor::compare`); its "Apply This
//!   Candidate" runs this module's [`apply`], the tab's own Apply handler.

mod push;

pub use push::{availability_inputs, clear, push};

/// The inspector tab index of the Optimize tab (`InspectorModel.tab`).
pub const OPTIMIZE_TAB: i32 = 2;

use crate::{
    AppWindow, InspectorModel, OptimizeModel, PathsModel, TuneModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
        solve::{flush_auto_solve, is_solving},
    },
    editor::{edit::Dirty, inspector::finish},
    workers,
};
use pleochroma_cut_core::{Design, OptimizeOptions, OptimizeOutcome};
use pleochroma_editor::{
    baseline_view::Origin,
    guide::{OptimizeView, solving_events::optimize_run_event},
    material_lookup::design_stone_material,
    optimize_view::{
        RunEnding, applied_message, applied_status, optimize_availability, optimize_change_rows,
        optimize_result_rows, optimize_start_status, optimize_status_text, parse_optimize_weights,
        prepare_anchor_hinges, run_ending, run_message, run_status, selected_scope,
    },
    trials::TrialOrigin,
};
use pleochroma_web_core::{
    guide_judge::optimize_view_of,
    solve::{OptimizeParams, SolveRequest, SolveResponse, VaryTick, design_to_toml},
    solve_error::SolveError,
};
use slint::{ComponentHandle, ModelRc, SharedString, VecModel};
use std::{cell::RefCell, collections::BTreeSet};

/// A finished result waiting for Apply.
struct Pending {
    outcome: OptimizeOutcome,
    /// The design generation the search ran against.
    generation: u64,
    /// The status line of the result, told again when the design moves on.
    status: String,
}

#[derive(Default)]
struct Runtime {
    /// Bumped by every Run and Cancel; a result of an older run is ignored.
    epoch: u64,
    pending: Option<Pending>,
    /// The Vary Anchored Tiers tick and the design epoch it belongs to.
    vary: VaryTick,
    /// The design generation the result on screen was computed against (applied or not):
    /// once the design moves on, the result is badged "Stale: design changed".
    shown: Option<u64>,
}

thread_local! {
    static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::default());
}

/// The pending Optimize result and the design generation the search ran against, for the
/// compare surface's request and guard: `None` when no result is held.
#[must_use]
pub fn pending_for_compare() -> Option<(u64, OptimizeOutcome)> {
    RUNTIME.with(|rt| {
        rt.borrow()
            .pending
            .as_ref()
            .map(|pending| (pending.generation, pending.outcome.clone()))
    })
}

/// The coordinate-stage evaluation budget the fields would run with now: blank, unparseable
/// or zero means 200.
fn configured_budget(model: &OptimizeModel<'_>) -> usize {
    model
        .get_budget_text()
        .trim()
        .parse::<usize>()
        .ok()
        .filter(|&v| v > 0)
        .unwrap_or(200)
}

/// The Worker request for the fields, or why they cannot run.
fn build_params(
    model: &OptimizeModel<'_>,
    multi_selected: &BTreeSet<usize>,
) -> Result<OptimizeParams, String> {
    let weights = parse_optimize_weights(
        &model.get_weight_windowing(),
        &model.get_weight_extinction(),
        &model.get_weight_tilt_brilliance(),
        model.get_weight_yield(),
        0.0,   // the web Optimize tab has no tone slider
        false, // no Lively slider
    )?;
    Ok(OptimizeParams {
        windowing: weights.windowing,
        extinction: weights.extinction,
        tilt_brilliance: weights.tilt_brilliance,
        yield_weight: weights.yield_weight,
        seed: model.get_seed_text().trim().parse::<u64>().unwrap_or(0),
        max_evaluations: u32::try_from(configured_budget(model)).unwrap_or(u32::MAX),
        polish: model.get_polish_enabled(),
        only_tiers: selected_scope(model.get_only_selected(), multi_selected).map(|scope| {
            scope
                .iter()
                .map(|&i| u32::try_from(i).unwrap_or(u32::MAX))
                .collect()
        }),
        starts: 1,
        keep_look: model.get_keep_look(),
        vary_anchored: model.get_vary_anchored(),
    })
}

/// The Optimize tab's weights, budget, seed and Keep the Design's Look as Worker settings --
/// what Retarget's Optimize mode searches with.
///
/// Best effort: a malformed weight falls back to the default weights, since this caller has no form
/// to report it in.
pub fn params_or_default(ui: &AppWindow) -> OptimizeParams {
    let model = ui.global::<OptimizeModel>();
    let weighted = parse_optimize_weights(
        &model.get_weight_windowing(),
        &model.get_weight_extinction(),
        &model.get_weight_tilt_brilliance(),
        model.get_weight_yield(),
        0.0,   // the web Optimize tab has no tone slider
        false, // no Lively slider
    )
    .map_or_else(
        |_| OptimizeParams::default(),
        |weights| OptimizeParams {
            windowing: weights.windowing,
            extinction: weights.extinction,
            tilt_brilliance: weights.tilt_brilliance,
            yield_weight: weights.yield_weight,
            ..OptimizeParams::default()
        },
    );
    OptimizeParams {
        seed: model.get_seed_text().trim().parse::<u64>().unwrap_or(0),
        max_evaluations: u32::try_from(configured_budget(&model)).unwrap_or(u32::MAX),
        keep_look: model.get_keep_look(),
        ..weighted
    }
}

/// What Run captured from the app.
struct Start {
    toml: String,
    design: Design,
    generation: u64,
    custom: Vec<pleochroma::optics::materials::GemMaterial>,
    multi_selected: BTreeSet<usize>,
}

fn capture(ctx: &Ctx) -> Result<Start, String> {
    let app = ctx.state.borrow();
    let design_state = app.design.as_ref().ok_or("No design loaded.")?;
    let design = design_state.session.design.clone();
    Ok(Start {
        toml: design_to_toml(&design)?,
        design,
        generation: design_state.session.current_generation(),
        custom: app.custom_materials.clone(),
        multi_selected: design_state.session.multi_selected.clone(),
    })
}

/// Refuses the run with the tab's reason when Optimize cannot start on `start` with the fields
/// as they are, and says why.
fn can_run(ctx: &Ctx, model: &OptimizeModel<'_>, start: &Start) -> bool {
    let mut options = OptimizeOptions {
        only_tiers: selected_scope(model.get_only_selected(), &start.multi_selected),
        vary_anchored: model.get_vary_anchored(),
        ..OptimizeOptions::default()
    };
    if let Err(reason) = prepare_anchor_hinges(&start.design, &mut options, None) {
        show_message(ctx, MessageKind::Error, &reason);
        return false;
    }
    let (available, reason) =
        optimize_availability(&start.design, configured_budget(model), &options);
    if !available {
        show_message(ctx, MessageKind::Error, &reason);
    }
    available
}

/// Run: sends the search to the Worker.
fn run(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<OptimizeModel>();
    if model.get_running() {
        return;
    }
    flush_auto_solve(ctx);
    if is_solving(ctx) {
        show_message(
            ctx,
            MessageKind::Info,
            "The design is still solving -- start Optimize when it has finished.",
        );
        return;
    }
    let start = match capture(ctx) {
        Ok(start) => start,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    if !can_run(ctx, &model, &start) {
        return;
    }
    let params = match build_params(&model, &start.multi_selected) {
        Ok(params) => params,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    let pool = match workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            show_message(ctx, MessageKind::Error, &message);
            return;
        }
    };
    // The design's own material, resolved against the catalog before the Worker starts: one
    // that resolves to nothing stops here with the catalog's sentence, and a guessed or typed
    // one is named on the status line.
    let material_note = match design_stone_material(&start.design, &start.custom) {
        Ok(material) => material.source_note(),
        Err(problem) => {
            let status = problem.sentence();
            model.set_status(status.as_str().into());
            model.set_status_is_problem(true);
            show_message(ctx, MessageKind::Error, &status);
            return;
        }
    };
    // A new run replaces the held result; an inline comparison of the old result closes.
    crate::editor::compare::invalidate_inline(ctx);
    let epoch = RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.epoch += 1;
        rt.pending = None;
        rt.shown = None;
        rt.epoch
    });
    model.set_result_stale(false);
    model.set_running(true);
    model.set_status(optimize_start_status(material_note.as_deref()).into());
    model.set_look_note(SharedString::new());
    model.set_status_is_problem(false);
    model.set_progress(-1.0);
    model.set_can_apply(false);
    model.set_result_rows(ModelRc::new(VecModel::default()));
    model.set_change_rows(ModelRc::new(VecModel::default()));
    model.set_change_note(SharedString::new());

    let request = SolveRequest::Optimize {
        params,
        custom_materials: start.custom,
    };
    let weak = ctx.ui.clone();
    let future = pool
        .solve()
        .solve_with_progress(start.toml, request, move |progress| {
            if RUNTIME.with(|rt| rt.borrow().epoch) != epoch {
                return;
            }
            if let Some(ui) = weak.upgrade() {
                let model = ui.global::<OptimizeModel>();
                model.set_status(progress.message.into());
                model.set_progress(progress.fraction.unwrap_or(-1.0));
            }
        });
    let ctx = ctx.clone();
    let (design, generation) = (start.design, start.generation);
    crate::platform::spawn_local(async move {
        let result = future.await;
        finish_run(&ctx, epoch, &design, generation, result);
    });
}

/// Puts a finished result on screen.
fn finish_run(
    ctx: &Ctx,
    epoch: u64,
    design: &Design,
    generation: u64,
    result: Result<SolveResponse, SolveError>,
) {
    if RUNTIME.with(|rt| rt.borrow().epoch) != epoch {
        return;
    }
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<OptimizeModel>();
    model.set_running(false);
    model.set_cancelling(false);
    model.set_progress(-1.0);
    match result {
        Ok(SolveResponse::Optimized(data)) => {
            let look = LookInfo {
                keep_look: data.keep_look,
                note: look_note(data.look_label.as_deref(), &data.look_lines),
            };
            show_outcome(ctx, &model, design, generation, data.to_outcome(), &look);
        }
        Ok(SolveResponse::AnalysisFailed { message, .. }) => {
            let status = format!("Optimize failed: {}.", message.trim_end_matches('.'));
            model.set_status(status.as_str().into());
            model.set_status_is_problem(true);
            model.set_can_apply(false);
            show_message(ctx, MessageKind::Error, &status);
        }
        Ok(SolveResponse::InvalidDesign { message }) => {
            let status = format!("The solve worker could not read the design: {message}");
            model.set_status(status.as_str().into());
            model.set_status_is_problem(true);
            show_message(ctx, MessageKind::Error, &status);
        }
        Ok(SolveResponse::Cancelled) => {
            model.set_status("Optimize cancelled before it had a result.".into());
            model.set_status_is_problem(false);
        }
        Ok(_) => {
            model.set_status("Optimize was interrupted.".into());
            model.set_status_is_problem(false);
        }
        // The Worker did not stop within the grace period and was terminated.
        Err(SolveError::Cancelled) => {
            model.set_status(
                "Optimize cancelled -- the search did not stop in time, so it keeps no partial result."
                    .into(),
            );
            model.set_status_is_problem(false);
            crate::app::solve::auto_solve(ctx);
        }
        Err(SolveError::Superseded) => {
            model.set_status(
                "Optimize stopped: the design changed while it was running. Run it again.".into(),
            );
            model.set_status_is_problem(false);
        }
        Err(error) => {
            let status = format!("Optimize failed: {error}");
            model.set_status(status.as_str().into());
            model.set_status_is_problem(true);
            show_message(ctx, MessageKind::Error, &status);
        }
    }
}

/// What a finished run says about the design's look.
struct LookInfo {
    /// The run searched in keep-look mode.
    keep_look: bool,
    /// The look note under the result text, empty for none.
    note: String,
}

/// The look note: the badge label, then what changed (a changed look only), or the label alone.
fn look_note(label: Option<&str>, lines: &[String]) -> String {
    match label {
        None => String::new(),
        Some(label) if lines.is_empty() => label.to_owned(),
        Some(label) => format!("{label}: {}", lines.join("; ")),
    }
}

/// The result text of a finished search. A keep-look run that found nothing says that no
/// better design keeps the look, and how to let Optimize reshape it; one that changed tiers
/// says it keeps the look.
fn outcome_text(outcome: &OptimizeOutcome, look: &LookInfo) -> String {
    let text = optimize_status_text(outcome);
    if !look.keep_look {
        return text;
    }
    if outcome.changes.is_empty() {
        let note = if outcome.cancelled {
            " (cancelled -- showing the best partial result found before the checkpoint fired)"
        } else {
            ""
        };
        return format!(
            "No better design keeps this look in {} evaluation{}. Turn off Keep the Design's \
             Look to let Optimize reshape it. No meets were relaxed.{note}",
            outcome.evaluations,
            if outcome.evaluations == 1 { "" } else { "s" },
        );
    }
    format!("{text} It keeps the design's look.")
}

/// The tiers the result would change, or the sentence that says why they cannot be listed.
/// A result without a changed angle has nothing to explain.
fn show_changes(model: &OptimizeModel<'_>, design: &Design, outcome: &OptimizeOutcome) {
    let (rows, note) = match optimize_change_rows(outcome, design) {
        Ok(lines) => (lines, String::new()),
        Err(sentence) if !outcome.changes.is_empty() => (Vec::new(), sentence),
        Err(_) => (Vec::new(), String::new()),
    };
    model.set_change_rows(ModelRc::new(VecModel::from(
        rows.into_iter()
            .map(|row| crate::OptimizeChangeRow {
                tier_number: row.tier_number.into(),
                name: row.name.into(),
                from_angle: row.from_angle.into(),
                to_angle: row.to_angle.into(),
                follows: row.follows.into(),
            })
            .collect::<Vec<_>>(),
    )));
    model.set_change_note(note.into());
}

/// The result table, the change rows and Apply for a finished search.
fn show_outcome(
    ctx: &Ctx,
    model: &OptimizeModel<'_>,
    design: &Design,
    generation: u64,
    outcome: OptimizeOutcome,
    look: &LookInfo,
) {
    let stale = ctx.state.borrow().generation() != Some(generation);
    let ending = run_ending(
        outcome.cancelled,
        !outcome.changes.is_empty(),
        outcome.after_score < outcome.before_score,
    );
    let status = run_status(ending, &outcome_text(&outcome, look));
    model.set_status(status.as_str().into());
    model.set_look_note(look.note.as_str().into());
    model.set_status_is_problem(ending == RunEnding::NoGain);
    model.set_result_rows(ModelRc::new(VecModel::from(
        optimize_result_rows(&outcome)
            .into_iter()
            .map(|row| crate::OptimizeResultRow {
                label: row.label.into(),
                before: row.before.into(),
                after: row.after.into(),
                direction: row.direction,
            })
            .collect::<Vec<_>>(),
    )));
    show_changes(model, design, &outcome);
    let can_apply = !outcome.changes.is_empty() && !stale;
    model.set_can_apply(can_apply);
    model.set_result_stale(stale);
    RUNTIME.with(|rt| {
        let mut rt = rt.borrow_mut();
        rt.shown = Some(generation);
        rt.pending = can_apply.then_some(Pending {
            outcome,
            generation,
            status: status.clone(),
        });
    });
    if stale {
        show_message(
            ctx,
            MessageKind::Info,
            "The design changed while Optimize was running -- its result is shown for \
             reference but can no longer be applied. Re-run Optimize on the current design.",
        );
    } else {
        show_message(
            ctx,
            if ending == RunEnding::Found {
                MessageKind::Success
            } else {
                MessageKind::Info
            },
            &run_message(ending, &status),
        );
        // The lesson's next steps read and apply a result, so a run with nothing to apply
        // does not finish its step.
        if let Some(event) = optimize_run_event(can_apply) {
            crate::editor::guide::raise(ctx, event);
        }
        if can_apply && let Some(ui) = ctx.ui.upgrade() {
            // Bring the tab into view: completion is easy to miss on another tab.
            let inspector = ui.global::<InspectorModel>();
            inspector.set_tab(OPTIMIZE_TAB);
            inspector.set_collapsed(false);
        }
    }
}

/// Cancel: asks the Worker to stop and keep its best result so far (see the module doc
/// comment). The result arrives through [`finish_run`] like a finished search's; only
/// when the pool cannot ask, or the Worker does not stop in time, is the search terminated
/// and its partial result lost.
fn cancel(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<OptimizeModel>();
    if !model.get_running() {
        return;
    }
    if model.get_cancelling() {
        // A second press while the Worker is still winding down ("Stop now"): give up
        // the partial result rather than wait for it.
        abandon(ctx, &model);
        return;
    }
    let asked = workers::pool().and_then(|pool| pool.solve().request_cancel());
    if asked.is_ok() {
        model.set_cancelling(true);
        model.set_status(
            "Cancelling -- keeping the best result found so far (scoring it can take \
             up to ~20 s; Stop now gives it up)..."
                .into(),
        );
        model.set_status_is_problem(false);
        return;
    }
    abandon(ctx, &model);
}

/// The hard cancel: the search's result is dropped, the page is free again.
fn abandon(ctx: &Ctx, model: &OptimizeModel<'_>) {
    RUNTIME.with(|rt| rt.borrow_mut().epoch += 1);
    if let Ok(pool) = workers::pool() {
        // Terminating the Worker discards the search; the pool starts a fresh one.
        let _ = pool.solve().cancel();
    }
    model.set_running(false);
    model.set_cancelling(false);
    model.set_progress(-1.0);
    model.set_status(
        "Optimize cancelled -- the search did not stop in time, so it keeps no partial result."
            .into(),
    );
    model.set_status_is_problem(false);
    // A solve that was queued behind the search has to run again.
    crate::app::solve::auto_solve(ctx);
}

/// Apply: commits the held result as one undoable edit, if it still describes the design, and
/// records the design before it and the candidate applied as trials. Also runs the compare
/// surface's "Apply This Candidate" (after its stale guard); an open inline comparison closes.
pub fn apply(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    crate::editor::compare::invalidate_inline(ctx);
    let model = ui.global::<OptimizeModel>();
    let held = RUNTIME.with(|rt| {
        rt.borrow()
            .pending
            .as_ref()
            .map(|p| (p.generation, p.outcome.clone()))
    });
    let Some((generation, outcome)) = held else {
        return;
    };
    // The design as it is before the apply, kept as a trial once the apply went through.
    let current = ctx.state.borrow().generation();
    let before = if current == Some(generation) {
        crate::editor::trials::hold(
            ctx,
            TrialOrigin::BeforeOptimize,
            Some("Before Optimize".to_owned()),
        )
    } else {
        None
    };
    let result = {
        let mut app = ctx.state.borrow_mut();
        let Some(design_state) = app.design.as_mut() else {
            return;
        };
        if design_state.session.current_generation() == generation {
            design_state
                .session
                .apply_optimize_outcome(&outcome)
                .map_err(Some)
        } else {
            Err(None)
        }
    };
    model.set_can_apply(false);
    match result {
        Ok(applied) => {
            // The design before, then the candidate now (its figures arrive with the strip's
            // next score).
            if let Some(before) = before {
                let _ = crate::editor::trials::record_held(ctx, before);
            }
            crate::editor::trials::record_after_apply(ctx, TrialOrigin::OptimizeCandidate);
            RUNTIME.with(|rt| {
                let mut rt = rt.borrow_mut();
                rt.pending = None;
                rt.shown = None;
            });
            model.set_result_stale(false);
            model.set_status(applied_status(None, applied).into());
            model.set_status_is_problem(false);
            // The applied design is the new Baseline, so hand-tuning starts from the result.
            crate::editor::baseline::install(ctx, Origin::Optimize);
            finish(ctx, Dirty::All);
            show_message(
                ctx,
                MessageKind::Success,
                &applied_message(applied),
            );
        }
        Err(None) => show_message(
            ctx,
            MessageKind::Warning,
            "Result discarded: the design changed while Optimize was running. Re-run Optimize.",
        ),
        Err(Some(e)) => show_message(ctx, MessageKind::Error, &e.to_string()),
    }
}

/// The Vary Anchored Tiers tick: the cutter's choice now outlives design edits, and the button
/// follows it at once.
fn vary_toggled(ctx: &Ctx) {
    let Some(ui) = ctx.ui.upgrade() else {
        return;
    };
    let model = ui.global::<OptimizeModel>();
    RUNTIME.with(|rt| rt.borrow_mut().vary.touch());
    model.set_vary_touched(true);
    if let Some(design_state) = ctx.state.borrow().design.as_ref() {
        push::show_availability(
            &model,
            &design_state.session.design,
            &design_state.session.multi_selected,
        );
    }
    super::paths::availability_written(ctx);
}

/// A view at the top of the Optimize tab was picked: 0 Search clears Tune and Paths, 1 Tune
/// shows Tune and clears Paths, 2 Paths shows Paths and clears Tune. An unknown number is
/// Search.
fn view_picked(ui: &AppWindow, index: i32) {
    let tune = ui.global::<TuneModel>();
    let paths = ui.global::<PathsModel>();
    match optimize_view_of(index) {
        OptimizeView::Search => {
            tune.set_active(false);
            paths.set_active(false);
        }
        OptimizeView::Tune => {
            paths.set_active(false);
            tune.set_active(true);
        }
        OptimizeView::Paths => {
            tune.set_active(false);
            paths.set_active(true);
        }
    }
}

/// Registers the Optimize tab's callbacks.
pub fn wire(ui: &AppWindow, ctx: &Ctx) {
    let model = ui.global::<OptimizeModel>();
    let c = ctx.clone();
    model.on_run(move || {
        if crate::editor::settle_typed(&c) {
            run(&c);
        }
    });
    let c = ctx.clone();
    model.on_cancel(move || cancel(&c));
    let c = ctx.clone();
    model.on_apply(move || {
        if crate::editor::settle_typed(&c) {
            apply(&c);
        }
    });
    let c = ctx.clone();
    model.on_vary_toggled(move || vary_toggled(&c));
    let c = ctx.clone();
    let weak = ctx.ui.clone();
    model.on_view_picked(move |index| {
        let _ = super::tune::settle_angle(&c);
        if let Some(ui) = weak.upgrade() {
            view_picked(&ui, index);
        }
    });
}
