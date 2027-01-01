//! Figures jobs on the figures Worker: the Baseline card and trial re-scores, "Measure the
//! Pattern" and the compare strip.
//!
//! Every figures job goes through this module's two calls, [`submit`] and [`cancel`]. They
//! submit a job key from the figures lane (`pleochroma_web_core::jobs::Lane::Figures`) to
//! the pool's lanes (`WorkerPool::submit_job`, see `pleochroma_web_core::jobs`); the page
//! keeps no queue of its own. The lane runs one job at a time, replaces a waiting job of
//! the same key and drops the answer of a running one it replaced.
//!
//! A job that cannot start -- no Worker, a design file that cannot be written, or a Worker
//! that failed, timed out or went away -- answers its caller as
//! `SolveResponse::AnalysisFailed`, which the callers show as "not scored". A superseded
//! job calls nothing: the newer job of the same key answers instead.

use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::Design;
use pleochroma_web_core::{
    host::Job,
    jobs::JobKey,
    solve::{SolveOutcome, SolveRequest, SolveResponse, design_to_toml, to_solved_tiers},
    solve_error::SolveError,
};

use crate::app::Ctx;

/// The callback a figures Worker answer is delivered to.
pub type Done = Box<dyn FnOnce(&Ctx, SolveResponse)>;

/// Submits `request` on `design` as the figures job `key` and calls `done` with the
/// figures Worker's answer.
///
/// The design is written with `design_to_toml` here; a design that cannot be written, no
/// Worker, a refused job and any Worker error but a supersede all answer `done` with
/// [`SolveResponse::AnalysisFailed`], which the callers show as "not scored". A superseded
/// job calls nothing: the newer job of the same key answers.
pub fn submit(ctx: &Ctx, key: JobKey, design: &Design, request: SolveRequest, done: Done) {
    let design_toml = match design_to_toml(design) {
        Ok(toml) => toml,
        Err(message) => {
            done(ctx, analysis_failed(message));
            return;
        }
    };
    let pool = match crate::workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            done(ctx, analysis_failed(message));
            return;
        }
    };
    let Ok(future) = pool.submit_job(Job {
        key,
        design_toml,
        request,
        progress: None,
    }) else {
        done(
            ctx,
            analysis_failed("The figures Worker could not take the job.".to_owned()),
        );
        return;
    };
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        match future.await {
            Ok(response) => done(&ctx, response),
            // A newer job of the same key answers instead.
            Err(SolveError::Superseded) => {}
            Err(error) => done(&ctx, analysis_failed(error.to_string())),
        }
    });
}

/// Cancels the figures job `key`: a waiting job with that key is dropped and a running one
/// is asked to stop.
pub fn cancel(key: JobKey) {
    if let Some(pool) = crate::workers::existing() {
        pool.cancel_job(key);
    }
}

/// The masts of a `SolveRequest::Solve` answer, or why there are none, in words for the
/// cutter.
pub fn solved_tiers(response: SolveResponse) -> Result<Vec<SolvedTier>, String> {
    match response {
        SolveResponse::Solved(outcome) => {
            let SolveOutcome {
                solved,
                error,
                status_text,
                ..
            } = outcome;
            solved.map_or_else(
                || Err(error.unwrap_or(status_text)),
                |tiers| Ok(to_solved_tiers(&tiers)),
            )
        }
        SolveResponse::AnalysisFailed { message, .. } => Err(message),
        SolveResponse::InvalidDesign { message } => Err(format!(
            "The solve worker could not read the design: {message}"
        )),
        SolveResponse::Cancelled => Err("The solve was cancelled.".to_owned()),
        _ => Err("The solve worker answered a different request.".to_owned()),
    }
}

/// The answer that makes a caller show "not scored".
const fn analysis_failed(message: String) -> SolveResponse {
    SolveResponse::AnalysisFailed {
        message,
        missing_anchor: false,
    }
}
