//! The mode-entry gate, driven through the same settlement and trace watch as the director.

use super::{DEBOUNCE, MARK, SCENE, Script, failed_with, finished};
use crate::harness_support::verdicts::{
    EditorPathLayout, SettleFacts, SettleMark, SettleNeed, TraceFrame, TraceState,
    authored_path_entry_need, settle_step,
};
use pleochroma_editor::guide::{GuideCatalog, Perform};
use std::time::Duration;

#[test]
fn the_path_entry_is_bound_to_the_authored_view_mode_step() {
    let catalog = GuideCatalog::new();
    let guide = catalog.get("viewing-live-render").expect("the lesson is authored");
    assert_eq!(authored_path_entry_need(guide, 0), Ok(SettleNeed::EditorPathEntry));
    assert_eq!(authored_path_entry_need(guide, 1), Ok(SettleNeed::Observe));
    let mut changed = guide.clone();
    changed.steps[0].perform = Some(Perform::ViewMode(2));
    assert!(authored_path_entry_need(&changed, 0).is_err());
    changed.id = "other-lesson".to_owned();
    assert_eq!(authored_path_entry_need(&changed, 0), Ok(SettleNeed::Observe));
}

const BEFORE: SettleMark = SettleMark { epoch: Some(5), ..MARK };

fn trace(scene: u64, frame: usize, samples: u32) -> SettleFacts {
    let mut facts = finished();
    facts.solve.design = BEFORE.design;
    facts.solve.epoch = BEFORE.epoch;
    let converged = samples == 256;
    facts.render.trace = if converged { TraceState::Idle } else { TraceState::Running };
    facts.render.scene = Some(scene);
    facts.render.picture_scene = Some(scene);
    facts.render.frame_generation = frame;
    facts.render.trace_frame = Some(TraceFrame { scene, frame, samples, target: 256, converged });
    facts.render.local = true;
    facts.render.editor_path = Some(EditorPathLayout {
        view: (1, 1),
        backend: 0,
        revisions: [10, 10, 10],
        geometry: [1000.0, 800.0, 120.0, 60.0],
        measured: true,
    });
    facts
}

fn wait(facts: impl Fn(Duration) -> SettleFacts) -> Result<SettleMark, &'static str> {
    settle_step(
        &mut Script { at: Duration::ZERO, facts },
        BEFORE,
        SettleNeed::EditorPathEntry,
        DEBOUNCE,
    )
}

#[test]
fn the_path_entry_waits_for_current_measurements_and_applied_layout_then_a_full_trace() {
    let result = wait(|at| {
        if at < Duration::from_millis(1300) {
            let mut intermediate = trace(SCENE + 1, 11, 64);
            intermediate.render.editor_path.as_mut().expect("layout").measured = false;
            intermediate
        } else if at < Duration::from_millis(1500) {
            let mut intermediate = trace(SCENE + 2, 12, 96);
            intermediate.render.editor_path.as_mut().expect("layout").revisions = [10, 10, 9];
            intermediate
        } else if at < Duration::from_millis(1600) {
            // One fully sampled frame can precede the next actual layout revision.
            trace(SCENE + 2, 13, 256)
        } else if at < Duration::from_millis(1900) {
            let mut final_scene = trace(SCENE + 3, 14, 144);
            final_scene.render.editor_path.as_mut().expect("layout").revisions = [11, 11, 11];
            final_scene
        } else {
            let mut final_scene = trace(SCENE + 3, 15, 256);
            final_scene.render.editor_path.as_mut().expect("layout").revisions = [11, 11, 11];
            final_scene
        }
    }).expect("only the applied final scene settles");
    assert_eq!(result.scene, Some(SCENE + 3));
    assert_eq!(result.frame, 15);
}

#[test]
fn the_path_entry_rejects_stale_frames_missing_layout_and_the_wrong_view() {
    let finished = trace(SCENE + 1, 11, 256);
    let mut stale = trace(SCENE + 1, MARK.frame, 256);
    failed_with(wait(|_| stale), "fresh current frame did not arrive");
    stale = finished;
    stale.render.picture_scene = Some(SCENE);
    failed_with(wait(|_| stale), "fresh current frame did not arrive");
    for revisions in [[10, 9, 9], [10, 10, 9]] {
        let mut pending = finished;
        pending.render.editor_path.as_mut().expect("layout").revisions = revisions;
        failed_with(wait(|_| pending), "layout or its fresh current frame did not arrive");
    }
    for geometry in [[0.0, 800.0, 120.0, 60.0], [1000.0, f32::NAN, 120.0, 60.0]] {
        let mut invalid = finished;
        invalid.render.editor_path.as_mut().expect("layout").geometry = geometry;
        failed_with(wait(|_| invalid), "layout or its fresh current frame did not arrive");
    }
    for view in [(2, 1), (1, 2)] {
        let mut wrong = finished;
        wrong.render.editor_path.as_mut().expect("layout").view = view;
        failed_with(wait(|_| wrong), "lost the editor's Path-Traced local view");
    }
    let mut fallback = finished;
    fallback.render.local = false;
    failed_with(wait(|_| fallback), "lost the editor's Path-Traced local view");
}

#[test]
fn the_admitted_path_entry_rejects_scene_layout_and_backend_changes() {
    let start = trace(SCENE + 1, 11, 64);
    let done = trace(SCENE + 1, 12, 256);
    let after_admission = |later: SettleFacts| {
        wait(|at| if at < Duration::from_millis(1300) { start } else { later })
    };
    failed_with(after_admission(trace(SCENE + 2, 12, 256)), "moved after Path-Traced admission");
    let mut moved = done;
    moved.render.editor_path.as_mut().expect("layout").revisions = [11, 10, 10];
    failed_with(after_admission(moved), "moved after Path-Traced admission");
    moved = done;
    moved.render.editor_path.as_mut().expect("layout").backend = 1;
    failed_with(after_admission(moved), "changed live compute backends");

    let post_frame = wait(|at| {
        if at < Duration::from_millis(1300) {
            start
        } else if at < Duration::from_millis(1500) {
            done
        } else {
            moved
        }
    });
    failed_with(post_frame, "changed");
}
