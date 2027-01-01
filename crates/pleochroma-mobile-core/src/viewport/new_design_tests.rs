//! The raster worker after New / Open / Load (a frame of the previous
//! design must not be drawn), and the facts `frame.rs`'s module documentation states about
//! one edit costing one frame.

use std::{collections::BTreeSet, sync::Arc};

use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{
    ConstraintTier, Design, FreshDesignSpec, MaterialSelection, PreformSpec, ScheduleMeta,
};
use pleochroma_editor::EditorSession;

use super::{
    JobInputs, ViewportState,
    frame::{RasterJob, RasterWorker},
};
use crate::{app_state::AppState, document::DocumentState, platform_mock::MockPlatform};

fn template_session(index: i32) -> EditorSession {
    EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        index,
    )
}

fn inputs_of(session: &EditorSession) -> JobInputs {
    JobInputs {
        design: Arc::new(session.design.clone()),
        generation: session.current_generation(),
        solved: Some(session.design.solve().expect("the template solves")),
        selected_tier: None,
        multi_selected: session.multi_selected.clone(),
        high_contrast: false,
    }
}

fn viewport() -> ViewportState {
    let mut viewport = ViewportState::default();
    viewport.set_view(320.0, 200.0, 1.0, false);
    viewport
}

/// New, Open and Load keep the generation counter running, so the worker cannot tell
/// the replacement from the generation alone. An unchanged job emits nothing (the worker
/// believes it already drew it), so before the design epoch a replacement whose first job
/// looked like the last one was never redrawn, and a replacement that does not close drew
/// the previous stone from the worker's cache. After `design_replaced` the worker drops its
/// pipeline and plans from scratch, emitting a frame for the very same inputs.
#[test]
fn a_replaced_design_makes_the_worker_forget_the_previous_one() {
    let session = template_session(1);
    let mut viewport = viewport();
    let mut worker = RasterWorker::new();
    let mut frames = Vec::new();

    worker.run(&viewport.job(1, inputs_of(&session)), &|| true, &mut |f| {
        frames.push(f);
    });
    assert_eq!(frames.len(), 1, "the first design draws");

    worker.run(&viewport.job(2, inputs_of(&session)), &|| true, &mut |f| {
        frames.push(f);
    });
    assert_eq!(frames.len(), 1, "an unchanged job emits nothing");

    viewport.design_replaced();
    worker.run(&viewport.job(3, inputs_of(&session)), &|| true, &mut |f| {
        frames.push(f);
    });
    assert_eq!(
        frames.len(),
        2,
        "a replaced design is planned from scratch, whatever its generation"
    );
    let fresh = frames.pop().expect("the replacement's frame");
    assert!(fresh.has_solid, "the new design's own stone is drawn");
}

/// The epoch is what the job carries: a replacement bumps it and owes a new picture.
#[test]
fn design_replaced_bumps_the_epoch_the_job_carries_and_owes_a_picture() {
    let session = template_session(1);
    let mut viewport = viewport();
    let before = viewport.job(1, inputs_of(&session)).design_epoch;
    let revision = viewport.revision;
    viewport.design_replaced();
    let after = viewport.job(2, inputs_of(&session)).design_epoch;
    assert_ne!(before, after);
    assert!(viewport.revision > revision, "the picture owes a new job");
}

/// New, Open and Load go through `document::install`. A second session installed over
/// the first changes the epoch the next job carries, so the worker forgets the first design.
/// Fails when `install` stops calling `ViewportState::design_replaced`.
#[test]
fn installing_a_second_session_changes_the_design_epoch() {
    let mut state = AppState::new(Arc::new(MockPlatform::default()));
    state.viewport.set_view(320.0, 200.0, 1.0, false);
    let first = template_session(1);
    let before = state.viewport.job(1, inputs_of(&first)).design_epoch;
    crate::document::install(
        &mut state,
        template_session(2),
        DocumentState::default(),
        None,
    );
    let after = state.viewport.job(2, inputs_of(&first)).design_epoch;
    assert_ne!(before, after, "the replacement is told to the worker");
}

/// A design that meets nothing: it does not solve.
fn unsolvable() -> Design {
    let tier = |name: &str, angle_deg: f64| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            symmetry_order: 8,
            refractive_index: 1.54,
            ..ScheduleMeta::default()
        },
        vec![tier("C1", 30.0), tier("C2", 40.0)],
    )
}

/// An unsolvable edit holds the stone over with a status; a redraw after it (a resize
/// here, which is a reproject) keeps both, and the next solvable edit clears them. The
/// solvable edits of the tests above would compare an empty status with an empty one. Fails
/// when the worker's redraw drops the status or the held-over flag, or when a solvable plan
/// keeps them.
#[test]
fn an_unsolvable_edits_status_stays_through_a_redraw_and_clears_on_the_next_solvable_edit() {
    let session = template_session(1);
    let mut viewport = viewport();
    let mut worker = RasterWorker::new();
    let mut frames = Vec::new();
    let mut run = |worker: &mut RasterWorker, job: RasterJob| {
        worker.run(&job, &|| true, &mut |frame| frames.push(frame));
    };
    run(&mut worker, viewport.job(1, inputs_of(&session)));
    let bad = |generation: u64| JobInputs {
        design: Arc::new(unsolvable()),
        generation,
        solved: None,
        selected_tier: None,
        multi_selected: BTreeSet::default(),
        high_contrast: false,
    };
    run(&mut worker, viewport.job(2, bad(2)));
    viewport.set_view(400.0, 240.0, 1.0, false);
    run(&mut worker, viewport.job(3, bad(2)));
    let mut good = inputs_of(&session);
    good.generation = 3;
    run(&mut worker, viewport.job(4, good));

    assert_eq!(frames.len(), 4, "one frame per change");
    let (failed, redrawn, next) = (&frames[1], &frames[2], &frames[3]);
    assert!(failed.held_over, "the stone is held over");
    assert!(!failed.status.is_empty(), "and the status says why");
    assert_ne!(redrawn.size, failed.size, "the third frame is a redraw");
    assert_eq!(redrawn.status, failed.status);
    assert!(redrawn.held_over);
    assert!(next.status.is_empty() && !next.held_over, "it clears");
}

/// `frame.rs`'s module documentation described a follow-up pass after a stale replan.
/// That pass is gone; the documentation must say what happens now.
#[test]
fn the_frame_module_doc_describes_one_frame_per_edit() {
    let source = include_str!("frame.rs");
    let doc: String = source
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join(" ");
    let doc = doc.replace("//!", " ");
    let doc = doc.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(
        !doc.contains("followed by one more pass"),
        "the follow-up pass no longer exists"
    );
    assert!(!doc.contains("late result"), "no late result is re-planned");
    assert!(
        doc.contains("One edit costs one plan and one frame"),
        "the one-frame rule is stated"
    );
    assert!(
        doc.contains("keeps that status and the held-over flag"),
        "the status stays through reproject and overlay frames"
    );
    assert!(
        doc.contains("forget the previous design's mesh cache"),
        "the New / Load reset is stated"
    );
}
