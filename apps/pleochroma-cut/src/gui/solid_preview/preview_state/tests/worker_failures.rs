//! A panic of the planner, of the drawing or of the check: what the sink hears, what the next
//! frames show and that both workers go on.

use super::{
    super::{
        controller::PreviewWork,
        draw_state::DrawState,
        plan_worker::{FindingsJob, build_planned_frame},
        request::{PlanJob, RedrawRequest},
    },
    replan::{planned_request, replan_request},
    *,
};
use crate::gui::editor::PanelLook;
use pleochroma_cut_core::{Design, ManufacturabilityWarning};
use pleochroma_solid::preview::{StoneGeometryBuf, test_pins::pin_design};
use std::sync::mpsc;

/// The planned stone of the pin design, as a camera redraw brings it.
fn pin_stone() -> StoneGeometryBuf {
    let RedrawRequest::Planned(frame) = planned_request(pin_design(), 0, (16, 16), 7) else {
        unreachable!("planned_request makes a planned request");
    };
    StoneGeometryBuf::from_halfspaces(&frame.planes).with_preform_planes(frame.preform_plane_count)
}

fn camera_redraw(generation: u64, yaw: f32, size: (u32, u32)) -> StoneRedraw {
    StoneRedraw {
        subject: PictureSubject::Design,
        geometry: pin_stone(),
        generation,
        camera: CameraPose { yaw, ..CAMERA },
        size,
        view_mode: 0,
        wheel: None,
        echo: false,
    }
}

/// A planner that breaks on the plan of generation 8.
fn breaks_on_eight() -> PreviewWork {
    PreviewWork {
        plan: Arc::new(|job: PlanJob| {
            assert_ne!(job.generation, 8, "the solver broke");
            build_planned_frame(job)
        }),
        ..PreviewWork::default()
    }
}

/// How often the planner was entered, and whether its first call may go on.
#[derive(Default)]
struct Gate {
    state: Mutex<(usize, bool)>,
    changed: Condvar,
}

impl Gate {
    fn wait_until_entered(&self) {
        let (held, result) = self
            .changed
            .wait_timeout_while(
                self.state.lock().unwrap_or_else(PoisonError::into_inner),
                DEADLINE,
                |state| state.0 == 0,
            )
            .unwrap_or_else(PoisonError::into_inner);
        drop(held);
        assert!(!result.timed_out(), "the planner was never entered");
    }

    fn open(&self) {
        self.state.lock().unwrap_or_else(PoisonError::into_inner).1 = true;
        self.changed.notify_all();
    }
}

/// A planner whose first call waits for `gate` and then breaks.
fn waits_then_breaks(gate: &Arc<Gate>) -> PreviewWork {
    let gate = Arc::clone(gate);
    PreviewWork {
        plan: Arc::new(move |job: PlanJob| {
            let mut state = gate.state.lock().unwrap_or_else(PoisonError::into_inner);
            state.0 += 1;
            let first = state.0 == 1;
            gate.changed.notify_all();
            if first {
                let (held, _) = gate
                    .changed
                    .wait_timeout_while(state, DEADLINE, |state| !state.1)
                    .unwrap_or_else(PoisonError::into_inner);
                drop(held);
                panic!("the solver broke");
            }
            drop(state);
            build_planned_frame(job)
        }),
        ..PreviewWork::default()
    }
}

fn frames(sink: &FakeSink, count: usize) -> Vec<(bool, String)> {
    sink.wait_until("the next frame", DEADLINE, |calls| calls.len() >= count)
}

fn flags(list: &Mutex<Vec<bool>>) -> Vec<bool> {
    list.lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[test]
fn a_plan_that_panics_is_named_and_the_next_plan_clears_it() {
    let sink = FakeSink::new();
    let state = SolidPreviewState::with_work(sink.clone(), breaks_on_eight());
    let design = Arc::new(pin_design());

    state.request_replan(replan_request(&design, 7));
    frames(&sink, 1);
    state.request_replan(replan_request(&design, 8));
    let failures = sink.wait_until_failed("the failed plan", DEADLINE, 1);
    assert_eq!(failures[0].generation, 8);
    state.request_redraw(camera_redraw(7, 0.4, (16, 16)));
    frames(&sink, 2);
    state.request_facet_overlay(FacetOverlay::default());
    frames(&sink, 3);
    state.request_replan(replan_request(&design, 9));
    let seen = frames(&sink, 4);

    assert_eq!(flags(&sink.outdated), [false, true, true, false]);
    assert_eq!(flags(&sink.held_over), [false, true, true, false]);
    let statuses: Vec<&str> = seen.iter().map(|(_, status)| status.as_str()).collect();
    let failed = "The picture of this design could not be drawn.";
    assert_eq!(statuses, ["", failed, failed, ""]);
    assert_eq!(sink.failures().len(), 1);
}

#[test]
fn the_background_solves_stone_ends_the_failure() {
    // The stone comes after the failed plan.
    let sink = FakeSink::new();
    let state = SolidPreviewState::with_work(sink.clone(), breaks_on_eight());
    let design = Arc::new(pin_design());
    state.request_replan(replan_request(&design, 8));
    sink.wait_until_failed("the failed plan", DEADLINE, 1);
    state.request_redraw(camera_redraw(8, 0.0, (16, 16)));
    frames(&sink, 1);
    state.request_redraw(camera_redraw(8, 0.4, (16, 16)));
    frames(&sink, 2);
    assert_eq!(flags(&sink.outdated), [false, false]);

    // The stone comes before the plan fails.
    let sink = FakeSink::new();
    let gate = Arc::new(Gate::default());
    let state = SolidPreviewState::with_work(sink.clone(), waits_then_breaks(&gate));
    state.request_replan(replan_request(&design, 8));
    gate.wait_until_entered();
    state.request_redraw(camera_redraw(8, 0.0, (16, 16)));
    frames(&sink, 1);
    gate.open();
    state.request_replan(replan_request(&design, 8));
    frames(&sink, 2);
    assert_eq!(sink.failures(), []);
}

#[test]
fn a_panic_while_drawing_starts_with_clean_tools() {
    let work = PreviewWork {
        draw: Arc::new(
            |state: &mut DrawState, request: RedrawRequest| -> Option<PreviewFrame> {
                let breaks = match &request {
                    RedrawRequest::Planned(planned) => planned.generation == 8,
                    RedrawRequest::Reproject { size, .. } => *size == (17, 17),
                    RedrawRequest::UpdateFacetOverlay(_) => false,
                };
                let frame = state.draw(request);
                assert!(!breaks, "the drawing broke");
                frame
            },
        ),
        ..PreviewWork::default()
    };
    let sink = FakeSink::new();
    let state = SolidPreviewState::with_work(sink.clone(), work);
    let design = Arc::new(pin_design());
    state.request_replan(replan_request(&design, 7));
    frames(&sink, 1);
    state.request_replan(replan_request(&design, 8));
    let failures = sink.wait_until_failed("the failed drawing", DEADLINE, 1);
    assert_eq!(failures[0].generation, 8);
    state.request_replan(replan_request(&design, 9));
    frames(&sink, 2);

    let fresh_sink = FakeSink::new();
    let fresh = SolidPreviewState::new(fresh_sink.clone());
    fresh.request_replan(replan_request(&design, 9));
    frames(&fresh_sink, 1);
    let images = |sink: &FakeSink| {
        sink.images
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
    };
    assert_eq!(images(&sink)[1], images(&fresh_sink)[0]);

    state.request_redraw(camera_redraw(9, 0.4, (17, 17)));
    sink.wait_until_failed("the failed camera redraw", DEADLINE, 2);
    state.request_redraw(camera_redraw(9, 0.4, (16, 16)));
    frames(&sink, 3);
    assert_eq!(sink.failures().len(), 2);
    assert_eq!(flags(&sink.outdated), [false, false, false]);
}

#[test]
fn a_failure_of_an_older_picture_says_nothing() {
    let design = Arc::new(pin_design());

    // A library row takes the picture.
    let sink = FakeSink::new();
    let gate = Arc::new(Gate::default());
    let state = SolidPreviewState::with_work(sink.clone(), waits_then_breaks(&gate));
    state.request_replan(replan_request(&design, 8));
    gate.wait_until_entered();
    let library = PictureSubject::Library { entry_id: 1 };
    state.request_redraw(StoneRedraw {
        subject: library,
        ..camera_redraw(0, 0.0, (16, 16))
    });
    frames(&sink, 1);
    gate.open();
    state.request_replan(ReplanRequest {
        takes_picture: false,
        ..replan_request(&design, 9)
    });
    sink.wait_until_filed("the plan after it", DEADLINE, 1);
    assert_eq!(sink.failures(), []);
    assert_eq!(sink.stamps().last().map(|(_, _, token)| token.subject), Some(library));

    // A newer plan is asked for.
    let sink = FakeSink::new();
    let gate = Arc::new(Gate::default());
    let state = SolidPreviewState::with_work(sink.clone(), waits_then_breaks(&gate));
    state.request_replan(replan_request(&design, 8));
    gate.wait_until_entered();
    state.request_replan(replan_request(&design, 9));
    gate.open();
    frames(&sink, 1);
    assert_eq!(sink.failures(), []);
    assert_eq!(sink.generations(), [9]);

    // The design is replaced.
    let sink = FakeSink::new();
    let gate = Arc::new(Gate::default());
    let state = SolidPreviewState::with_work(sink.clone(), waits_then_breaks(&gate));
    state.request_replan(replan_request(&design, 8));
    gate.wait_until_entered();
    state.bump_generation_floor(9);
    gate.open();
    state.request_replan(replan_request(&design, 9));
    frames(&sink, 1);
    assert_eq!(sink.failures(), []);
    assert_eq!(sink.generations(), [9]);
}

#[test]
fn a_check_that_panics_costs_the_findings_and_not_the_worker() {
    let (told, entered) = mpsc::channel();
    let work = PreviewWork {
        check: Arc::new(
            move |_: &FindingsJob,
                  _: &dyn Fn() -> bool|
                  -> Option<Vec<ManufacturabilityWarning>> {
                let _ = told.send(());
                panic!("the check broke");
            },
        ),
        ..PreviewWork::default()
    };
    let sink = FakeSink::new();
    let state = SolidPreviewState::with_work(sink.clone(), work);
    let design = Arc::new(Design::concave_fixture());
    let look = PanelLook {
        custom: Arc::new(Vec::new()),
        custom_sg: Arc::new(Vec::new()),
    };
    let plan = |generation| ReplanRequest {
        look: Some(look.clone()),
        ..replan_request(&design, generation)
    };

    for (count, generation) in [(1, 7), (2, 8)] {
        state.request_replan(plan(generation));
        frames(&sink, count);
        entered.recv_timeout(DEADLINE).expect("the check ran");
    }
    state.request_replan(plan(9));
    frames(&sink, 3);

    assert_eq!(flags(&sink.outdated), [false, false, false]);
    assert_eq!(sink.failures(), []);
    assert_eq!(*sink.findings.lock().unwrap_or_else(PoisonError::into_inner), 0);
    assert_eq!(
        *sink.panels.lock().unwrap_or_else(PoisonError::into_inner),
        [Some(false); 3]
    );
}
