//! The shared progress throttle, the hook of every counted job, and a sweep reporting its
//! count through it in the Worker.

use std::{
    cell::{Cell, RefCell},
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
};

use pleochroma_cut_core::{FreshDesignSpec, MaterialSelection, PreformSpec};
use pleochroma_editor::{
    EditorSession,
    sweep::{SweepRange, plan_sweep},
};

use super::{
    CancelProbe, FromWorker, PROTOCOL_VERSION, ToWorker, WorkerHandler, WorkerRole,
    jobs::{CancelWatch, JobEnv, ReportGate, job_hook},
};
use crate::solve::{
    JobProgress, SolveRequest, SolveResponse, SweepParams, SweepPlanData, design_to_toml,
};

/// The gate passes a new stage at once and throttles a repeated stage to one report per
/// interval.
#[test]
fn the_report_gate_passes_a_new_stage_and_throttles_the_rest() {
    let gate = ReportGate::<u32>::new();
    assert!(gate.pass(0.0, 0));
    assert!(!gate.pass(50.0, 0));
    assert!(gate.pass(60.0, 1), "a new stage always passes");
    assert!(!gate.pass(100.0, 1));
    assert!(gate.pass(260.0, 1), "200 ms since the last pass");
}

/// The job hook reports throttled progress through the Worker's emit, clamps the
/// fraction, and sets `cancel` once the job's cancel URL is revoked.
#[test]
fn the_job_hook_reports_throttled_progress_and_stops_on_a_revoked_url() {
    const READINGS: [f64; 4] = [0.0, 50.0, 300.0, 450.0];
    let next = Cell::new(0usize);
    let clock = || {
        let value = READINGS[next.get()];
        next.set(next.get() + 1);
        value
    };
    let emitted = RefCell::new(Vec::new());
    let emit = |message: FromWorker| emitted.borrow_mut().push(message);
    let asked = Cell::new(0);
    let probe = |url: &str| {
        assert_eq!(url, "blob:x");
        asked.set(asked.get() + 1);
        if asked.get() == 1 {
            CancelProbe::Live
        } else {
            CancelProbe::Revoked
        }
    };
    let mark = AtomicU64::new(0);
    let cancel = AtomicBool::new(false);
    let env = JobEnv {
        now_ms: &clock,
        emit: &emit,
        watch: Some("blob:x"),
        probe: &probe,
        mark: &mark,
    };
    let watch = CancelWatch::new(Some("blob:x"), &probe, None);
    let hook = job_hook(7, &env, &watch, &cancel);
    let report = |message: &str, fraction: Option<f32>| JobProgress {
        message: message.to_string(),
        fraction,
        stage: 0,
    };

    hook(report("one", Some(0.25)));
    assert!(!cancel.load(Ordering::Relaxed));
    hook(report("two", Some(0.5)));
    assert!(!cancel.load(Ordering::Relaxed));
    hook(report("three", Some(1.5)));
    assert!(
        cancel.load(Ordering::Relaxed),
        "the third report sees the revoked URL"
    );
    hook(report("four", Some(0.75)));
    drop(hook);

    assert_eq!(
        emitted.into_inner(),
        vec![
            FromWorker::Progress {
                job_id: 7,
                message: "one".to_string(),
                fraction: Some(0.25),
            },
            FromWorker::Progress {
                job_id: 7,
                message: "three".to_string(),
                fraction: Some(1.0),
            },
        ]
    );
}

/// The Worker runs an angle sweep through the counted-job hook: one progress report per
/// finished angle, worded by the dialog's running status, with the share done rising.
#[test]
fn an_angle_sweep_streams_its_count() {
    let design = EditorSession::from_template(
        FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::cylinder(96, 1.5, 1.0, 1.5),
        },
        5,
    )
    .design;
    // The Rich Teaching Design's pavilion main over three angles, the current one among
    // them.
    let plan = plan_sweep(
        &design,
        0,
        SweepRange {
            from_deg: 39.0,
            to_deg: 41.0,
            step_deg: 1.0,
        },
    )
    .expect("the rich design's pavilion main sweeps");
    assert_eq!(plan.angles.len(), 3);
    let toml = design_to_toml(&design).expect("encodes");
    let mut handler = WorkerHandler::new();
    let ready = handler.handle(
        ToWorker::Init {
            protocol_version: PROTOCOL_VERSION,
            role: WorkerRole::Solve,
            worker_index: 1,
        },
        &|| 0.0,
    );
    assert!(matches!(ready, Some(FromWorker::Ready { .. })));
    // Each clock reading is 250 ms later, so every finished angle's report passes the
    // 200 ms throttle of the counted-job hook.
    let now = Cell::new(0.0);
    let clock = || {
        now.set(now.get() + 250.0);
        now.get()
    };
    let emitted = RefCell::new(Vec::new());
    let emit = |message: FromWorker| emitted.borrow_mut().push(message);
    let reply = handler.handle_probed(
        ToWorker::Solve {
            job_id: 4,
            design_toml: toml,
            request: SolveRequest::AngleSweep {
                params: SweepParams {
                    plan: SweepPlanData::from(&plan),
                    tilt_average: false,
                },
                custom_materials: Vec::new(),
            },
        },
        &clock,
        &emit,
        &|_| CancelProbe::Live,
    );
    let Some(FromWorker::SolveResult {
        job_id: 4,
        response,
        ..
    }) = reply
    else {
        panic!("expected the sweep's result, got {reply:?}");
    };
    assert!(matches!(*response, SolveResponse::AngleSwept(_)));
    let emitted = emitted.into_inner();
    assert_eq!(emitted.len(), 3, "{emitted:?}");
    let mut fractions = Vec::new();
    for (index, message) in emitted.iter().enumerate() {
        let FromWorker::Progress {
            job_id,
            message,
            fraction,
        } = message
        else {
            panic!("expected progress, got {message:?}");
        };
        assert_eq!(*job_id, 4);
        let done = index + 1;
        assert_eq!(*message, format!("{done} of 3 angles done"));
        fractions.push(fraction.expect("the sweep reports its share"));
    }
    assert_eq!(fractions, vec![1.0_f32 / 3.0, 2.0_f32 / 3.0, 1.0]);
}
