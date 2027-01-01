//! Which transfer a picture takes, what the cutter reads about it, and what a failed final
//! picture costs.

use super::super::plan::unused_cache_note;
use super::*;
use crate::{
    bridge::{
        export_thread::worker::taps::{LinearImage, RawTapSink, RenderTaps},
        remote::scripted_peer::{ScriptedPeer, welcome_as},
    },
    settings::LocalComputeTarget,
};
use pleochroma_net::messages::{
    Backend, ClientMessage, ErrorMsg, StreamEvent, error_codes, read_control_message,
    write_stream_event,
};
use pleochroma::renderer::{
    accel::PathCacheSettings,
    adaptive::AdaptiveSettings,
    engine::{EngineSpec, RenderEngine},
    gpu_backend::GpuBackend,
};
use std::{
    io::Write as _,
    path::Path,
    sync::{Arc, atomic::AtomicUsize},
};

const ADAPTIVE_NOTE: &str = "Final Picture Only is not used: adaptive sampling needs Full Data.";
const CACHE_COORDINATOR_NOTE: &str =
    "Path Cache is not used: the coordinator renders the finished picture.";
const CACHE_REMOTE_ONLY_NOTE: &str =
    "Path Cache is not used: with Remote Only this computer renders nothing.";

/// A coordinator without a certificate folder: a request fails before any network call.
fn unreachable(name: &str, dir: &Path, compute_target: ComputeTarget) -> RemoteSelection {
    RemoteSelection {
        compute_target,
        worker: Some(WorkerSettings {
            address: format!("{name}.invalid:1"),
            cert_dir: dir.join("no-such-bundle").display().to_string(),
            ..WorkerSettings::default()
        }),
        transfer: ExportTransfer::FinalPicture,
        contribute_local: false,
    }
}

/// One 4 x 4 picture of `scene` with one sample on the CPU.
fn render(
    scene: &SceneSnapshot,
    remote: &RemoteSelection,
    carry: &mut AccumulationCarry,
    report_progress: impl FnMut(ExportProgress),
) -> RenderedImage {
    render_image_rgba(
        RenderSetup {
            scene,
            pose: (scene.yaw, scene.pitch),
            params: ExportParams {
                engine: scene.engine,
                width: 4,
                height: 4,
                samples_per_pixel: 1,
                max_bounces: scene.max_bounces,
            },
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ColorSpace::Srgb,
        remote,
        carry,
        &AtomicBool::new(false),
        report_progress,
    )
}

/// One 4 x 4 picture of `scene()` with one sample on the CPU; the messages go to `messages`.
fn picture(
    remote: &RemoteSelection,
    carry: &mut AccumulationCarry,
    messages: &mut Vec<ExportProgress>,
) -> RenderedImage {
    render(&scene(), remote, carry, |message| messages.push(message))
}

#[test]
fn the_note_of_a_tail_taken_back_names_no_cause() {
    assert_eq!(reclaimed_note(0, 10), None);
    assert_eq!(reclaimed_note(5, 0), None);
    assert_eq!(
        reclaimed_note(3, 10).as_deref(),
        Some("The coordinator rendered 3 of the 10 samples reserved for this computer itself.")
    );
    assert_eq!(
        reclaimed_note(99, 10).as_deref(),
        Some("The coordinator rendered 10 of the 10 samples reserved for this computer itself.")
    );
}

#[test]
fn a_sweep_asks_for_a_final_picture_again_after_one_failure() {
    let dir = tempfile::tempdir().unwrap();
    let remote = unreachable("sweep-retry", dir.path(), ComputeTarget::Both);
    let mut carry = AccumulationCarry::default();
    let mut messages = Vec::new();
    for expected in [
        FinalPictureTransferMemory::FailedOnce,
        FinalPictureTransferMemory::Declined,
        FinalPictureTransferMemory::Declined,
    ] {
        let image = picture(&remote, &mut carry, &mut messages);
        assert!(matches!(image, RenderedImage::Rgba(ref rgba) if rgba.len() == 64));
        assert_eq!(carry.final_picture_transfer, expected);
    }
    let stamp = carry.final_picture_worker.as_ref().unwrap();
    assert!(!final_picture_refused(stamp));
}

#[test]
fn a_failed_final_picture_starts_the_bar_again_before_its_note() {
    let dir = tempfile::tempdir().unwrap();
    let remote = unreachable("restart", dir.path(), ComputeTarget::Both);
    let mut messages = Vec::new();
    picture(&remote, &mut AccumulationCarry::default(), &mut messages);
    let Some(ExportProgress::Tracing(first)) = messages.first() else {
        panic!("the restart comes first");
    };
    assert_eq!(first.fraction, 0.0);
    assert_eq!((first.samples_done, first.samples_total), (0, 1));
    assert!(first.preview.is_none());
    assert!(matches!(
        messages.get(1),
        Some(ExportProgress::Note(text)) if text.starts_with("The final picture failed (")
    ));
    let last = messages
        .iter()
        .rev()
        .find_map(|message| match message {
            ExportProgress::Tracing(tick) => Some((tick.samples_done, tick.samples_total)),
            _ => None,
        });
    assert_eq!(last, Some((1, 1)));
}

/// A coordinator that refuses every final picture for good, and the requests it has read.
fn refusing_coordinator() -> (ScriptedPeer, Arc<AtomicUsize>) {
    let requests = Arc::new(AtomicUsize::new(0));
    let counted = Arc::clone(&requests);
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        move |_, stream| {
            while let Ok(ClientMessage::FinalImageRequest(request)) = read_control_message(stream) {
                counted.fetch_add(1, Ordering::SeqCst);
                let refusal = StreamEvent::Error(ErrorMsg {
                    code: error_codes::VALIDATION_FAILED,
                    message: "no".into(),
                    request_id: Some(request.request_id),
                });
                write_stream_event(&mut *stream, &refusal, None).expect("the refusal");
                stream.flush().expect("sent");
            }
        },
    );
    (peer, requests)
}

#[test]
fn a_picture_the_coordinator_refuses_ends_a_remote_only_export_at_once() {
    let (peer, requests) = refusing_coordinator();
    let selection = |compute_target| RemoteSelection {
        compute_target,
        worker: Some(peer.worker().clone()),
        transfer: ExportTransfer::FinalPicture,
        contribute_local: false,
    };

    let mut messages = Vec::new();
    let image = picture(
        &selection(ComputeTarget::RemoteOnly),
        &mut AccumulationCarry::default(),
        &mut messages,
    );
    assert!(matches!(
        image,
        RenderedImage::Failed(ref text) if text == "The coordinator cannot render this (no)."
    ));
    assert!(messages.is_empty());
    assert_eq!(requests.load(Ordering::SeqCst), 1);

    let remote = selection(ComputeTarget::Both);
    let mut carry = AccumulationCarry::default();
    for _ in 0..2 {
        let image = picture(&remote, &mut carry, &mut messages);
        assert!(matches!(image, RenderedImage::Rgba(ref rgba) if rgba.len() == 64));
    }
    assert_eq!(requests.load(Ordering::SeqCst), 2);
    assert_eq!(
        carry.final_picture_transfer,
        FinalPictureTransferMemory::Declined
    );
    let stamp = carry.final_picture_worker.as_ref().unwrap();
    assert!(!final_picture_refused(stamp));
}

#[test]
fn a_refusal_known_before_the_sweep_is_only_noted() {
    let dir = tempfile::tempdir().unwrap();
    let remote = unreachable("refused-before", dir.path(), ComputeTarget::Both);
    remember_final_picture_refused(&remote::stamp_final_picture(
        remote.worker.as_ref().unwrap(),
    ));
    let mut carry = AccumulationCarry::default();
    let mut messages = Vec::new();
    picture(&remote, &mut carry, &mut messages);
    picture(&remote, &mut carry, &mut messages);

    let note = "The coordinator does not support Final Picture Only; using Full Data.";
    assert!(matches!(
        messages.first(),
        Some(ExportProgress::Note(text)) if text == note
    ));
    let notes: Vec<&str> = messages
        .iter()
        .filter_map(|message| match message {
            ExportProgress::Note(text) => Some(text.as_str()),
            _ => None,
        })
        .collect();
    assert_eq!(notes.iter().filter(|text| **text == note).count(), 1);
    assert!(
        notes.iter().all(|text| !text.contains("final picture failed")),
        "{notes:?}"
    );
    assert!(messages.iter().all(|message| !matches!(
        message,
        ExportProgress::Tracing(tick) if tick.samples_done == 0
    )));
}

/// A sink that drops what it gets.
#[derive(Debug)]
struct NoSink;

impl RawTapSink for NoSink {
    fn linear_image(&self, _image: &LinearImage<'_>) {}
}

fn adaptive_taps() -> RenderTaps {
    RenderTaps {
        adaptive: Some(AdaptiveSettings::provisional(8)),
        ..RenderTaps::default()
    }
}

/// The taps, the compute choice, the transfer and the memory of a sweep, and the plan and
/// sentence they give.
type TransferRow = (
    RenderTaps,
    ComputeTarget,
    ExportTransfer,
    FinalPictureTransferMemory,
    TransferPlan,
    Option<&'static str>,
);

/// Every reason for a transfer, with a final picture chosen and not.
fn transfer_rows() -> [TransferRow; 10] {
    use ComputeTarget::{Both, LocalOnly, RemoteOnly};
    use ExportTransfer::{FinalPicture, FullData};
    use FinalPictureTransferMemory::{Declined, Untried};
    let offset = RenderTaps {
        sample_offset: 5,
        ..RenderTaps::default()
    };
    let sink = RenderTaps {
        sink: Some(Arc::new(NoSink)),
        ..RenderTaps::default()
    };
    let plain = RenderTaps::default;
    [
        (plain(), Both, FinalPicture, Untried, TransferPlan::FinalPicture, None),
        (plain(), LocalOnly, FinalPicture, Untried, TransferPlan::FullData, None),
        (plain(), Both, FullData, Untried, TransferPlan::FullData, None),
        (plain(), Both, FinalPicture, Declined, TransferPlan::FullDataRefusedBefore, None),
        (adaptive_taps(), Both, FinalPicture, Untried, TransferPlan::FullData, Some(ADAPTIVE_NOTE)),
        (adaptive_taps(), RemoteOnly, FinalPicture, Untried, TransferPlan::FullData, Some(ADAPTIVE_NOTE)),
        (adaptive_taps(), Both, FullData, Untried, TransferPlan::FullData, None),
        (adaptive_taps(), Both, FinalPicture, Declined, TransferPlan::FullData, None),
        (offset, Both, FinalPicture, Untried, TransferPlan::FullData, None),
        (sink, Both, FinalPicture, Untried, TransferPlan::FullData, None),
    ]
}

#[test]
fn a_setting_that_needs_full_data_is_told_only_when_a_final_picture_was_chosen() {
    let dir = tempfile::tempdir().unwrap();
    let rows = transfer_rows().into_iter().enumerate();
    for (row, (taps, target, transfer, memory, plan, note)) in rows {
        let remote = RemoteSelection {
            transfer,
            ..unreachable("planned", dir.path(), target)
        };
        let mut carry = AccumulationCarry::default();
        carry.bind_final_picture_worker(remote.worker.as_ref());
        carry.taps = taps;
        carry.final_picture_transfer = memory;
        let planned = planned_transfer(&scene(), &remote, &carry);
        assert_eq!(planned.plan, plan, "row {row}");
        assert_eq!(planned.note, note, "row {row}");
    }
}

fn cache(persist: bool) -> RenderTaps {
    RenderTaps {
        path_cache: Some(PathCacheSettings {
            persist,
            ..PathCacheSettings::default()
        }),
        ..RenderTaps::default()
    }
}

#[test]
fn a_kept_cache_that_is_not_made_is_explained() {
    use ComputeTarget::{Both, LocalOnly, RemoteOnly};
    use TransferPlan::{FinalPicture, FullData, FullDataRefusedBefore};
    let kept_adaptive = RenderTaps {
        adaptive: Some(AdaptiveSettings::provisional(8)),
        ..cache(true)
    };
    for (taps, is_ray, target, plan, note) in [
        (cache(true), false, Both, FinalPicture, Some(CACHE_COORDINATOR_NOTE)),
        (cache(true), false, RemoteOnly, FinalPicture, Some(CACHE_COORDINATOR_NOTE)),
        (cache(true), false, RemoteOnly, FullData, Some(CACHE_REMOTE_ONLY_NOTE)),
        (cache(true), false, RemoteOnly, FullDataRefusedBefore, Some(CACHE_REMOTE_ONLY_NOTE)),
        (cache(true), false, Both, FullData, None),
        (cache(true), false, LocalOnly, FullData, None),
        (cache(false), false, RemoteOnly, FullData, None),
        (RenderTaps::default(), false, RemoteOnly, FullData, None),
        (kept_adaptive, false, RemoteOnly, FullData, None),
        (cache(true), true, RemoteOnly, FullData, None),
    ] {
        assert_eq!(
            unused_cache_note(&taps, is_ray, target, plan),
            note,
            "{is_ray} {target:?} {plan:?} {taps:?}"
        );
    }
}

#[test]
fn the_planned_transfer_carries_the_note_about_the_cache() {
    use ComputeTarget::{Both, RemoteOnly};
    use ExportTransfer::{FinalPicture, FullData};
    let dir = tempfile::tempdir().unwrap();
    let offset = RenderTaps {
        sample_offset: 5,
        ..cache(true)
    };
    let adaptive = RenderTaps {
        adaptive: Some(AdaptiveSettings::provisional(8)),
        ..cache(true)
    };
    let path_traced = scene();
    let mut ray_traced = scene();
    ray_traced.engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ..EngineSpec::default()
    };
    for (taps, target, transfer, scene, plan, note) in [
        (cache(true), Both, FinalPicture, &path_traced, TransferPlan::FinalPicture, Some(CACHE_COORDINATOR_NOTE)),
        (offset, RemoteOnly, FinalPicture, &path_traced, TransferPlan::FullData, Some(CACHE_REMOTE_ONLY_NOTE)),
        (adaptive, Both, FinalPicture, &path_traced, TransferPlan::FullData, Some(ADAPTIVE_NOTE)),
        (cache(true), Both, FullData, &path_traced, TransferPlan::FullData, None),
        (cache(true), Both, FinalPicture, &ray_traced, TransferPlan::FinalPicture, None),
    ] {
        let remote = RemoteSelection {
            transfer,
            ..unreachable("planned-cache", dir.path(), target)
        };
        let mut carry = AccumulationCarry::default();
        carry.bind_final_picture_worker(remote.worker.as_ref());
        carry.taps = taps;
        let planned = planned_transfer(scene, &remote, &carry);
        assert_eq!(planned.plan, plan);
        assert_eq!(planned.note, note);
    }
}

#[test]
fn a_picture_on_this_computer_alone_can_fail() {
    let remote = RemoteSelection::local_only();
    let mut carry = AccumulationCarry::with_taps(RenderTaps {
        sample_offset: u32::MAX,
        ..RenderTaps::default()
    });
    let image = render(&scene(), &remote, &mut carry, |_| {});
    assert!(matches!(
        image,
        RenderedImage::Failed(ref text) if text == "The requested sample range is too large."
    ));

    let mut broken = scene();
    broken.distance = f32::NAN;
    let image = render(&broken, &remote, &mut AccumulationCarry::default(), |_| {});
    let RenderedImage::Failed(text) = image else {
        panic!("a camera at no distance is refused");
    };
    assert!(text.contains("camera is not valid"), "{text}");
}
