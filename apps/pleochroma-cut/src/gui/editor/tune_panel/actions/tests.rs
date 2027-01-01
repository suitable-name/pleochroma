//! Tests for the Tune actions.

use super::{
    Found, Picked, accept, commit_answer, find_in, hover_of, position_in, revert_with_acceptance,
    saved_angle_in,
};
use crate::{
    TypedDrafts,
    gui::{
        editor::{
            callbacks::test_window::TestWindow,
            state::{EditorState, flat_tier_identity},
            trials::{
                saved_note,
                test_support::{brilliant, while_in_use},
            },
            tune_panel::{Deps, HUB, Hub, mini_sweep},
        },
        window_local,
    },
};
use pleochroma_cut_core::{Edit, History, TierId};
use pleochroma_editor::{
    EditorSession,
    session::InlineAngle,
    sweep::{RowMetrics, SweepRow, nudged_angle},
    tune_view::{ACCEPT_NOT_RECORDED, EDITOR_BUSY, TIER_GONE, Visibility, angle_field, basis_is_current},
};
use slint::{ComponentHandle, SharedString};
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, atomic::Ordering},
};

/// An editor state of the standard round brilliant.
fn brilliant_state() -> EditorState {
    EditorState::fresh_from_session(EditorSession::with_history(brilliant(), History::new()))
}

#[test]
fn a_click_checks_the_chart_against_the_design_of_that_moment() {
    let design = brilliant();
    let shown = mini_sweep::basis_now(&design, 3, 5);
    let same = mini_sweep::basis_now(&design, 3, 5);
    assert!(basis_is_current(Some(&shown), &same));

    let mut changed = design;
    changed.tiers[2].angle_deg += 0.5;
    let now = mini_sweep::basis_now(&changed, 3, 5);
    assert!(!basis_is_current(Some(&shown), &now));
}

/// Types `text` as the angle of tier 5.
fn set_angle(state: &mut EditorState, text: &str) {
    let applied = state.set_tier_angle_from_text(5, text);
    assert!(
        matches!(applied, Ok(InlineAngle::Applied(_))),
        "{text}: {applied:?}"
    );
}

/// Tier 5's stored angle is `wanted`.
fn assert_angle(state: &EditorState, wanted: f64) {
    let angle = state.design.tiers[5].angle_deg;
    assert!((angle - wanted).abs() < 1e-9, "{angle}, expected {wanted}");
}

#[test]
fn a_waiting_nudge_and_a_tune_nudge_add_up() {
    let mut state = brilliant_state();
    set_angle(&mut state, "41.1");
    let wanted = nudged_angle(state.design.tiers[5].angle_deg, 0.1).expect("in range");
    assert_eq!(angle_field(wanted), "41.2");
    set_angle(&mut state, &angle_field(wanted));
    assert_angle(&state, -41.2);
    assert!(state.undo().expect("undoes").is_some());
    assert_angle(&state, -41.1);
    assert!(state.undo().expect("undoes").is_some());
    assert_angle(&state, -41.0);
}

#[test]
fn a_nudge_starts_from_the_angle_typed_before_it() {
    let mut state = brilliant_state();
    set_angle(&mut state, "43.1");
    let delta = f64::from(0.1_f32);
    let wanted = nudged_angle(state.design.tiers[5].angle_deg, delta).expect("in range");
    set_angle(&mut state, &angle_field(wanted));
    assert_angle(&state, -43.2);
    assert!(state.undo().expect("undoes").is_some());
    assert_angle(&state, -43.1);
    assert!(state.undo().expect("undoes").is_some());
    assert_angle(&state, -41.0);
    assert!(state.undo().expect("nothing is left").is_none());
}

#[test]
fn the_tune_box_reads_the_design_and_never_calls_a_held_editor_gone() {
    let shown = || SharedString::from("40.90");
    let state = RefCell::new(brilliant_state());
    let row = state.borrow().tier_form_identity(5);
    let read = |identity: &str| saved_angle_in(&state, identity, shown());
    assert_eq!(read(&row), Some("41.00".into()));
    set_angle(&mut state.borrow_mut(), "41.2367");
    assert_eq!(read(&row), Some("41.2367".into()));

    let held = state.borrow_mut();
    assert_eq!(read(&row), Some(shown()));
    drop(held);

    let epoch = state.borrow().design_epoch.load(Ordering::Relaxed);
    let id = state.borrow().design.tier_id_at(5).expect("an id");
    assert_eq!(read(&flat_tier_identity(epoch + 1, id)), None, "another design");

    state
        .borrow_mut()
        .apply(Edit::RemoveTier { index: 5 })
        .expect("the tier is removed");
    assert_eq!(read(&row), None, "removed");

    let state = RefCell::new(brilliant_state());
    let row = state.borrow().tier_form_identity(5);
    set_angle(&mut state.borrow_mut(), "=[Lower Girdle] + 1");
    assert_eq!(saved_angle_in(&state, &row, shown()), None, "driven");
}

#[test]
fn the_commit_answers_with_a_sentence_only_when_it_was_refused() {
    let mut state = brilliant_state();
    let answer = |state: &mut EditorState, row: usize, text: &str| {
        commit_answer(state.set_tier_angle_from_text(row, text))
    };
    assert_eq!(answer(&mut state, 5, "43.1"), "", "applied");
    assert_eq!(answer(&mut state, 5, "43.1"), "", "no change");
    assert_eq!(answer(&mut state, 5, "=[Lower Girdle] + 1"), "", "a relation");
    assert_eq!(
        answer(&mut state, 99, "41"),
        "This tier cannot be tuned any more: it was removed, or its angle follows a relation now."
    );

    let mut state = brilliant_state();
    let refused = brilliant_state()
        .set_tier_angle_from_text(5, "999")
        .expect_err("999 is refused");
    assert_eq!(answer(&mut state, 5, "999"), refused);
}

#[test]
fn an_action_finds_its_tier_where_it_is_now() {
    let design = brilliant();
    let id = design.tier_id_at(5).expect("an id");
    assert_eq!(position_in(&design, 3, 3, id), Some(5));

    let mut inserted = design.clone();
    let tier = inserted.tiers[1].clone();
    inserted
        .apply_edit(Edit::AddTier { index: 0, tier })
        .expect("the tier is added");
    assert_eq!(position_in(&inserted, 3, 3, id), Some(6));

    let mut moved = design.clone();
    moved
        .apply_edit(Edit::MoveTier { from: 5, to: 1 })
        .expect("the tier moves");
    assert_eq!(position_in(&moved, 3, 3, id), Some(1));

    assert_eq!(position_in(&design, 4, 3, id), None, "another design");

    let mut removed = design.clone();
    removed
        .apply_edit(Edit::RemoveTier { index: 5 })
        .expect("the tier is removed");
    assert_eq!(position_in(&removed, 3, 3, id), None);

    let mut session = EditorSession::with_history(design.clone(), History::new());
    let applied = session.set_tier_angle_from_text(5, "=[Lower Girdle] + 1");
    assert!(
        matches!(applied, Ok(InlineAngle::Applied(_))),
        "{applied:?}"
    );
    assert_eq!(position_in(&session.design, 3, 3, id), None, "driven");

    for tier in [4, 0] {
        let id = design.tier_id_at(tier).expect("an id");
        assert_eq!(position_in(&design, 3, 3, id), None, "tier {tier}");
    }
}

#[test]
fn a_named_tier_is_found_busy_or_gone_and_each_says_so() {
    let design = brilliant();
    let id = design.tier_id_at(5).expect("an id");
    let state = RefCell::new(EditorState::fresh_from_session(
        EditorSession::with_history(design, History::new()),
    ));
    let epoch = state.borrow().design_epoch.load(Ordering::Relaxed);

    let found = find_in(&state, epoch, None);
    assert!(matches!(found, Found::Nothing));
    assert_eq!(found.why_not(), None);

    let found = find_in(&state, epoch, Some(id));
    assert!(matches!(found, Found::At(Picked { at: 5, .. })));
    assert_eq!(found.why_not(), None);

    let held = state.borrow_mut();
    let found = find_in(&state, epoch, Some(id));
    drop(held);
    assert!(matches!(found, Found::Busy));
    assert_eq!(found.why_not(), Some(EDITOR_BUSY));

    let found = find_in(&state, epoch + 1, Some(id));
    assert!(matches!(found, Found::Gone));
    assert_eq!(found.why_not(), Some(TIER_GONE));

    state
        .borrow_mut()
        .apply(Edit::RemoveTier { index: 5 })
        .expect("the tier is removed");
    let found = find_in(&state, epoch, Some(id));
    assert!(matches!(found, Found::Gone));
    assert_eq!(found.why_not(), Some(TIER_GONE));
}

/// Runs `revert_with_acceptance` over `accepted`; the edit reports whether the tier was still
/// accepted while it ran (`seen`) and whether it is applied.
fn revert(accepted: &RefCell<BTreeSet<TierId>>, id: TierId, applied: bool) -> (bool, bool) {
    let mut seen = true;
    let result = revert_with_acceptance(
        &|visit: &mut dyn FnMut(&mut BTreeSet<TierId>)| visit(&mut accepted.borrow_mut()),
        Some(id),
        || {
            seen = accepted.borrow().contains(&id);
            applied
        },
    );
    (result, seen)
}

/// Revert This Tier clears the tier's acceptance BEFORE the edit runs
/// (so the redraw the edit causes shows the reverted angle and the cleared tick together) and
/// a refused edit gives it back; an applied edit leaves it cleared, and a tier that was not
/// accepted stays so. Clearing after the edit would come too late.
#[test]
fn a_revert_clears_the_acceptance_before_the_edit_and_a_refusal_gives_it_back() {
    let id = TierId(7);
    let accepted = RefCell::new(BTreeSet::from([id, TierId(8)]));
    assert_eq!(
        revert(&accepted, id, true),
        (true, false),
        "cleared before the edit"
    );
    assert_eq!(
        *accepted.borrow(),
        BTreeSet::from([TierId(8)]),
        "and it stays cleared"
    );

    let accepted = RefCell::new(BTreeSet::from([id, TierId(8)]));
    assert_eq!(
        revert(&accepted, id, false),
        (false, false),
        "cleared before the edit"
    );
    assert_eq!(
        *accepted.borrow(),
        BTreeSet::from([id, TierId(8)]),
        "a refused edit gives the acceptance back"
    );

    let accepted = RefCell::new(BTreeSet::from([TierId(8)]));
    assert_eq!(revert(&accepted, id, false), (false, false));
    assert_eq!(
        *accepted.borrow(),
        BTreeSet::from([TierId(8)]),
        "nothing invented"
    );
}

/// A refused Accept changes nothing: with the trials in use the typed angle stays typed, the
/// design and its Undo steps are as before, and the sentence is shown. With the trials free the
/// same Accept makes one edit and one trial. Fails when the typed angle is entered first.
#[test]
fn an_accept_without_a_trial_leaves_the_typed_angle_alone() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let w = TestWindow::on(brilliant());
        let id = w.state.borrow().design.tier_id_at(5).expect("the pavilion main has an ID");
        let deps = Rc::new(Deps {
            state: Rc::clone(&w.state),
            render_ctx: Arc::clone(&w.render_ctx),
            preview_state: Arc::clone(&w.preview_state),
            solid_last_solved: Arc::clone(&w.solid_last_solved),
        });
        HUB.set(Hub {
            ui: Some(w.ui.as_weak()),
            deps: Some(Rc::clone(&deps)),
            epoch: w.state.borrow().design_epoch.load(Ordering::Relaxed),
            picked: Some(id),
            ..Hub::default()
        });
        // The typed text is entered by the settle step, as a typed draft is.
        let state = Rc::clone(&w.state);
        w.ui.global::<TypedDrafts>().on_settle(move || {
            let set = state.borrow_mut().set_tier_angle_from_text(5, "40.25");
            assert!(matches!(set, Ok(InlineAngle::Applied(_))));
            0
        });
        let now = || {
            let state = w.state.borrow();
            (state.design.tiers[5].angle_deg, state.history().len_undo())
        };

        let before = now();
        while_in_use(|| assert!(!accept(&w.ui, &deps)));
        assert_eq!(now(), before);
        assert_eq!(
            w.message(),
            (ACCEPT_NOT_RECORDED.to_owned(), "warning".to_owned())
        );
        assert!(HUB.with(|hub| hub.accepted.is_empty()));
        assert!(saved_note(&w.ui, "1").is_none(), "no trial is kept");

        assert!(accept(&w.ui, &deps));
        assert_eq!(now(), (-40.25, before.1 + 1));
        assert!(HUB.with(|hub| hub.accepted == BTreeSet::from([id])));
        assert!(saved_note(&w.ui, "1").is_some(), "one trial is kept");
        assert!(saved_note(&w.ui, "2").is_none());
        window_local::release_all();
    });
}

/// One sample of a sweep; `brilliance_pct` `None` is an angle that gives no stone.
fn sample(angle_deg: f64, brilliance_pct: Option<f32>) -> SweepRow {
    SweepRow {
        angle_deg,
        is_current: brilliance_pct.is_none(),
        metrics: brilliance_pct.map(|brilliance_pct| RowMetrics {
            brilliance_pct,
            windowing_pct: 8.0,
            extinction_pct: 5.0,
            fire_index: 1.0,
            scintillation_pct: 20.0,
            yield_pct: Some(30.0),
            warning_count: 0,
            has_girdle: true,
            active_energy: None,
            budget: None,
            appearance: None,
            ladder: None,
            fire_unpaired_pct: None,
            fire_spread_deg: None,
            rock_difference: None,
            aset: None,
            tilt: None,
        }),
        notes: Vec::new(),
    }
}

/// A pointer over a missing sample picks no row and reads the best
/// angle, never a neighbor's figures; over an angle that gives no stone it reads that, with no
/// figures. Fails if the gap takes the nearest row.
#[test]
fn a_hover_over_a_missing_sample_reads_no_neighbors_figures() {
    // 41.0 degrees is missing, the middle of the plot.
    let gap = [
        sample(-40.0, Some(70.0)),
        sample(-40.5, Some(76.0)),
        sample(-41.5, Some(78.0)),
        sample(-42.0, Some(71.0)),
    ];
    let visible = Visibility::default();
    let (row, text) = hover_of(&gap, 0, 0.5, visible);
    assert_eq!(row, None);
    assert!(text.starts_with("Best (Brilliance): 41.50\u{b0}"), "{text}");

    let (row, text) = hover_of(&gap, 0, 0.26, visible);
    assert_eq!(row, Some(1), "control: a sample under the pointer");
    assert!(text.starts_with("40.50\u{b0}"), "{text}");

    let mut invalid = gap.to_vec();
    invalid.insert(2, sample(-41.0, None));
    let (row, text) = hover_of(&invalid, 0, 0.5, visible);
    assert_eq!(row, Some(2));
    assert_eq!(text, "41.00\u{b0} (current): not valid");

    let (row, text) = hover_of(&invalid, 0, -1.0, visible);
    assert_eq!(row, None, "the pointer left");
    assert!(text.starts_with("Best (Brilliance)"), "{text}");
}
