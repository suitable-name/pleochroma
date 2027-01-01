//! Tests of the editor panel refresh without a solve.

use super::{
    FormSyncMark, LastSolve, end_is_current, finish_keeps_solve, form_reseed_request, restamp_cache,
};
use crate::gui::solid_preview::preview_state::{LastSolved, SolidLastSolved};
use pleochroma_cut_core::Edit;
use pleochroma_editor::{EditorSession, ResultBasis};
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

/// Two edits before the next solve. The second edit's dirty set alone would let the first
/// edit's row take the old mast back; the accumulated set names both, and a finish-only edit
/// (empty dirty set) keeps what was accumulated.
#[test]
fn dirty_rows_accumulate_across_edits_until_the_next_solve() {
    let mut solved = LastSolved::without_design(3, Vec::new());
    let first = BTreeSet::from([2_usize]);
    let second = BTreeSet::from([5_usize]);
    assert_eq!(solved.accumulate_dirty(&first), first);
    let both = solved.accumulate_dirty(&second);
    assert_eq!(both.iter().copied().collect::<Vec<_>>(), [2, 5]);
    let after_finish_only = solved.accumulate_dirty(&BTreeSet::new());
    assert_eq!(after_finish_only, both);
    // A newer solve is a new entry: nothing is dirty relative to it.
    let fresh = LastSolved::without_design(4, Vec::new());
    assert!(fresh.dirty_since.is_empty());
}

/// Through the stale tier list, a row the first edit changed does not get its old mast back
/// after a second edit that names another row; the accumulated set keeps it unsolved while
/// untouched rows keep their readings.
#[test]
fn a_changed_rows_old_mast_is_not_resurrected_by_a_later_edit() {
    use crate::gui::editor::state::tier_items_stale_with_last_solved;
    use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
    let design = pleochroma_cut_core::Design::concave_fixture();
    let masts: Vec<SolvedTier> = (0..design.tiers.len())
        .map(|index| SolvedTier {
            mast: 10.0 + index as f64,
            strategy: SolveStrategy::DependencyOrder,
            detail: String::new(),
        })
        .collect();
    let mut solved = LastSolved::without_design(3, masts.clone());
    let first = BTreeSet::from([1_usize]);
    let second = BTreeSet::from([2_usize]);
    solved.accumulate_dirty(&first);
    let accumulated = solved.accumulate_dirty(&second);
    let last = LastSolve::new(&design, masts).expect("one reading per tier");
    let rows = |dirty: &BTreeSet<usize>| {
        tier_items_stale_with_last_solved(&design, 1.54, Some(&last), dirty)
    };
    let newest_only = rows(&second);
    assert_ne!(
        newest_only[1].mast.as_str(),
        "-",
        "the newest set alone brings the first edit's old mast back"
    );
    let kept = rows(&accumulated);
    assert_eq!(
        kept[1].mast.as_str(),
        "-",
        "the first edit's row stays unsolved"
    );
    assert_eq!(
        kept[2].mast.as_str(),
        "-",
        "the second edit's row is unsolved"
    );
    assert_ne!(
        kept[0].mast.as_str(),
        "-",
        "an untouched row keeps its reading"
    );
}

const fn mark(generation: u64, tier_count: usize) -> FormSyncMark {
    FormSyncMark {
        generation,
        tier_count,
    }
}

#[test]
fn a_new_generation_with_a_surviving_selection_requests_a_reseed() {
    assert_eq!(
        form_reseed_request(Some(mark(4, 6)), mark(5, 6), true),
        Some(false),
        "an in-place edit re-seeds without claiming the tier count moved"
    );
}

#[test]
fn a_tier_count_change_is_reported_in_the_request() {
    assert_eq!(
        form_reseed_request(Some(mark(4, 6)), mark(5, 7), true),
        Some(true)
    );
    assert_eq!(
        form_reseed_request(Some(mark(4, 6)), mark(5, 5), true),
        Some(true)
    );
}

#[test]
fn an_unchanged_design_never_requests_a_reseed() {
    assert_eq!(
        form_reseed_request(Some(mark(4, 6)), mark(4, 6), true),
        None,
        "a refresh with no edit must not disturb a form being typed into"
    );
}

#[test]
fn a_vanished_selection_leaves_the_form_to_the_reset_pulse() {
    assert_eq!(
        form_reseed_request(Some(mark(4, 6)), mark(5, 5), false),
        None
    );
    assert_eq!(form_reseed_request(None, mark(1, 0), false), None);
}

#[test]
fn the_first_refresh_reseeds_once() {
    assert_eq!(form_reseed_request(None, mark(1, 3), true), Some(false));
}

/// The end of a run belongs to the design it was told for, until that design changes.
#[test]
fn the_end_of_a_run_belongs_to_the_design_it_was_told_for() {
    let mut session = EditorSession::fresh();
    let end = ResultBasis::of(&session);
    let current = |session: &EditorSession, running: bool, end: Option<&ResultBasis>| {
        end_is_current(running, end, &session.current_design_id())
    };
    assert!(current(&session, false, Some(&end)));
    assert!(!current(&session, true, Some(&end)));
    assert!(!current(&session, false, None));
    session
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0),
        })
        .expect("the width applies");
    assert!(!current(&session, false, Some(&end)));
    session.undo().expect("the edit undoes");
    assert!(current(&session, false, Some(&end)));
}

/// The caller of an RI range edit moves the claim and leaves the loop alone.
#[test]
fn a_kept_solve_moves_the_claim_and_leaves_the_trace_running() {
    use crate::bridge::render_thread::{PlanesOwner, RenderContext};
    use std::sync::atomic::Ordering;
    let context = |planes_owner| {
        Arc::new(Mutex::new(RenderContext {
            planes_owner,
            dirty: false,
            ..RenderContext::default()
        }))
    };
    let owner = |ctx: &Arc<Mutex<RenderContext>>| ctx.lock().expect("locks").planes_owner;

    let ctx = context(PlanesOwner::Editor { generation: 4 });
    let (wake, cancel) = {
        let held = ctx.lock().expect("locks");
        (Arc::clone(&held.wake), Arc::clone(&held.frame_cancel))
    };
    let epoch = wake.epoch();
    super::restamp_previous_render(&ctx, 5);
    assert_eq!(owner(&ctx), PlanesOwner::Editor { generation: 5 });
    assert!(!ctx.lock().expect("locks").dirty);
    assert!(!cancel.load(Ordering::Relaxed));
    assert_eq!(wake.epoch(), epoch);

    for held in [
        PlanesOwner::Editor { generation: 3 },
        PlanesOwner::Catalogue { entry_id: 1 },
    ] {
        let ctx = context(held);
        super::restamp_previous_render(&ctx, 5);
        assert_eq!(owner(&ctx), held);
    }
}

#[test]
fn a_claim_of_the_picture_moves_with_the_choice_only_one_step() {
    use crate::bridge::render_thread::{PlanesOwner, RenderContext};

    let ctx = Arc::new(Mutex::new(RenderContext {
        planes_owner: PlanesOwner::Editor { generation: 5 },
        ..RenderContext::default()
    }));
    let owner = || ctx.lock().expect("locks").planes_owner;
    super::restamp_previous_render(&ctx, 6);
    assert_eq!(owner(), PlanesOwner::Editor { generation: 6 });
    super::restamp_previous_render(&ctx, 9);
    assert_eq!(owner(), PlanesOwner::Editor { generation: 6 });
    ctx.lock().expect("locks").planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
    super::restamp_previous_render(&ctx, 10);
    assert_eq!(owner(), PlanesOwner::Catalogue { entry_id: 1 });
}

#[test]
fn a_finish_only_edit_keeps_a_solved_design_solved() {
    // Solved at generation 7, one edit (the haze) later: still solved. The decision reads
    // the cache alone, so a solved design that shows a problem ("failed" on the strip: a
    // vanished facet, say) is kept as well as a clean one.
    assert!(finish_keeps_solve(7, 12, 8, 12));
}

/// A kept solve is re-stamped one generation at a time: a finish edit then an RI-range apply
/// then another finish edit all keep it, and a gap (an edit that did not re-stamp) does not.
#[test]
fn the_cache_follows_consecutive_finish_edits_but_not_a_gap() {
    let cache: SolidLastSolved =
        Arc::new(Mutex::new(Some(LastSolved::without_design(7, Vec::new()))));
    let stamp = || {
        cache
            .lock()
            .expect("locks")
            .as_ref()
            .map(|held| held.generation)
    };
    assert!(restamp_cache(&cache, 8, 0).is_some(), "the haze edit");
    assert_eq!(stamp(), Some(8));
    assert!(restamp_cache(&cache, 9, 0).is_some(), "the RI range apply");
    assert_eq!(stamp(), Some(9));
    assert!(restamp_cache(&cache, 10, 0).is_some(), "the next haze edit");
    // Generation 11 was a geometry edit that re-stamped nothing, so 12 is two behind.
    assert!(restamp_cache(&cache, 12, 0).is_none());
    assert_eq!(stamp(), Some(10), "a refused edit leaves the cache alone");
    // A different tier count never keeps it.
    assert!(restamp_cache(&cache, 11, 1).is_none());
}

#[test]
fn a_cache_from_older_edits_or_another_tier_count_is_not_kept() {
    // Two edits since the cache was filled: an earlier one may have moved a mast.
    assert!(!finish_keeps_solve(6, 12, 8, 12));
    // The cache is not behind at all (nothing to carry) or ahead of the design.
    assert!(!finish_keeps_solve(8, 12, 8, 12));
    assert!(!finish_keeps_solve(9, 12, 8, 12));
    // The tier count moved since the masts were solved.
    assert!(!finish_keeps_solve(7, 11, 8, 12));
    // A cache stamped with the largest generation has no next one.
    assert!(!finish_keeps_solve(u64::MAX, 12, 0, 12));
}

/// A choice of the RI range moves the claim of a solve and writes no solve status, whatever it
/// reads; a choice the refresh was not told of leaves the kept masts two behind.
#[test]
fn every_change_of_the_range_ends_in_one_refresh() {
    use super::{refresh_after_range_change, sync_tier_form_with_design};
    use crate::{
        EditorModel, SolverState, UndoRedoLabels,
        gui::editor::{
            auto_solve::{self, tests::window::wired},
            callbacks::test_window::round_brilliant,
        },
    };
    use pleochroma::geometry::meet_solver::{SolveStrategy, SolvedTier};
    use pleochroma_cut_core::{Edit, native::RiRangeChoice};
    use slint::ComponentHandle as _;

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let mut design = round_brilliant();
        design.tiers.truncate(1);
        // One identity per tier, or the session refuses every edit.
        design.tier_ids.truncate(1);
        let w = wired(design);
        let masts = vec![SolvedTier {
            mast: 1.0,
            strategy: SolveStrategy::DependencyOrder,
            detail: String::new(),
        }];
        let cached = || {
            auto_solve::solid_last_solved()
                .expect("the wiring holds the cache")
                .lock()
                .expect("locks")
                .as_ref()
                .map(|held| held.generation)
        };
        let choose = |choice| {
            w.state
                .borrow_mut()
                .session
                .apply(Edit::SetRiRangeChoice { choice })
                .expect("the choice applies");
        };
        *w.solid_last_solved.lock().expect("locks") = Some(LastSolved::without_design(
            w.state.borrow().current_generation(),
            masts,
        ));
        sync_tier_form_with_design(&w.ui, &w.state.borrow());
        let editor = w.ui.global::<EditorModel>();
        let check = |before: u64, expected: SolverState| {
            let state = w.state.borrow();
            let now = state.current_generation();
            assert_eq!(editor.get_solve_state(), expected);
            assert_eq!(editor.get_status_text(), "kept");
            assert_eq!(editor.get_tier_form_revision(), now.to_string().as_str());
            assert!(editor.get_is_dirty());
            assert!(editor.get_can_undo());
            assert_eq!(
                w.ui.global::<UndoRedoLabels>().get_undo_label(),
                state.undo_hint().as_str()
            );
            assert_eq!(auto_solve::generation_now(before), now);
        };
        let rounds = [
            (SolverState::Solving, RiRangeChoice::Estimate),
            (SolverState::Solved, RiRangeChoice::Off),
            (SolverState::Stale, RiRangeChoice::Estimate),
        ];
        for (solver, choice) in rounds {
            editor.set_solve_state(solver);
            editor.set_status_text("kept".into());
            let before = w.state.borrow().current_generation();
            choose(choice);
            refresh_after_range_change(&w.ui, &w.render_ctx, &w.state.borrow(), before);
            check(before, solver);
            assert_eq!(cached(), Some(w.state.borrow().current_generation()));
        }
        let old = cached();
        choose(RiRangeChoice::Off);
        let before = w.state.borrow().current_generation();
        choose(RiRangeChoice::Estimate);
        refresh_after_range_change(&w.ui, &w.render_ctx, &w.state.borrow(), before);
        check(before, SolverState::Stale);
        assert_eq!(cached(), old, "two behind stays");
    });
}

/// A change of the look over kept masts, with the findings of the generation before kept
/// (`known`) or not.
fn frost_over_kept_masts(known: bool) {
    use crate::{
        EditorModel, EditorTierItem, SolverState,
        gui::editor::{
            auto_solve::{self, tests::window::wired},
            callbacks::test_window::round_brilliant,
            state::checks_run_here,
        },
    };
    use slint::{ComponentHandle as _, Model as _, ModelRc, VecModel};

    crate::gui::window_local::release_all();
    let w = wired(round_brilliant());
    let generation = w.state.borrow().current_generation();
    let design = w.state.borrow().design.clone();
    let masts = design.solve().expect("it solves");
    *w.solid_last_solved.lock().expect("locks") = Some(LastSolved::for_design(
        generation,
        masts.clone(),
        Arc::new(design),
    ));
    if known {
        super::super::kept_findings::remember(generation, &[]);
    }
    let model = w.ui.global::<EditorModel>();
    model.set_solve_state(SolverState::Solved);
    model.set_status_text("Closed solid".into());
    model.set_tiers(ModelRc::new(VecModel::from(vec![EditorTierItem::default()])));
    let mut effects = w.state.borrow().design.render_effects;
    effects.girdle_frosted = true;
    w.state
        .borrow_mut()
        .apply(Edit::SetRenderEffects { effects })
        .expect("the effects apply");

    let checks = checks_run_here();
    super::refresh_editor_panel_finish_only(&w.ui, &w.render_ctx, &mut w.state.borrow_mut());
    assert_eq!(checks_run_here(), checks, "no pass on this thread");
    let now = w.state.borrow().current_generation();
    if known {
        assert_eq!(model.get_solve_state(), SolverState::Solved);
        assert_eq!(model.get_status_text(), "Closed solid");
        assert!(!auto_solve::solves_the_masts_of(now), "nothing runs");
    } else {
        assert_eq!(model.get_solve_state(), SolverState::Solving);
        assert!(auto_solve::solves_the_masts_of(now));
        assert_eq!(auto_solve::last_known_masts(), Some(masts));
        assert_eq!(model.get_tiers().row_count(), 1, "the rows were not pushed");
        auto_solve::retire_solve(&w.ui);
    }
    crate::gui::window_local::release_all();
}

#[test]
fn a_change_of_the_look_without_findings_goes_to_the_worker() {
    use super::{LookRefresh, look_refresh};

    assert_eq!(look_refresh(false, false), LookRefresh::Stale);
    assert_eq!(look_refresh(false, true), LookRefresh::Stale);
    assert_eq!(look_refresh(true, false), LookRefresh::OnTheWorker);
    assert_eq!(look_refresh(true, true), LookRefresh::Here);
    pleochroma_cut_ui_units::on_ui_thread(|| {
        frost_over_kept_masts(true);
        frost_over_kept_masts(false);
    });
}

#[test]
fn the_texts_of_every_row_follow_the_identities() {
    use super::{annotation_texts, sync_tier_form_with_design};
    use crate::{EditorModel, MainWindow, gui::editor::state::EditorState};
    use pleochroma_cut_core::Edit;
    use slint::{ComponentHandle as _, Model as _, ModelRc, SharedString, VecModel};

    pleochroma_cut_ui_units::on_ui_thread(|| {
        let mut state = EditorState::fresh();
        state.design = pleochroma_cut_core::Design::concave_fixture();
        state
            .apply(Edit::SetTierNote {
                index: 0,
                note: Some("n".into()),
            })
            .expect("the note applies");
        state
            .apply(Edit::SetCheaterOffset {
                index: 1,
                offset_deg: Some(-0.25),
            })
            .expect("the offset applies");
        let rows = state.design.tiers.len() + state.design.concave_tiers.len();
        let mut notes = vec![SharedString::new(); rows];
        notes[0] = "n".into();
        let mut offsets = vec![SharedString::new(); rows];
        offsets[1] = "-0.25".into();
        assert_eq!(annotation_texts(&state), (notes.clone(), offsets.clone()));

        let ui = MainWindow::new().expect("the window is built");
        sync_tier_form_with_design(&ui, &state);
        let model = ui.global::<EditorModel>();
        let held_notes: Vec<SharedString> = model.get_tier_note_texts().iter().collect();
        let held_offsets: Vec<SharedString> = model.get_tier_cheater_texts().iter().collect();
        assert_eq!((held_notes, held_offsets), (notes, offsets));
        assert_eq!(
            model.get_tier_form_revision(),
            state.current_generation().to_string().as_str()
        );

        model.set_tier_note_texts(ModelRc::new(VecModel::from(Vec::<SharedString>::new())));
        sync_tier_form_with_design(&ui, &state);
        assert_eq!(model.get_tier_note_texts().row_count(), 0);
        crate::gui::window_local::release_all();
    });
}
