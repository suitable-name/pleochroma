//! The Trials hub driven through its own entry points: what a hidden view costs,
//! what "Record Every Change" records across an Undo and the wording of Re-score.

mod looks;
mod notes;
mod runs;

use super::{
    Choice, HUB, Hub, Snap, TrialOrigin,
    actions::{cancel_pattern, cancel_rescore, design_now, pick_then_show},
    pattern_measure,
    present::preview_texts,
    record, rescore, status_of_pick,
    test_support::{brilliant, score},
    with_hub,
};
use crate::gui::{
    editor::{
        material_lookup::design_stone_material, state::EditorState, stone_preview::PreviewStatus,
    },
    long_jobs::JobTicket,
};
use pleochroma::{
    color::metrics::{
        FinishedStone, PatternFigures, canonical_environment, evaluate_gem_optical_metrics_finished,
    },
    geometry::StoneGeometry,
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{ConstraintTier, Edit, TierFrosting};
use pleochroma_editor::{
    solve_policy::design_to_gpu_planes_from_solved,
    stone_preview::{PreviewOwner, PreviewSlot},
    sweep::RowMetrics,
    trials::{MeasuredPattern, PATTERN_CAPTION, TrialsView, revisions_of},
};
use std::{
    cell::{Cell, RefCell},
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

/// While the Trials view is hidden, any number of refreshes build no
/// view (nothing is sorted or formatted); the first one with the view on screen builds exactly
/// one, and a second one with an unchanged view builds one more but pushes nothing.
#[test]
fn a_hidden_trials_view_builds_no_view_and_a_shown_one_builds_once() {
    let mut hub = Hub::default();
    let builds = Cell::new(0_u32);
    let build = |_: &Hub| {
        builds.set(builds.get() + 1);
        TrialsView::default()
    };
    for _ in 0..100 {
        assert!(hub.next_view(false, build).is_none());
    }
    assert_eq!(builds.get(), 0, "hidden: nothing was built");

    let first = hub.next_view(true, build);
    assert_eq!(builds.get(), 1, "the first visible refresh builds one view");
    let first = first.expect("nothing was pushed yet, so the view is pushed");
    hub.last_view = Some(first);
    assert!(
        hub.next_view(true, build).is_none(),
        "an unchanged view is not pushed again"
    );
    assert_eq!(builds.get(), 2);
}

/// Looks at `state` the way the timer does and lets the hub record, `millis` after it started.
fn look(hub: &mut Hub, state: &RefCell<EditorState>, millis: u64) {
    let materials = hub.catalogue.held_revision();
    let _ = hub.snap_of(state, materials);
    let now = hub.started + Duration::from_millis(millis);
    hub.record_edits(state, now);
}

fn girdle(mm: f64) -> Edit {
    Edit::SetGirdleDiameterMm {
        girdle_diameter_mm: Some(mm),
    }
}

/// An edit made while the one-per-second gate is shut is owed; an
/// Undo before the gate opens cancels it, so no trial is recorded from whatever the design is
/// by then. An edit that stays the newest step is recorded once the gate opens.
#[test]
fn an_edit_undone_before_the_gate_opens_is_never_recorded() {
    let mut hub = Hub::default();
    hub.book.every_change = true;
    let mut fresh = EditorState::fresh();
    fresh.has_design = true;
    let state = RefCell::new(fresh);

    look(&mut hub, &state, 0);
    assert!(
        hub.book.gate.allow(0),
        "the gate is shut for the next second"
    );

    state.borrow_mut().apply(girdle(5.0)).expect("edit applies");
    look(&mut hub, &state, 100);
    assert!(
        hub.book.list.is_empty(),
        "the gate is shut: the edit is owed"
    );
    assert!(state.borrow_mut().undo().expect("undo applies").is_some());
    look(&mut hub, &state, 5_000);
    assert!(
        hub.book.list.is_empty(),
        "the Undo cancelled the debt: nothing is recorded"
    );
    assert_eq!(hub.book.owed, None);

    // The gate was last used at 0, so by 5100 it is long open; shut it again
    // for the next second the way the start of the test does.
    assert!(
        hub.book.gate.allow(5_000),
        "the gate is shut for the next second"
    );
    state.borrow_mut().apply(girdle(6.0)).expect("edit applies");
    look(&mut hub, &state, 5_100);
    assert!(hub.book.list.is_empty(), "owed again");
    look(&mut hub, &state, 7_000);
    assert_eq!(hub.book.list.len(), 1, "the kept edit is recorded once");
    look(&mut hub, &state, 9_000);
    assert_eq!(hub.book.list.len(), 1, "and not again");
}

/// An edit that appends a flat tier called `name`.
fn add_tier(at: usize, name: &str) -> Edit {
    let mut tier = ConstraintTier::standard_round_brilliant().swap_remove(0);
    name.clone_into(&mut tier.name);
    Edit::AddTier { index: at, tier }
}

/// Whether the hub's detail of trial `number` shows a pattern group.
fn shows_pattern(hub: &Hub, number: u32) -> bool {
    let trial = hub.book.list.get(number).expect("the trial is kept");
    hub.book
        .figures_of(trial, None, &trial.material_key, &hub.current_stamp())
        .groups
        .iter()
        .any(|group| group.title == PATTERN_CAPTION)
}

/// Delivers a finished measurement of trial `number`, started now.
fn measurement_started(hub: &mut Hub, number: u32) {
    hub.pattern_stamp = hub.current_stamp();
    hub.pattern_filed = hub
        .book
        .list
        .get(number)
        .expect("the trial is kept")
        .material_key
        .clone();
    let measured = MeasuredPattern {
        trial: PatternFigures::default(),
        baseline: None,
    };
    hub.pattern_run = Some(pattern_measure::Run::finished(number, &Ok(measured)));
}

/// Fails when "Re-score Trials" files another figure for a frosted trial than the
/// face-grid rating of its finished stone, or under another key than the item names.
#[test]
fn a_rescored_trial_carries_the_face_grid_rating() {
    let mut design = brilliant();
    design.material.name = Some("Diamond".to_owned());
    design
        .apply_edit(Edit::SetTierFrosting {
            index: 5,
            frosting: Some(TierFrosting::Tier),
        })
        .expect("the pavilion main exists");
    let job = rescore::Job {
        material: design_stone_material(&design, &[]).expect("diamond resolves"),
        items: vec![rescore::Item {
            number: 4,
            design: design.clone(),
            filed_under: "the key now".to_owned(),
            solved: None,
        }],
    };
    let results = Mutex::new(Vec::new());
    rescore::run(&job, &AtomicBool::new(false), &results);

    let solved = design.solve().expect("every tier is pinned");
    let planes = design_to_gpu_planes_from_solved(&design, &solved);
    let finishes = design.facet_finishes_from_solved(&solved, &planes);
    let direct = evaluate_gem_optical_metrics_finished(
        FinishedStone::new(StoneGeometry::planes_only(&planes), &finishes),
        &GemMaterial::diamond(),
        0.0,
        std::f32::consts::FRAC_PI_2,
        canonical_environment(),
    );
    let done = results.into_inner().expect("no thread panicked");
    assert_eq!(done.len(), 1);
    let scored = &done[0];
    assert_eq!(
        (scored.number, scored.filed_under.as_str()),
        (4, "the key now")
    );
    let rescore::Outcome::Figures(metrics) = &scored.outcome else {
        panic!("the trial is scored: {:?}", scored.outcome);
    };
    assert_eq!(
        [
            metrics.brilliance_pct,
            metrics.windowing_pct,
            metrics.extinction_pct
        ]
        .map(f32::to_bits),
        [
            direct.brilliance_pct,
            direct.windowing_pct,
            direct.extinction_pct
        ]
        .map(f32::to_bits)
    );
}

/// The desktop's hub records a hook trial and skips the hook's own
/// edit, records an independent hand edit, files a late score on the current trial only, and
/// never shows a pattern measured under another material or before a re-score. It fails when
/// the hook's edit is recorded twice, when a late score reaches another row, or when a stale
/// pattern stays on screen (the desktop kept its own book for all three).
#[test]
fn the_desktop_hub_keeps_the_books_rows_and_figures_straight() {
    let mut hub = Hub::default();
    hub.book.every_change = true;
    let mut fresh = EditorState::fresh();
    fresh.has_design = true;
    let state = RefCell::new(fresh);
    look(&mut hub, &state, 0);

    let held = record::hold(
        &hub.catalogue,
        &state.borrow(),
        TrialOrigin::BeforeOptimize,
        None,
    );
    state
        .borrow_mut()
        .apply(add_tier(0, "Main"))
        .expect("the hook's edit applies");
    assert_eq!(hub.push(held), 1);
    let (epoch, revisions) = {
        let state = state.borrow();
        (
            state.design_epoch.load(Ordering::Relaxed),
            revisions_of(&state.session),
        )
    };
    hub.book.own_edit_recorded(epoch, &revisions);
    look(&mut hub, &state, 100);
    assert_eq!(hub.book.list.len(), 1, "the hook recorded its own change");

    state
        .borrow_mut()
        .apply(add_tier(1, "Break"))
        .expect("the hand edit applies");
    look(&mut hub, &state, 2_000);
    let rows: Vec<(u32, &str, String)> = hub
        .book
        .list
        .iter()
        .map(|trial| (trial.number, trial.origin.label(), trial.label.clone()))
        .collect();
    assert_eq!(
        rows,
        [
            (1, "Before Optimize", "First trial".to_owned()),
            (2, "Manual", "Main added, Break added".to_owned()),
        ]
    );
    let now = state.borrow().current_generation();
    let waiting: Vec<u32> = hub.book.pending.iter().map(|&(number, _)| number).collect();
    assert_eq!(waiting, [1, 2], "neither trial has figures yet");

    // The score of the design as it is now arrives late: it is the second trial's.
    let typed_index = pleochroma_editor::material_lookup::resolve_stone_material(
        &pleochroma_cut_core::MaterialSelection {
            refractive_index_override: Some(1.54),
            ..pleochroma_cut_core::MaterialSelection::none()
        },
        1.54,
        &pleochroma_editor::material_lookup::EditorMaterialLookup::new(&[]),
    )
    .expect("a typed index resolves");
    let scored = score(&brilliant(), &typed_index);
    let snap = Snap::of(&state.borrow(), &hub.catalogue);
    let key = snap.key.clone();
    hub.fill_pending(Some(&snap), &|generation| {
        (generation == now).then(|| (key.clone(), Some(scored)))
    });
    let metrics: Vec<Option<RowMetrics>> =
        hub.book.list.iter().map(|trial| trial.metrics).collect();
    assert_eq!(metrics, [None, Some(scored)]);
    assert_eq!(hub.book.pending, [] as [(u32, u64); 0]);

    // A measurement that comes back after the material changed is dropped.
    hub.book.current_key.clone_from(&snap.key);
    measurement_started(&mut hub, 2);
    hub.book.current_key = "another material".to_owned();
    assert_eq!(hub.poll_pattern(), None);
    assert!(!shows_pattern(&hub, 2), "made under another material");

    // Control: under unchanged conditions it is filed on its own row.
    hub.book.current_key.clone_from(&snap.key);
    measurement_started(&mut hub, 2);
    assert_eq!(hub.poll_pattern(), None);
    assert!(shows_pattern(&hub, 2));
    assert!(!shows_pattern(&hub, 1));

    // Scored again under another key, the pattern measured before is not shown any more.
    hub.book
        .file_rescored(2, Some(scored), "scored again elsewhere");
    assert!(!shows_pattern(&hub, 2));
}

/// Keeps the design of `state` as the next trial of `hub`.
fn keep(hub: &mut Hub, state: &EditorState) {
    let held = record::hold(&hub.catalogue, state, TrialOrigin::Manual, None);
    hub.push(held);
}

/// A hub with trial 1 (no tier) and trial 2 (one tier named "Main").
fn two_trials() -> Hub {
    let mut hub = Hub::default();
    let mut state = EditorState::fresh();
    keep(&mut hub, &state);
    state
        .apply(add_tier(0, "Main"))
        .expect("the edit applies");
    keep(&mut hub, &state);
    hub
}

#[test]
fn a_pick_ends_with_the_design_it_was_made_over() {
    let mut hub = Hub::default();
    let mut state = EditorState::fresh();
    keep(&mut hub, &state);
    let over = state.current_design_id();
    assert!(!hub.design_moved(&over), "nothing is picked");

    hub.pick(Some(1), Some(over.clone()));
    assert!(!hub.design_moved(&over), "the same design");
    assert_eq!(hub.book.selected, Some(1));

    state.apply(girdle(5.0)).expect("the edit applies");
    assert!(hub.design_moved(&state.current_design_id()));
    assert_eq!(hub.book.selected, None);
    assert_eq!(hub.picked_over, None);
    assert!(!hub.design_moved(&state.current_design_id()));

    hub.pick(Some(1), Some(state.current_design_id()));
    hub.clear_for_new_design();
    assert_eq!(hub.book.selected, None);
    assert_eq!(hub.picked_over, None);
}

#[test]
fn a_hidden_view_ends_the_pick_and_names_the_preview_to_end() {
    let picked = || {
        let mut hub = two_trials();
        hub.pick(Some(1), None);
        hub
    };
    let mut none = two_trials();
    assert_eq!(none.leave_when_hidden(false), None);

    let mut shown = picked();
    assert_eq!(shown.leave_when_hidden(true), None);
    assert_eq!(shown.book.selected, Some(1));

    let mut hidden = picked();
    assert_eq!(
        hidden.leave_when_hidden(false),
        Some(PreviewOwner::Trial { number: 1 })
    );
    assert_eq!(hidden.book.selected, None);
    assert_eq!(hidden.leave_when_hidden(false), None);
}

#[test]
fn the_stone_is_asked_only_for_a_picked_trial() {
    let asked = Cell::new(0);
    let unpicked = status_of_pick(None, |_| {
        asked.set(asked.get() + 1);
        PreviewStatus::Shown
    });
    assert_eq!(unpicked, PreviewStatus::Off);
    assert_eq!(asked.get(), 0);

    let picked = status_of_pick(Some(3), |owner| {
        asked.set(asked.get() + 1);
        assert_eq!(*owner, PreviewOwner::Trial { number: 3 });
        PreviewStatus::Solving
    });
    assert_eq!(picked, PreviewStatus::Solving);
    assert_eq!(asked.get(), 1);
}

#[test]
fn a_click_picks_clears_or_does_nothing() {
    let mut hub = two_trials();
    hub.pick(Some(1), None);

    assert!(matches!(hub.choice(1), Choice::Unpick));
    match hub.choice(2) {
        Choice::Preview(design) => {
            assert_eq!(design.tiers.len(), 1);
            assert_eq!(design.tiers[0].name, "Main");
        }
        other => panic!("the other row is previewed: {other:?}"),
    }
    assert!(matches!(hub.choice(9), Choice::Gone));
    assert_eq!(hub.book.selected, Some(1));
}

#[test]
fn deleting_the_picked_trial_stops_its_measurement() {
    let mut none = two_trials();
    assert_eq!(none.delete_picked(), None);
    assert_eq!(none.book.list.len(), 2);

    let mut own = two_trials();
    own.pick(Some(2), Some(EditorState::fresh().current_design_id()));
    measurement_started(&mut own, 2);
    assert_eq!(own.delete_picked(), Some(2));
    assert!(own.pattern_run.is_none());
    assert_eq!(own.book.list.len(), 1);
    assert_eq!(own.book.selected, None);
    assert_eq!(own.picked_over, None);

    let mut other = two_trials();
    other.pick(Some(2), None);
    measurement_started(&mut other, 1);
    assert_eq!(other.delete_picked(), Some(2));
    assert!(other.pattern_run.is_some());
}

/// Two trials with a re-score that has ended and a measurement of trial 2 that has ended,
/// each holding its ticket.
fn with_ticketed_runs() -> Hub {
    let mut hub = two_trials();
    hub.pick(Some(2), None);
    let mut rescoring = rescore::Run::over(Vec::new());
    rescoring.ticket = Some(JobTicket::for_test(7));
    hub.rescoring = Some(rescoring);
    measurement_started(&mut hub, 2);
    let run = hub.pattern_run.as_mut().expect("just started");
    run.ticket = Some(JobTicket::for_test(7));
    hub
}

/// The ticket is a field of the run, so a run that is gone has given it back.
#[test]
fn the_run_gives_its_ticket_back_however_it_ends() {
    let mut over = with_ticketed_runs();
    assert_eq!(over.poll_rescore(), None);
    assert_eq!(over.poll_pattern(), None);
    assert!(over.rescoring.is_none() && over.pattern_run.is_none(), "done");

    let mut stale = with_ticketed_runs();
    stale.book.current_key = "another material".to_owned();
    assert_eq!(stale.poll_pattern(), None);
    assert!(stale.pattern_run.is_none(), "made under another material");

    let mut deleted = with_ticketed_runs();
    assert_eq!(deleted.delete_picked(), Some(2));
    assert!(deleted.pattern_run.is_none(), "the measured trial is gone");

    let mut replaced = with_ticketed_runs();
    replaced.clear_for_new_design();
    assert!(replaced.rescoring.is_none() && replaced.pattern_run.is_none());

    HUB.set(with_ticketed_runs());
    cancel_rescore();
    let left = with_hub(|hub| (hub.rescoring.is_none(), hub.pattern_run.is_none()));
    assert_eq!(left, Some((true, false)), "only the re-score is cancelled");
    cancel_pattern();
    let left = with_hub(|hub| (hub.rescoring.is_none(), hub.pattern_run.is_none()));
    assert_eq!(left, Some((true, true)));
    let said = with_hub(|hub| (hub.poll_rescore(), hub.poll_pattern()));
    assert_eq!(said, Some((None, None)), "a cancelled run says nothing");
}

#[test]
fn a_busy_editor_gives_no_design_to_pick_over() {
    let state = RefCell::new(EditorState::fresh());
    let id = design_now(&state).expect("the state is free");
    assert_eq!(id, state.borrow().current_design_id());

    let held = state.borrow_mut();
    assert_eq!(design_now(&state), None);
    drop(held);

    state
        .borrow_mut()
        .apply(girdle(5.0))
        .expect("the edit applies");
    let other = design_now(&state).expect("the state is free");
    assert_ne!(other, id);
}

#[test]
fn a_trial_is_picked_before_it_is_shown_and_stays_picked_when_it_is_refused() {
    HUB.set(two_trials());
    let over = EditorState::fresh().current_design_id();
    let mut seen = None;
    pick_then_show(2, over.clone(), || {
        seen = with_hub(|hub| hub.book.selected);
        false
    });
    assert_eq!(seen, Some(Some(2)), "the hub was free and already picked");
    let after = with_hub(|hub| (hub.book.selected, hub.picked_over.clone()));
    assert_eq!(after, Some((Some(2), Some(over.clone()))));

    pick_then_show(1, over, || true);
    assert_eq!(with_hub(|hub| hub.book.selected), Some(Some(1)));
}

#[test]
fn a_trial_that_does_not_solve_is_picked_and_says_nothing_about_the_stone() {
    let mut hub = two_trials();
    let over = EditorState::fresh().current_design_id();
    let mut slot = PreviewSlot::<()>::new();
    let owner = PreviewOwner::Trial { number: 2 };
    hub.pick(Some(2), Some(over.clone()));
    let ticket = slot.begin(owner.clone(), over.clone());
    assert_eq!(preview_texts(PreviewStatus::Solving).0, "being solved");

    let told = slot.fail(ticket, "Tier P1 has no meet.");
    let status = slot
        .holder()
        .map_or(PreviewStatus::Off, |_| PreviewStatus::Solving);
    assert_eq!(
        told,
        Some((
            owner,
            Some("Trial 2 cannot be shown. Tier P1 has no meet.".to_owned())
        ))
    );
    assert_eq!(
        preview_texts(status),
        ("", "Selected. Click it again to clear the selection.")
    );
    assert_eq!(hub.book.selected, Some(2));
    assert!(!hub.design_moved(&over));
}

/// The Re-score text in the manual and on the button says what Re-score
/// covers (another material, other optics, another crystal axis) and that effects stay.
#[test]
fn the_rescore_wording_names_optics_and_the_crystal_axis() {
    let manual = include_str!("../../../../docs/manual/18-history-and-variants.md");
    let normal = manual.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        normal.contains("another material, with other optics or under another crystal axis"),
        "the manual names what Re-score covers"
    );
    assert!(
        normal.contains("whose effects differ from the design's stays gray"),
        "the manual says an effects difference stays"
    );
    let view = include_str!("../../../../ui/components/editor_inspector/trials_view.slint");
    assert!(
        view.contains("optics\\nand crystal axis"),
        "the button hint"
    );
    assert!(!view.contains("or not at all, under the design's material"));
}
