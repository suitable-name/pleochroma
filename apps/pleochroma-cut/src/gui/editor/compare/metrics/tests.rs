//! The desktop's entry into the shared figures strip: the desktop session is built as the
//! solve thread builds it and measured by the editor crate's `SessionMetrics`, and a cancelled
//! measuring run says that it stopped. The strip's own rules are tested in the editor crate.

use super::*;
use crate::gui::{
    editor::compare::session::{CompareSession, SideInput, build_session},
    solid_preview::preview_state::CameraPose,
};
use pleochroma::{geometry::meet_solver::MeetConstraint, optics::raytracer::FacetFinish};
use pleochroma_cut_core::{ConstraintTier, Design, MaterialSelection, PreformSpec, ScheduleMeta};
use pleochroma_editor::{
    compare_view::{
        session::{CompareOrigin, resolve_side_material},
        strip::{PatternOutcome, SessionMetrics, TiltOutcome},
    },
    metric_deltas::DEFAULT_DISPLAY_TILT_WINDOW_DEG,
};
use std::sync::atomic::Ordering;

const POSE: CameraPose = CameraPose {
    roll: 0.0,
    yaw: 0.0,
    pitch: 0.0,
    distance: 3.0,
    pan: [0.0, 0.0],
};

fn round_brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.material = MaterialSelection {
        name: Some("Diamond".to_string()),
        ..MaterialSelection::default()
    };
    design
}

/// A design with no scale-reference anchor at all: it cannot solve.
fn unsolvable() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design
}

fn input(design: Design) -> SideInput {
    let material = resolve_side_material(&design, &[]);
    SideInput {
        physics_color: None,
        machine: pleochroma::optics::raytracer::surface::FacetingMachine::DEFAULT,
        design,
        label: "side".to_string(),
        material,
    }
}

fn session(before: Design, after: Design) -> CompareSession {
    build_session(input(before), input(after), CompareOrigin::Optimize, POSE)
}

/// The desktop session gets the shared strip: six rows for two solving
/// sides, no difference for the same stone twice, and the note that names a side that does
/// not solve.
#[test]
fn the_desktop_session_gets_the_shared_strip() {
    let same = SessionMetrics::measure(&session(round_brilliant(), round_brilliant()))
        .strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert_eq!(same.rows.len(), 6);
    assert_eq!(same.rows[5].label, "Contrast");
    assert_eq!(same.summary, "No clear optical difference.");
    assert!(same.tilt_available);

    let broken = SessionMetrics::measure(&session(round_brilliant(), unsolvable()))
        .strip(DEFAULT_DISPLAY_TILT_WINDOW_DEG);
    assert!(broken.rows.is_empty() && !broken.tilt_available);
    assert_eq!(
        broken.note,
        "The after side does not solve into a closed stone, so there are no optical figures to compare."
    );
}

/// The frosting of the desktop side's design reaches the tilt run's finishes.
#[test]
fn a_frosted_girdle_of_the_desktop_side_reaches_the_tilt_request() {
    let mut frosted = round_brilliant();
    frosted.render_effects.girdle_frosted = true;
    let session = session(round_brilliant(), frosted);
    let mut metrics = SessionMetrics::measure(&session);
    let request = metrics.begin_tilt(&session).expect("both sides measured");
    assert_eq!(request.sides[0].finishes, [] as [FacetFinish; 0]);
    assert!(request.sides[1].finishes.contains(&FacetFinish::Frosted));
}

fn no_progress(report: TiltReport) {
    panic!("a cancelled run posted {} evaluations", report.done);
}

#[test]
fn a_cancelled_tilt_run_says_that_it_stopped() {
    let session = session(round_brilliant(), round_brilliant());
    let mut metrics = SessionMetrics::measure(&session);
    let pattern = metrics.begin_pattern(&session).expect("started");
    let tilt = metrics.begin_tilt(&session).expect("started");
    // Cancelled before the first step, which answers no.
    tilt.cancel.store(true, Ordering::Relaxed);
    pattern.cancel.store(true, Ordering::Relaxed);
    assert!(matches!(
        run_tilt(77, &tilt, no_progress),
        TiltOutcome::Stopped
    ));
    assert!(matches!(run_pattern(&pattern), PatternOutcome::Stopped));
}
