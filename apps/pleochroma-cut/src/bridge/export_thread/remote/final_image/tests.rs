//! Pure decisions of the final-picture transfer and the picture -> PNG path.

use super::{
    super::{
        reply_watch::{DISPATCH_TIMEOUT, liveness_deadline},
        test_updates,
    },
    *,
};
use crate::bridge::{
    export_thread::tonemap_png::{save_png, tonemap_accumulation},
    remote::{
        guard_fixtures::material_with_unwireable_inclusions, inclusions_refusal, remote_can_render,
    },
};
use glam::Vec3;
use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_cut_test_support::markdown::Page;
use pleochroma_net::{
    messages::{
        DisplayEncoding, Done, FinalImageHeader, PayloadEncoding, PreviewHeader, Stats, StreamEvent,
    },
    radiance::{self, PayloadEncoder},
    scene::effects::SceneEffects,
};

mod refusals;
mod retries;

/// Each cell of the manual's transfer table is an answer of the two rule functions.
#[test]
fn the_transfer_table_of_the_manual_is_the_rule_of_the_code() {
    let page = Page::open("docs/manual/10-remote-worker-setup.md");
    let says = |sentence: &str| assert!(page.flat().contains(sentence), "{sentence}");

    let local = plan_export_transfer(
        ExportTransfer::FinalPicture,
        ComputeTarget::LocalOnly,
        true,
        false,
        false,
    );
    assert_eq!(local, TransferPlan::FullData);
    says("| **Final Picture Only**, still export or tilt video | not offered |");

    let hdr_refused = plan_export_transfer(
        ExportTransfer::FinalPicture,
        ComputeTarget::Both,
        true,
        true,
        false,
    );
    assert_eq!(hdr_refused, TransferPlan::FullData);
    says(
        "an HDR map that cannot be sent to the coordinator is rendered with full data \
         on this computer",
    );

    let failed = || FinalPictureOutcome::Failed("x".to_owned());
    assert!(matches!(
        final_picture_follow_up(failed(), ComputeTarget::RemoteOnly),
        FinalPictureFollowUp::Fail(_)
    ));
    says("the coordinator alone; if the final picture fails, the export fails |");
    assert!(matches!(
        final_picture_follow_up(failed(), ComputeTarget::Both),
        FinalPictureFollowUp::FallBackToFullData {
            decline: Decline::Once,
            ..
        }
    ));
    says("if the final picture fails, the image is rendered with full data |");
}

fn progress_update() -> RemoteUpdate {
    RemoteUpdate::Progress {
        request_id: REQUEST_ID,
        samples_done: 1,
        rows_done: 0,
    }
}

/// One pass of the wait: the message first, then the deadlines.
fn pass(
    watch: &mut ReplyWatch,
    sent: Option<Instant>,
    now: Instant,
    update: &RemoteUpdate,
) -> Option<Overdue> {
    if is_sign_of_life(update) {
        watch.sign_of_life(now);
    }
    watch.overdue(sent, None, now)
}

#[test]
fn an_early_contribution_does_not_shorten_the_first_reply_window() {
    let started = Instant::now();
    let sent = started + Duration::from_secs(12);
    let mut watch = ReplyWatch::new(started);
    let connected = test_updates::connected(REQUEST_ID);
    let early = started + Duration::from_secs(2);
    assert_eq!(pass(&mut watch, None, early, &connected), None);
    watch.sent_more(sent + Duration::from_millis(250));
    let first = sent + Duration::from_secs(10);
    assert_eq!(
        pass(&mut watch, Some(sent), first, &progress_update()),
        None
    );
    let end = first + liveness_deadline(true);
    assert!(matches!(
        watch.overdue(Some(sent), None, end),
        Some(Overdue::Silent(_))
    ));
}

#[test]
fn unrelated_chatter_cannot_extend_dispatch_or_first_reply_deadlines() {
    let started = Instant::now();
    let mut transport = ReplyWatch::new(started);
    let connected = test_updates::connected(REQUEST_ID);
    let capabilities = RemoteUpdate::CapabilityChanged {
        request_id: REQUEST_ID,
        render: None,
    };
    assert!(matches!(
        pass(
            &mut transport,
            None,
            started + DISPATCH_TIMEOUT,
            &connected
        ),
        Some(Overdue::NotSent(_))
    ));

    let sent = started + Duration::from_secs(5);
    let mut watch = ReplyWatch::new(started);
    let deadline = sent + liveness_deadline(false);
    let mut now = sent;
    let mut chatter = [&connected, &capabilities].into_iter().cycle();
    while now < deadline {
        let update = chatter.next().expect("the cycle never ends");
        assert_eq!(pass(&mut watch, Some(sent), now, update), None);
        now += Duration::from_millis(50);
    }
    let update = chatter.next().expect("the cycle never ends");
    assert!(matches!(
        pass(&mut watch, Some(sent), deadline, update),
        Some(Overdue::Silent(_))
    ));

    // A heartbeat in the pass in which the deadline ends still counts.
    let mut heard = ReplyWatch::new(started);
    assert_eq!(
        pass(&mut heard, Some(sent), deadline, &progress_update()),
        None
    );
}

// ---- plan_export_transfer --------------------------------------------------------

#[test]
fn final_picture_is_used_only_when_asked_for_with_a_usable_remote() {
    use ComputeTarget::{Both, LocalOnly, RemoteOnly};
    use ExportTransfer::{FinalPicture, FullData};
    let plan = plan_export_transfer;
    assert_eq!(
        plan(FinalPicture, Both, true, false, false),
        TransferPlan::FinalPicture
    );
    assert_eq!(
        plan(FinalPicture, RemoteOnly, true, false, false),
        TransferPlan::FinalPicture
    );
    // Asked for full data, local-only, no remote, or an HDR scene: never.
    assert_eq!(
        plan(FullData, Both, true, false, false),
        TransferPlan::FullData
    );
    assert_eq!(
        plan(FinalPicture, LocalOnly, true, false, false),
        TransferPlan::FullData
    );
    assert_eq!(
        plan(FinalPicture, Both, false, false, false),
        TransferPlan::FullData
    );
    assert_eq!(
        plan(FinalPicture, Both, true, true, false),
        TransferPlan::FullData
    );
    // A remote that already refused is not asked again.
    assert_eq!(
        plan(FinalPicture, Both, true, false, true),
        TransferPlan::FullDataRefusedBefore
    );
    assert_eq!(
        plan(FullData, Both, true, false, true),
        TransferPlan::FullData
    );
}

/// Both reasons of the caller, a map without a file and inclusions that cannot be sent, are a
/// refused scene.
#[test]
fn a_scene_that_cannot_be_sent_never_asks_for_a_final_picture() {
    use ComputeTarget::{Both, RemoteOnly};
    let map = Arc::new(EnvironmentMap::uniform(2, 2, [1.0, 1.0, 1.0]));
    let inclusions = inclusions_refusal(
        false,
        &material_with_unwireable_inclusions(),
        &SceneEffects::default(),
    )
    .is_err();
    let hdr_map = remote_can_render(Some(&map), true).is_err();
    for refused in [inclusions, hdr_map] {
        assert!(refused);
        for target in [Both, RemoteOnly] {
            let plan = |scene_refused| {
                plan_export_transfer(
                    ExportTransfer::FinalPicture,
                    target,
                    true,
                    scene_refused,
                    false,
                )
            };
            assert_eq!(plan(refused), TransferPlan::FullData, "{target:?}");
            assert_eq!(plan(false), TransferPlan::FinalPicture, "{target:?}");
        }
    }
}

// ---- final_picture_follow_up: the UNSUPPORTED_REQUEST / failure fallbacks ----------

#[test]
fn unsupported_request_falls_back_to_full_data_and_is_remembered() {
    for target in [ComputeTarget::Both, ComputeTarget::RemoteOnly] {
        let follow_up = final_picture_follow_up(
            FinalPictureOutcome::Unsupported("not a coordinator".to_string()),
            target,
        );
        let FinalPictureFollowUp::FallBackToFullData { note, decline } = follow_up else {
            panic!("expected a fallback, got {follow_up:?}");
        };
        assert_eq!(
            decline,
            Decline::Session,
            "a plain worker will not grow the feature on a retry"
        );
        assert!(note.contains("Full Data"), "{note}");
    }
}

#[test]
fn a_failure_falls_back_under_both_but_fails_under_remote_only() {
    let both = final_picture_follow_up(
        FinalPictureOutcome::Failed("All remote workers were lost".to_string()),
        ComputeTarget::Both,
    );
    assert!(matches!(
        both,
        FinalPictureFollowUp::FallBackToFullData { decline: Decline::Once, ref note }
            if note.contains("All remote workers were lost")
    ));
    let remote_only = final_picture_follow_up(
        FinalPictureOutcome::Failed("boom".to_string()),
        ComputeTarget::RemoteOnly,
    );
    assert!(matches!(remote_only, FinalPictureFollowUp::Fail(ref m) if m.contains("boom")));
}

#[test]
fn a_picture_is_used_and_a_cancel_stays_a_cancel() {
    assert_eq!(
        final_picture_follow_up(
            FinalPictureOutcome::Completed {
                rgba: vec![1, 2, 3, 4],
                reclaimed_samples: 0,
                lost_light: false,
            },
            ComputeTarget::Both
        ),
        FinalPictureFollowUp::Use(vec![1, 2, 3, 4])
    );
    assert_eq!(
        final_picture_follow_up(FinalPictureOutcome::Cancelled, ComputeTarget::RemoteOnly),
        FinalPictureFollowUp::Cancelled
    );
}

#[test]
fn refusals_are_remembered_per_endpoint_until_forgotten() {
    let worker = WorkerSettings {
        address: "final-picture-refusal-test.invalid:7878".to_string(),
        ..WorkerSettings::default()
    };
    let other = WorkerSettings {
        address: "final-picture-other-test.invalid:7878".to_string(),
        ..WorkerSettings::default()
    };
    let stamp = stamp_final_picture(&worker);
    remember_final_picture_refused(&stamp);
    assert!(final_picture_refused(&stamp));
    assert!(!final_picture_refused(&stamp_final_picture(&other)));

    forget_final_picture_refusals(Some(&worker), None);
    assert!(!final_picture_refused(&stamp_final_picture(&worker)));
}

#[test]
fn what_a_missing_picture_means_for_the_next_ones() {
    use ComputeTarget::{Both, RemoteOnly};
    let unsupported = || FinalPictureOutcome::Unsupported("no workers".to_owned());
    let failed = || FinalPictureOutcome::Failed("boom".to_owned());
    let refused = || FinalPictureOutcome::Refused("too old".to_owned());
    let full_data = |note: &str, decline| FinalPictureFollowUp::FallBackToFullData {
        note: note.to_owned(),
        decline,
    };
    let no_support = || {
        full_data(
            "The coordinator does not support Final Picture Only (no workers); using Full \
             Data instead.",
            Decline::Session,
        )
    };
    for (outcome, target, expected) in [
        (unsupported(), Both, no_support()),
        (unsupported(), RemoteOnly, no_support()),
        (
            failed(),
            Both,
            full_data(
                "The final picture failed (boom); continuing with Full Data.",
                Decline::Once,
            ),
        ),
        (
            failed(),
            RemoteOnly,
            FinalPictureFollowUp::Fail("The final picture failed: boom".to_owned()),
        ),
        (
            refused(),
            Both,
            full_data(
                "The final picture failed (too old); continuing with Full Data.",
                Decline::Sweep,
            ),
        ),
        (
            refused(),
            RemoteOnly,
            FinalPictureFollowUp::Fail("The coordinator cannot render this (too old).".to_owned()),
        ),
    ] {
        assert_eq!(final_picture_follow_up(outcome, target), expected, "{target:?}");
    }

    let x = || "x".to_owned();
    assert_eq!(
        judged_picture(FinalPictureOutcome::Failed(x()), true),
        FinalPictureOutcome::Refused(x())
    );
    assert_eq!(
        judged_picture(FinalPictureOutcome::Failed(x()), false),
        FinalPictureOutcome::Failed(x())
    );
    assert_eq!(judged_picture(came(), true), came());
}

// ---- picture_with_retries: a Remote Only picture is asked for again ----------------

/// A finished picture.
fn came() -> FinalPictureOutcome {
    FinalPictureOutcome::Completed {
        rgba: vec![1, 2, 3, 4],
        reclaimed_samples: 0,
        lost_light: false,
    }
}

#[test]
fn the_reasons_for_a_failed_picture_name_the_coordinator() {
    assert_eq!(
        decode_final_picture(&Accumulator::new(4, 4), 4, 4),
        Err("the coordinator finished without sending a picture".to_owned())
    );
    let rgba = vec![9_u8; 2 * 2 * 4];
    let png = pleochroma_net::display::encode_rgba8(DisplayEncoding::Png, 2, 2, &rgba).unwrap();
    assert_eq!(
        decode_final_picture(&accumulator_with_final_image(2, 2, &png), 4, 4),
        Err("the coordinator sent a 2x2 picture for a 4x4 request".to_owned())
    );
    let broken = decode_final_picture(&accumulator_with_final_image(2, 2, b"no png"), 2, 2)
        .expect_err("the payload is no picture");
    assert!(
        broken.starts_with("the coordinator's picture did not decode: "),
        "{broken}"
    );

    let cancelled = on_update(
        RemoteUpdate::Done {
            request_id: 1,
            cancelled: true,
        },
        &Mutex::new(Accumulator::new(4, 4)),
        4,
        4,
        0,
        &mut |_, _, _| {},
    );
    assert_eq!(
        cancelled,
        Some(FinalPictureOutcome::Failed(
            "the coordinator cancelled the render without being asked".to_owned()
        ))
    );

    assert_eq!(
        overdue_picture(Overdue::CancelUnanswered),
        FinalPictureOutcome::Cancelled
    );
    for (overdue, seconds) in [
        (Overdue::NotSent(Duration::from_secs(45)), 45),
        (Overdue::Silent(Duration::from_secs(30)), 30),
    ] {
        assert_eq!(
            overdue_picture(overdue),
            FinalPictureOutcome::Failed(format!("the coordinator was silent for {seconds}s"))
        );
    }
}

// ---- The picture -> RGBA -> PNG path ---------------------------------------------

/// A small deterministic accumulation buffer.
fn accumulation(width: u32, height: u32) -> Vec<Vec3> {
    (0..width * height)
        .map(|i| {
            let f = i as f32;
            Vec3::new(
                f.mul_add(0.11, 0.3),
                f.mul_add(0.07, 0.2),
                0.1 + (f * 0.13) % 2.0,
            )
        })
        .collect()
}

/// An accumulator holding `png` as request 1's `FINAL_IMAGE`, as the connection
/// thread leaves it before `DONE`.
fn accumulator_with_final_image(width: u32, height: u32, png: &[u8]) -> Accumulator {
    let mut acc = Accumulator::new(width, height);
    acc.begin_request(1);
    let header = FinalImageHeader {
        request_id: 1,
        width,
        height,
        samples_done: 16,
        encoding: DisplayEncoding::Png,
        payload_len: u32::try_from(png.len()).expect("test PNG fits in u32"),
        lost: pleochroma_net::messages::LostLight::NONE,
    };
    acc.apply(&StreamEvent::FinalImage(header), Some(png))
        .expect("a well-formed picture applies");
    acc
}

/// The server tone-maps with the same function and sends a lossless PNG, so the decoded
/// picture equals the local tone-mapped bytes, and the PNG written from it (ICC included)
/// is byte-identical to a local export, for sRGB and a wide-gamut space alike.
#[test]
fn a_decoded_final_picture_writes_the_same_png_as_a_local_export() {
    let (width, height) = (7_u32, 5_u32);
    let accum = accumulation(width, height);
    let dir = tempfile::tempdir().unwrap();
    for color_space in [ColorSpace::Srgb, ColorSpace::DisplayP3] {
        let local = tonemap_accumulation(width, height, 16, &accum, color_space);
        let wire =
            pleochroma_net::display::encode_rgba8(DisplayEncoding::Png, width, height, &local)
                .unwrap();
        let acc = accumulator_with_final_image(width, height, &wire);
        let remote = decode_final_picture(&acc, width, height).expect("decodes");
        assert_eq!(
            remote, local,
            "{color_space:?}: lossless relative to the product"
        );

        let local_path = dir.path().join(format!("local_{color_space:?}.png"));
        let remote_path = dir.path().join(format!("remote_{color_space:?}.png"));
        save_png(&local_path, width, height, &local, color_space).unwrap();
        save_png(&remote_path, width, height, &remote, color_space).unwrap();
        assert_eq!(
            std::fs::read(&local_path).unwrap(),
            std::fs::read(&remote_path).unwrap(),
            "{color_space:?}"
        );
    }
}

// ---- on_update: RemoteUpdate::Preview -> a progress preview ----------------------

/// A `RemoteUpdate::Preview` from the coordinator's periodic look at a `FinalImageRequest`
/// (`coordinator::job::serve_final_image`) must reach `on_progress` as a tone-mapped image.
#[test]
fn a_preview_update_becomes_a_progress_preview() {
    let (width, height) = (4_u32, 3_u32);
    let accumulator = Mutex::new(Accumulator::new(width, height));
    accumulator.lock().unwrap().begin_request(1);

    let radiance_buf = accumulation(width, height);
    let mut encoder = PayloadEncoder::new(PayloadEncoding::Raw);
    let wire_payload = encoder.encode(radiance::as_bytes(&radiance_buf));
    let header = PreviewHeader::for_encoded(1, width, height, 7, &wire_payload);
    accumulator
        .lock()
        .unwrap()
        .apply(&StreamEvent::Preview(header), Some(wire_payload.bytes))
        .expect("a well-formed PREVIEW applies");

    let mut seen: Option<(u32, u32, Option<SharedPixelBuffer<Rgba8Pixel>>)> = None;
    let outcome = on_update(
        RemoteUpdate::Preview { request_id: 1 },
        &accumulator,
        width,
        height,
        0,
        &mut |samples_done, local_done, preview| seen = Some((samples_done, local_done, preview)),
    );

    assert!(outcome.is_none(), "a PREVIEW never ends the request");
    let (samples_done, local_done, preview) =
        seen.expect("on_progress must fire for a PREVIEW update");
    assert_eq!(
        samples_done, 7,
        "must report the snapshot's own samples_done"
    );
    assert_eq!(
        local_done, 0,
        "must pass the caller's own local_done through"
    );
    let preview = preview.expect("a PREVIEW update must carry a tone-mapped image");
    assert_eq!(preview.width(), width);
    assert_eq!(preview.height(), height);
}

// ---- Viewer contribution: history and reclaim reporting ----

#[test]
fn a_delayed_old_export_cannot_restore_history_after_same_address_replacement() {
    let old = WorkerSettings {
        address: "final-picture-replaced-test.invalid:7878".into(),
        cert_dir: "old-certs".into(),
        ..WorkerSettings::default()
    };
    let next = WorkerSettings {
        cert_dir: "next-certs".into(),
        ..old.clone()
    };
    let pending = stamp_final_picture(&old);
    record_split_rates(&pending, 100, Some(25.0), Some(75.0));
    remember_final_picture_refused(&pending);
    assert!(!final_picture_refused(&stamp_final_picture(&next)));

    forget_final_picture_refusals(Some(&old), Some(&next));
    let active = stamp_final_picture(&next);
    record_split_rates(&active, 100, Some(50.0), Some(50.0));
    record_split_rates(&pending, 100, Some(1.0), Some(9.0));
    remember_final_picture_refused(&pending);

    assert!(!final_picture_refused(&active));
    assert_eq!(split_rates(&active, 200), (Some(25.0), Some(25.0)));
    let old_after_reset = stamp_final_picture(&old);
    assert!(!final_picture_refused(&old_after_reset));
    assert_eq!(split_rates(&old_after_reset, 100), (None, None));

    forget_final_picture_refusals(Some(&next), Some(&next));
    record_split_rates(&active, 100, Some(1.0), Some(9.0));
    remember_final_picture_refused(&active);
    let resaved = stamp_final_picture(&next);
    assert!(!final_picture_refused(&resaved));
    assert_eq!(split_rates(&resaved, 100), (None, None));
}

/// `on_update`'s `DONE` arm must unpack `Accumulator::done_stats().reclaimed_samples`
/// into `FinalPictureOutcome::Completed`, not just decode the picture -- this is the
/// data `worker::final_picture::final_picture` turns into a "the coordinator rendered N
/// of your samples itself" note.
#[test]
fn a_reclaim_in_done_stats_becomes_a_note() {
    let (width, height) = (2_u32, 2_u32);
    let rgba = vec![5_u8; (width * height * 4) as usize];
    let png =
        pleochroma_net::display::encode_rgba8(DisplayEncoding::Png, width, height, &rgba).unwrap();
    let acc = Mutex::new(accumulator_with_final_image(width, height, &png));
    acc.lock()
        .unwrap()
        .apply(
            &StreamEvent::Done(Done {
                request_id: 1,
                cancelled: false,
                stats: Stats {
                    samples_done: 16,
                    requested_cadence_ms: 0,
                    effective_cadence_ms: 0,
                    reclaimed_samples: 3,
                },
            }),
            None,
        )
        .expect("a well-formed DONE applies");

    let outcome = on_update(
        RemoteUpdate::Done {
            request_id: 1,
            cancelled: false,
        },
        &acc,
        width,
        height,
        0,
        &mut |_, _, _| {},
    );
    let Some(FinalPictureOutcome::Completed {
        reclaimed_samples, ..
    }) = outcome
    else {
        panic!("expected a completed picture carrying reclaimed_samples, got {outcome:?}");
    };
    assert_eq!(reclaimed_samples, 3);
}

/// Fails when a picture whose header says it lost light completes as a clean one, or a
/// clean one does not.
#[test]
fn a_lossy_picture_completes_saying_so() {
    let (width, height) = (2_u32, 2_u32);
    let rgba = vec![5_u8; (width * height * 4) as usize];
    let png =
        pleochroma_net::display::encode_rgba8(DisplayEncoding::Png, width, height, &rgba).unwrap();
    for pixels in [0_u32, 3] {
        let mut acc = Accumulator::new(width, height);
        acc.begin_request(1);
        let header = FinalImageHeader {
            request_id: 1,
            width,
            height,
            samples_done: 16,
            encoding: DisplayEncoding::Png,
            payload_len: u32::try_from(png.len()).expect("test PNG fits in u32"),
            lost: pleochroma_net::messages::LostLight {
                solves: u64::from(pixels),
                pixels,
            },
        };
        acc.apply(&StreamEvent::FinalImage(header), Some(&png))
            .unwrap();
        let done = RemoteUpdate::Done {
            request_id: 1,
            cancelled: false,
        };
        let outcome = on_update(done, &Mutex::new(acc), width, height, 0, &mut |_, _, _| {});
        let Some(FinalPictureOutcome::Completed { lost_light, .. }) = outcome else {
            panic!("expected a completed picture, got {outcome:?}");
        };
        assert_eq!(lost_light, pixels > 0);
    }
}
