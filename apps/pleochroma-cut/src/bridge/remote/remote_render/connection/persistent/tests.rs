mod closing;
mod live_connection;
mod shared_scene;

use super::{super::route_event, *};
use crate::bridge::{
    export_thread::{SceneSnapshot, scene_state_for_job},
    remote::{remote_render::RemoteRenderRequest, scripted_peer::done},
    render_thread::RenderContext,
};
use glam::Vec3;
use pleochroma_net::{
    SceneState,
    client::Accumulator,
    handshake::{local_build_hash, local_source_hash},
    messages::{
        Backend, ClientMessage, Done, ErrorMsg, FrameHeader, PayloadEncoding, Progress,
        RenderCapability, RequestIntent, Stats, read_control_message,
    },
    radiance,
};
use std::sync::{Mutex, mpsc};

const FIRST_SAMPLE: u32 = 33;
const SAMPLES: u32 = 8;

fn scene_at(scene: &SceneState, id: u16) -> RemoteRenderRequest {
    let mut scene = scene.clone();
    scene.yaw = f32::from(id) / 100.0;
    RemoteRenderRequest {
        worker: WorkerSettings::default(),
        request_id: u32::from(id),
        scene: Arc::new(scene),
        first_sample: FIRST_SAMPLE,
        samples: SAMPLES,
        width: 1,
        height: 1,
        intent: RequestIntent::Interactive,
        display_only: false,
    }
}

fn fixture_welcome() -> Welcome {
    Welcome::new(
        local_build_hash(),
        local_source_hash(),
        Some(RenderCapability {
            backend: Backend::Coordinator {
                workers: 2,
                threads: 2,
                gpus: 0,
            },
            max_pixels: 1,
            min_cadence_ms: 500,
            hdr: false,
        }),
        true,
        true,
        None,
        PayloadEncoding::Raw,
    )
}

fn deliver_frame(current: &mut Option<CurrentRequest>, id: u32, count: u32, pixel: Vec3) {
    let bytes = radiance::encode(&[pixel]);
    let header = FrameHeader::for_payload_sized(id, FIRST_SAMPLE, count, (1, 1), &bytes);
    route_event(current, &StreamEvent::Frame(header), Some(bytes));
}

fn deliver_done(current: &mut Option<CurrentRequest>, id: u32, count: u32) {
    let event = StreamEvent::Done(Done {
        request_id: id,
        cancelled: false,
        stats: Stats {
            samples_done: count,
            requested_cadence_ms: 500,
            effective_cadence_ms: 500,
            reclaimed_samples: 0,
        },
    });
    route_event(current, &event, None);
}

fn dispatch_fixture(
    welcome: &Welcome,
    commands: &ConnectionCommands,
) -> (CurrentRequest, Vec<u8>) {
    let Some(ConnectionCommand::Render(command)) = commands.next(true).unwrap() else {
        panic!("a render should be ready for the scripted worker");
    };
    let mut wire = Vec::new();
    let (current, broken) = send_render(welcome, &mut wire, commands, *command);
    assert!(!broken);
    (current.expect("render started"), wire)
}

/// Delivers the newest request (id 100) frame and done around a stale request's (id 1) late
/// frame and done, and checks that only the newest image lands: the stale frame touches no
/// accumulator, the newest request keeps running until its own done, and the newest updates
/// are exactly its frame and its done.
fn assert_only_the_newest_image_lands(
    connection: &mut Connection,
    newest_accumulator: &Arc<Mutex<Accumulator>>,
    old_accumulator: &Arc<Mutex<Accumulator>>,
    new_updates: &mpsc::Receiver<RemoteUpdate>,
) {
    let pixel = Vec3::new(3.0, 5.0, 7.0);
    deliver_frame(&mut connection.current, 100, SAMPLES, pixel);
    deliver_frame(&mut connection.current, 1, 1, Vec3::splat(500.0));
    deliver_done(&mut connection.current, 1, 1);
    assert!(connection.current.is_some());
    assert_eq!(newest_accumulator.lock().unwrap().samples_done(), 0);
    assert!(new_updates.try_recv().is_err());

    deliver_done(&mut connection.current, 100, SAMPLES);
    assert!(connection.current.is_none());
    let newest = newest_accumulator.lock().unwrap();
    assert_eq!(newest.samples_done(), SAMPLES);
    assert_eq!(newest.buffer(), &[pixel]);
    assert_eq!(old_accumulator.lock().unwrap().buffer(), &[Vec3::ZERO]);
    assert!(matches!(
        new_updates.try_iter().collect::<Vec<_>>().as_slice(),
        [
            RemoteUpdate::Frame {
                request_id: 100,
                samples_done: SAMPLES
            },
            RemoteUpdate::Done {
                request_id: 100,
                cancelled: false
            },
        ]
    ));
}

#[test]
fn outage_burst_finishes_only_the_latest_image_after_cancel_transport_loss() {
    let commands = Arc::new(ConnectionCommands::new(|| true));
    let handle = RemoteConnectionHandle {
        worker: WorkerSettings::default(),
        commands: Arc::clone(&commands),
    };
    let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let scene = scene_state_for_job(&snapshot, 1, 1);
    let welcome = fixture_welcome();
    let mut connection = Connection::new();

    let (old_tx, old_updates) = mpsc::channel();
    let old_accumulator = Arc::new(Mutex::new(Accumulator::new(1, 1)));
    let old = handle
        .render(
            scene_at(&scene, 1),
            Arc::clone(&old_accumulator),
            move |event| {
                old_tx.send(event).unwrap();
            },
        )
        .unwrap();
    connection.current = Some(dispatch_fixture(&welcome, &commands).0);
    assert!(matches!(
        old_updates.try_recv().unwrap(),
        RemoteUpdate::Connected { request_id: 1, .. }
    ));

    // The script's writer disappears while the request is current. The old cancel
    // and subsequent camera events are queued until the connection loop can resume.
    old.cancel();
    for id in 2..100 {
        let replaced = handle
            .render(
                scene_at(&scene, id),
                Arc::new(Mutex::new(Accumulator::new(1, 1))),
                |_| panic!("skipped renders never start"),
            )
            .unwrap();
        replaced.cancel();
    }
    let newest_accumulator = Arc::new(Mutex::new(Accumulator::new(1, 1)));
    let (new_tx, new_updates) = mpsc::channel();
    let _newest = handle
        .render(
            scene_at(&scene, 100),
            Arc::clone(&newest_accumulator),
            move |event| {
                new_tx.send(event).unwrap();
            },
        )
        .unwrap();

    for expected in 1..100 {
        let Some(ConnectionCommand::Cancel { request_id }) = commands.next(true).unwrap() else {
            panic!("ordered cancel for request {expected} should precede the newest render");
        };
        assert_eq!(request_id, expected);
        connection.cancel_request(request_id);
    }
    assert!(connection.current.is_none());
    assert!(matches!(
        old_updates.try_recv().unwrap(),
        RemoteUpdate::Failed { request_id: 1, .. }
    ));
    assert!(old_updates.try_recv().is_err());

    let (current, wire) = dispatch_fixture(&welcome, &commands);
    connection.current = Some(current);
    let mut input = wire.as_slice();
    let ClientMessage::RenderRequest(sent) = read_control_message(&mut input).unwrap() else {
        panic!("the recovered writer should receive one render request");
    };
    assert_eq!(sent.request_id, 100);
    assert_eq!(sent.scene.yaw.to_bits(), 1.0_f32.to_bits());
    assert_eq!(input, [] as [u8; 0]);
    assert!(commands.next(true).unwrap().is_none());

    assert!(matches!(
        new_updates.try_recv().unwrap(),
        RemoteUpdate::Connected {
            request_id: 100,
            ..
        }
    ));
    assert_only_the_newest_image_lands(
        &mut connection,
        &newest_accumulator,
        &old_accumulator,
        &new_updates,
    );
}

#[test]
fn a_live_picture_over_the_limit_is_not_sent() {
    let commands = Arc::new(ConnectionCommands::new(|| true));
    let handle = RemoteConnectionHandle {
        worker: WorkerSettings::default(),
        commands: Arc::clone(&commands),
    };
    let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let mut request = scene_at(&scene_state_for_job(&snapshot, 2, 1), 1);
    request.width = 2;

    let (tx, updates) = mpsc::channel();
    let _render = handle
        .render(
            request,
            Arc::new(Mutex::new(Accumulator::new(2, 1))),
            move |event| {
                tx.send(event).unwrap();
            },
        )
        .unwrap();
    let Some(ConnectionCommand::Render(command)) = commands.next(true).unwrap() else {
        panic!("a render should be ready");
    };
    let mut wire = Vec::new();
    let (current, broken) = send_render(&fixture_welcome(), &mut wire, &commands, *command);

    assert!(current.is_none());
    assert!(!broken);
    assert_eq!(wire, [] as [u8; 0]);
    let seen = updates.try_iter().collect::<Vec<_>>();
    assert!(
        matches!(
            seen.as_slice(),
            [
                RemoteUpdate::Connected { .. },
                RemoteUpdate::Failed { request_id: 1, message, .. },
            ] if message == "the coordinator does not take a picture of 2 x 1 pixels"
        ),
        "{seen:?}"
    );
}

/// The connection thread names the refusal of a scene the coordinator cannot render.
#[test]
fn a_live_request_the_coordinator_cannot_render_fails_with_the_refusal() {
    use crate::bridge::remote::guard::RemoteRefusal;
    use pleochroma::optics::materials::{GemMaterial, ametrine_zoning};
    let commands = Arc::new(ConnectionCommands::new(|| true));
    let handle = RemoteConnectionHandle {
        worker: WorkerSettings::default(),
        commands: Arc::clone(&commands),
    };
    let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let mut scene = scene_state_for_job(&snapshot, 1, 1);
    scene.material = GemMaterial::diamond().with_zoning(ametrine_zoning());

    let (tx, updates) = mpsc::channel();
    let _render = handle
        .render(
            scene_at(&scene, 1),
            Arc::new(Mutex::new(Accumulator::new(1, 1))),
            move |event| {
                tx.send(event).unwrap();
            },
        )
        .unwrap();
    let Some(ConnectionCommand::Render(command)) = commands.next(true).unwrap() else {
        panic!("a render should be ready");
    };
    let mut wire = Vec::new();
    let (current, broken) = send_render(&fixture_welcome(), &mut wire, &commands, *command);

    assert!(current.is_none());
    assert!(!broken);
    assert_eq!(wire, [] as [u8; 0]);
    let seen = updates.try_iter().collect::<Vec<_>>();
    assert!(
        matches!(
            seen.as_slice(),
            [
                RemoteUpdate::Connected { .. },
                RemoteUpdate::Failed {
                    cause: FailureCause::Refused(RemoteRefusal::NoZoningSupport),
                    ..
                },
            ]
        ),
        "{seen:?}"
    );
}

#[test]
fn broken_cancel_retires_the_request_and_reports_the_error() {
    let (output, updates) = mpsc::channel();
    let mut current = Some(CurrentRequest {
        request_id: 23,
        accumulator: Arc::new(std::sync::Mutex::new(
            pleochroma_net::client::Accumulator::new(1, 1),
        )),
        on_update: Box::new(move |update| output.send(update).unwrap()),
        coordinator_frame: None,
        cancel_requested: false,
        asset: AssetAsk::default(),
    });
    assert!(!cancel_current_with(&mut current, |id| {
        assert_eq!(id, 23);
        Err("The connection was interrupted.".into())
    }));
    assert!(current.is_none());
    assert!(matches!(updates.try_recv().unwrap(), RemoteUpdate::Failed {
        request_id: 23, message, ..
    } if message == "The connection was interrupted."));
    assert!(cancel_current_with(&mut current, |_| panic!(
        "request is already retired"
    )));
}

#[test]
fn a_cancelled_or_broken_live_request_speaks_of_the_coordinator() {
    let (output, updates) = mpsc::channel();
    let mut connection = Connection::new();
    connection.current = Some(CurrentRequest {
        request_id: 23,
        accumulator: Arc::new(Mutex::new(Accumulator::new(1, 1))),
        on_update: Box::new(move |update| output.send(update).unwrap()),
        coordinator_frame: None,
        cancel_requested: false,
        asset: AssetAsk::default(),
    });
    connection.cancel();
    assert!(matches!(
        updates.try_recv(),
        Ok(RemoteUpdate::Failed { request_id: 23, message, .. })
            if message == "The connection to the coordinator closed during the cancel."
    ));
}

#[test]
fn a_refused_live_thread_is_an_error_and_the_next_start_works() {
    let fault = crate::harness_support::refuse_next_thread("live-remote");
    let refused = spawn_remote_connection(WorkerSettings::default(), || true);
    assert!(refused.is_err());
    assert!(fault.reached());
    spawn_remote_connection(WorkerSettings::default(), || true).expect("the next start");
}

#[test]
fn a_panicking_connection_body_still_closes_its_commands() {
    let commands = ConnectionCommands::new(|| true);
    serve(&commands, || panic!("boom"));
    assert!(!commands.is_open());
}

/// The entry of a request whose cancel was written at `cancel_sent_at`.
const fn owed(request_id: u32, cancel_sent_at: Option<Instant>) -> Owed {
    Owed {
        request_id,
        max_payload: 0,
        cancel_sent_at,
    }
}

#[test]
fn a_late_confirmation_gets_a_new_connection() {
    let t0 = Instant::now();
    let cancelled = VecDeque::from([owed(1, Some(t0))]);
    let secs = Duration::from_secs;
    assert!(keeps_transport(&cancelled, t0 + secs(1)));
    assert!(keeps_transport(&cancelled, t0 + secs(2)));
    assert!(!keeps_transport(
        &cancelled,
        t0 + secs(2) + Duration::from_millis(1)
    ));
    let later = t0 + secs(3600);
    assert!(keeps_transport(&VecDeque::from([owed(1, None)]), later));
    assert!(keeps_transport(&VecDeque::new(), later));
    let second_only = VecDeque::from([owed(1, None), owed(2, Some(t0))]);
    assert!(keeps_transport(&second_only, later));
}

#[test]
fn a_terminal_event_ends_its_request_and_all_older_ones() {
    let list = || VecDeque::from([owed(1, None), owed(2, None), owed(3, None)]);
    let ids = |owed: &VecDeque<Owed>| owed.iter().map(|o| o.request_id).collect::<Vec<_>>();
    let error = |request_id| {
        StreamEvent::Error(ErrorMsg {
            code: 9,
            message: "boom".into(),
            request_id,
        })
    };

    let mut ended = list();
    assert!(settle_owed(&mut ended, &done(1, 0, false)));
    assert_eq!(ids(&ended), [2, 3]);
    assert!(settle_owed(&mut ended, &done(2, 0, false)));
    assert_eq!(ids(&ended), [3]);
    assert!(settle_owed(&mut ended, &error(Some(3))));
    assert!(ended.is_empty());

    let mut kept = list();
    let progress = StreamEvent::Progress(Progress {
        request_id: 1,
        samples_done: 1,
        rows_done: 0,
    });
    for event in [error(None), done(9, 0, false), progress] {
        assert!(!settle_owed(&mut kept, &event));
        assert_eq!(ids(&kept), [1, 2, 3]);
    }
}

#[test]
fn a_cancel_that_is_never_confirmed_ends_the_connection_also_without_a_current_request() {
    let t0 = Instant::now();
    let cancelled = VecDeque::from([owed(1, Some(t0))]);
    let limit = Duration::from_secs(10);
    let over = limit + Duration::from_millis(1);
    assert_eq!(overdue_cancel(&cancelled, t0 + limit), None);
    assert_eq!(overdue_cancel(&cancelled, t0 + over), Some(over));
    assert_eq!(overdue_cancel(&VecDeque::from([owed(1, None)]), t0 + over), None);
    assert_eq!(overdue_cancel(&VecDeque::new(), t0 + over), None);

    // One hour old, or just overdue on a machine that has not run that long.
    let old = t0
        .checked_sub(Duration::from_secs(3600))
        .or_else(|| t0.checked_sub(Duration::from_secs(11)))
        .expect("the clock has run for 11 s");
    let mut connection = Connection::new();
    connection.owed.push_back(owed(1, Some(old)));
    connection.read_event(&ConnectionCommands::new(|| true), Duration::from_secs(8));
    assert!(connection.owed.is_empty());
}
