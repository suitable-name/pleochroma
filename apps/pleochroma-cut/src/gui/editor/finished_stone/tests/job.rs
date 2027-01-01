//! Tests for the finished stone's job: the shared copy of the design, the masts read where they
//! are used and the solve that stops once nobody wants it.

use super::*;
use crate::gui::{editor::state::EditorState, window_local::release_all};
use std::sync::atomic::AtomicBool;

#[test]
fn many_requests_for_one_design_share_one_copy() {
    release_all();
    let mut state = EditorState::fresh();
    state.design = round_brilliant();
    let first = shared_design(&state);
    let again = shared_design(&state);
    assert!(Arc::ptr_eq(&first, &again));
    assert_eq!(*first, state.design);

    state.design.tiers[0].angle_deg += 1.0;
    state.generation.fetch_add(1, Ordering::Relaxed);
    let edited = shared_design(&state);
    assert_eq!(*edited, state.design);

    state.replace_wholesale(EditorState::fresh());
    let replaced = shared_design(&state);
    assert_eq!(*replaced, state.design);

    // Only the epoch moves: another document at the same generation.
    state.design_epoch.fetch_add(1, Ordering::Relaxed);
    let moved = shared_design(&state);
    assert_eq!(*moved, state.design);
    for (one, other) in [
        (&first, &edited),
        (&first, &replaced),
        (&first, &moved),
        (&edited, &replaced),
        (&edited, &moved),
        (&replaced, &moved),
    ] {
        assert!(!Arc::ptr_eq(one, other));
    }

    for job in [
        FinishedStoneJob::for_design(Arc::clone(&first), 1, None),
        FinishedStoneJob::for_design(Arc::clone(&first), 1, None),
    ] {
        assert!(Arc::ptr_eq(&job.design, &first));
    }
    release_all();
}

/// Who wants the solve gone: the editor moved on (`editor`), or the caller has a newer request
/// (`caller`).
#[derive(Clone, Copy)]
struct Unwanted {
    editor: bool,
    caller: bool,
}

const NOBODY: Unwanted = Unwanted {
    editor: false,
    caller: false,
};
const EDITOR: Unwanted = Unwanted {
    editor: true,
    caller: false,
};
const CALLER: Unwanted = Unwanted {
    editor: false,
    caller: true,
};
const BOTH: Unwanted = Unwanted {
    editor: true,
    caller: true,
};

/// Resolves a job of generation 7 whose solve is unwanted `before` it starts or `during` it,
/// and answers `answer`. Gives the job's result and what the cache holds afterwards.
fn resolve_unwanted(
    design: &Arc<Design>,
    before: Unwanted,
    during: Unwanted,
    answer: &Result<Vec<SolvedTier>, String>,
) -> (Result<StoneGeometryBuf, Withheld>, Option<u64>) {
    let live = Arc::new(AtomicU64::new(if before.editor { 8 } else { 7 }));
    let newer = AtomicBool::new(before.caller);
    let cache = empty_cache();
    let job = FinishedStoneJob::for_design(Arc::clone(design), 7, Some(Arc::clone(&cache)))
        .following(Arc::clone(&live));
    let result = job.resolve_with(&|| newer.load(Ordering::SeqCst), |_, control| {
        assert!(
            !before.editor && !before.caller,
            "an unwanted job must not solve"
        );
        assert!(!control.is_cancelled());
        if during.editor {
            live.fetch_add(1, Ordering::Relaxed);
        }
        if during.caller {
            newer.store(true, Ordering::SeqCst);
        }
        assert_eq!(control.is_cancelled(), during.editor || during.caller);
        answer.clone()
    });
    (result, stored_for(&cache))
}

#[test]
fn a_solve_stops_when_the_editor_moves_on_or_a_newer_request_comes() {
    let design = Arc::new(round_brilliant());
    let masts = design.solve().expect("every tier is pinned");
    let stopped: Result<Vec<SolvedTier>, String> = Err("cancelled".into());
    let failed: Result<Vec<SolvedTier>, String> = Err("tier C1 meets nothing".into());
    let solved: Result<Vec<SolvedTier>, String> = Ok(masts);
    let unsolvable = Withheld::Unsolvable("tier C1 meets nothing".to_string());

    let cases = [
        (NOBODY, EDITOR, &stopped, Withheld::Stale, None),
        (NOBODY, CALLER, &stopped, Withheld::Displaced, None),
        (NOBODY, BOTH, &stopped, Withheld::Stale, None),
        (NOBODY, NOBODY, &failed, unsolvable, None),
        (NOBODY, EDITOR, &solved, Withheld::Stale, Some(7)),
        (EDITOR, NOBODY, &solved, Withheld::Stale, None),
        (CALLER, NOBODY, &solved, Withheld::Displaced, None),
    ];
    for (number, (before, during, answer, withheld, held)) in (1..).zip(cases) {
        let (result, stored) = resolve_unwanted(&design, before, during, answer);
        assert_eq!(result, Err(withheld), "case {number}");
        assert_eq!(stored, held, "case {number}");
    }
}

#[test]
fn the_remembered_solve_names_the_shared_design() {
    let shared = Arc::new(round_brilliant());
    let solved = shared.solve().expect("every tier is pinned");
    let whole = cut_slider::cut_geometry(&shared, Some(&solved), None);
    let cache = empty_cache();
    let job = FinishedStoneJob::for_design(Arc::clone(&shared), 1, Some(Arc::clone(&cache)));
    assert_eq!(job.resolve(&|| false), Ok(whole));
    assert!(
        cache
            .lock()
            .unwrap()
            .as_ref()
            .and_then(|held| held.design.as_ref())
            .is_some_and(|kept| Arc::ptr_eq(kept, &shared))
    );
}

#[test]
fn a_stone_is_ready_at_once_only_from_current_depths() {
    let design = Arc::new(round_brilliant());
    let solved = design.solve().expect("every tier is pinned");
    let whole = cut_slider::cut_geometry(&design, Some(&solved), None);
    let cases = [
        (
            Some(cache_holding(1, solved.clone())),
            1,
            Some(Ok(Some(whole))),
        ),
        (Some(cache_holding(1, solved.clone())), 2, None),
        (Some(empty_cache()), 1, None),
        (None, 1, None),
    ];
    for (cache, generation, expected) in cases {
        let job = FinishedStoneJob::for_design(Arc::clone(&design), generation, cache);
        assert_eq!(job.stone_at_once(), expected, "generation {generation}");
    }
    assert_eq!(delivered(&design, &solved[..1]), Err(no_facets()));
}

#[test]
fn a_design_above_the_plane_limit_is_refused_with_the_solvers_sentence() {
    let mut design = round_brilliant();
    let mut tier = design.tiers[0].clone();
    tier.indices = (0..96).map(f64::from).collect();
    while !design.exceeds_plane_cap() {
        design.tiers.push(tier.clone());
    }
    let sentence = design
        .solve_with(&SolveControl::default())
        .expect_err("above the plane limit")
        .to_string();
    let job = FinishedStoneJob::for_design(Arc::new(design), 1, Some(empty_cache()));
    assert_eq!(
        job.resolve(&|| false),
        Err(Withheld::Unsolvable(sentence))
    );
}
