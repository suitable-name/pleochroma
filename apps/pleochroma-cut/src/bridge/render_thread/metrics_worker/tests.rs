use super::*;
use crate::harness_support::refuse_next_thread;
use std::thread;

fn pending(first_queued: Instant, last_changed: Instant) -> Pending {
    Pending {
        request: Request {
            id: 0,
            planes: Arc::new(Vec::new()),
            tools: Arc::new(Vec::new()),
            finishes: Arc::new(Vec::new()),
            planes_hash: 0,
            finishes_hash: 0,
            material: GemMaterial::diamond(),
            own_material: None,
            pose: [0.0; 4],
            table_up: false,
            lighting_preset: LightingPreset::RingLights,
            env_map: None,
            env_name: Arc::from(""),
            env_rotation: EnvRotation::IDENTITY,
            head_shadow_deg: pleochroma::optics::raytracer::DEFAULT_HEAD_SHADOW_DEG,
        },
        first_queued,
        last_changed,
    }
}

/// The real worker thread wakes the render loop with the evaluation it publishes. Fails
/// without the wake: the wait never ends.
#[test]
fn a_published_evaluation_wakes_the_render_loop() {
    let wake: Arc<LoopWake> = Arc::default();
    let mut worker = MetricsWorker::new(Arc::clone(&wake));
    let seen = wake.epoch();
    worker.request(
        &Arc::new(Vec::new()),
        &Arc::new(Vec::new()),
        &GemMaterial::diamond(),
        [0.1, 0.2, 0.3, 0.4],
        LightingPreset::RingLights,
        None,
    );
    let (woken, wait) = std::sync::mpsc::channel();
    thread::spawn(move || {
        wake.wait_after(seen);
        let _ = woken.send(());
    });
    wait.recv_timeout(Duration::from_secs(120))
        .expect("the evaluation wakes the loop");
    assert_eq!(worker.latest().0, 1);
}

/// A refused start is a visible answer, and the next request that asks for something new
/// starts the thread. Fails when a refusal publishes nothing or is never tried again.
#[test]
fn a_refused_metrics_thread_is_told_and_started_again() {
    let wake: Arc<LoopWake> = Arc::default();
    let mut worker = MetricsWorker::new(Arc::clone(&wake));
    let fault = refuse_next_thread("metrics");
    let ask = |worker: &mut MetricsWorker, light_pitch: f32| {
        worker.request(
            &Arc::new(Vec::new()),
            &Arc::new(Vec::new()),
            &GemMaterial::diamond(),
            [0.1, 0.2, 0.3, light_pitch],
            LightingPreset::RingLights,
            None,
        );
    };
    let told = |worker: &MetricsWorker| {
        let (version, figures) = worker.latest();
        (
            version,
            figures.request,
            figures.failure.as_deref().map(str::to_owned),
            worker.queued_request(),
        )
    };
    let refused = (
        1,
        1,
        Some("The figures wait for a free worker thread.".to_owned()),
        Some(1),
    );

    let before = wake.epoch();
    ask(&mut worker, 0.4);
    assert!(fault.reached());
    assert_eq!(told(&worker), refused);
    assert_eq!(wake.epoch(), before + 1);

    ask(&mut worker, 0.4);
    assert_eq!(told(&worker), refused, "the equal request changes nothing");
    assert_eq!(wake.epoch(), before + 1);

    let seen = wake.epoch();
    ask(&mut worker, 0.5);
    let (woken, wait) = std::sync::mpsc::channel();
    thread::spawn(move || {
        wake.wait_after(seen);
        let _ = woken.send(());
    });
    wait.recv_timeout(Duration::from_secs(120))
        .expect("the started thread answers");
    let (version, figures) = worker.latest();
    assert_eq!((version, figures.request), (2, 2));
    assert_eq!(figures.failure, None);
}

/// A pose that is not a number is queued once: queued on every frame, each result would wake
/// a parked loop into queuing the next. Fails when the poses are compared as numbers.
#[test]
fn a_pose_that_is_not_a_number_is_queued_once() {
    let (mut worker, _publisher) = MetricsWorker::without_thread(Arc::default());
    let planes = Arc::new(Vec::new());
    let tools = Arc::new(Vec::new());
    let pose = [f32::NAN, 0.2, 0.3, 0.4];
    let mut queue = || {
        worker.request(
            &planes,
            &tools,
            &GemMaterial::diamond(),
            pose,
            LightingPreset::RingLights,
            None,
        );
        worker.shared.lock().pending.take().is_some()
    };
    assert!(queue(), "the first request");
    assert!(!queue(), "the same pose again");
}

/// A camera change schedules one pose and a repeated input none; each scheduled pose
/// gives the figures of the pose entry point and nothing beside them, and a closed worker
/// hands out no further work. The evaluation carries no tilt profile to compute.
#[test]
fn a_view_change_traces_no_unused_profile() {
    use pleochroma::{
        color::metrics::{FinishedStone, evaluate_gem_optical_metrics_finished},
        geometry::cuts::StandardGemCuts,
    };
    let (mut worker, _publisher) = MetricsWorker::without_thread(Arc::default());
    let planes = Arc::new(StandardGemCuts::standard_round_brilliant());
    let tools = Arc::new(Vec::new());
    let diamond = GemMaterial::diamond();
    let preset = LightingPreset::RingLights;
    let mut evaluator = Evaluator::new();
    let mut scheduled = 0;
    for (pose, total) in [
        ([0.1, 0.9, 0.85, 0.95], 1),
        ([0.1, 0.9, 0.85, 0.95], 1),
        ([0.4, 1.2, 0.85, 0.95], 2),
    ] {
        worker.request(&planes, &tools, &diamond, pose, preset, None);
        // Taken at once, as the thread does once a request is due.
        let due = worker.shared.lock().pending.take();
        if let Some(Pending { request, .. }) = due {
            scheduled += 1;
            let evaluated = evaluator.evaluate(&request);
            let direct = evaluate_gem_optical_metrics_finished(
                FinishedStone::polished(StoneGeometry::planes_only(&planes)),
                &diamond,
                pose[0],
                pose[1],
                preset.studio(1.0, pose[2], pose[3]),
            );
            assert_eq!(format!("{:?}", evaluated.metrics), format!("{direct:?}"));
        }
        assert_eq!(scheduled, total, "{pose:?}");
    }

    worker.request(&planes, &tools, &diamond, [0.5; 4], preset, None);
    let shared = Arc::clone(&worker.shared);
    drop(worker);
    assert!(shared.next_due().is_none(), "closed: nothing more");
}

/// Each published result goes to the window once, however often the loop asks and wherever
/// the camera has moved to meanwhile. Fails when a camera move alone sends figures, when a
/// published result is not sent or sent twice, or when one is sent around a cycle in flight.
#[test]
fn a_camera_move_sends_no_figures_again() {
    let (mut worker, publisher) = MetricsWorker::without_thread(Arc::default());
    let planes = Arc::new(Vec::new());
    let tools = Arc::new(Vec::new());
    let mut pushed_version = 0;
    let mut sent = Vec::new();
    // the camera pitch asked for, the request published then, whether the UI is idle
    let rows = [
        (0.2, None, true),
        (0.2, Some(1), false),
        (0.2, None, true),
        (0.2, None, true),
        (0.9, None, true),
        (0.9, Some(2), true),
        (0.5, None, true),
    ];
    for (pitch, arriving, ui_idle) in rows {
        worker.request(
            &planes,
            &tools,
            &GemMaterial::diamond(),
            [0.1, pitch, 0.3, 0.4],
            LightingPreset::RingLights,
            None,
        );
        if let Some(request) = arriving {
            publisher.publish(&ViewFigures {
                request,
                ..NOT_YET_EVALUATED
            });
        }
        push_figures_if_due(worker.latest(), &mut pushed_version, ui_idle, |figures| {
            sent.push(figures.request);
        });
    }
    assert_eq!(sent, [1, 2]);
}

/// The Doubling figure goes from the worker's end through the shared state into the payload
/// of the window's callback.
#[test]
fn the_doubling_figure_reaches_the_window_callback() {
    let (worker, publisher) = MetricsWorker::without_thread(Arc::default());
    let mut figures = NOT_YET_EVALUATED;
    figures.metrics.doubling_arcmin = 3.5;
    publisher.publish(&figures);

    let latest = worker.latest();
    assert_eq!(latest.0, 1);
    let mut seen = None;
    assert!(push_figures_if_due(latest, &mut 0, true, |pushed| {
        seen = Some(pushed.metrics.doubling_arcmin.to_bits());
    }));
    assert_eq!(seen, Some(3.5f32.to_bits()));
}

#[test]
fn a_settled_request_starts_after_the_debounce() {
    let t0 = Instant::now();
    assert_eq!(pending(t0, t0).due_at(true), t0 + DEBOUNCE);
}

#[test]
fn a_request_that_keeps_changing_starts_no_later_than_the_max_defer() {
    let t0 = Instant::now();
    let last_changed = t0 + MAX_DEFER;
    assert_eq!(pending(t0, last_changed).due_at(true), t0 + MAX_DEFER);
}

#[test]
fn the_first_request_starts_immediately() {
    let t0 = Instant::now();
    assert_eq!(pending(t0, t0 + DEBOUNCE).due_at(false), t0);
}

#[test]
fn an_unchanged_request_is_not_queued_twice() {
    let mut worker = worker_for_tests();
    let planes = Arc::new(Vec::new());
    let tools = Arc::new(Vec::new());
    let material = GemMaterial::diamond();
    let pose = [0.1, 0.2, 0.3, 0.4];
    let preset = LightingPreset::RingLights;

    worker.request(&planes, &tools, &material, pose, preset, None);
    assert_eq!(
        worker.queued_request(),
        Some(1),
        "the first request must queue"
    );

    worker.request(&planes, &tools, &material, pose, preset, None);
    assert_eq!(
        worker.queued_request(),
        Some(1),
        "identical inputs must not re-queue"
    );

    worker.request(
        &planes,
        &tools,
        &material,
        [0.1, 0.2, 0.3, 0.5],
        preset,
        None,
    );
    assert_eq!(
        worker.queued_request(),
        Some(2),
        "a changed light pose must re-queue"
    );

    worker.request(
        &planes,
        &tools,
        &material,
        [0.1, 0.2, 0.3, 0.5],
        LightingPreset::LightTent,
        None,
    );
    assert_eq!(
        worker.queued_request(),
        Some(3),
        "a changed lighting preset must re-queue"
    );

    let map = Arc::new(EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]));
    worker.request(
        &planes,
        &tools,
        &material,
        [0.1, 0.2, 0.3, 0.5],
        LightingPreset::LightTent,
        Some(&map),
    );
    assert_eq!(
        worker.queued_request(),
        Some(4),
        "a loaded HDR map must re-queue"
    );

    let cut = Arc::new(vec![ToolPrimitive::ball(
        glam::Vec3::new(0.0, 0.3, 0.0),
        0.1,
    )]);
    worker.request(
        &planes,
        &cut,
        &material,
        [0.1, 0.2, 0.3, 0.5],
        LightingPreset::LightTent,
        Some(&map),
    );
    assert_eq!(
        worker.queued_request(),
        Some(5),
        "adding a concave tool changes the stone, so the metrics must be re-evaluated"
    );
}

/// Turning the HDR map (or, with the map following the camera, orbiting) changes the
/// radiance the figures are scored under, so it re-queues.
#[test]
fn a_turned_map_requeues_the_metrics() {
    let mut worker = MetricsWorker::without_thread(Arc::default()).0;
    let planes = Arc::new(Vec::new());
    let tools = Arc::new(Vec::new());
    let material = GemMaterial::diamond();
    let map = Arc::new(EnvironmentMap::uniform(4, 2, [1.0, 1.0, 1.0]));
    let mut ask = |rotation: EnvRotation| {
        worker.request_with_head_shadow(
            SharedGeometry {
                planes: &planes,
                tools: &tools,
                finishes: &[],
                own_material: None,
            },
            &material,
            [0.1, 0.2, 0.3, 0.4],
            LightingPreset::RingLights,
            Some(ViewMap {
                map: &map,
                rotation,
                source: None,
            }),
            pleochroma::optics::raytracer::DEFAULT_HEAD_SHADOW_DEG,
        );
        worker.queued_request()
    };
    assert_eq!(ask(EnvRotation::IDENTITY), Some(1));
    assert_eq!(ask(EnvRotation::IDENTITY), Some(1), "same map, no re-queue");
    assert_eq!(
        ask(EnvRotation::from_yaw(0.7)),
        Some(2),
        "a turned map must re-queue"
    );
}

fn worker_for_tests() -> MetricsWorker {
    MetricsWorker::without_thread(Arc::default()).0
}

/// The frosted facets and the frosted girdle are part of the stone the figures describe:
/// editing them re-queues the evaluation, an unchanged list does not.
#[test]
fn a_frosting_change_requeues_the_metrics() {
    let mut worker = worker_for_tests();
    let planes = Arc::new(Vec::new());
    let tools = Arc::new(Vec::new());
    let material = GemMaterial::diamond();
    let pose = [0.1, 0.2, 0.3, 0.4];
    let preset = LightingPreset::RingLights;
    let ask = |worker: &mut MetricsWorker, finishes: &[FacetFinish]| {
        worker.request_finished(
            SharedGeometry {
                planes: &planes,
                tools: &tools,
                finishes,
                own_material: None,
            },
            &material,
            pose,
            preset,
            None,
        );
        worker.queued_request()
    };

    assert_eq!(
        ask(&mut worker, &[]),
        Some(1),
        "the first request must queue"
    );
    assert_eq!(
        ask(&mut worker, &[]),
        Some(1),
        "the same polished stone must not re-queue"
    );
    assert_eq!(
        ask(&mut worker, &[FacetFinish::Polished, FacetFinish::Polished]),
        Some(1),
        "an all-polished list is the polished stone"
    );

    assert_eq!(
        ask(&mut worker, &[FacetFinish::Frosted]),
        Some(2),
        "frosting a facet must re-queue"
    );
    assert_eq!(
        ask(&mut worker, &[FacetFinish::Frosted]),
        Some(2),
        "the same frosting must not re-queue"
    );
    assert_eq!(
        worker
            .shared
            .lock()
            .pending
            .as_ref()
            .map(|pending| pending.request.finishes.to_vec()),
        Some(vec![FacetFinish::Frosted]),
        "the queued request carries the finish list the numbers are scored on"
    );

    assert_eq!(
        ask(&mut worker, &[FacetFinish::Polished, FacetFinish::Frosted]),
        Some(3),
        "frosting another facet must re-queue"
    );
    assert_eq!(
        ask(&mut worker, &[]),
        Some(4),
        "removing the frosting must re-queue"
    );
}

/// An idle request of the same stone content hashes nothing and
/// queues nothing again; a changed finish list, plane set or tool set hashes anew and
/// re-queues, and another material re-queues without rehashing the unchanged stone.
#[test]
fn a_repeated_request_of_one_stone_hashes_nothing() {
    use pleochroma::geometry::cuts::StandardGemCuts;
    let mut worker = worker_for_tests();
    let planes = Arc::new(StandardGemCuts::standard_round_brilliant());
    let tools = Arc::new(Vec::new());
    let diamond = GemMaterial::diamond();
    let ruby = GemMaterial::ruby();
    let pose = [0.1, 0.2, 0.3, 0.4];
    let preset = LightingPreset::RingLights;
    let ask = |worker: &mut MetricsWorker,
               planes: &Arc<Vec<GpuFacetPlane>>,
               tools: &Arc<Vec<ToolPrimitive>>,
               material: &GemMaterial,
               finishes: &[FacetFinish]| {
        worker.request_with_head_shadow(
            SharedGeometry {
                planes,
                tools,
                finishes,
                own_material: None,
            },
            material,
            pose,
            preset,
            None,
            pleochroma::optics::raytracer::DEFAULT_HEAD_SHADOW_DEG,
        );
    };
    let queued = |worker: &MetricsWorker| worker.shared.lock().pending.is_some();
    let clear = |worker: &MetricsWorker| {
        worker.shared.lock().pending = None;
    };

    ask(&mut worker, &planes, &tools, &diamond, &[]);
    assert_eq!(worker.hashes(), 1, "the first request hashes the stone");
    assert!(queued(&worker), "the first request queues");
    clear(&worker);
    ask(&mut worker, &planes, &tools, &diamond, &[]);
    assert_eq!(
        worker.hashes(),
        1,
        "an idle request of the same stone hashes nothing"
    );
    assert!(!queued(&worker), "and queues nothing again");

    ask(
        &mut worker,
        &planes,
        &tools,
        &diamond,
        &[FacetFinish::Frosted],
    );
    assert_eq!(
        worker.hashes(),
        2,
        "another finish list hashes the stone anew"
    );
    assert!(queued(&worker), "a frosting change re-queues");
    clear(&worker);
    ask(
        &mut worker,
        &planes,
        &tools,
        &diamond,
        &[FacetFinish::Frosted],
    );
    assert_eq!(
        worker.hashes(),
        2,
        "the same frosted stone hashes nothing again"
    );
    assert!(!queued(&worker), "and queues nothing again");

    ask(&mut worker, &planes, &tools, &ruby, &[FacetFinish::Frosted]);
    assert!(queued(&worker), "another material re-queues");
    assert_eq!(
        worker.hashes(),
        2,
        "another material does not change the stone content hashed"
    );

    let emerald = Arc::new(StandardGemCuts::emerald_cut());
    ask(&mut worker, &emerald, &tools, &ruby, &[]);
    assert_eq!(
        worker.hashes(),
        3,
        "another plane set hashes the stone anew"
    );
    assert!(queued(&worker), "another plane set re-queues");
    clear(&worker);

    let cut = Arc::new(vec![ToolPrimitive::ball(
        glam::Vec3::new(0.0, 0.3, 0.0),
        0.1,
    )]);
    ask(&mut worker, &emerald, &cut, &ruby, &[]);
    assert_eq!(worker.hashes(), 4, "another tool set hashes the stone anew");
    assert!(queued(&worker), "another tool set re-queues");
}
