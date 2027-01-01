//! The adaptive sampling gating of a build without the `adaptive-sampling` feature: the decision
//! and the note.

use super::*;
use crate::{
    bridge::{
        export_thread::{
            params::RemoteSelection,
            worker::{RenderedImage, render_image_rgba},
        },
        render_thread::RenderContext,
    },
    settings::ExportTransfer,
};
use pleochroma::{color::ColorSpace, renderer::adaptive::AdaptiveSettings};

/// The note a build without the `adaptive-sampling` feature gives for a render that asks for
/// adaptive sampling.
const NOTE: &str = "Adaptive sampling off: this build has no adaptive sampling.";

/// The taps of a job file that asks for adaptive sampling.
fn asks_for_adaptive() -> RenderTaps {
    RenderTaps {
        adaptive: Some(AdaptiveSettings::provisional(8)),
        ..RenderTaps::default()
    }
}

/// One CPU picture of the default scene, `size` pixels square with `samples` samples per pixel;
/// its notes go to `notes`.
fn picture(
    (size, samples): (u32, u32),
    remote: &RemoteSelection,
    carry: &mut AccumulationCarry,
    notes: &mut Vec<String>,
) -> Vec<u8> {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    let image = render_image_rgba(
        RenderSetup {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            params: ExportParams {
                engine: scene.engine,
                width: size,
                height: size,
                samples_per_pixel: samples,
                max_bounces: scene.max_bounces,
            },
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ColorSpace::Srgb,
        remote,
        carry,
        &AtomicBool::new(false),
        |progress| notes.extend(progress.into_note()),
    );
    let RenderedImage::Rgba(rgba) = image else {
        panic!("the picture renders");
    };
    rgba
}

/// A request the build drops does not cost the chosen transfer.
#[test]
fn a_job_with_adaptive_settings_keeps_the_final_picture_in_a_build_without_them() {
    let dir = tempfile::tempdir().unwrap();
    let remote = RemoteSelection {
        compute_target: ComputeTarget::Both,
        worker: Some(WorkerSettings {
            address: "adaptive-off.invalid:1".to_owned(),
            cert_dir: dir.path().join("no-such-bundle").display().to_string(),
            ..WorkerSettings::default()
        }),
        transfer: ExportTransfer::FinalPicture,
        contribute_local: false,
    };
    let mut carry = AccumulationCarry::with_taps(asks_for_adaptive());
    let mut notes = Vec::new();
    let rgba = picture((4, 1), &remote, &mut carry, &mut notes);
    assert_eq!(rgba.len(), 64);
    assert_eq!(notes.first().map(String::as_str), Some(NOTE), "{notes:?}");
    assert!(
        notes
            .get(1)
            .is_some_and(|note| note.starts_with("The final picture failed (")),
        "{notes:?}"
    );
    assert!(carry.taps.adaptive.is_none());
}

/// A render that asks for adaptive sampling is the plain render at its own samples per pixel,
/// and a sweep says why once.
#[test]
fn a_render_that_asks_for_adaptive_sampling_renders_plain_and_reports_the_note() {
    let remote = RemoteSelection::local_only();
    let mut carry = AccumulationCarry::with_taps(asks_for_adaptive());
    let mut notes = Vec::new();
    let first = picture((8, 4), &remote, &mut carry, &mut notes);
    let second = picture((8, 4), &remote, &mut carry, &mut notes);
    let mut plain_notes = Vec::new();
    let plain = picture(
        (8, 4),
        &remote,
        &mut AccumulationCarry::default(),
        &mut plain_notes,
    );
    assert_eq!(first, plain);
    assert_eq!(second, plain);
    assert_eq!(notes, [NOTE], "the note is reported once");
    assert!(plain_notes.is_empty(), "{plain_notes:?}");
}
