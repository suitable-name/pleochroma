//! A preview of another design: planned like a design, kept by the camera redraws and apart
//! from the open design's plans.

use super::{
    replan::{planned_request, replan_request, tier},
    *,
};
use super::super::{
    controller::PreviewWork,
    plan_worker::build_planned_frame,
    request::{RedrawRequest, StampedPlan},
};
use crate::{
    gui::latest_worker::{LatestWorker, Turn},
    harness_support::view_workers::ViewWorkers,
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::Design;
use pleochroma_solid::{
    diagram2d::PanelKind,
    preview::{StoneGeometryBuf, test_pins::pin_design, view::ReplanBasis},
};
use std::sync::mpsc::{Receiver, Sender, channel};

/// The size the preview tests draw the Diagram at.
const DIAGRAM_SIZE: (u32, u32) = (600, 360);

/// A sink that keeps every frame, for tests that read the tables.
#[derive(Default)]
struct KeepingSink {
    frames: Mutex<Vec<PreviewFrame>>,
    arrived: Condvar,
}

impl PreviewSink for KeepingSink {
    fn apply(&self, frame: PreviewFrame) {
        self.frames
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(frame);
        self.arrived.notify_all();
    }
}

impl KeepingSink {
    /// Waits for the `count`-th frame, then reads it.
    fn frame<R>(&self, count: usize, read: impl FnOnce(&PreviewFrame) -> R) -> R {
        let (frames, result) = self
            .arrived
            .wait_timeout_while(
                self.frames.lock().unwrap_or_else(PoisonError::into_inner),
                DEADLINE,
                |frames| frames.len() < count,
            )
            .unwrap_or_else(PoisonError::into_inner);
        assert!(!result.timed_out(), "frame {count} never came");
        read(&frames[count - 1])
    }
}

struct HeldPreview {
    state: Arc<SolidPreviewState>,
    sink: Arc<FakeSink>,
    solved: Receiver<()>,
    resume: Sender<()>,
}

impl HeldPreview {
    fn new() -> Self {
        let (solved, observe) = channel();
        let (resume, gate) = channel();
        let gate = Mutex::new(gate);
        let work = PreviewWork {
            plan: Arc::new(move |job| {
                let frame = build_planned_frame(job);
                solved.send(()).expect("the test observes the completed plan");
                gate.lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .recv_timeout(DEADLINE)
                    .expect("the test releases the plan");
                frame
            }),
            ..PreviewWork::default()
        };
        let sink = FakeSink::new();
        let state = SolidPreviewState::with_work(sink.clone(), work);
        Self {
            state,
            sink,
            solved: observe,
            resume,
        }
    }

    fn request(&self, ticket: u64) -> (Arc<SolidPreviewState>, StampedPlan) {
        let design = Arc::new(pin_design());
        let plan = self.state
            .preview_plan(ticket, replan_request(&design, 0))
            .expect("the real preview plan");
        (Arc::clone(&self.state), plan)
    }

    fn wait_for_plan(&self) {
        self.solved.recv_timeout(DEADLINE).expect("the plan is held after solving");
    }
}

fn preview_worker() -> LatestWorker<(Arc<SolidPreviewState>, StampedPlan)> {
    LatestWorker::new_for_view(
        "preview-plan",
        |(_, plan): &(Arc<SolidPreviewState>, StampedPlan)| plan.token,
        |(state, plan), turn: &Turn| state.draw_plan(plan, || turn.superseded()),
        |_, reason| panic!("the real plan failed: {reason}"),
    )
}

#[test]
fn a_cold_preview_starts_and_joins_the_render_worker_of_its_owning_view() {
    let owner = ViewWorkers::begin();
    let preview = HeldPreview::new();
    let worker = preview_worker();
    worker.submit(preview.request(4)).expect("the preview starts");
    preview.wait_for_plan();
    assert_eq!(owner.pending(), ["preview-plan"]);
    owner.end();
    let next = ViewWorkers::begin();

    preview.resume.send(()).expect("release the old view's plan");
    let frames = preview
        .sink
        .wait_until("the real preview frame", DEADLINE, |frames| !frames.is_empty());
    assert!(frames[0].0, "the preview has a closed solid");
    assert_eq!(preview.sink.stamps()[0].2.subject, PictureSubject::Preview { ticket: 4 });
    assert_eq!(owner.started(), ["preview-plan", "solid-render"]);
    assert_eq!(next.started(), [] as [&str; 0]);

    drop(worker);
    drop(preview);
    assert!(owner.drained_within(DEADLINE), "both workers joined under the original view");
    assert_eq!(owner.take_panicked(), [] as [&str; 0]);
    next.end();
}

#[test]
fn dropping_a_held_preview_plan_starts_no_render_worker() {
    let owner = ViewWorkers::begin();
    let preview = HeldPreview::new();
    let worker = preview_worker();
    worker.submit(preview.request(8)).expect("the preview starts");
    preview.wait_for_plan();
    assert_eq!(owner.pending(), ["preview-plan"]);

    drop(worker);
    owner.end();
    preview.resume.send(()).expect("release after cancelling the running turn");
    assert!(owner.drained_within(DEADLINE));
    assert_eq!(owner.started(), ["preview-plan"]);
    assert_eq!(owner.take_panicked(), [] as [&str; 0]);
    assert_eq!(preview.sink.stamps(), [] as [(bool, u64, PictureToken); 0]);
}

#[test]
fn a_superseded_plan_for_the_same_picture_does_not_start_rendering() {
    let owner = ViewWorkers::begin();
    let preview = HeldPreview::new();
    let worker = preview_worker();
    let first = preview.request(9);
    let next = preview.request(9);
    assert_eq!(first.1.token, next.1.token, "picture freshness alone cannot reject the first job");
    worker.submit(first).expect("the first preview starts");
    preview.wait_for_plan();
    worker.submit(next).expect("the replacement preview queues");
    preview.resume.send(()).expect("release the overtaken plan");
    preview.wait_for_plan();
    assert_eq!(owner.started(), ["preview-plan"]);
    assert_eq!(preview.sink.stamps(), [] as [(bool, u64, PictureToken); 0]);

    preview.resume.send(()).expect("release the current plan");
    let frames = preview
        .sink
        .wait_until("the current preview frame", DEADLINE, |frames| !frames.is_empty());
    assert!(frames[0].0);
    assert_eq!(preview.sink.stamps()[0].2.subject, PictureSubject::Preview { ticket: 9 });
    drop(worker);
    drop(preview);
    owner.end();
    assert!(owner.drained_within(DEADLINE));
    assert_eq!(owner.take_panicked(), [] as [&str; 0]);
}

/// The pin design with another star angle, one more tier and half the symmetry.
fn candidate_of(design: &Design) -> Design {
    let mut candidate = design.clone();
    let star = candidate
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Star")
        .expect("the pin design has a star tier");
    star.angle_deg = 20.0;
    candidate
        .tiers
        .push(tier("Extra", 50.0, MeetConstraint::ScaleReference(0.6)));
    candidate.meta.symmetry_order = 4;
    candidate
}

/// The preview plan of `design` in the Diagram.
fn diagram_preview(state: &SolidPreviewState, design: &Design, enlarged_panel: i32) {
    let masts = design.solve().expect("the candidate solves");
    let request = ReplanRequest {
        basis: ReplanBasis::Current { masts },
        size: DIAGRAM_SIZE,
        view_mode: 3,
        enlarged_panel,
        ..replan_request(&Arc::new(design.clone()), 0)
    };
    let plan = state.preview_plan(1, request).expect("a known view mode");
    state.draw_plan(plan, || false);
}

#[test]
fn turning_a_preview_keeps_its_stone_and_tables() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::new(sink.clone());
    let design = Arc::new(pin_design());
    let plan = state
        .preview_plan(4, replan_request(&design, 0))
        .expect("a known view mode");
    state.draw_plan(plan, || false);
    sink.wait_until("the preview", DEADLINE, |frames| !frames.is_empty());

    let subject = PictureSubject::Preview { ticket: 4 };
    let RedrawRequest::Planned(frame) = planned_request(pin_design(), 0, (16, 16), 0) else {
        panic!("a plan");
    };
    for (count, yaw) in [(2, 0.4), (3, 0.8)] {
        state.request_redraw(StoneRedraw {
            subject,
            geometry: StoneGeometryBuf::from_halfspaces(&frame.planes)
                .with_preform_planes(frame.preform_plane_count),
            generation: 0,
            camera: CameraPose { yaw, ..CAMERA },
            size: (16, 16),
            view_mode: 0,
            wheel: None,
            echo: true,
        });
        sink.wait_until("the turned preview", DEADLINE, |frames| frames.len() >= count);
    }

    let planes = sink.plane_counts();
    assert_eq!(planes, [planes[0]; 3]);
    let hover = sink.hover_lens();
    assert!(hover[0] > 0);
    assert_eq!(hover, [hover[0]; 3]);
    assert_eq!(
        sink.cameras()[1..],
        [0.4, 0.8].map(|yaw| Some(CameraPose { yaw, ..CAMERA }))
    );
    assert!(sink.stamps().iter().all(|&(_, generation, token)| {
        generation == 0 && token.subject == subject
    }));

    let token = state.token();
    let unknown = ReplanRequest {
        view_mode: 9,
        ..replan_request(&design, 0)
    };
    assert!(state.preview_plan(5, unknown).is_none());
    assert_eq!(state.token(), token, "the picture was not taken");
}

#[test]
fn a_preview_plan_carries_the_candidates_own_tables_and_leaves_the_design_alone() {
    let design = pin_design();
    let candidate = candidate_of(&design);
    let sink = Arc::new(KeepingSink::default());
    let state = SolidPreviewState::new(sink.clone());
    state.submit(
        planned_request(pin_design(), 3, DIAGRAM_SIZE, 1),
        state.take_picture(PictureSubject::Design),
    );
    let of_design = sink.frame(1, |frame| Arc::clone(&frame.hover_text));

    diagram_preview(&state, &candidate, -1);
    let (of_candidate, planes, preform) = sink.frame(2, |frame| {
        assert!(frame.diagram.is_some());
        assert_eq!(frame.token.subject, PictureSubject::Preview { ticket: 1 });
        (
            Arc::clone(&frame.hover_text),
            frame.planes.clone(),
            frame.preform_planes,
        )
    });

    let other = Arc::new(KeepingSink::default());
    let other_state = SolidPreviewState::new(other.clone());
    other_state.submit(
        planned_request(candidate.clone(), 3, DIAGRAM_SIZE, 1),
        other_state.take_picture(PictureSubject::Design),
    );
    let expected = other.frame(1, |frame| Arc::clone(&frame.hover_text));
    assert_eq!(of_candidate, expected);
    assert_ne!(of_candidate, of_design);

    state.request_redraw(StoneRedraw {
        subject: PictureSubject::Preview { ticket: 1 },
        geometry: StoneGeometryBuf::from_halfspaces(&planes).with_preform_planes(preform),
        generation: 0,
        camera: CAMERA,
        size: DIAGRAM_SIZE,
        view_mode: 3,
        wheel: None,
        echo: true,
    });
    sink.frame(3, |frame| {
        assert!(frame.diagram.is_some());
        assert!(
            Arc::ptr_eq(&frame.hover_text, &of_candidate),
            "the worker keeps the plan's tables"
        );
    });

    diagram_preview(&state, &candidate, 0);
    sink.frame(4, |frame| {
        let layout = &frame.diagram.as_ref().expect("a diagram").layout;
        assert_eq!(layout.panels.len(), 1);
        assert_eq!(layout.panels[0].kind, PanelKind::Crown);
    });

    state.request_replan(ReplanRequest {
        size: DIAGRAM_SIZE,
        view_mode: 3,
        ..replan_request(&Arc::new(design), 2)
    });
    sink.frame(5, |frame| assert_eq!(frame.hover_text, of_design));
}
