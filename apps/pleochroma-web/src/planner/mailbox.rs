//! The one hand-off from the browser's Rough Planner to the planner lane of the page's Worker
//! pool (`pleochroma_web_core::host::WorkerPool`, `solve::rough`).
//!
//! The job is submitted under its own key ([`RoughJob::key`]); its progress reports go to
//! `progress` while it runs, and `done` receives its answer on the page's task queue, where the
//! Slint model can be written again. A superseded answer is dropped here: the lane ended the
//! job because a newer one replaced it, and nobody waits for it any more.

use std::rc::Rc;

use crate::app::Ctx;
use pleochroma_web_core::{
    host::{Job, SolveProgress},
    jobs::refusal,
    solve::{RoughAnswer, RoughJob, SolveRequest, SolveResponse},
    solve_error::SolveError,
};

/// Submits `job` to the planner lane. `Err(SolveError::Superseded)` answers are dropped;
/// every other ending, including a pool that could not start or a lane that refused the job,
/// reaches `done` with `Err`.
pub fn send(
    ctx: &Ctx,
    job: RoughJob,
    progress: Option<Rc<dyn Fn(SolveProgress)>>,
    done: impl FnOnce(&Ctx, Result<RoughAnswer, SolveError>) + 'static,
) {
    let key = job.key();
    let pool = match crate::workers::pool() {
        Ok(pool) => pool,
        Err(message) => {
            done(ctx, Err(SolveError::Failed(message)));
            return;
        }
    };
    let future = match pool.submit_job(Job {
        key,
        design_toml: String::new(),
        request: SolveRequest::RoughPlanner(job),
        progress,
    }) {
        Ok(future) => future,
        Err(holder) => {
            done(ctx, Err(SolveError::Failed(refusal(holder))));
            return;
        }
    };
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let answer = match future.await {
            Ok(SolveResponse::RoughPlanner(answer)) => Ok(answer),
            Ok(_) => Err(SolveError::Failed(
                "The planner worker answered a different request.".to_string(),
            )),
            Err(SolveError::Superseded) => return,
            Err(error) => Err(error),
        };
        done(&ctx, answer);
    });
}
