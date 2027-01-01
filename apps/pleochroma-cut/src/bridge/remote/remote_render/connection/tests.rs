use super::{super::types::RemoteUpdate, *};

mod liveness;
mod worker_error;

// ---- `route_event`: the stale-response filtering a persistent connection needs --
//
// No socket involved -- `route_event` only ever touches `Option<CurrentRequest>`
// and a decoded `StreamEvent`, so this exercises the actual correctness mechanism
// (`Accumulator::apply`'s epoch check, driven the same way `dispatch_render` drives
// it for a real connection) without a live `pleochroma-worker`.

use glam::Vec3;
use pleochroma_net::{
    client::Accumulator,
    messages::{Done, ErrorMsg, FrameHeader, Progress, Stats},
    radiance,
};

/// Builds a [`CurrentRequest`] whose accumulator has already begun `request_id`'s
/// epoch (mirrors exactly what [`dispatch_render`] does right before sending the
/// request on the wire), plus a shared `Vec` every [`RemoteUpdate`] its `on_update`
/// receives is recorded into, so tests can assert on what was (or wasn't) reported.
fn current_request(
    request_id: u32,
    width: u32,
    height: u32,
) -> (CurrentRequest, Arc<Mutex<Vec<RemoteUpdate>>>) {
    let mut acc = Accumulator::new(width, height);
    acc.begin_request(request_id);
    let updates = Arc::new(Mutex::new(Vec::new()));
    let updates_for_closure = Arc::clone(&updates);
    let on_update = Box::new(move |u: RemoteUpdate| {
        updates_for_closure
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(u);
    });
    (
        CurrentRequest {
            request_id,
            accumulator: Arc::new(Mutex::new(acc)),
            on_update,
            coordinator_frame: None,
            cancel_requested: false,
            asset: AssetAsk::default(),
        },
        updates,
    )
}

fn coordinator_request() -> (CurrentRequest, Arc<Mutex<Vec<RemoteUpdate>>>) {
    use pleochroma_net::messages::{Backend, TransferMode};

    let (mut current, updates) = current_request(7, 1, 1);
    current
        .accumulator
        .lock()
        .unwrap()
        .begin_request_for_range(7, 33, 8);
    let mut config = crate::settings::WorkerSettings::default().stream_config(500, 1, 1);
    current.coordinator_frame = CoordinatorFrame::for_render(
        &Backend::Coordinator {
            workers: 2,
            threads: 2,
            gpus: 0,
        },
        &mut config,
        33,
        8,
    );
    assert_eq!(config.transfer_mode, TransferMode::FinalOnly);
    assert!(config.preview.is_none());
    (current, updates)
}

fn coordinator_pixels(current: &mut Option<CurrentRequest>, first: u32, samples: u32) {
    let bytes = radiance::as_bytes(&[Vec3::splat(samples as f32)]).to_vec();
    let event = StreamEvent::Frame(FrameHeader::for_payload_sized(
        7,
        first,
        samples,
        (1, 1),
        &bytes,
    ));
    route_event(current, &event, Some(bytes));
}

fn coordinator_done(cancelled: bool, samples_done: u32) -> StreamEvent {
    StreamEvent::Done(Done {
        request_id: 7,
        cancelled,
        stats: Stats {
            samples_done,
            requested_cadence_ms: 500,
            effective_cadence_ms: 500,
            reclaimed_samples: 0,
        },
    })
}

#[test]
fn coordinator_live_samples_become_visible_only_after_full_acknowledgement() {
    let (request, updates) = coordinator_request();
    let accumulator = Arc::clone(&request.accumulator);
    let mut current = Some(request);
    coordinator_pixels(&mut current, 33, 8);
    assert_eq!(accumulator.lock().unwrap().samples_done(), 0);
    assert!(updates.lock().unwrap().is_empty());

    route_event(&mut current, &coordinator_done(false, 8), None);
    assert!(current.is_none());
    let acc = accumulator.lock().unwrap();
    assert_eq!(acc.samples_done(), 8);
    assert_eq!(acc.buffer(), &[Vec3::splat(8.0)]);
    assert!(matches!(
        updates.lock().unwrap().as_slice(),
        [
            RemoteUpdate::Frame {
                samples_done: 8,
                ..
            },
            RemoteUpdate::Done {
                cancelled: false,
                ..
            }
        ]
    ));
}

#[test]
fn coordinator_live_rejects_reversed_partial_or_duplicate_deltas() {
    for frames in [
        &[(37, 4), (33, 4)][..],
        &[(33, 4), (33, 4)],
        &[(33, 8), (33, 8)],
    ] {
        let (request, updates) = coordinator_request();
        let accumulator = Arc::clone(&request.accumulator);
        let mut current = Some(request);
        for &(first, count) in frames {
            coordinator_pixels(&mut current, first, count);
        }
        route_event(&mut current, &coordinator_done(false, 8), None);
        let acc = accumulator.lock().unwrap();
        assert_eq!(acc.samples_done(), 0);
        assert_eq!(acc.buffer(), &[Vec3::ZERO]);
        assert!(matches!(
            updates.lock().unwrap().as_slice(),
            [RemoteUpdate::Failed { .. }]
        ));
    }
}

#[test]
fn coordinator_live_discards_an_unacknowledged_full_frame_on_either_cancel() {
    for local_cancel in [false, true] {
        let (mut request, updates) = coordinator_request();
        request.cancel_requested = local_cancel;
        let accumulator = Arc::clone(&request.accumulator);
        let mut current = Some(request);
        coordinator_pixels(&mut current, 33, 8);
        route_event(&mut current, &coordinator_done(true, 8), None);
        assert_eq!(accumulator.lock().unwrap().samples_done(), 0);
        if local_cancel {
            assert!(matches!(
                updates.lock().unwrap().as_slice(),
                [RemoteUpdate::Done {
                    cancelled: true,
                    ..
                }]
            ));
        } else {
            assert!(matches!(
                updates.lock().unwrap().as_slice(),
                [RemoteUpdate::Failed { .. }]
            ));
        }
    }
}

#[test]
fn route_event_with_no_current_request_is_a_harmless_no_op() {
    let mut current: Option<CurrentRequest> = None;
    let event = StreamEvent::Progress(Progress {
        request_id: 1,
        samples_done: 5,
        rows_done: 0,
    });
    route_event(&mut current, &event, None); // must not panic
    assert!(current.is_none());
}

/// The update of a heartbeat carries the event's image rows.
#[test]
fn a_heartbeats_update_carries_its_rows() {
    let event = StreamEvent::Progress(Progress {
        request_id: 1,
        samples_done: 7,
        rows_done: 3,
    });
    let update = to_remote_update(1, &event, ApplyOutcome::Progress { samples_done: 7 });
    assert!(
        matches!(
            update,
            Some(RemoteUpdate::Progress {
                request_id: 1,
                samples_done: 7,
                rows_done: 3
            })
        ),
        "{update:?}"
    );
}

#[test]
fn route_event_applies_a_matching_frame_and_reports_it() {
    let (cur, updates) = current_request(1, 2, 2);
    let mut current = Some(cur);
    let bytes = radiance::encode(&[Vec3::splat(1.0); 4]);
    let header = FrameHeader::for_payload_sized(1, 0, 3, (2, 2), &bytes);

    route_event(&mut current, &StreamEvent::Frame(header), Some(bytes));

    assert!(current.is_some(), "a FRAME is never terminal");
    assert!(matches!(
        updates.lock().unwrap()[..],
        [RemoteUpdate::Frame {
            request_id: 1,
            samples_done: 3
        }]
    ));
}

/// The scenario the whole persistent-connection design exists to get right: a
/// reply for a request this connection has already moved on from must never reach
/// the NEW request's accumulator or `on_update` -- simulated here exactly as
/// `dispatch_render` produces it for a real supersede (a fresh `CurrentRequest`
/// whose accumulator's epoch is the NEW id), just without a real socket.
#[test]
fn route_event_drops_a_stale_frame_for_a_superseded_request() {
    let (cur, updates) = current_request(2, 2, 2); // current epoch is 2, not 1
    let mut current = Some(cur);
    let bytes = radiance::encode(&[Vec3::splat(9.0); 4]);
    let stale_header = FrameHeader::for_payload_sized(1, 0, 3, (2, 2), &bytes); // a leftover from id 1

    route_event(&mut current, &StreamEvent::Frame(stale_header), Some(bytes));

    assert!(
        current.is_some(),
        "the current (id 2) request must be untouched by a stale id-1 reply"
    );
    assert!(
        updates.lock().unwrap().is_empty(),
        "a stale reply for a superseded request must never reach on_update"
    );
}

#[test]
fn route_event_clears_current_on_done() {
    let (cur, updates) = current_request(7, 1, 1);
    let mut current = Some(cur);

    route_event(
        &mut current,
        &StreamEvent::Done(Done {
            request_id: 7,
            cancelled: false,
            stats: Stats {
                samples_done: 10,
                requested_cadence_ms: 0,
                effective_cadence_ms: 0,
                reclaimed_samples: 0,
            },
        }),
        None,
    );

    assert!(current.is_none(), "DONE must end this request's epoch");
    assert!(matches!(
        updates.lock().unwrap()[..],
        [RemoteUpdate::Done {
            request_id: 7,
            cancelled: false
        }]
    ));
}

/// A stale `DONE` (for an already-superseded epoch) must be dropped exactly like a
/// stale `FRAME` -- and, since it doesn't match the current epoch, must NOT clear
/// `current`, which is still legitimately in flight for the NEW request.
#[test]
fn route_event_drops_a_stale_done_without_clearing_the_real_current_request() {
    let (cur, updates) = current_request(2, 1, 1);
    let mut current = Some(cur);

    route_event(
        &mut current,
        &StreamEvent::Done(Done {
            request_id: 1, // stale -- current epoch is 2
            cancelled: true,
            stats: Stats {
                samples_done: 1,
                requested_cadence_ms: 0,
                effective_cadence_ms: 0,
                reclaimed_samples: 0,
            },
        }),
        None,
    );

    assert!(
        current.is_some(),
        "a stale DONE for a superseded request must never end the CURRENT one"
    );
    assert!(
        updates.lock().unwrap().is_empty(),
        "no update reaches the UI"
    );
}

#[test]
fn route_event_worker_error_clears_current_regardless_of_epoch() {
    let (cur, updates) = current_request(3, 1, 1);
    let mut current = Some(cur);

    route_event(
        &mut current,
        &StreamEvent::Error(ErrorMsg {
            code: 9,
            message: "boom".to_string(),
            request_id: None,
        }),
        None,
    );

    assert!(current.is_none(), "a WorkerError always ends the request");
    assert!(matches!(
        &updates.lock().unwrap()[..],
        [RemoteUpdate::Failed { request_id: 3, message, .. }] if message == "boom"
    ));
}

// ---- Server errors and picture/capability events ----------------------------------

/// A plain worker refusing a coordinator feature ends the request as `Unsupported`
/// (the fallback trigger), never as a generic failure.
#[test]
fn route_event_turns_unsupported_request_into_an_unsupported_update() {
    let (cur, updates) = current_request(3, 1, 1);
    let mut current = Some(cur);
    route_event(
        &mut current,
        &StreamEvent::Error(ErrorMsg {
            code: pleochroma_net::messages::error_codes::UNSUPPORTED_REQUEST,
            message: "DisplayOnly is not supported by this worker".to_string(),
            request_id: None,
        }),
        None,
    );
    assert!(current.is_none(), "UNSUPPORTED_REQUEST ends the request");
    assert!(matches!(
        &updates.lock().unwrap()[..],
        [RemoteUpdate::Unsupported { request_id: 3, .. }]
    ));
}

/// A coordinator losing every lane ends the stream with `ALL_WORKERS_LOST` and no
/// `DONE`: surfaced as an ordinary failure with a clear note.
#[test]
fn route_event_reports_all_workers_lost_as_a_failure_with_a_clear_note() {
    let (cur, updates) = current_request(4, 1, 1);
    let mut current = Some(cur);
    route_event(
        &mut current,
        &StreamEvent::Error(ErrorMsg {
            code: pleochroma_net::messages::error_codes::ALL_WORKERS_LOST,
            message: String::new(),
            request_id: None,
        }),
        None,
    );
    assert!(current.is_none());
    assert!(matches!(
        &updates.lock().unwrap()[..],
        [RemoteUpdate::Failed { request_id: 4, message, .. }]
            if message == "All remote workers were lost"
    ));
}

#[test]
fn route_event_reports_a_display_frame_and_keeps_the_request_open() {
    use pleochroma_net::messages::{DisplayEncoding, DisplayFrameHeader};
    let (cur, updates) = current_request(5, 2, 1);
    let mut current = Some(cur);
    let rgba = vec![7_u8; 2 * 4];
    let header = DisplayFrameHeader {
        request_id: 5,
        samples_done: 64,
        width: 2,
        height: 1,
        encoding: DisplayEncoding::Rgba8,
        payload_len: u32::try_from(rgba.len()).expect("an 8-byte payload fits u32"),
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    // The production routing path takes the payload by value, so the accumulator keeps
    // the very allocation the reader produced instead of a copy.
    let accumulator = Arc::clone(&current.as_ref().unwrap().accumulator);
    let pointer = rgba.as_ptr();
    route_event(&mut current, &StreamEvent::DisplayFrame(header), Some(rgba));
    assert_eq!(
        accumulator
            .lock()
            .unwrap()
            .last_display_frame()
            .unwrap()
            .bytes
            .as_ptr(),
        pointer
    );
    assert!(current.is_some(), "a DISPLAY_FRAME is never terminal");
    assert!(matches!(
        updates.lock().unwrap()[..],
        [RemoteUpdate::DisplayFrame {
            request_id: 5,
            samples_done: 64
        }]
    ));
}

#[test]
fn route_event_reports_a_capability_change_for_the_current_request() {
    let (cur, updates) = current_request(6, 1, 1);
    let mut current = Some(cur);
    route_event(
        &mut current,
        &StreamEvent::CapabilityChanged { render: None },
        None,
    );
    assert!(current.is_some());
    assert!(matches!(
        updates.lock().unwrap()[..],
        [RemoteUpdate::CapabilityChanged {
            request_id: 6,
            render: None
        }]
    ));
}

/// Final-picture live transfer asks for `DisplayOnly` with no preview stream; full data
/// keeps the worker's own configuration untouched.
#[test]
fn live_stream_config_switches_to_display_only_without_a_preview() {
    use crate::settings::WorkerSettings;
    use pleochroma_net::messages::TransferMode;
    let worker = WorkerSettings::default();
    let full = super::persistent::live_stream_config(&worker, 100, 800, 600, false);
    assert_eq!(full, worker.stream_config(100, 800, 600));
    let display = super::persistent::live_stream_config(&worker, 100, 800, 600, true);
    assert_eq!(display.transfer_mode, TransferMode::DisplayOnly);
    assert_eq!(display.preview, None);
    assert_eq!(display.cadence_ms, full.cadence_ms);
}

#[test]
fn cancel_unacknowledged_names_the_wait_in_its_message() {
    let message = RemoteError::CancelUnacknowledged(Duration::from_secs(10)).to_string();
    assert_eq!(
        message,
        "the coordinator did not confirm the cancel within 10s"
    );
}

#[test]
fn a_cancelled_or_broken_live_request_speaks_of_the_coordinator() {
    let (request, updates) = coordinator_request();
    let mut current = Some(request);
    route_event(&mut current, &coordinator_done(true, 8), None);
    assert!(matches!(
        updates.lock().unwrap().as_slice(),
        [RemoteUpdate::Failed { message, .. }]
            if message == "The coordinator cancelled the render without being asked."
    ));
}

// ---- `check_capability`: what is asked of the `WELCOME` before a request is sent --------

#[test]
fn a_scene_is_checked_against_everything_the_welcome_says() {
    use crate::bridge::{
        export_thread::{SceneSnapshot, scene_state_for_job},
        remote::scripted_peer::welcome_as,
        render_thread::RenderContext,
    };
    use pleochroma::optics::materials::{GemMaterial, ametrine_zoning};
    use pleochroma_net::{
        messages::{Backend, Hello},
        scene::{HdrEnvironment, SceneEnvironment},
    };

    let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let plain = scene_state_for_job(&snapshot, 10, 10);
    let sized = |width, height| {
        let mut scene = plain.clone();
        scene.width = width;
        scene.height = height;
        scene
    };
    let with_hdr = |mut scene: SceneState| {
        scene.environment = SceneEnvironment::Hdr(HdrEnvironment {
            content_hash: [1; 32],
            width: 6,
            height: 4,
        });
        scene
    };
    let mut zoned = plain.clone();
    zoned.material = GemMaterial::diamond().with_zoning(ametrine_zoning());

    let hello = Hello::viewer(52, [1; 8], [1; 8]);
    let welcome = |max_pixels: u32, hdr: bool, zoning: bool| {
        let mut welcome = welcome_as(&hello, Backend::Cpu { threads: 1 }, hdr);
        welcome.render.as_mut().expect("it renders").max_pixels = max_pixels;
        welcome.zoning = zoning;
        welcome
    };
    let allowed = |welcome: &Welcome, scene: &SceneState| {
        let capability = check_capability(welcome, scene).expect("allowed");
        assert_eq!(Some(capability), welcome.render.as_ref());
    };

    let mut silent = welcome(100, false, false);
    silent.render = None;
    assert!(matches!(
        check_capability(&silent, &with_hdr(plain.clone())),
        Err(RemoteError::NoRenderCapacity)
    ));
    allowed(&welcome(100, false, false), &plain);
    assert!(matches!(
        check_capability(&welcome(100, false, false), &with_hdr(sized(101, 1))),
        Err(RemoteError::PictureTooLarge {
            width: 101,
            height: 1
        })
    ));
    assert!(matches!(
        check_capability(&welcome(u32::MAX, false, false), &sized(65_536, 65_536)),
        Err(RemoteError::PictureTooLarge { .. })
    ));
    assert!(matches!(
        check_capability(&welcome(100, false, false), &with_hdr(plain.clone())),
        Err(RemoteError::HdrUnsupported)
    ));
    allowed(&welcome(100, true, false), &with_hdr(plain.clone()));
    assert!(matches!(
        check_capability(&welcome(100, false, false), &zoned),
        Err(RemoteError::ZoningUnsupported)
    ));
    allowed(&welcome(100, false, true), &zoned);

    let refusal = RemoteError::PictureTooLarge {
        width: 7680,
        height: 4320,
    };
    assert_eq!(
        refusal.to_string(),
        "the coordinator does not take a picture of 7680 x 4320 pixels"
    );
    assert!(refusal.connection_is_intact());
}

// ---- `RemoteRenderHandle::contribute`: one-shot only ------------------------------

/// A persistent connection never dispatches a `FinalImageRequest` with `viewer_samples > 0`,
/// so `contribute` on its handle must refuse (`false`) rather than pretend the upload was
/// queued. `run_final_image_request` reads the `bool` to decide whether to keep the local
/// sum and retry.
#[test]
fn contribute_is_refused_on_a_persistent_handle() {
    use super::super::{
        commands::ConnectionCommands,
        types::{HandleKind, RemoteRenderHandle},
    };
    let handle = RemoteRenderHandle(HandleKind::Connection {
        request_id: 1,
        commands: Arc::new(ConnectionCommands::new(|| true)),
    });
    assert!(!handle.contribute(vec![Vec3::ZERO; 4]));
}
