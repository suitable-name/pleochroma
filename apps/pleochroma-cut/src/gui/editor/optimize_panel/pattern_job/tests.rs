use super::{
    super::tests::{fixture, stored},
    *,
};
use crate::gui::editor::callbacks::test_window::TestWindow;
use pleochroma::optics::materials::body_color::BODY_COLOR_PRESETS;
use pleochroma_cut_ui_units::on_ui_thread;
use std::cell::RefCell;

/// A custom material of the cutter's own list.
fn garnet() -> GemMaterial {
    let mut garnet =
        GemMaterial::sapphire().with_body_color(BODY_COLOR_PRESETS[1].absorption_rgb);
    garnet.name = "My Garnet".into();
    garnet
}

/// The fresh design with an explicit built-in material: `sized_material` refuses a design
/// that names none, so the fixture states the material it is rated with instead of
/// depending on the schedule index guess.
fn design() -> Design {
    let mut design = pleochroma_editor::EditorSession::fresh().design;
    design.material.name = Some(GemMaterial::diamond().name);
    design
}

fn install(start: Option<Outcome>, outcomes: BTreeMap<usize, Outcome>) {
    RUN.set(Some(Run {
        id: 1,
        cancel: Arc::new(AtomicBool::new(false)),
        context: Arc::new(Context::new(design(), Vec::new(), Arc::default())),
        start,
        outcomes,
        asked: BTreeSet::new(),
        start_unasked: false,
    }));
}

fn figures(contrast: Option<f32>) -> StoneFigures {
    StoneFigures {
        pattern: PatternFigures::default(),
        contrast,
        estimated_geometry: false,
    }
}

#[test]
fn the_rows_wait_for_both_stones_and_carry_both_contrasts() {
    install(None, BTreeMap::from([(0, Ok(figures(Some(40.0))))]));
    assert!(figures_for(Some(0)).is_none(), "the start is missing");

    install(Some(Ok(figures(Some(41.0)))), BTreeMap::new());
    assert!(figures_for(Some(0)).is_none(), "the candidate is missing");

    install(
        Some(Ok(figures(Some(41.0)))),
        BTreeMap::from([(0, Ok(figures(Some(37.0))))]),
    );
    let shown = figures_for(Some(0)).expect("both landed");
    assert_eq!(shown.contrast, Some((41.0, 37.0)));
    assert!(figures_for(Some(1)).is_none(), "another candidate");
    assert!(figures_for(None).is_none(), "nothing picked");

    install(
        Some(Ok(figures(None))),
        BTreeMap::from([(0, Ok(figures(Some(37.0))))]),
    );
    assert_eq!(figures_for(Some(0)).expect("landed").contrast, None);
    reset();
}

#[test]
fn observation_notes_are_scoped_to_the_picked_candidate() {
    let cases = [
        (
            ObservationStatus::Estimated(ObservationReason::PartialCoverage),
            "estimated (some required samples were missing)",
        ),
        (
            ObservationStatus::Unavailable(ObservationReason::NoHits),
            "unavailable (no samples hit the stone)",
        ),
        (
            ObservationStatus::Cancelled(ObservationReason::CallerStopped),
            "cancelled (the run was stopped)",
        ),
        (
            ObservationStatus::Failed(ObservationReason::NonFinite),
            "failed (a value was non-finite)",
        ),
    ];
    install(Some(Ok(figures(None))), BTreeMap::new());
    for (index, (status, detail)) in cases.into_iter().enumerate() {
        assert!(keep_outcome(1, Target::Candidate(index), Err(status)));
        assert_eq!(
            note_for(Some(index)),
            format!("Candidate pattern observation {detail}.")
        );
        assert!(figures_for(Some(index)).is_none());
    }
    assert!(note_for(Some(4)).is_empty(), "pending candidate");
    assert!(note_for(None).is_empty(), "nothing picked");
    reset();
    assert!(note_for(Some(0)).is_empty(), "no current run");
}

#[test]
fn notes_include_starting_stone_failure_alongside_the_picked_outcome() {
    let start = ObservationStatus::Unavailable(ObservationReason::MissingReference);
    let candidate = ObservationStatus::Failed(ObservationReason::InvalidInput);
    install(Some(Err(start)), BTreeMap::from([(0, Err(candidate))]));
    assert_eq!(
        note_for(Some(1)),
        "Starting stone pattern observation unavailable (a required reference was missing)."
    );
    assert_eq!(
        note_for(Some(0)),
        "Starting stone pattern observation unavailable (a required reference was missing). \
         Candidate pattern observation failed (a required observation was invalid)."
    );
    assert!(figures_for(Some(0)).is_none());
    reset();
}

#[test]
fn fitted_geometry_keeps_the_optical_reading_and_reports_its_provenance() {
    let fitted = StoneFigures {
        estimated_geometry: true,
        ..figures(Some(41.0))
    };
    install(
        Some(Ok(fitted)),
        BTreeMap::from([(0, Ok(figures(Some(37.0))))]),
    );
    assert_eq!(
        figures_for(Some(0)).expect("both measured").contrast,
        Some((41.0, 37.0))
    );
    assert_eq!(
        note_for(Some(0)),
        "Starting stone geometry estimated (a geometric fit supplied the value)."
    );
    reset();
}

#[test]
fn stale_and_cancelled_workers_cannot_replace_the_current_outcomes() {
    install(
        Some(Ok(figures(None))),
        BTreeMap::from([(0, Ok(figures(None)))]),
    );
    let failed = Err(ObservationStatus::Failed(ObservationReason::SolverFailed));
    assert!(!keep_outcome(0, Target::Start, failed));
    RUN.with(|slot| {
        slot.as_ref()
            .expect("installed")
            .cancel
            .store(true, Ordering::Relaxed);
    });
    assert!(!keep_outcome(1, Target::Candidate(0), failed));
    assert!(figures_for(Some(0)).is_some());
    assert_eq!(note_for(Some(0)).len(), 0);
    reset();
    assert!(!keep_outcome(1, Target::Start, failed));
}

#[test]
fn material_preparation_failure_is_delivered_for_each_target() {
    use pleochroma::geometry::meet_solver::MeetConstraint;
    use pleochroma_cut_core::design::ConstraintTier;

    let mut unanchored = design();
    unanchored.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "C1".to_owned(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    let context = Context::new(unanchored, Vec::new(), Arc::default());
    let delivered = RefCell::new(Vec::new());
    measure_all(
        &context,
        &AtomicBool::new(false),
        &[Target::Start, Target::Candidate(0)],
        |target, outcome| delivered.borrow_mut().push((target, outcome.err())),
    );
    let expected = Some(ObservationStatus::Failed(
        ObservationReason::MissingReference,
    ));
    assert_eq!(
        *delivered.borrow(),
        [(Target::Start, expected), (Target::Candidate(0), expected)]
    );
}

#[test]
fn the_pattern_of_a_custom_material_is_measured_with_the_runs_list() {
    let mut named = design();
    named.material.name = Some("My Garnet".into());
    let mut recolored = named.clone();
    recolored.material.body_color_override = Some(BODY_COLOR_PRESETS[2].absorption_rgb);
    for design in [named, recolored] {
        let solved = design.solve().expect("fixture solves");
        let planes = design_to_gpu_planes_from_solved(&design, &solved);
        let expected = design_stone_material(&design, &[garnet()])
            .expect("the list holds it")
            .rated(&design, &planes);
        let listed = Context::new(design.clone(), Vec::new(), Arc::new(vec![garnet()]));
        assert_eq!(listed.sized_material(&AtomicBool::new(false)).cloned(), Ok(expected));
        let unlisted = Context::new(design, Vec::new(), Arc::default());
        assert_eq!(
            unlisted.sized_material(&AtomicBool::new(false)).cloned(),
            Err(ObservationStatus::Failed(
                ObservationReason::MissingReference
            ))
        );
    }
}

#[test]
fn a_finished_run_always_has_a_context_to_measure_from() {
    on_ui_thread(|| {
        let (mut session, _, candidate) = fixture();
        session.design.material.name = Some("My Garnet".into());
        let design = session.design.clone();
        let window = TestWindow::on(design.clone());
        let custom = Arc::new(vec![garnet()]);
        let result = stored(&session, vec![candidate]).result;
        let installed = || {
            RUN.with(|slot| {
                slot.as_ref()
                    .map(|run| (run.start.is_some(), run.start_unasked, run.asked.contains(&0)))
            })
        };
        let refused = "The pattern of the candidate could not be measured: ";

        let fault = crate::harness_support::refuse_next_thread("optimize-pattern");
        begin(&window.ui, &result, &design, &custom, Some(0), false);
        assert!(fault.reached());
        assert_eq!(installed(), Some((false, true, false)));
        assert!(window.message().0.starts_with(refused));

        let again = crate::harness_support::refuse_next_thread("optimize-pattern");
        request_candidate(&window.ui, 0);
        assert!(again.reached());
        assert_eq!(installed(), Some((false, true, false)));

        begin(&window.ui, &result, &design, &custom, Some(0), true);
        assert_eq!(installed(), None, "a stale run measures nothing");
        let mut empty = result;
        empty.candidates.clear();
        begin(&window.ui, &empty, &design, &custom, None, false);
        assert_eq!(installed(), None, "nothing to measure");
    });
}

#[test]
fn a_reset_forgets_the_figures_and_raises_the_cancel_flag() {
    install(
        Some(Ok(figures(None))),
        BTreeMap::from([(0, Ok(figures(None)))]),
    );
    let cancel = RUN.with(|slot| {
        slot.as_ref()
            .map(|run| Arc::clone(&run.cancel))
            .expect("installed")
    });
    reset();
    assert!(cancel.load(Ordering::Relaxed));
    assert!(figures_for(Some(0)).is_none());
}

#[test]
fn cancelled_sensing_remains_a_cancelled_observation() {
    let context = Context::new(design(), Vec::new(), Arc::default());
    let material = context.sized_material(&AtomicBool::new(false)).expect("fixture material");
    let outcome = measure_target(&context, material, Target::Start, &AtomicBool::new(true));
    assert_eq!(
        outcome.err(),
        Some(ObservationStatus::Cancelled(
            ObservationReason::CallerStopped
        ))
    );
}

/// A cancelled job returns even while another job holds the sensing gate.
#[test]
fn a_cancelled_job_returns_without_taking_the_gate() {
    let context = Context::new(design(), Vec::new(), Arc::default());
    let held = PatternPermit::acquire(&AtomicBool::new(false)).expect("hold the real gate");
    let delivered = RefCell::new(0_usize);
    measure_all(
        &context,
        &AtomicBool::new(true),
        &[Target::Start],
        |_, _| *delivered.borrow_mut() += 1,
    );
    drop(held);
    assert_eq!(
        *delivered.borrow(),
        0,
        "nothing is measured after the cancel"
    );
}

/// The starting stone is solved once for the whole run; every pick
/// and the material reuse that one solve.
#[test]
fn the_run_solves_its_starting_stone_once() {
    let context = Context::new(design(), Vec::new(), Arc::default());
    let first = context.base_solve(&AtomicBool::new(false)).expect("fixture solves");
    let _material = context.sized_material(&AtomicBool::new(false)).expect("fixture material");
    let second = context.base_solve(&AtomicBool::new(false)).expect("fixture solves");
    assert!(
        std::ptr::eq(first.as_ptr(), second.as_ptr()),
        "the same solve, not a new one per pick"
    );
}

/// Targets are delivered in order and the flag is looked at before each of them.
#[test]
fn a_worker_stops_between_two_targets_once_cancelled() {
    let context = Context::new(design(), Vec::new(), Arc::default());
    let delivered_when = |cancel_on_delivery: bool| {
        let cancel = AtomicBool::new(false);
        let delivered = RefCell::new(Vec::new());
        measure_all(
            &context,
            &cancel,
            &[Target::Start, Target::Candidate(0)],
            |target, _| {
                delivered.borrow_mut().push(target);
                if cancel_on_delivery {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );
        delivered.into_inner()
    };
    assert_eq!(delivered_when(true), [Target::Start]);
    assert_eq!(delivered_when(false), [Target::Start, Target::Candidate(0)]);
}

#[test]
fn a_run_that_is_let_go_stops_its_work() {
    use crate::gui::window_local::release_all;

    let installed_flag = || {
        RUN.with(|run| Arc::clone(&run.as_ref().expect("installed").cancel))
    };

    install(None, BTreeMap::new());
    let reset_flag = installed_flag();
    reset();
    assert!(reset_flag.load(Ordering::Relaxed));

    install(None, BTreeMap::new());
    let first = installed_flag();
    install(None, BTreeMap::new());
    let second = installed_flag();
    assert!(first.load(Ordering::Relaxed));
    assert!(!second.load(Ordering::Relaxed));

    release_all();
    assert!(second.load(Ordering::Relaxed));
}

#[test]
fn the_window_drains_pattern_workers_from_replaced_and_cancelled_runs() {
    use crate::{
        gui::window_release::release_window_state, harness_support::view_workers::ViewWorkers,
    };
    use std::time::Duration;

    on_ui_thread(|| {
        let (session, _, candidate) = fixture();
        let design = design();
        let window = TestWindow::on(design.clone());
        let result = stored(&session, vec![candidate]).result;
        let custom = Arc::default();
        let owner = ViewWorkers::begin();
        let current_run = || {
            RUN.with(|slot| {
                let run = slot.as_ref().expect("the pattern run is installed");
                (run.id, Arc::clone(&run.cancel))
            })
        };

        // Hold the real measurement gate across both starts. Neither begin nor a subsequent
        // replacement can join a worker on the window thread while that gate is held.
        let sensing = PatternPermit::acquire(&AtomicBool::new(false)).expect("hold the real gate");
        begin(&window.ui, &result, &design, &custom, None, false);
        request_candidate(&window.ui, 0);
        let (replaced, replaced_cancel) = current_run();
        assert_eq!(owner.pending(), ["optimize-pattern", "optimize-pattern"]);
        assert!(!replaced_cancel.load(Ordering::Relaxed));

        begin(&window.ui, &result, &design, &custom, Some(0), false);
        let (active, active_cancel) = current_run();
        assert_ne!(replaced, active);
        assert!(replaced_cancel.load(Ordering::Relaxed));
        assert!(!active_cancel.load(Ordering::Relaxed));
        assert!(owner.pending().contains(&"optimize-pattern"));
        let outcome = Ok(figures(Some(42.0)));
        assert!(!keep_outcome(replaced, Target::Start, outcome));
        assert!(keep_outcome(active, Target::Start, outcome));

        drop(window);
        release_window_state();
        assert!(active_cancel.load(Ordering::Relaxed));
        assert!(RUN.peek(Option::is_none));
        assert!(!keep_outcome(active, Target::Start, outcome));
        owner.end();

        let next = ViewWorkers::begin();
        assert!(owner.drained_within(Duration::from_secs(10)));
        drop(sensing);
        assert_eq!(owner.take_panicked(), [] as [&str; 0]);
        assert_eq!(next.started(), [] as [&str; 0]);
        assert_eq!(next.remaining(), [] as [&str; 0]);
        next.end();
    });
}

