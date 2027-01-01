use super::{super::display_frame::display_frame_rgba, *};

mod failures;
mod pictures;
use pleochroma_cut_test_support::markdown::Page;
use pleochroma_net::messages::{DisplayEncoding, DisplayFrameHeader, StreamEvent};

/// After the coordinator gave up, the live view goes on here in both modes, and the manual says
/// so.
#[test]
fn the_live_view_goes_on_here_as_the_manual_says() {
    use super::super::testing::Rig;
    use crate::settings::LiveTransfer;
    const OFF: FailureCause = FailureCause::Down(Down::NoAnswer);
    for target in [LiveComputeTarget::RemoteOnly, LiveComputeTarget::Both] {
        let mut rig = Rig::new(target, LiveTransfer::FullData);
        rig.move_camera();
        rig.settle();
        rig.sent();
        rig.connected();
        rig.fail(OFF);
        rig.sent();
        rig.fail(OFF);
        let (active, epoch) = rig.flags();
        if target == LiveComputeTarget::RemoteOnly {
            assert!(!active && !epoch, "the remote work is released");
        } else {
            assert!(epoch, "this computer finishes the combined picture");
        }
        assert_eq!(rig.ui.messages.borrow().len(), 1, "{target:?}");
    }
    let rendering = Page::topic("09-rendering-and-export");
    assert!(rendering.contains("The live view goes on rendering on this computer and says so once."));
    let setup = Page::topic("10-remote-worker-setup");
    assert!(setup.contains("the live view goes on rendering on this computer and says so once"));
}

// ---- The remote path records its traced frame under the epoch's own scene --

/// Through the `RemoteOnly` seam (`remote_frame_generation` + the solid sink's
/// `record_traced_frame`, the two steps `push_image` runs before it shows anything): the local
/// frame at scene A is on screen, the design is edited to scene B and its solid frame lands,
/// then the remote's epoch of B matches the solid frame while the remote's old epoch of A does
/// not. Fails when the remote presentation labels an image with the live planes at delivery.
#[test]
fn a_remote_epoch_matches_the_solid_frame_only_for_its_own_scene() {
    use pleochroma::geometry::plane::GpuFacetPlane;
    let arrangement = |offset: f32| {
        Arc::new(vec![
            GpuFacetPlane::try_new(glam::Vec3::X, -offset).expect("a valid plane"),
        ])
    };
    let ctx = Mutex::new(RenderContext::default());
    let (epoch_a, epoch_b) = {
        let mut held = RenderContext::lock(&ctx);
        held.active_planes = arrangement(1.0);
        let scene_a = held.scene_generation();
        let first = Arc::clone(&held.active_planes);
        held.note_solid_planes(Some(first));
        held.active_planes = arrangement(0.8);
        let scene_b = held.scene_generation();
        let second = Arc::clone(&held.active_planes);
        held.note_solid_planes(Some(second));
        let epochs = (
            LiveEpoch::new(1, 1, 100).for_scene(scene_a),
            LiveEpoch::new(1, 1, 100).for_scene(scene_b),
        );
        drop(held);
        epochs
    };
    assert_ne!(
        remote_frame_generation(&epoch_a),
        remote_frame_generation(&epoch_b),
        "the premise: the edit is a new scene"
    );
    assert!(
        crate::gui::solid_sink::record_traced_frame(&ctx, remote_frame_generation(&epoch_b)),
        "the remote frame of the edited stone is the solid frame's"
    );
    assert!(
        !crate::gui::solid_sink::record_traced_frame(&ctx, remote_frame_generation(&epoch_a)),
        "the old remote frame is not"
    );
}

/// A preview is a picture of the same plane arrangement as the full
/// frame of its epoch, so recording it as the traced picture leaves `traced_matches_solid`
/// exactly where the full frame leaves it, and a full frame of the same generation still follows.
#[test]
fn a_preview_leaves_the_traced_match_equal_to_the_full_frames() {
    use pleochroma::geometry::plane::GpuFacetPlane;
    let ctx = Mutex::new(RenderContext::default());
    let generation = {
        let mut held = RenderContext::lock(&ctx);
        held.active_planes = Arc::new(vec![
            GpuFacetPlane::try_new(glam::Vec3::X, -1.0).expect("a valid plane"),
        ]);
        let planes = Arc::clone(&held.active_planes);
        held.note_solid_planes(Some(planes));
        held.scene_generation()
    };
    assert!(
        crate::gui::solid_sink::record_traced_frame(&ctx, generation),
        "the preview"
    );
    let after_preview = RenderContext::lock(&ctx).traced_matches_solid();
    assert!(
        crate::gui::solid_sink::record_traced_frame(&ctx, generation),
        "the full frame"
    );
    let after_full = RenderContext::lock(&ctx).traced_matches_solid();
    assert!(
        after_preview,
        "the preview is of the arrangement the solid view shows"
    );
    assert_eq!(after_preview, after_full);
}

/// At the publication seam both paths present through: a late local
/// callback of an older scene generation never replaces the newer remote image, and a late remote
/// frame never replaces a newer local one; a frame of the same or a newer generation is shown.
#[test]
fn a_late_frame_of_an_older_scene_is_never_shown_over_a_newer_one() {
    use crate::gui::solid_sink::admit_traced_frame;
    let ctx = Mutex::new(RenderContext::default());
    let ((old, new), newest) = {
        let mut held = RenderContext::lock(&ctx);
        let old = held.scene_generation();
        held.yaw += 0.5;
        let new = held.scene_generation();
        held.yaw += 0.5;
        ((old, new), held.scene_generation())
    };
    assert!(old < new && new < newest, "the premise: three scenes");
    // The remote frame of `newest` arrives before any local image; the old local callback last.
    assert!(
        admit_traced_frame(&ctx, newest).is_some(),
        "the remote frame is shown"
    );
    assert!(
        admit_traced_frame(&ctx, old).is_none(),
        "the late local callback is dropped"
    );
    assert!(
        admit_traced_frame(&ctx, new).is_none(),
        "so is any older frame"
    );
    assert!(
        admit_traced_frame(&ctx, newest).is_some(),
        "the same scene is shown again"
    );
    // And the other way round: a newer local frame, then a late remote frame of an older epoch.
    let fresh = Mutex::new(RenderContext::default());
    assert!(admit_traced_frame(&fresh, new).is_some());
    assert!(
        admit_traced_frame(&fresh, old).is_none(),
        "a late remote frame is dropped"
    );
    // A picture of an earlier scene is shown while nothing newer is on screen.
    let dragged = Mutex::new(RenderContext::default());
    let (first, last) = {
        let mut held = RenderContext::lock(&dragged);
        let first = held.scene_generation();
        held.yaw += 0.5;
        let between = held.scene_generation();
        held.yaw += 0.5;
        let last = held.scene_generation();
        assert!(first < between && between < last, "the premise: three scenes");
        drop(held);
        (first, last)
    };
    assert!(
        admit_traced_frame(&dragged, first).is_some(),
        "the scene has moved on, but nothing newer is on screen"
    );
    assert!(admit_traced_frame(&dragged, last).is_some());
    assert!(
        admit_traced_frame(&dragged, first).is_none(),
        "an older scene than the one on screen"
    );
}

/// While combining, a remote frame of the current chunk wakes the render loop, which may be
/// parked; a frame of a stale chunk wakes nobody. Fails when the parked loop is not told.
#[test]
fn a_combined_remote_frame_wakes_the_render_loop() {
    use crate::settings::{SettingsFile, SettingsPersister};
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    let settings = Arc::new(SettingsPersister::spawn(
        temp.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    RenderContext::lock(&ctx).live_compute_target = LiveComputeTarget::Both;
    assert!(is_combining(&ctx), "the premise");
    let state = Arc::new(Mutex::new(super::super::state::Orchestrator::new(
        &ctx, &settings,
    )));
    let revision = {
        let mut orch = lock(&state);
        orch.current_request_id = Some(7);
        orch.endpoint_revision
    };
    // The frame the first snapshot would consume is taken, so only a notify moves the count.
    RenderContext::lock(&ctx).dirty = false;
    let wake = Arc::clone(&RenderContext::lock(&ctx).wake);
    let chunk = Arc::new(Mutex::new(Accumulator::new(1, 1)));
    let epoch = Arc::new(LiveEpoch::new(1, 1, 64));
    let deliver = |request_id| {
        handle_remote_update(
            &Weak::default(),
            &ctx,
            &state,
            (revision, &epoch, &chunk),
            RemoteUpdate::Frame {
                request_id,
                samples_done: 4,
            },
        );
    };
    let seen = wake.epoch();
    deliver(6);
    assert_eq!(wake.epoch(), seen, "a stale chunk");
    deliver(7);
    assert_eq!(wake.epoch(), seen + 1, "the render loop is told");
}

/// Under Remote Only the loop hears of a frame too, because its note line reads the epoch; a
/// progress report is none.
#[test]
fn a_frame_of_a_remote_only_epoch_wakes_the_loop() {
    use crate::settings::{SettingsFile, SettingsPersister};
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("a window");
        let temp = tempfile::tempdir().expect("a temporary settings folder");
        let settings = Arc::new(SettingsPersister::spawn(
            temp.path().join("settings.toml"),
            SettingsFile::default(),
        ));
        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        RenderContext::lock(&ctx).live_compute_target = LiveComputeTarget::RemoteOnly;
        let state = Arc::new(Mutex::new(super::super::state::Orchestrator::new(
            &ctx, &settings,
        )));
        RenderContext::lock(&ctx).dirty = false;
        let wake = Arc::clone(&RenderContext::lock(&ctx).wake);
        let chunk = Arc::new(Mutex::new(Accumulator::new(1, 1)));
        let deliver = |update| {
            apply_update(
                &UpdateCtx {
                    tick: Tick {
                        ui: &ui,
                        render_ctx: &ctx,
                        state: &state,
                    },
                    now: Instant::now(),
                    chunk_accumulator: &chunk,
                    width: 1,
                    height: 1,
                },
                update,
            );
        };
        let seen = wake.epoch();
        deliver(RemoteUpdate::Frame {
            request_id: 7,
            samples_done: 4,
        });
        assert_eq!(wake.epoch(), seen + 1, "a frame");
        deliver(RemoteUpdate::Progress {
            request_id: 7,
            samples_done: 4,
            rows_done: 0,
        });
        assert_eq!(wake.epoch(), seen + 1, "a progress report");
    });
}

/// The updates after which no further frame of a chunk comes wake the render loop; a frame or
/// a progress report does not count as one. Fails when a kind is missed.
#[test]
fn done_failed_and_unsupported_end_a_chunk() {
    let message = String::new;
    assert!(ends_chunk(&RemoteUpdate::Done {
        request_id: 1,
        cancelled: false,
    }));
    assert!(ends_chunk(&RemoteUpdate::Failed {
        request_id: 1,
        cause: FailureCause::Down(Down::Request),
        message: message(),
    }));
    assert!(ends_chunk(&RemoteUpdate::Unsupported {
        request_id: 1,
        message: message(),
    }));
    assert!(!ends_chunk(&RemoteUpdate::Frame {
        request_id: 1,
        samples_done: 4,
    }));
    assert!(!ends_chunk(&RemoteUpdate::Progress {
        request_id: 1,
        samples_done: 4,
        rows_done: 0,
    }));
}

/// The connection thread's half of a chunk's end merges it; a stale update and a progress
/// report merge nothing. Fails when the merge waits for the event loop.
#[test]
fn the_end_of_a_chunk_is_merged_before_it_reaches_the_window() {
    use crate::settings::{SettingsFile, SettingsPersister};
    use pleochroma_net::{messages::FrameHeader, radiance};
    let temp = tempfile::tempdir().expect("a temporary settings folder");
    let settings = Arc::new(SettingsPersister::spawn(
        temp.path().join("settings.toml"),
        SettingsFile::default(),
    ));
    let ctx = Arc::new(Mutex::new(RenderContext::default()));
    let state = Arc::new(Mutex::new(super::super::state::Orchestrator::new(
        &ctx, &settings,
    )));
    let revision = {
        let mut orch = lock(&state);
        orch.current_request_id = Some(7);
        orch.endpoint_revision
    };
    let fresh_chunk = || {
        let epoch = Arc::new(LiveEpoch::new(1, 1, 64));
        let range = epoch.claim_remote(4).expect("samples to claim");
        let mut accumulator = Accumulator::new(1, 1);
        accumulator.begin_request_for_range(7, 0, 4);
        let bytes = radiance::encode(&[glam::Vec3::ONE]);
        let header = FrameHeader::for_payload_sized(7, 0, 4, (1, 1), &bytes);
        accumulator
            .apply(&StreamEvent::Frame(header), Some(&bytes))
            .expect("the frame applies");
        let chunk = Arc::new(Mutex::new(accumulator));
        epoch.begin_chunk(range, Arc::clone(&chunk));
        (epoch, chunk)
    };
    let pixels = |chunk: &Mutex<Accumulator>| chunk.lock().expect("not poisoned").buffer().len();
    let done = |request_id, cancelled| RemoteUpdate::Done {
        request_id,
        cancelled,
    };
    let ends: [&dyn Fn(u32) -> RemoteUpdate; 4] = [
        &|request_id| done(request_id, false),
        &|request_id| done(request_id, true),
        &|request_id| RemoteUpdate::Failed {
            request_id,
            cause: FailureCause::Down(Down::Request),
            message: String::new(),
        },
        &|request_id| RemoteUpdate::Unsupported {
            request_id,
            message: String::new(),
        },
    ];
    for end in ends {
        let (epoch, chunk) = fresh_chunk();
        let deliver = |update| {
            handle_remote_update(
                &Weak::default(),
                &ctx,
                &state,
                (revision, &epoch, &chunk),
                update,
            );
        };
        deliver(end(6));
        assert_eq!(pixels(&chunk), 1, "a stale end merges nothing");
        deliver(end(7));
        assert_eq!(pixels(&chunk), 0, "the sum took the buffer");
        assert_eq!(epoch.remote_done(), 4);
        assert!(epoch.has_chunk_in_flight());
        assert_eq!(epoch.finish_chunk().map(|end| end.done), Some(4));
    }

    let (epoch, chunk) = fresh_chunk();
    handle_remote_update(
        &Weak::default(),
        &ctx,
        &state,
        (revision, &epoch, &chunk),
        RemoteUpdate::Progress {
            request_id: 7,
            samples_done: 4,
            rows_done: 0,
        },
    );
    assert_eq!(pixels(&chunk), 1, "progress is no end");
}

/// A coordinator that cannot send finished pictures is asked for full data, and the message
/// holds nothing of what the server said. The same answer to a full-data request is a failed
/// attempt.
#[test]
fn a_refused_final_picture_transfer_is_told_without_the_servers_words() {
    use super::super::{testing::Rig, wording::full_data_instead};
    use crate::{bridge::remote::remote_render::SentCommand, settings::LiveTransfer};
    for transfer in [LiveTransfer::FinalPicture, LiveTransfer::FullData] {
        let mut rig = Rig::new(LiveComputeTarget::Both, transfer);
        rig.move_camera();
        rig.settle();
        let sent = rig.sent();
        let [SentCommand::Render(render)] = sent.as_slice() else {
            panic!("{transfer:?}: one render, not {}", sent.len());
        };
        let request_id = render.request.request_id;
        let samples = render.request.samples;
        let accumulator = Arc::clone(&render.accumulator);
        rig.connected();
        rig.epoch().merge_chunk(&accumulator);
        let revision = lock(&rig.state).endpoint_revision;
        land(
            rig.tick_parts(),
            RemoteRedraw {
                revision,
                update: RemoteUpdate::Unsupported {
                    request_id,
                    message: "code 7".into(),
                },
                width: 4,
                height: 4,
                chunk_accumulator: accumulator,
            },
            rig.now,
        );
        rig.run(Duration::from_secs(1));
        let sent = rig.sent();
        let [SentCommand::Render(next)] = sent.as_slice() else {
            panic!("{transfer:?}: one render, not {}", sent.len());
        };
        assert!(!next.request.display_only, "{transfer:?}");
        let messages = rig.ui.messages.borrow();
        if transfer == LiveTransfer::FinalPicture {
            assert_eq!((next.request.first_sample, next.request.samples), (0, 8));
            assert_eq!(
                *messages,
                [(full_data_instead("Studio PC"), MessageKind::Info)]
            );
        } else {
            assert_eq!(next.request.samples, samples);
            assert!(messages.is_empty(), "{messages:?}");
        }
    }
}

// ---- display_frame_rgba: the final-picture live transfer's frame -> image path --

/// An accumulator holding `rgba` as request 1's latest display frame, encoded the
/// way a coordinator sends it.
fn with_display_frame(width: u32, height: u32, rgba: &[u8]) -> Accumulator {
    let png = pleochroma_net::display::encode_rgba8(DisplayEncoding::Png, width, height, rgba)
        .expect("encodes");
    let mut acc = Accumulator::new(width, height);
    acc.begin_request(1);
    let header = DisplayFrameHeader {
        request_id: 1,
        samples_done: 32,
        width,
        height,
        encoding: DisplayEncoding::Png,
        payload_len: u32::try_from(png.len()).expect("a test PNG fits u32"),
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    acc.apply(&StreamEvent::DisplayFrame(header), Some(&png))
        .expect("applies");
    acc
}

#[test]
fn a_display_frame_decodes_to_exactly_the_pixels_the_remote_sent() {
    let rgba: Vec<u8> = (0..3 * 2 * 4)
        .map(|i| u8::try_from(i * 7 % 256).expect("i * 7 % 256 is in 0..=255"))
        .collect();
    let acc = with_display_frame(3, 2, &rgba);
    assert_eq!(display_frame_rgba(&acc, 3, 2), Ok(Some(rgba)));
}

#[test]
fn no_display_frame_yet_shows_nothing_and_a_mis_sized_one_is_refused() {
    assert_eq!(display_frame_rgba(&Accumulator::new(2, 2), 2, 2), Ok(None));
    let acc = with_display_frame(2, 2, &[5_u8; 16]);
    assert!(
        display_frame_rgba(&acc, 4, 4).is_err(),
        "a frame for another view size never reaches the viewport"
    );
}

/// A display-only `DONE` counts as done only with a valid decoded
/// picture. An empty accumulator, a mis-sized frame and a corrupt PNG are failures (the chunk is
/// retried within the budget); a valid frame is shown with exactly the sent pixels.
#[test]
fn a_display_only_done_needs_a_valid_decoded_picture() {
    use super::super::display_frame::{
        DisplayDone, decode_latest_display_frame, display_done_outcome,
    };
    let outcome = |acc: Accumulator, w, h| {
        display_done_outcome(decode_latest_display_frame(&Mutex::new(acc), w, h), w, h)
    };
    assert!(
        matches!(
            outcome(Accumulator::new(2, 2), 2, 2),
            DisplayDone::Failed(_)
        ),
        "a reported sample count without any frame is no picture"
    );
    assert!(
        matches!(
            outcome(with_display_frame(2, 2, &[5_u8; 16]), 4, 4),
            DisplayDone::Failed(_)
        ),
        "a frame for another view size is no picture"
    );

    let rgba = vec![9_u8; 3 * 2 * 4];
    let png =
        pleochroma_net::display::encode_rgba8(DisplayEncoding::Png, 3, 2, &rgba).expect("encodes");
    let truncated = &png[..png.len() / 2];
    let mut corrupt = Accumulator::new(3, 2);
    corrupt.begin_request(1);
    let header = DisplayFrameHeader {
        request_id: 1,
        samples_done: 32,
        width: 3,
        height: 2,
        encoding: DisplayEncoding::Png,
        payload_len: u32::try_from(truncated.len()).expect("a test PNG fits u32"),
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    corrupt
        .apply(&StreamEvent::DisplayFrame(header), Some(truncated))
        .expect("the accumulator stores the bytes; the decode finds the damage");
    assert!(
        matches!(outcome(corrupt, 3, 2), DisplayDone::Failed(_)),
        "a corrupt PNG is no picture"
    );

    let DisplayDone::Shown(pixels) = outcome(with_display_frame(3, 2, &rgba), 3, 2) else {
        panic!("a valid frame is a picture");
    };
    assert_eq!(pixels.as_bytes(), rgba.as_slice());
}

/// The decode works from a copy of the encoded frame taken under the
/// accumulator lock, so it runs after the accumulator (and its lock) is out of the picture. The
/// copy of a mis-sized frame is refused before anything is decoded.
#[test]
fn a_display_frame_decodes_from_its_copy_without_the_accumulator() {
    use super::super::display_frame::{decode_display_frame, display_frame_copy};
    let rgba: Vec<u8> = (0..3 * 2 * 4)
        .map(|i| u8::try_from(i * 5 % 256).expect("i * 5 % 256 is in 0..=255"))
        .collect();
    let acc = with_display_frame(3, 2, &rgba);
    let copy = display_frame_copy(&acc, 3, 2)
        .expect("the size matches")
        .expect("a frame arrived");
    assert!(display_frame_copy(&acc, 9, 9).is_err());
    drop(acc);
    assert_eq!(decode_display_frame(&copy, 3, 2), Ok(rgba));
}

// ---- redraw_is_due: remote redraw rate limit ----

#[test]
fn no_prior_redraw_is_always_due() {
    assert!(redraw_is_due(
        None,
        REMOTE_REDRAW_MIN_INTERVAL,
        Instant::now()
    ));
}

#[test]
fn a_redraw_within_the_interval_is_not_due() {
    let last = Instant::now();
    let now = last + Duration::from_millis(10);
    assert!(
        !redraw_is_due(Some(last), REMOTE_REDRAW_MIN_INTERVAL, now),
        "10ms after the last redraw is well inside the ~33ms interval"
    );
}

#[test]
fn a_redraw_exactly_at_the_interval_boundary_is_due() {
    let last = Instant::now();
    let now = last + REMOTE_REDRAW_MIN_INTERVAL;
    assert!(
        redraw_is_due(Some(last), REMOTE_REDRAW_MIN_INTERVAL, now),
        "the boundary itself (elapsed >= min_interval) must count as due"
    );
}

#[test]
fn a_redraw_well_past_the_interval_is_due() {
    let last = Instant::now();
    let now = last + REMOTE_REDRAW_MIN_INTERVAL + Duration::from_secs(1);
    assert!(redraw_is_due(Some(last), REMOTE_REDRAW_MIN_INTERVAL, now));
}

/// A whole burst of updates arriving within one interval must only ever find one of
/// them due -- the time-based half of rate-limiting redraws (`RedrawGate`
/// separately bounds the queue to one pending closure; this bounds how often a
/// redraw is even attempted).
#[test]
fn a_burst_of_updates_within_one_interval_finds_at_most_one_due() {
    let start = Instant::now();
    let mut last_redraw_at: Option<Instant> = None;
    let mut due_count = 0;
    for ms in [0u64, 5, 10, 15, 20, 25, 30] {
        let now = start + Duration::from_millis(ms);
        if redraw_is_due(last_redraw_at, REMOTE_REDRAW_MIN_INTERVAL, now) {
            due_count += 1;
            last_redraw_at = Some(now);
        }
    }
    assert_eq!(
        due_count, 1,
        "only the FIRST update of a burst inside one ~33ms interval may redraw"
    );

    // Once the interval genuinely elapses, the next update must be due again.
    let now = start + REMOTE_REDRAW_MIN_INTERVAL + Duration::from_millis(1);
    assert!(redraw_is_due(
        last_redraw_at,
        REMOTE_REDRAW_MIN_INTERVAL,
        now
    ));
}
