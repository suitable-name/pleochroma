//! Masts for a view that has to draw a design its solve does not cover.
//!
//! With Auto-solve Off an edited design is solved only by the Solve button (and whatever
//! else a person asks for by name). A view that needs masts it cannot work out while drawing then
//! gets them here, as the desktop's preview worker does: the answer is kept in
//! [`ViewSolve`] for drawing only, and the design's solve state, the tier table and the
//! status line stay as they are. With Auto-solve on, the view's request is the design's
//! solve.
//!
//! A view solve never replaces another feature's job on the solve Worker: it waits until the
//! Worker is free and then tells the views to ask again.

use std::{sync::atomic::AtomicBool, time::Duration};

use pleochroma_web_core::{
    solve::{SolveRequest, SolveResponse, design_to_toml, solve_design},
    solve_error::SolveError,
};
use slint::{Timer, TimerMode};

use super::{
    Ctx, coalesce_now,
    push::{MessageKind, show_message},
    solve::{count_failure, gave_up, is_solving, solves_on_page, state_of, with_solved},
    state::SolveState,
};

/// How often a view solve that waits for the solve Worker looks whether it is free.
const WAIT_POLL: Duration = Duration::from_millis(200);

thread_local! {
    /// Runs while another job has the solve Worker.
    static WAIT: Timer = Timer::default();
    /// Waits out the pause before a failed view solve is tried again.
    static RETRY: Timer = Timer::default();
}

/// What the views hold of their own solve.
pub struct ViewSolve {
    /// The generation a view solve is on its way for.
    asked: Option<u64>,
    /// The generation whose failed view solve waits to be tried again.
    paused: Option<u64>,
    /// The answer the views draw from, whatever generation it is of.
    pub state: SolveState,
}

impl ViewSolve {
    /// Nothing asked for and nothing held.
    pub const NONE: Self = Self {
        asked: None,
        paused: None,
        state: SolveState::NotSolved,
    };
}

/// Gets the views masts of the design as it is now. The views and the renderer are told when
/// they are there.
pub fn solve_for_view(ctx: &Ctx) {
    let (off, generation, held) = {
        let app = ctx.state.borrow();
        let generation = app.generation();
        let answered = matches!(
            app.drawn_solve(),
            SolveState::Failed { generation: failed, .. } if Some(*failed) == generation
        ) || app.drawn_solve().current_solved(generation).is_some();
        let held =
            answered || app.view_solve.asked == generation || app.view_solve.paused == generation;
        (app.auto_solve_budget_ms == 0, generation, held)
    };
    if !off {
        with_solved(ctx, |ctx, _| crate::views::request_refresh(ctx));
        return;
    }
    // A solve on its way (the Solve button, an opened design) tells the views itself. It is
    // not joined: a joined request would move on to a later edit and solve that.
    if is_solving(ctx) {
        return;
    }
    let Some(generation) = generation else {
        return;
    };
    // A solve given up on stays so until the design changes or Solve is pressed.
    if held || gave_up(ctx).is_some() {
        return;
    }
    let on_page = solves_on_page(ctx);
    if !on_page && ctx.state.borrow().view_solve.asked.is_none() && worker_busy() {
        wait_for_worker(ctx);
        return;
    }
    ctx.state.borrow_mut().view_solve.asked = Some(generation);
    if on_page {
        let ctx = ctx.clone();
        // A turn later, so that no caller's borrow is still held.
        Timer::single_shot(Duration::ZERO, move || solve_here(&ctx, generation));
    } else {
        solve_in_worker(ctx, generation);
    }
}

/// Whether the solve Worker is computing a job.
fn worker_busy() -> bool {
    crate::workers::pool().is_ok_and(|pool| pool.solve().is_busy())
}

/// Tells the views and the renderer to ask again once the solve Worker is free.
fn wait_for_worker(ctx: &Ctx) {
    WAIT.with(|timer| {
        if timer.running() {
            return;
        }
        let ctx = ctx.clone();
        timer.start(TimerMode::Repeated, WAIT_POLL, move || {
            if worker_busy() {
                return;
            }
            WAIT.with(Timer::stop);
            ask_again(&ctx);
        });
    });
}

/// Lets the views, which ask once for each generation, and the renderer ask once more.
fn ask_again(ctx: &Ctx) {
    crate::views::ask_again(ctx);
    crate::render::solve_finished(ctx);
}

fn solve_here(ctx: &Ctx, generation: u64) {
    let started = coalesce_now();
    let response = {
        let app = ctx.state.borrow();
        app.design
            .as_ref()
            .filter(|design| design.session.current_generation() == generation)
            .map(|design| solve_design(&design.session.design, &AtomicBool::new(false)))
    };
    let took = coalesce_now().saturating_sub(started);
    land(ctx, generation, response.map(Ok), took);
}

fn solve_in_worker(ctx: &Ctx, generation: u64) {
    let toml = {
        let app = ctx.state.borrow();
        app.design.as_ref().map_or_else(
            || Err("No design loaded.".to_string()),
            |design| design_to_toml(&design.session.design),
        )
    };
    let (toml, pool) = match toml.and_then(|toml| crate::workers::pool().map(|pool| (toml, pool))) {
        Ok(pair) => pair,
        Err(error) => {
            let failed = Some(Err(SolveError::Failed(error)));
            land(ctx, generation, failed, Duration::ZERO);
            return;
        }
    };
    let future = pool.solve().solve(toml, SolveRequest::Solve);
    let started = coalesce_now();
    let ctx = ctx.clone();
    crate::platform::spawn_local(async move {
        let result = future.await;
        let took = coalesce_now().saturating_sub(started);
        land(&ctx, generation, Some(result), took);
    });
}

/// Keeps the answer for the design's `generation` of now for drawing and tells the views. A
/// design the solve refuses is an answer too; a Worker that failed is tried again as the
/// design's solve is; a solve another request took over is asked for again. An answer for an
/// earlier generation leaves nothing.
fn land(
    ctx: &Ctx,
    generation: u64,
    result: Option<Result<SolveResponse, SolveError>>,
    took: Duration,
) {
    let current = {
        let mut app = ctx.state.borrow_mut();
        if app.view_solve.asked == Some(generation) {
            app.view_solve.asked = None;
        }
        app.generation() == Some(generation)
    };
    if !current {
        return;
    }
    let failed = |message| SolveState::Failed {
        generation,
        message,
    };
    let state = match result {
        Some(Ok(SolveResponse::Solved(outcome))) => state_of(generation, outcome, took),
        Some(Ok(SolveResponse::InvalidDesign { message })) => failed(format!(
            "The solve worker could not read the design: {message}"
        )),
        Some(Err(SolveError::Failed(message))) => {
            retry(ctx, generation, &message);
            return;
        }
        None
        | Some(
            Ok(SolveResponse::Cancelled) | Err(SolveError::Superseded | SolveError::Cancelled),
        ) => {
            ask_again(ctx);
            return;
        }
        Some(Ok(_)) => failed("The solve worker answered a different request.".to_string()),
    };
    ctx.state.borrow_mut().view_solve.state = state;
    crate::views::request_refresh(ctx);
    crate::render::solve_finished(ctx);
}

/// A Worker that timed out, crashed or could not start: says so and asks again after the
/// pause, or leaves the generation given up on when it has failed too often.
fn retry(ctx: &Ctx, generation: u64, message: &str) {
    show_message(ctx, MessageKind::Error, &format!("Solve failed: {message}"));
    let Some(pause) = count_failure(generation, message) else {
        // The renderer shows why.
        crate::render::solve_finished(ctx);
        return;
    };
    ctx.state.borrow_mut().view_solve.paused = Some(generation);
    let ctx = ctx.clone();
    RETRY.with(|timer| {
        timer.start(TimerMode::SingleShot, pause, move || {
            ctx.state.borrow_mut().view_solve.paused = None;
            ask_again(&ctx);
        });
    });
}
