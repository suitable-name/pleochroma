//! Tests of the write-time solve group: its window-free parts, and a refused worker.

use super::{
    NEXT_SOLVE_KEY, PENDING_SOLVES, PendingSolve, SOLVE_LANE, SOLVE_OWNER, SolveContinuation,
    SolveFailure, LOCAL_SOLVE_CACHE, WINDOW_CLOSED_MESSAGE, closing_notices, full_solve_kind,
    local_cache_matching, submit_full_solve,
};
use crate::{MainWindow, harness_support::refuse_next_thread};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use pleochroma_rules::module_doc;
use pleochroma_cut_ui_units::on_ui_thread;
use slint::ComponentHandle as _;
use std::{
    cell::Cell,
    collections::{HashMap, VecDeque},
    rc::Rc,
    sync::Arc,
};

/// A waiting solve whose continuation only counts how often it is called.
fn waiting(design: &Arc<Design>, calls: &Rc<Cell<u32>>) -> PendingSolve {
    let calls = Rc::clone(calls);
    let on_done: SolveContinuation = Box::new(move |_ui, result| {
        assert!(matches!(result, Err(SolveFailure::WindowClosed)));
        calls.set(calls.get() + 1);
    });
    PendingSolve {
        design: Arc::clone(design),
        on_done,
        make_kind: full_solve_kind,
    }
}

/// Releasing the window hands every waiting save or export its own
/// sentence instead of dropping it silently, and in key order so the order never varies. Dropping
/// the whole pending map would leave a waiting caller without an answer.
#[test]
fn closing_the_window_tells_every_waiting_continuation_why_in_key_order() {
    let design = Arc::new(Design::fresh(
        PreformSpec::block(2.0, 1.0, 2.0),
        96,
        8,
        1.54,
    ));
    let calls = Rc::new(Cell::new(0));
    let mut pending = HashMap::new();
    for key in [7_u64, 2, 5] {
        pending.insert(key, waiting(&design, &calls));
    }
    let notices = closing_notices(pending);
    let keys: Vec<u64> = notices.iter().map(|(key, _, _)| *key).collect();
    assert_eq!(keys, [2, 5, 7], "oldest key first");
    for (_, _, outcome) in &notices {
        assert!(
            matches!(outcome, Err(SolveFailure::WindowClosed)),
            "each waiting caller is told the window closed, not that its design failed"
        );
        assert_eq!(
            outcome.as_ref().err().map(ToString::to_string).as_deref(),
            Some(WINDOW_CLOSED_MESSAGE)
        );
    }
    assert_eq!(calls.get(), 0, "building the notices calls nobody");
}

/// The write path's own solve is reused for exactly its generation and its design.
#[test]
fn a_write_paths_solve_is_reused_only_for_its_generation_and_design() {
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let solved = design.solve().expect("standard round brilliant solves");
    LOCAL_SOLVE_CACHE.set(Some((7, Arc::new(design.clone()), solved)));

    let found = local_cache_matching(&design, 7);
    assert_eq!(found.map(|masts| masts.len()), Some(8));
    assert!(local_cache_matching(&design, 8).is_none(), "another generation");
    let mut edited = design.clone();
    edited.tiers[1].angle_deg += 1.0;
    assert!(local_cache_matching(&edited, 7).is_none(), "another design");
    let mut shorter = design.clone();
    shorter.tiers.pop();
    assert!(local_cache_matching(&shorter, 7).is_none(), "another tier count");
    LOCAL_SOLVE_CACHE.set(None);
    assert!(local_cache_matching(&design, 7).is_none(), "nothing held");
    crate::gui::window_local::release_all();
}

/// The module doc names each entry point of the module, and no other function of that kind
/// exists.
#[test]
fn the_module_doc_of_solve_names_its_three_entry_points() {
    let source = include_str!("../solve.rs");
    let doc = module_doc(source).expect("a module doc");
    let mut entries: Vec<&str> = source
        .lines()
        .filter_map(|line| line.strip_prefix("pub(in crate::gui::editor) fn "))
        .filter_map(|rest| rest.split(['(', '<']).next())
        .filter(|name| name.ends_with("_then") || name.ends_with("_at"))
        .collect();
    entries.sort_unstable();
    assert_eq!(
        entries,
        ["resolve_solve_at", "resolve_solved_then", "solve_proposal_then"]
    );
    for name in entries {
        assert!(doc.contains(name), "{name}: {doc}");
    }
}

#[test]
fn a_refused_write_solve_frees_the_lane_for_the_next_one() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        let design = Arc::new(Design::fresh(
            PreformSpec::block(2.0, 1.0, 2.0),
            96,
            8,
            1.54,
        ));
        let first = NEXT_SOLVE_KEY.with(Cell::get);
        let fault = refuse_next_thread("editor-solve");
        submit_full_solve(&ui, Arc::clone(&design), |_ui, _result| {});
        submit_full_solve(&ui, design, |_ui, _result| {});
        assert!(fault.reached());
        SOLVE_LANE.with(|lane| {
            assert_eq!(lane.running, Some(first + 1));
            assert_eq!(lane.queued, VecDeque::new());
        });
    });
}

#[test]
fn a_waiting_save_is_told_that_its_window_closed() {
    use crate::gui::window_local::{held, release_all};

    on_ui_thread(|| {
        release_all();
        let ui = MainWindow::new().expect("a window");
        let design = Arc::new(Design::fresh(
            PreformSpec::block(2.0, 1.0, 2.0),
            96,
            8,
            1.54,
        ));

        for (owner, expected_calls) in [
            (Some(ui.as_weak()), 2),
            (Some(slint::Weak::default()), 0),
            (None, 0),
        ] {
            let calls = Rc::new(Cell::new(0));
            PENDING_SOLVES.with_mut(|pending| {
                pending.insert(5, waiting(&design, &calls));
                pending.insert(2, waiting(&design, &calls));
            });
            SOLVE_OWNER.set(owner);

            super::release_window_state();
            assert_eq!(calls.get(), expected_calls);
            assert!(PENDING_SOLVES.peek(HashMap::is_empty));

            super::release_window_state();
            assert_eq!(calls.get(), expected_calls);
            release_all();
            assert!(
                held().iter().all(|name| !name.contains("::native_io::solve "))
            );
        }
    });
}
