//! The Tune view's small sweep in the analysis Worker: submitting the one-tier angle sweep as
//! `SolveRequest::AngleSweep` under `JobKey::TuneSweep`, reporting its progress and reading its
//! answer.
//!
//! The job shares the analysis Worker: the lane rules (`pleochroma_web_core::jobs`) queue it
//! behind a holding job (the Angle Sweep dialog, Design Paths or the Tilt Performance sweep),
//! and a newer `TuneSweep` job with the same key replaces a waiting one and stops a running one,
//! whose answer then ends `Err(SolveError::Superseded)` and is ignored. The token in the hub
//! (`super::Hub`) and the design epoch drop any other older answer too.

use super::{tick, with_hub};
use crate::{
    TuneModel,
    app::{
        Ctx,
        push::{MessageKind, show_message},
    },
    workers,
};
use pleochroma_cut_core::Design;
use pleochroma_editor::{
    sweep::SWEEP_STOPPED_UNEXPECTEDLY,
    tune_view::{Basis, plan},
};
use pleochroma_web_core::{
    host::{Job, SolveProgress},
    jobs::JobKey,
    solve::{SolveRequest, SolveResponse, SweepParams, design_to_toml},
    solve_error::SolveError,
};
use slint::ComponentHandle as _;
use std::rc::Rc;

/// Submits the small sweep of `tier` of `design` for `basis` to the analysis Worker.
///
/// A tier whose plan is refused, a design that cannot be written out and a Worker that cannot
/// be reached keep `basis` with its sentence, say it once and are not tried again.
/// Progress fills `sweep_progress` and keeps `sweep_state` at 1 while drawing.
pub(super) fn submit(ctx: &Ctx, design: &Design, tier: usize, basis: Basis) {
    let sweep_plan = match plan(design, tier) {
        Ok(sweep_plan) => sweep_plan,
        Err(refused) => {
            refuse(ctx, &basis, &refused.to_string());
            return;
        }
    };
    let design_toml = match design_to_toml(design) {
        Ok(toml) => toml,
        Err(message) => {
            refuse(ctx, &basis, &message);
            return;
        }
    };
    let custom_materials = ctx.state.borrow().custom_materials.clone();
    let pool = match workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            refuse(ctx, &basis, &message);
            return;
        }
    };
    let Some(token) = with_hub(|hub| {
        hub.token = hub.token.wrapping_add(1);
        hub.run = Some((basis.clone(), hub.token));
        hub.progress = 0.0;
        hub.token
    }) else {
        return;
    };
    let weak = ctx.ui.clone();
    let watched = basis.clone();
    let progress: Rc<dyn Fn(SolveProgress)> = Rc::new(move |report: SolveProgress| {
        let fraction = report.fraction.map_or(0.0, |value| value.clamp(0.0, 1.0));
        let current = with_hub(|hub| {
            if hub
                .run
                .as_ref()
                .is_some_and(|(run, ticket)| *ticket == token && *run == watched)
            {
                hub.progress = fraction;
                true
            } else {
                false
            }
        })
        .unwrap_or(false);
        if current && let Some(ui) = weak.upgrade() {
            let model = ui.global::<TuneModel>();
            model.set_sweep_state(1);
            model.set_sweep_progress(fraction);
        }
    });
    let job = Job {
        key: JobKey::TuneSweep,
        design_toml,
        request: SolveRequest::AngleSweep {
            params: SweepParams {
                plan: (&sweep_plan).into(),
                tilt_average: false,
            },
            custom_materials,
        },
        progress: Some(progress),
    };
    let future = match pool.submit_job(job) {
        Ok(future) => future,
        Err(_holder) => {
            refuse(ctx, &basis, "The sweep could not start.");
            return;
        }
    };
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<TuneModel>();
        model.set_sweep_state(1);
        model.set_sweep_progress(0.0);
        model.set_sweep_stale(false);
        model.set_can_jump(false);
    }
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let result = future.await;
        answer(&ctx, token, &basis, result);
    });
}

/// Keeps `basis` as not sweepable and says why.
fn refuse(ctx: &Ctx, basis: &Basis, reason: &str) {
    mark_failed(basis, reason);
    show_message(ctx, MessageKind::Error, reason);
}

/// Keeps `basis` with why its sweep could not run: not tried again.
fn mark_failed(basis: &Basis, reason: &str) {
    let had_run = with_hub(|hub| {
        let had_run = hub.run.take().is_some();
        if had_run {
            hub.token = hub.token.wrapping_add(1);
        }
        hub.refused.note(basis.clone(), reason.to_owned());
        had_run
    })
    .unwrap_or(false);
    if had_run && let Ok(pool) = workers::pool() {
        pool.cancel_job(JobKey::TuneSweep);
    }
}

/// The Worker answered the sweep for `token` and `basis`: a drawn sweep goes into the cache and
/// is shown, any other answer is dropped or reported.
fn answer(ctx: &Ctx, token: u64, basis: &Basis, result: Result<SolveResponse, SolveError>) {
    let current = with_hub(|hub| {
        let mine = hub
            .run
            .as_ref()
            .is_some_and(|(run, ticket)| *ticket == token && run == basis);
        if !mine {
            return false;
        }
        hub.run = None;
        hub.epoch == basis.epoch
    })
    .unwrap_or(false);
    if !current {
        return;
    }
    match result {
        Ok(SolveResponse::AngleSwept(data)) => {
            let outcome = data.to_editor();
            if outcome.cancelled {
                mark_failed(basis, SWEEP_STOPPED_UNEXPECTEDLY);
                tick(ctx);
                return;
            }
            let kept = with_hub(|hub| {
                if hub.epoch != basis.epoch {
                    return false;
                }
                hub.cache.put(basis.clone(), outcome);
                true
            })
            .unwrap_or(false);
            if kept {
                tick(ctx);
            }
        }
        Ok(SolveResponse::AnalysisFailed { message, .. }) => {
            refuse(ctx, basis, &message);
            tick(ctx);
        }
        Ok(SolveResponse::Cancelled) | Err(SolveError::Cancelled | SolveError::Superseded) => {}
        Ok(_) => {
            refuse(ctx, basis, SWEEP_STOPPED_UNEXPECTEDLY);
            tick(ctx);
        }
        Err(error) => {
            crate::app::diagnostics::console_warn(&format!("tune sweep failed: {error}"));
            refuse(ctx, basis, SWEEP_STOPPED_UNEXPECTEDLY);
            tick(ctx);
        }
    }
}
