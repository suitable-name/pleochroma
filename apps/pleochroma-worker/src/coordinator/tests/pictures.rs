//! "Final picture only", tilt routing and `CAPABILITY_CHANGED` through a real
//! coordinator on loopback with a joined CPU worker.

use super::{
    fixtures::{bundles, coordinator},
    support::{collect, render, send, spawn_worker, viewer},
};
use crate::{
    coordinator::JobConfig,
    render_core::trace_samples,
    test_support::{
        WAIT, scene,
        server::{fan_out_config, tls_client, wait_for},
        zoned_material,
    },
};
use pleochroma::{
    color::metrics::{FIGURE_MODEL_VERSION, PATTERN_MODEL_VERSION, PatternRequest},
    geometry::cuts::StandardGemCuts,
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
    renderer::{
        denoise::AtrousDenoiser,
        frame_denoise::{DenoiseScratch, FirstHitSnapshot, denoise_and_tonemap_frame},
        guide_pass::generate_guide_buffers_with_index,
        tonemap::tonemap_accumulation,
    },
};
use pleochroma_net::{
    SceneState,
    client::{handshake_with_hello, send_final_image_request_for_peer},
    display, handshake,
    library::{LibraryRequest, LibraryResponse},
    messages::{
        AxisTiltCurves, Backend, ClientMessage, DisplayEncoding, FinalImageRequest, FinalOutput,
        PatternScoreRequest, PatternScoreResponse, PayloadEncoding, RequestIntent, StreamEvent,
        TILT_CURVE_AXIS_COUNT, TiltCurvesRequest, TiltCurvesResponse, TransferMode, WireColorSpace,
        error_codes,
    },
    radiance::PayloadEncoder,
};
use std::{sync::Arc, time::Duration};

/// How long the viewer waits for the tilt sweep's reply: the sweep runs one whole stone on a
/// single thread, so it gets three `WAIT` periods and moves with that constant.
const TILT_SWEEP_WAIT: Duration = WAIT.saturating_mul(3);

/// A `FinalImageRequest` answered through a coordinator and a joined
/// worker is byte-identical to the GUI export's own `tonemap_accumulation` of the same
/// float sum, rendered directly on this machine (2 samples: the only chunk and sub-batch
/// partition is 1 + 1 on both paths, so the float sums agree bit for bit). PROGRESS,
/// then exactly one `FINAL_IMAGE`, then `DONE` (the order the transcript recorded).
#[test]
fn a_final_image_is_byte_identical_to_the_gui_tonemap_of_the_same_sum() {
    let handle = coordinator("pictures-final");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(9, 7);
    let sum = trace_samples(&image, 5, 2, 2);
    for (id, color_space) in [(1, WireColorSpace::Srgb), (2, WireColorSpace::DisplayP3)] {
        send(
            &mut client,
            &ClientMessage::FinalImageRequest(Box::new(FinalImageRequest {
                request_id: id,
                scene: image.clone(),
                first_sample: 5,
                samples: 2,
                width: 9,
                height: 7,
                color_space,
                output: FinalOutput::PngRgba8,
                viewer_samples: 0,
            })),
        );
        let transcript = collect(&mut client, (9, 7), |_, _| {});
        transcript.assert_final_image_sequence();
        let done = transcript.done.expect("DONE after FINAL_IMAGE");
        assert!(!done.cancelled && done.request_id == id && done.stats.samples_done == 2);
        assert_eq!(
            transcript.frame_samples, 0,
            "no FRAME on a final-picture request"
        );
        let (header, png) = transcript.final_image.expect("one FINAL_IMAGE");
        assert_eq!((header.request_id, header.width, header.height), (id, 9, 7));
        assert_eq!(
            (header.samples_done, header.encoding),
            (2, DisplayEncoding::Png)
        );
        let pixels = display::decode_rgba8_cow(DisplayEncoding::Png, 9, 7, &png).unwrap();
        let expected = tonemap_accumulation(9, 7, 2, &sum, color_space.into());
        assert_eq!(
            pixels, expected,
            "{color_space:?}: PNG differs from the GUI tonemap"
        );
    }
}

/// A zoned `FinalImageRequest` through a render-less coordinator keeps its zones. The
/// coordinator advertises the capability to a zoning viewer, re-attaches the zones the viewer
/// sent ahead of the request and sends them again ahead of the joined worker's chunk: the
/// picture is byte-identical to the GUI tonemap of the zoned scene traced here, and differs
/// from the unzoned stone's.
#[test]
fn a_zoned_final_image_through_a_joined_worker_keeps_its_zones() {
    let handle = coordinator("pictures-zoned");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let mut client = tls_client(handle.viewer_addr, &viewer_bundle);
    let welcome = handshake_with_hello(&mut client, &handshake::local_hello_zoning()).unwrap();
    assert!(
        welcome.zoning,
        "a coordinator advertises zoning to a zoning viewer"
    );

    let image = SceneState {
        material: zoned_material(),
        ..scene(9, 7)
    };
    // The zones go first, then the request (whose scene carries none on the wire).
    send_final_image_request_for_peer(
        &mut client,
        &FinalImageRequest {
            request_id: 1,
            scene: image.clone(),
            first_sample: 5,
            samples: 2,
            width: 9,
            height: 7,
            color_space: WireColorSpace::Srgb,
            output: FinalOutput::PngRgba8,
            viewer_samples: 0,
        },
        welcome.zoning,
    )
    .unwrap();
    let transcript = collect(&mut client, (9, 7), |_, _| {});
    transcript.assert_final_image_sequence();
    let done = transcript.done.expect("DONE after FINAL_IMAGE");
    assert!(!done.cancelled && done.request_id == 1 && done.stats.samples_done == 2);
    let (_, png) = transcript.final_image.expect("one FINAL_IMAGE");
    let pixels = display::decode_rgba8_cow(DisplayEncoding::Png, 9, 7, &png).unwrap();
    let zoned_sum = trace_samples(&image, 5, 2, 2);
    let expected = tonemap_accumulation(9, 7, 2, &zoned_sum, WireColorSpace::Srgb.into());
    assert_eq!(pixels, expected, "the joined worker traced the zoned stone");
    let unzoned_sum = trace_samples(&scene(9, 7), 5, 2, 2);
    let unzoned = tonemap_accumulation(9, 7, 2, &unzoned_sum, WireColorSpace::Srgb.into());
    assert_ne!(pixels, unzoned, "the zones change the picture");
}

/// `viewer_samples` reserves the request's tail for the viewer; the server plans
/// only the rest, the viewer uploads its own trace as `CONTRIBUTION`, and the merged
/// `FINAL_IMAGE` is byte-identical to summing both halves directly -- the server's own
/// share and the viewer's, exactly as each was traced.
#[test]
fn a_viewer_contribution_completes_a_byte_identical_final_image() {
    let handle = coordinator("pictures-contribution");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(9, 7);
    let (first_sample, total_samples, viewer_samples) = (5, 4, 2);
    let server_samples = total_samples - viewer_samples;
    // Bit-identical to what the job itself traces for a 2-sample range (see the sibling
    // test above): the server's own share and the viewer's contribution, computed and
    // summed exactly the same way the production code does.
    let server_sum = trace_samples(&image, first_sample, server_samples, 2);
    let viewer_sum = trace_samples(&image, first_sample + server_samples, viewer_samples, 2);
    let mut expected_sum = server_sum;
    for (e, v) in expected_sum.iter_mut().zip(&viewer_sum) {
        *e += *v;
    }

    send(
        &mut client,
        &ClientMessage::FinalImageRequest(Box::new(FinalImageRequest {
            request_id: 7,
            scene: image,
            first_sample,
            samples: total_samples,
            width: 9,
            height: 7,
            color_space: WireColorSpace::Srgb,
            output: FinalOutput::PngRgba8,
            viewer_samples,
        })),
    );
    // Uploaded before reading anything back -- the server's own lanes take a moment,
    // giving this plenty of time to land before the wait even starts.
    let mut encoder = PayloadEncoder::new(PayloadEncoding::Raw);
    pleochroma_net::client::send_contribution(
        &mut client,
        7,
        (first_sample + server_samples, viewer_samples),
        9,
        7,
        &viewer_sum,
        &mut encoder,
    )
    .unwrap();

    let transcript = collect(&mut client, (9, 7), |_, _| {});
    transcript.assert_final_image_sequence();
    let done = transcript.done.expect("DONE after FINAL_IMAGE");
    assert!(!done.cancelled && done.request_id == 7);
    assert_eq!(done.stats.samples_done, total_samples);
    assert_eq!(
        done.stats.reclaimed_samples, 0,
        "the contribution arrived in time; nothing should be reclaimed"
    );
    let (header, png) = transcript.final_image.expect("one FINAL_IMAGE");
    assert_eq!(
        (header.samples_done, header.encoding),
        (4, DisplayEncoding::Png)
    );
    let pixels = display::decode_rgba8_cow(DisplayEncoding::Png, 9, 7, &png).unwrap();
    let expected = tonemap_accumulation(
        9,
        7,
        total_samples,
        &expected_sum,
        pleochroma::color::ColorSpace::Srgb,
    );
    assert_eq!(pixels, expected, "PNG differs from the server+viewer sum");
}

/// When the viewer's `CONTRIBUTION` never arrives, the coordinator traces that
/// range itself after `contribution_wait` elapses, reports it in
/// `DONE.stats.reclaimed_samples`, and the export still succeeds -- with a picture
/// equal to tracing the whole request server-side.
#[test]
fn a_missing_contribution_is_reclaimed_and_reported_in_done_stats() {
    let handle = coordinator("pictures-reclaim");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    handle
        .coordinator
        .as_ref()
        .unwrap()
        .set_job_config(JobConfig {
            contribution_wait: Duration::from_millis(200),
            ..fan_out_config()
        });
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(9, 7);
    let (first_sample, total_samples, viewer_samples) = (5, 4, 2);
    let server_samples = total_samples - viewer_samples;
    let server_sum = trace_samples(&image, first_sample, server_samples, 2);
    let reclaimed_sum = trace_samples(&image, first_sample + server_samples, viewer_samples, 2);
    let mut expected_sum = server_sum;
    for (e, r) in expected_sum.iter_mut().zip(&reclaimed_sum) {
        *e += *r;
    }

    send(
        &mut client,
        &ClientMessage::FinalImageRequest(Box::new(FinalImageRequest {
            request_id: 8,
            scene: image,
            first_sample,
            samples: total_samples,
            width: 9,
            height: 7,
            color_space: WireColorSpace::Srgb,
            output: FinalOutput::PngRgba8,
            viewer_samples,
        })),
    );
    // No CONTRIBUTION ever sent for request 8.
    let transcript = collect(&mut client, (9, 7), |_, _| {});
    transcript.assert_final_image_sequence();
    let done = transcript.done.expect("DONE after FINAL_IMAGE");
    assert!(!done.cancelled && done.request_id == 8);
    assert_eq!(done.stats.samples_done, total_samples);
    assert_eq!(done.stats.reclaimed_samples, viewer_samples);
    let (_, png) = transcript.final_image.expect("one FINAL_IMAGE");
    let pixels = display::decode_rgba8_cow(DisplayEncoding::Png, 9, 7, &png).unwrap();
    let expected = tonemap_accumulation(
        9,
        7,
        total_samples,
        &expected_sum,
        pleochroma::color::ColorSpace::Srgb,
    );
    assert_eq!(
        pixels, expected,
        "a reclaimed export must equal an all-server render"
    );
}

/// `viewer_samples` over half of `samples` is refused with `VALIDATION_FAILED`,
/// before any route is planned -- no worker or own lane is even needed for this.
#[test]
fn viewer_samples_over_half_is_refused_with_validation_failed() {
    let handle = coordinator("pictures-viewer-share");
    let (viewer_bundle, _) = bundles(&handle);
    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    let image = scene(4, 4);
    send(
        &mut client,
        &ClientMessage::FinalImageRequest(Box::new(FinalImageRequest {
            request_id: 9,
            scene: image,
            first_sample: 0,
            samples: 4,
            width: 4,
            height: 4,
            color_space: WireColorSpace::Srgb,
            output: FinalOutput::PngRgba8,
            viewer_samples: 3, // > samples / 2 == 2
        })),
    );
    let (event, _) = pleochroma_net::messages::read_stream_event(&mut client).unwrap();
    let StreamEvent::Error(err) = event else {
        panic!("expected StreamEvent::Error, got {event:?}");
    };
    assert_eq!(err.code, error_codes::VALIDATION_FAILED);
    assert_eq!(err.request_id, Some(9));
}

/// Display-only live view: `DisplayOnly` on a render-less coordinator runs on the
/// single fastest worker and streams DENOISED, tone-mapped `DISPLAY_FRAME`s (no
/// `FRAME`); the last one is the whole request's picture, byte-identical to the GUI's
/// own `denoise_and_tonemap_frame` of the same sum with guides from the same pose and
/// geometry (including the path-signature guide) -- and not the plain tone-map. Rendered
/// at 32x24 so facets span several pixels; see the comment in the body.
#[test]
fn display_only_streams_tone_mapped_display_frames() {
    const W: u32 = 32;
    const H: u32 = 24;
    let handle = coordinator("pictures-display");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (welcome, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    // The denoiser's path-signature guide rejects taps whose first-hit facet/TIR path
    // differs from the centre's, so facets must span several pixels for equal-signature
    // neighbours to exist. In a tiny picture almost every gem pixel has a unique signature
    // and the denoiser has nothing to filter.
    let image = scene(W, H);
    let mode = TransferMode::DisplayOnly;
    send(
        &mut client,
        &render(3, image.clone(), (0, 2), mode, RequestIntent::Interactive),
    );
    let transcript = collect(&mut client, (W, H), |_, _| {});
    assert_eq!(transcript.done.expect("DONE").stats.samples_done, 2);
    assert_eq!(transcript.frame_samples, 0, "no FRAME in DisplayOnly");
    assert!(transcript.display_frames >= 1);
    let (header, payload) = transcript.display.expect("a DISPLAY_FRAME");
    assert_eq!((header.request_id, header.samples_done), (3, 2));
    let encoding = DisplayEncoding::for_payload_encoding(welcome.payload_encoding);
    assert_eq!(header.encoding, encoding);
    let pixels = display::decode_rgba8_cow(encoding, W, H, &payload).unwrap();
    let sum = trace_samples(&image, 0, 2, 2);
    let camera = Camera::new(image.yaw, image.pitch, image.distance, DEFAULT_FOV_DEG)
        .expect("the test image's camera is valid")
        .with_roll(image.camera_roll)
        .with_pan(image.camera_pan);
    let guides = generate_guide_buffers_with_index(
        W,
        H,
        &camera,
        &image.planes,
        image.material.dispersion.n_d(),
    );
    let expected = denoise_and_tonemap_frame(
        FirstHitSnapshot {
            width: W,
            height: H,
            current_sample_count: 2,
            accum_buffer: &sum,
            first_hit_depth: &guides.depth,
            first_hit_normal: &guides.normal,
            first_hit_facet_id: &guides.facet_id,
            first_hit_path_sig: &guides.path_sig,
        },
        &mut DenoiseScratch {
            denoiser: &mut AtrousDenoiser::new(),
            avg_color_buf: &mut Vec::new(),
            filtered_buf: &mut Vec::new(),
        },
    );
    assert_eq!(
        pixels, expected,
        "the GUI's denoised picture of the same sum"
    );
    let plain = tonemap_accumulation(W, H, 2, &sum, pleochroma::color::ColorSpace::Srgb);
    assert_ne!(
        pixels, plain,
        "a display frame is denoised, not just tone-mapped"
    );
}

/// The curves of axis `index` of `image`, computed here the way the worker computes them (the
/// scene's pose ignored, its facet finishes honoured, one thread).
fn local_tilt_axis(image: &SceneState, index: usize) -> AxisTiltCurves {
    use pleochroma::{
        color::metrics::{
            FinishedStone, PROFILE_AZIMUTHS_DEG,
            evaluate_full_axis_profile_at_azimuth_finished_threaded,
        },
        geometry::StoneGeometry,
    };
    let stone = image;
    let finishes = crate::render_core::resolve_facet_finishes(stone);
    let (brilliance, extinction, windowing) =
        evaluate_full_axis_profile_at_azimuth_finished_threaded(
            FinishedStone::new(
                StoneGeometry {
                    planes: &stone.planes,
                    tools: &stone.tools,
                },
                &finishes,
            ),
            &stone.material,
            PROFILE_AZIMUTHS_DEG[index],
            Some(1),
        );
    AxisTiltCurves::from_arrays(brilliance, extinction, windowing)
}

/// The stone of the tilt-forwarding test: the emerald cut, the design with the fewest facets
/// of the standard cuts, because the sweep runs on one thread and its cost follows the facets.
fn tilt_stone() -> SceneState {
    SceneState {
        planes: StandardGemCuts::emerald_cut(),
        ..scene(4, 4)
    }
}

/// The tilt-forwarding test's wait and stone are what its doc says: the
/// viewer waits three `WAIT` periods (derived from `WAIT`, never a literal of its own) and
/// the stone is the emerald cut with its facet count, so a heavier stone or a shortened wait
/// fails here at once instead of making the slow test flaky.
#[test]
fn the_tilt_forwarding_test_waits_three_waits_for_the_emerald_cut() {
    assert!(TILT_SWEEP_WAIT >= WAIT);
    assert_eq!(TILT_SWEEP_WAIT, WAIT.saturating_mul(3));
    let cut = StandardGemCuts::emerald_cut();
    let planes = tilt_stone().planes;
    assert_eq!(planes.len(), cut.len());
    for (index, (plane, expected)) in planes.iter().zip(&cut).enumerate() {
        assert_eq!(
            plane, expected,
            "plane {index} of the stone is not the emerald cut's"
        );
    }
}

/// The viewer's read timeout is `TILT_SWEEP_WAIT`, tied to `WAIT`, not a
/// literal of its own.
///
/// A render-less coordinator forwards `TiltCurvesRequest` whole to one idle worker
/// and relays the curves under the viewer's own `request_id`: the curves are those of the
/// stone that was sent (the first axis equals a local computation of the same stone).
///
/// The stone is the emerald cut, the design with the fewest facets of the standard cuts: the
/// sweep runs on one thread and its cost follows the facets, not the picture size.
#[test]
fn tilt_curves_are_forwarded_to_a_joined_worker() {
    let handle = coordinator("pictures-tilt");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (welcome, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    assert!(welcome.tilt_curves);
    client.sock.set_read_timeout(Some(TILT_SWEEP_WAIT)).unwrap();
    let stone = tilt_stone();
    send(
        &mut client,
        &ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
            request_id: 41,
            scene: stone.clone(),
            model_version: FIGURE_MODEL_VERSION,
        })),
    );
    match crate::test_support::wire::read_reply::<_, TiltCurvesResponse>(&mut client) {
        TiltCurvesResponse::Curves(result) => {
            assert_eq!(result.request_id, 41);
            assert_eq!(result.axes.len(), TILT_CURVE_AXIS_COUNT);
            assert_eq!(
                result.axes[0],
                local_tilt_axis(&stone, 0),
                "the curves are those of the stone that was sent"
            );
        }
        other => panic!("expected curves, got {other:?}"),
    }
    assert!(wait_for(WAIT, || registry
        .workers()
        .iter()
        .all(|(_, idle)| *idle)));
}

/// A render-less coordinator forwards a `PatternScoreRequest` whole to one idle worker and
/// relays its figures under the viewer's `request_id`: they are those of measuring the same
/// request here, the four figure groups included.
#[test]
fn a_pattern_score_is_forwarded_to_a_joined_worker() {
    let handle = coordinator("pictures-pattern");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));

    let (_, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    client.sock.set_read_timeout(Some(TILT_SWEEP_WAIT)).unwrap();
    let ask = PatternScoreRequest {
        request_id: 43,
        scene: tilt_stone(),
        model_version: PATTERN_MODEL_VERSION,
        figure_model_version: FIGURE_MODEL_VERSION,
        tilt_rating_range_deg: 3,
        rock: PatternRequest {
            grid: 16,
            ..PatternRequest::rock()
        },
        second: PatternRequest {
            grid: 16,
            ..PatternRequest::second_grid()
        },
        dark_pocket_min_poses: 10,
    };
    send(
        &mut client,
        &ClientMessage::PatternScore(Box::new(ask.clone())),
    );
    let response: PatternScoreResponse = crate::test_support::wire::read_reply(&mut client);
    let PatternScoreResponse::Scored(result) = response else {
        panic!("expected figures, got {response:?}");
    };
    assert_eq!(result.request_id, 43);
    assert_eq!(result.validate_for(&ask), Ok(()));
    let local = crate::serve::measure_request(&ask, 1, &std::sync::atomic::AtomicBool::new(false))
        .expect("nothing cancelled the work");
    assert_eq!(*result, local);
}

/// `CAPABILITY_CHANGED`: a viewer of a bare coordinator (WELCOME.render `None`) that has
/// made a stream request, and was refused for lack of capacity, is told as soon as a worker
/// joins, without sending anything more.
#[test]
fn an_idle_viewer_learns_about_a_joining_worker() {
    let handle = coordinator("pictures-capability");
    let (viewer_bundle, worker_bundle) = bundles(&handle);

    let (welcome, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    assert_eq!(welcome.render, None);
    // The stream request is what makes the connection a stream connection.
    send(
        &mut client,
        &render(
            71,
            scene(4, 4),
            (0, 2),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let (event, _) = pleochroma_net::messages::read_stream_event(&mut client).unwrap();
    let StreamEvent::Error(error) = event else {
        panic!("expected the request to be refused, got {event:?}");
    };
    assert_eq!(error.code, error_codes::NO_RENDER_CAPACITY);
    spawn_worker(&handle, &worker_bundle);
    let (event, _) = pleochroma_net::messages::read_stream_event(&mut client).unwrap();
    let StreamEvent::CapabilityChanged {
        render: Some(render),
    } = event
    else {
        panic!("expected CAPABILITY_CHANGED with a capability, got {event:?}");
    };
    assert_eq!(
        render.backend,
        Backend::Coordinator {
            workers: 1,
            threads: 2,
            gpus: 0
        }
    );
    // The connection keeps serving requests afterwards.
    send(&mut client, &ClientMessage::Ping { nonce: 9 });
    let (event, _) = pleochroma_net::messages::read_stream_event(&mut client).unwrap();
    assert_eq!(event, StreamEvent::Pong { nonce: 9 });
}

/// `CAPABILITY_CHANGED` for the own lane: a connected viewer of a coordinator that renders
/// nothing is told when the own lane is switched on, and again when it is switched off, without
/// sending anything more.
#[test]
fn a_connected_viewer_learns_when_the_own_lane_is_switched() {
    use pleochroma_net::admin::status::{RenderMode, SettingsPatch};
    // This test is about the absence of a settings file: it holds the empty store for its whole
    // life (declared first, so it is released after the server is gone).
    let _store = crate::settings::empty_for_test();
    let handle = coordinator("pictures-capability-own-lane");
    let (viewer_bundle, _) = bundles(&handle);

    let (welcome, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    assert_eq!(welcome.render, None);
    send(
        &mut client,
        &render(
            72,
            scene(4, 4),
            (0, 2),
            TransferMode::FinalOnly,
            RequestIntent::Batch,
        ),
    );
    let (event, _) = pleochroma_net::messages::read_stream_event(&mut client).unwrap();
    assert!(matches!(event, StreamEvent::Error(_)), "{event:?}");

    let on = SettingsPatch {
        render_enabled: Some(true),
        render_mode: Some(RenderMode::CpuOnly),
        ..SettingsPatch::default()
    };
    assert_eq!(handle.apply_live_checked(&on), Ok(true));
    let (event, _) = pleochroma_net::messages::read_stream_event(&mut client).unwrap();
    let StreamEvent::CapabilityChanged { render } = event else {
        panic!("expected CAPABILITY_CHANGED after the switch-on, got {event:?}");
    };
    assert!(render.is_some(), "the own lane renders now");

    let off = SettingsPatch {
        render_enabled: Some(false),
        ..SettingsPatch::default()
    };
    assert_eq!(handle.apply_live_checked(&off), Ok(true));
    let (event, _) = pleochroma_net::messages::read_stream_event(&mut client).unwrap();
    assert_eq!(event, StreamEvent::CapabilityChanged { render: None });
    // The connection keeps serving requests afterwards.
    send(&mut client, &ClientMessage::Ping { nonce: 5 });
    let (event, _) = pleochroma_net::messages::read_stream_event(&mut client).unwrap();
    assert_eq!(event, StreamEvent::Pong { nonce: 5 });
}

/// A connection that only asks the library questions never made a stream request, so a
/// joining worker sends it no `CAPABILITY_CHANGED`: the frame it reads is the answer to each of
/// its questions, the second too.
///
/// The server flushes a pending change at the top of its idle read loop, after it answered the
/// request it was polling for, so a wrong `CAPABILITY_CHANGED` would sit in front of the second
/// answer and not in front of the first. Fails when a library-only connection is sent the event.
#[test]
fn a_library_only_viewer_gets_no_capability_change() {
    let handle = coordinator("pictures-capability-library");
    let (viewer_bundle, worker_bundle) = bundles(&handle);
    let registry = Arc::clone(handle.registry.as_ref().unwrap());

    let (welcome, mut client) = viewer(handle.viewer_addr, &viewer_bundle);
    assert_eq!(welcome.render, None);
    spawn_worker(&handle, &worker_bundle);
    assert!(wait_for(WAIT, || registry.capacity().workers == 1));
    for round in 1..=2 {
        send(
            &mut client,
            &ClientMessage::Library(Box::new(LibraryRequest::FilterOptions)),
        );
        let response =
            pleochroma_net::messages::read_message::<_, LibraryResponse>(&mut client).unwrap();
        assert!(
            matches!(response, LibraryResponse::FilterOptions { .. }),
            "round {round}: expected the filter options, got {response:?}"
        );
    }
}
