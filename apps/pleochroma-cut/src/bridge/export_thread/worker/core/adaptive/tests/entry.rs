//! Adaptive renders through the export's entry point, `render_image_rgba`.

use super::*;
use crate::{
    bridge::export_thread::{
        params::RemoteSelection,
        worker::{RenderedImage, render_image_rgba},
    },
    settings::{ExportTransfer, WorkerSettings},
};
use pleochroma::{color::ColorSpace, renderer::tonemap::tonemap_accumulation};

#[test]
fn the_picture_goes_through_the_exports_own_tone_map() {
    let scene = capture();
    let cancel = AtomicBool::new(false);
    let (size, cap) = (24_u32, 32_u32);
    let settings = settings(cap, 0.5);
    let done = completed(render(
        &scene,
        size,
        cap,
        taps_with(settings),
        ComputeTarget::LocalOnly,
        &cancel,
        |_| {},
    ));
    let recorder = std::sync::Arc::new(Recorder::default());
    let rgba = render_image_rgba(
        RenderSetup {
            scene: &scene,
            pose: (0.3, 0.2),
            params: params(&scene, size, cap),
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ColorSpace::Srgb,
        &RemoteSelection::local_only(),
        &mut AccumulationCarry::with_taps(RenderTaps {
            sink: Some(recorder.clone()),
            adaptive: Some(settings),
            ..RenderTaps::default()
        }),
        &cancel,
        |_| {},
    );
    let RenderedImage::Rgba(rgba) = rgba else {
        panic!("the picture renders")
    };
    assert_eq!(
        rgba,
        tonemap_accumulation(size, size, 1, &done.accum, ColorSpace::Srgb),
        "the means go through `tonemap_accumulation` with a count of 1"
    );
    // The final image reached the sink with the real counts.
    let stats = done.adaptive.expect("stats");
    let seen = recorder.seen.lock().unwrap();
    let (kind, samples, counts, means) = seen.last().expect("the final image is published");
    assert_eq!(*kind, LinearImageKind::Final);
    assert_eq!(*samples, stats.samples_done);
    assert_eq!(*counts, stats.counts);
    assert_eq!(means.len(), (size * size) as usize);
    drop(seen);
}

#[test]
fn remote_only_without_a_coordinator_ends_with_where_to_render_instead() {
    let scene = capture();
    let cancel = AtomicBool::new(false);
    let remote = RemoteSelection {
        compute_target: ComputeTarget::RemoteOnly,
        ..RemoteSelection::local_only()
    };
    let outcome = render_image_rgba(
        RenderSetup {
            scene: &scene,
            pose: (0.3, 0.2),
            params: params(&scene, 16, 16),
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ColorSpace::Srgb,
        &remote,
        &mut AccumulationCarry::with_taps(taps_with(settings(16, 0.5))),
        &cancel,
        |_| {},
    );
    let RenderedImage::Failed(message) = outcome else {
        panic!("there is no coordinator to render on")
    };
    assert_eq!(message, super::super::remote_lane::NO_WORKER);
}

#[test]
fn an_adaptive_render_says_once_that_it_needs_full_data() {
    const NOTE: &str = "Final Picture Only is not used: adaptive sampling needs Full Data.";
    let scene = capture();
    let cancel = AtomicBool::new(false);
    let dir = tempfile::tempdir().unwrap();
    let remote = RemoteSelection {
        compute_target: ComputeTarget::Both,
        worker: Some(WorkerSettings {
            address: "adaptive-full-data.invalid:1".to_owned(),
            cert_dir: dir.path().join("no-such-bundle").display().to_string(),
            ..WorkerSettings::default()
        }),
        transfer: ExportTransfer::FinalPicture,
        contribute_local: false,
    };
    let picture = |remote: &RemoteSelection, carry: &mut AccumulationCarry| {
        let mut notes = Vec::new();
        let image = render_image_rgba(
            RenderSetup {
                scene: &scene,
                pose: (0.3, 0.2),
                params: params(&scene, 24, 64),
                gpu: &GpuBackend::disabled(),
                local_compute: LocalComputeTarget::Cpu,
            },
            ColorSpace::Srgb,
            remote,
            carry,
            &cancel,
            |progress| notes.extend(progress.into_note()),
        );
        assert!(matches!(image, RenderedImage::Rgba(_)));
        notes
    };

    let mut carry = AccumulationCarry::with_taps(taps_with(settings(64, 0.5)));
    let mut notes = picture(&remote, &mut carry);
    notes.extend(picture(&remote, &mut carry));
    assert_eq!(
        notes.iter().filter(|note| *note == NOTE).count(),
        1,
        "{notes:?}"
    );

    let full_data = RemoteSelection {
        transfer: ExportTransfer::FullData,
        ..remote
    };
    let mut carry = AccumulationCarry::with_taps(taps_with(settings(64, 0.5)));
    let notes = picture(&full_data, &mut carry);
    assert!(notes.iter().all(|note| note != NOTE), "{notes:?}");
}
