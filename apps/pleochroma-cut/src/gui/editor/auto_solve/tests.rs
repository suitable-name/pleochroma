//! Unit tests for the scheduling decisions, the design/generation stash, and the cancellable
//! solve's refusal of a raised flag. What needs a window is in [`window`] and [`landing`].

mod landing;
pub(in crate::gui::editor) mod window;

use super::{
    dispatch::{dispatch_is_obsolete, solve_cancellably, solving_banner},
    replan::{design_of_generation, stash_current_design, take_matching_design},
    runtime::{RUNTIME, stash_editor_state},
    scheduling::{
        auto_solve_off_note, clear_frame_pending, disarm_debounce, forget_design, frame_pending,
        last_solve, live_request, preview_frame_may_push_status, record_solve_duration,
        should_schedule_auto_solve,
    },
};
use crate::{SolverState, gui::editor::state::EditorState};
use pleochroma::geometry::meet_solver::SolveError;
use pleochroma_cut_core::{Design, DesignSolveError, Edit};
use std::{
    cell::RefCell,
    rc::Rc,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::Duration,
};

// --- a replaced design ---

/// New, Load and Open forget the picked facet and hold the old picture back from clicks.
#[test]
fn a_replaced_design_has_no_picked_facet() {
    use crate::gui::solid_preview::{
        facet_selection,
        preview_state::{NullSink, SolidPreviewState},
    };

    let state = SolidPreviewState::new(Arc::new(NullSink));
    facet_selection::note_drawn_numbering(1);
    facet_selection::note_drawn_held_over(false);
    facet_selection::resubmit_facet_overlay(&state, |overlay| overlay.multi_selected = vec![7]);
    facet_selection::select_clicked_facet(&state, 20, Some(2));

    forget_design(0);

    assert_eq!(facet_selection::selected_facet_id(), None);
    assert_eq!(facet_selection::drawn_numbering(), Some(1));
    assert!(facet_selection::drawn_held_over());
    // The next frame notes its own value.
    facet_selection::note_drawn_held_over(false);
    assert!(!facet_selection::drawn_held_over());
}

// --- should_schedule_auto_solve ---

#[test]
fn zero_budget_disables_auto_solve_regardless_of_measurement() {
    assert!(!should_schedule_auto_solve(None, Duration::ZERO));
    assert!(!should_schedule_auto_solve(
        Some(Duration::from_millis(1)),
        Duration::ZERO
    ));
}

#[test]
fn no_measurement_yet_is_scheduled_optimistically() {
    // A fresh design (or one just New/Loaded) has no measurement -- see this
    // function's own doc comment for why that is treated as "try it," not
    // "refuse until proven cheap."
    assert!(should_schedule_auto_solve(None, Duration::from_millis(300)));
}

#[test]
fn a_measurement_under_budget_is_scheduled() {
    assert!(should_schedule_auto_solve(
        Some(Duration::from_millis(120)),
        Duration::from_millis(300)
    ));
}

#[test]
fn a_measurement_at_or_over_budget_is_not_scheduled() {
    assert!(!should_schedule_auto_solve(
        Some(Duration::from_millis(300)),
        Duration::from_millis(300)
    ));
    assert!(!should_schedule_auto_solve(
        Some(Duration::from_secs(6)),
        Duration::from_millis(300)
    ));
}

// --- preview_frame_may_push_status ---

#[test]
fn a_preview_marks_a_stale_design_solved_only_with_auto_solve() {
    for budget in [-1, 0, 1, 300] {
        for state in [
            SolverState::Solved,
            SolverState::Solving,
            SolverState::Stale,
            SolverState::Failed,
        ] {
            let refused = budget <= 0 && state == SolverState::Stale;
            assert_eq!(
                preview_frame_may_push_status(budget, state),
                !refused,
                "{budget} {state:?}"
            );
        }
    }
}

// --- last_solve ---

#[test]
fn last_solve_reflects_record_solve_duration() {
    forget_design(0);
    assert_eq!(last_solve(), None);
    record_solve_duration(Duration::from_millis(77));
    assert_eq!(last_solve(), Some(Duration::from_millis(77)));
    forget_design(0);
    assert_eq!(last_solve(), None);
}

// --- what a dispatch takes of the open design ---

/// The debounce holds no design: what is solved is the design open when it fires. Fails when
/// the request keeps an older design, or waits for a held state.
#[test]
fn the_debounced_solve_takes_the_design_of_the_moment_it_fires() {
    let state = RefCell::new(EditorState::fresh());
    let first = live_request(&state).expect("free");
    let started = state.borrow().current_generation();
    assert_eq!(first.started_generation, started);
    assert_eq!(first.design.girdle_diameter_mm, None);
    assert!(Arc::ptr_eq(&first.generation, &state.borrow().generation));
    assert!(!first.asked_for);

    state
        .borrow_mut()
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(6.0),
        })
        .expect("the width applies");
    let second = live_request(&state).expect("free");
    assert_eq!(second.started_generation, started + 1);
    assert_eq!(second.design.girdle_diameter_mm, Some(6.0));

    let held = state.borrow_mut();
    assert!(live_request(&state).is_none());
    drop(held);
}

// --- the policy and the debounce ---

/// Switching to an ineligible policy during the debounce disarms the timer.
#[test]
fn an_ineligible_policy_disarms_the_debounce() {
    RUNTIME.with_mut(|rt| rt.of_design.debounce = Some(slint::Timer::default()));
    disarm_debounce();
    RUNTIME.with(|rt| {
        assert!(
            rt.of_design.debounce.is_none(),
            "the old debounce must not stay armed"
        );
    });
}

/// A dispatch snapshotted before a later edit is obsolete.
#[test]
fn a_dispatch_behind_the_live_generation_is_obsolete() {
    let generation = AtomicU64::new(7);
    assert!(!dispatch_is_obsolete(&generation, 7));
    generation.store(8, Ordering::Relaxed);
    assert!(dispatch_is_obsolete(&generation, 7));
}

#[test]
fn a_wholesale_load_waits_to_be_framed_until_a_claim_clears_it() {
    forget_design(0);
    assert!(
        frame_pending(),
        "the first claim of the new design frames it"
    );
    clear_frame_pending();
    assert!(!frame_pending(), "later results of the same design do not");
    forget_design(0);
    assert!(frame_pending(), "the next New/Load/Open frames again");
    clear_frame_pending();
}

// --- record_solve_duration / reset_for_new_design ---

#[test]
fn record_solve_duration_is_visible_to_the_next_schedule_decision() {
    record_solve_duration(Duration::from_millis(42));
    let last = RUNTIME.with(|rt| rt.of_design.last_solve);
    assert_eq!(last, Some(Duration::from_millis(42)));
    forget_design(0);
    let last = RUNTIME.with(|rt| rt.of_design.last_solve);
    assert_eq!(last, None);
}

// --- banner text ---

#[test]
fn solving_banner_pluralizes_the_tier_count() {
    assert!(solving_banner(1, Duration::ZERO).contains("1 tier)"));
    assert!(solving_banner(2, Duration::ZERO).contains("2 tiers)"));
}

#[test]
fn auto_solve_off_note_reports_the_measured_seconds() {
    let text = auto_solve_off_note(Duration::from_millis(5900), Duration::from_secs(3));
    assert!(text.contains("5.9 s"), "{text}");
    assert!(text.contains("3.0 s"), "{text}");
}

// --- stash_current_design / take_matching_design ---

/// A minimal, cheap-to-build fixture -- content never matters to these tests,
/// only that a `Design` value round-trips through the stash unchanged.
fn fixture_design() -> Design {
    Design::fresh(
        pleochroma_cut_core::PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        96,
        8,
        1.54,
    )
}

#[test]
fn take_matching_design_returns_none_when_nothing_stashed() {
    // `RUNTIME` is thread-local and may hold a stash from an earlier test on this thread.
    forget_design(0);
    assert!(take_matching_design(1).is_none());
}

#[test]
fn take_matching_design_returns_the_stash_for_its_own_generation() {
    let design = Arc::new(fixture_design());
    stash_current_design(5, Arc::clone(&design));
    let taken = take_matching_design(5).expect("stashed at generation 5");
    assert!(Arc::ptr_eq(&taken, &design));
}

#[test]
fn take_matching_design_only_matches_once_per_stash() {
    // A camera-drag `Reproject` frame repeats the generation of its `Replan`. A second
    // call for that generation must find nothing, or each orbit frame would rebuild the
    // tier table.
    stash_current_design(11, Arc::new(fixture_design()));
    assert!(
        take_matching_design(11).is_some(),
        "the first call must match"
    );
    assert!(
        take_matching_design(11).is_none(),
        "a second call for the same generation must not match again"
    );
}

/// Two replans of one generation, submitted before the first frame lands, stash twice.
/// The first frame to land takes the stash, so the second frame pushes no rows.
/// `apply_matching_preview_frame` reports that as `false`, and the sink must not record
/// the frame as shown.
#[test]
fn a_second_frame_of_the_same_generation_finds_the_stash_taken() {
    let later = Arc::new(fixture_design());
    stash_current_design(9, Arc::new(fixture_design()));
    stash_current_design(9, Arc::clone(&later));
    let taken = take_matching_design(9).expect("the first frame lands");
    assert!(
        Arc::ptr_eq(&taken, &later),
        "the later stash overwrote the earlier one"
    );
    assert!(
        take_matching_design(9).is_none(),
        "the second frame of the generation claims nothing, so it pushes no rows"
    );
}

/// The sink files a frame's masts with the design they were solved for, after the frame took
/// the stash: the design of a generation is known before and after the take, never for another
/// generation, and not once the editor starts a new design.
///
/// Fails when the design is forgotten at the take (the cache entry would then be filed without
/// it) or is handed out for a generation it was not stashed for.
#[test]
fn the_design_of_a_generation_is_known_before_and_after_the_frame_takes_the_stash() {
    forget_design(0);
    let snapshot = Arc::new(fixture_design());
    stash_current_design(13, Arc::clone(&snapshot));
    let stashed = design_of_generation(13).expect("stashed at generation 13");
    assert!(Arc::ptr_eq(&stashed, &snapshot), "the same allocation");
    assert!(design_of_generation(14).is_none());

    assert!(take_matching_design(13).is_some());
    let taken = design_of_generation(13).expect("known after the take");
    assert!(Arc::ptr_eq(&taken, &snapshot));
    assert!(design_of_generation(12).is_none());

    forget_design(0);
    assert!(
        design_of_generation(13).is_none(),
        "a new design starts clean"
    );
}

#[test]
fn take_matching_design_rejects_a_superseded_generation() {
    stash_current_design(5, Arc::new(fixture_design()));
    assert!(
        take_matching_design(6).is_none(),
        "a newer generation must not match an older stash -- an edit landed \
         after the frame asking for generation 6 was submitted"
    );
}

/// An edit whose solve runs in the background submits no replan, so the stash still names the
/// design before it. Its late frame must land nowhere: it would show the old rows as solved and
/// hand an armed Adopt notice the wrong design.
#[test]
fn take_matching_design_rejects_a_frame_the_live_design_has_left() {
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    stash_editor_state(&state);
    stash_current_design(5, Arc::new(fixture_design()));
    state
        .borrow()
        .generation
        .store(6, std::sync::atomic::Ordering::Relaxed);
    assert!(take_matching_design(5).is_none());
    RUNTIME.with_mut(|rt| rt.editor_state = None);
}

#[test]
fn stash_current_design_shares_the_arc_rather_than_deep_cloning() {
    // `stash_current_design` must share the caller's `Arc<Design>` rather than deep-clone
    // it. A strong count rising by one confirms that.
    let snapshot = Arc::new(fixture_design());
    assert_eq!(Arc::strong_count(&snapshot), 1);
    stash_current_design(7, Arc::clone(&snapshot));
    assert_eq!(
        Arc::strong_count(&snapshot),
        2,
        "the stash must hold a SHARED clone of the same allocation, not a deep copy"
    );
    let taken = take_matching_design(7).expect("stashed at generation 7");
    assert!(
        Arc::ptr_eq(&snapshot, &taken),
        "take_matching_design must hand back the SAME allocation stash_current_design \
         was given, never a fresh deep clone"
    );
}

// --- solve_cancellably / Cancel actually stops the worker ---

/// The flag a retired solve's worker sees raised is the one `solve_cancellably` reads, so a
/// solve asked to stop returns `Cancelled` and a free one
/// finishes. A controlled design, no fixture, no sleep and no clock: the cancel-while-running
/// proof on the largest real design (entered and cancelled from the solver's own progress
/// report) is `cancel_during_a_large_real_solve_is_observed_after_the_solve_was_entered` in
/// `solve_service`'s tests; how fast it stops is a performance probe, not a unit assertion.
#[test]
fn solve_cancellably_returns_cancelled_for_a_raised_flag_and_solves_without_it() {
    use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
    let design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let raised = AtomicBool::new(true);
    assert!(
        matches!(
            solve_cancellably(&design, &raised),
            Err(DesignSolveError::Solve(SolveError::Cancelled))
        ),
        "expected a cancelled solve"
    );
    let free = AtomicBool::new(false);
    assert!(solve_cancellably(&design, &free).is_ok());
}

#[test]
fn take_matching_design_drops_the_pending_debounce_on_a_match() {
    stash_current_design(9, Arc::new(fixture_design()));
    RUNTIME.with_mut(|rt| rt.of_design.debounce = Some(slint::Timer::default()));
    assert!(take_matching_design(9).is_some());
    RUNTIME.with(|rt| {
        assert!(
            rt.of_design.debounce.is_none(),
            "a matching frame must cancel whatever debounced auto-solve was pending"
        );
    });
}
