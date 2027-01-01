//! What one color match is asked for, the worker that runs it and where its answer lands.
//!
//! One worker serves both kinds of match, so a newer request of either kind replaces the older
//! one. Every request is answered: with the solves, or with nothing when the fit was cancelled
//! or panicked. A match never runs on the window thread.

use std::sync::{Arc, PoisonError, atomic::AtomicBool};

use pleochroma_editor::lch_color::{self, LchSolve};
use slint::ComponentHandle as _;

use super::{
    LastSolve, SharedAxes, StoneSize, UNMATCHED_TEXT, accept_solves, lock_axes, push_axes,
    push_solve, push_unmatched,
};
use crate::{
    BodyColorEditorModel, MainWindow,
    gui::{
        background::Asked,
        latest_worker::{LatestWorker, Turn},
        thread_start::refusal_sentence,
    },
};

/// What one match is asked for.
#[derive(Debug)]
pub(super) enum Match {
    /// Every color row of the stone.
    Rows {
        /// The typed `[L*, C*, h]` of each row.
        lch: Vec<[f64; 3]>,
        /// The earlier solve of each row: an unchanged row is not solved again.
        previous: Vec<Option<LchSolve>>,
        /// The reference path (mm) every row is solved for.
        path_mm: f64,
    },
    /// The one color of a target without rows.
    Single { lch: [f64; 3], stone: StoneSize },
}

/// What a match came to.
#[derive(Debug, PartialEq)]
pub(super) enum Matched {
    /// The solves of the rows `input`.
    Rows {
        input: Vec<[f64; 3]>,
        solves: Vec<LchSolve>,
    },
    /// The solve of the one color, and the stone it was asked for.
    Single(LchSolve, StoneSize),
}

/// One match with the question it answers.
#[derive(Debug)]
pub(super) struct Request {
    /// Dropped answers are those of a question that is not wanted any more.
    pub(super) asked: Asked,
    /// What to solve.
    pub(super) wanted: Match,
}

/// Takes the answer of a match; `None` when it came to nothing.
pub(super) type Land = Arc<dyn Fn(Asked, Option<Matched>) + Send + Sync>;

/// The match worker. `solve` runs on the thread "color-solve", which starts with the first
/// request, and `land` gets every answer, also the `None` of a solve that panicked.
pub(super) fn worker(
    solve: impl Fn(&Match, &AtomicBool) -> Option<Matched> + Send + 'static,
    land: Land,
) -> LatestWorker<Request> {
    let failed_land = Arc::clone(&land);
    LatestWorker::new(
        "color-solve",
        |request: &Request| request.asked.clone(),
        move |request: Request, turn: &Turn| {
            let matched = solve(&request.wanted, turn.flag());
            land(request.asked, matched);
        },
        move |asked: Asked, _: &str| failed_land(asked, None),
    )
}

/// The match worker of the window: it solves with [`solve`] and lands on the window thread
/// ([`land_match`]).
pub(super) fn window_worker(
    ui: &MainWindow,
    axes: &SharedAxes,
    last: &LastSolve,
) -> LatestWorker<Request> {
    let (weak, axes, last) = (ui.as_weak(), Arc::clone(axes), Arc::clone(last));
    let land: Land = Arc::new(move |asked: Asked, matched: Option<Matched>| {
        let (axes, last) = (Arc::clone(&axes), Arc::clone(&last));
        let _ = weak.upgrade_in_event_loop(move |ui| {
            land_match(&ui, &axes, &last, &asked, matched);
        });
    });
    worker(solve, land)
}

/// Whether the harness asked this match to fail.
#[cfg(feature = "ui-harness")]
fn faulted() -> bool {
    crate::harness_support::take_color_solve_fault()
}

/// Without the harness no match is made to fail.
#[cfg(not(feature = "ui-harness"))]
const fn faulted() -> bool {
    false
}

/// Solves `wanted`; `None` when `cancel` was set.
pub(super) fn solve(wanted: &Match, cancel: &AtomicBool) -> Option<Matched> {
    let matched = match wanted {
        Match::Rows {
            lch,
            previous,
            path_mm,
        } => lch_color::solve_axes(lch, previous, *path_mm, cancel).map(|solves| Matched::Rows {
            input: lch.clone(),
            solves,
        }),
        Match::Single { lch, stone } => lch_color::solve_lch(*lch, stone.path_mm, cancel)
            .map(|solve| Matched::Single(solve, *stone)),
    };
    matched.filter(|_| !faulted())
}

/// Hands `request` to the worker. A thread that cannot be started ends the matching state with a
/// sentence in the badge; the next request tries again.
pub(super) fn submit(ui: &MainWindow, worker: &LatestWorker<Request>, request: Request) {
    if let Err(refused) = worker.submit(request) {
        push_unmatched(
            &ui.global::<BodyColorEditorModel>(),
            &refusal_sentence("The color could not be matched", &refused.error),
        );
    }
}

/// Lands the answer of a match on the window thread: the rows' or the single color's figures, or
/// the sentence that nothing could be matched. An answer whose question is not wanted any more
/// changes nothing.
pub(super) fn land_match(
    ui: &MainWindow,
    axes: &SharedAxes,
    last: &LastSolve,
    asked: &Asked,
    matched: Option<Matched>,
) {
    if !asked.still_wanted() {
        return;
    }
    let model = ui.global::<BodyColorEditorModel>();
    match matched {
        Some(Matched::Rows { input, solves }) => {
            let shown = {
                let mut state = lock_axes(axes);
                accept_solves(&mut state, &input, solves).then(|| state.clone())
            };
            // Rows that are no longer the editor's leave no finished solve to apply.
            match shown {
                Some(shown) => push_axes(&model, &shown),
                None => push_unmatched(&model, UNMATCHED_TEXT),
            }
        }
        Some(Matched::Single(solve, stone)) => {
            push_solve(&model, &solve, stone);
            *last.lock().unwrap_or_else(PoisonError::into_inner) = Some(solve);
        }
        None => push_unmatched(&model, UNMATCHED_TEXT),
    }
}

#[cfg(test)]
mod tests;
