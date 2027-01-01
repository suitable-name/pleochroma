//! Per-frame rendering for the tilt performance video.
//!
//! Each frame goes through `bridge::export_thread::render_image_rgba`, the per-image entry
//! point the still-image export uses too, so both share one render core (local CPU/GPU/hybrid
//! and remote) and cannot drift apart.
//!
//! [`VideoComputeConfig`] holds the compute settings a still-image export reads: the
//! local CPU/GPU/hybrid setting (`RenderContext::local_compute_target`) and the remote
//! endpoint (`AppSettings::remote`), plus the section's "Transfer" choice. The section's
//! "Compute" pill sets `compute_target`. Under `Both`, the remote-unavailable fallback in
//! `render_image_rgba` decides frame by frame whether the remote is reachable. Under
//! `RemoteOnly` there is no fallback, so an unreachable remote fails the frame.
//!
//! # Final picture only
//!
//! With "Transfer: Final picture only" each frame is one `FinalImageRequest`: the remote
//! renders and tone-maps the frame, and the viewer decodes the PNG to RGBA8 and overlays
//! it like a local frame. A coordinator that answers `UNSUPPORTED_REQUEST` is not asked
//! again in the sweep (through the shared `AccumulationCarry`), nor is one that failed
//! twice; those frames use full data.

use crate::{
    bridge::export_thread::{
        AccumulationCarry, ExportParams, ExportProgress, RemoteSelection, RenderSetup,
        RenderedImage, SceneSnapshot, render_image_rgba,
    },
    settings::LocalComputeTarget,
};
use pleochroma::{color::ColorSpace, renderer::gpu_backend::GpuBackend};
use std::sync::atomic::AtomicBool;

/// The compute configuration of one whole video, read once when it starts and reused
/// for every frame of the sweep.
pub(super) struct VideoComputeConfig {
    /// The "Compute" choice, the remote endpoint (snapshotted once per video) and the
    /// "Transfer" choice.
    pub(super) remote: RemoteSelection,
    /// The persisted CPU/CPU+GPU/GPU setting, as it was when the video started.
    pub(super) local_compute: LocalComputeTarget,
}

/// What one frame of the video is: the scene, the picture's size and samples, the camera pose
/// `(yaw, pitch)` and the color space it is tone-mapped into.
pub(super) struct FrameRequest<'a> {
    /// The scene every frame starts from; only the pose changes per frame.
    pub(super) scene: &'a SceneSnapshot,
    /// The picture's width in pixels.
    pub(super) width: u32,
    /// The picture's height in pixels.
    pub(super) height: u32,
    /// Samples per pixel (at least one is traced).
    pub(super) samples_per_pixel: u32,
    /// The camera's `(yaw, pitch)` in radians.
    pub(super) pose: (f32, f32),
    /// The color space of the tone-mapped picture.
    pub(super) color_space: ColorSpace,
}

/// One frame's outcome from [`render_frame_rgba`].
///
/// `Rendered` is tone-mapped RGBA8 whichever side did the tone-mapping: a video frame has
/// no PNG or ICC step, and the overlay draws straight onto this buffer in `run.rs`.
pub(super) enum FrameOutcome {
    /// Tone-mapped RGBA8 bytes, `width * height * 4` long.
    Rendered(Vec<u8>),
    /// `cancel` was observed before this frame finished.
    Cancelled,
    /// The frame could not be rendered; the text says why (`RenderedImage::Failed`).
    Failed(String),
}

/// Renders one frame at `(cam_yaw, cam_pitch)` through `render_image_rgba`.
///
/// This is the per-image entry point the still-image export uses. Only the camera pose
/// changes per frame: material, geometry, light, exposure and bounce cap come from `scene`.
///
/// `gpu` and `carry` belong to the whole video (owned by `frames::render_frames_tapped`), not
/// to one frame, so the accumulation carry is reused across frames. `config` is fixed for the
/// sweep.
pub(super) fn render_frame_rgba(
    frame: &FrameRequest<'_>,
    config: &VideoComputeConfig,
    gpu: &GpuBackend,
    carry: &mut AccumulationCarry,
    cancel: &AtomicBool,
    report_progress: impl FnMut(ExportProgress),
) -> FrameOutcome {
    let scene = frame.scene;
    let params = ExportParams {
        engine: scene.engine,
        width: frame.width,
        height: frame.height,
        samples_per_pixel: frame.samples_per_pixel.max(1),
        max_bounces: scene.max_bounces,
    };
    match render_image_rgba(
        RenderSetup {
            scene,
            pose: frame.pose,
            params,
            gpu,
            local_compute: config.local_compute,
        },
        frame.color_space,
        &config.remote,
        carry,
        cancel,
        report_progress,
    ) {
        RenderedImage::Cancelled => FrameOutcome::Cancelled,
        RenderedImage::Failed(message) => FrameOutcome::Failed(message),
        RenderedImage::Rgba(rgba) => FrameOutcome::Rendered(rgba),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::render_thread::RenderContext;
    use std::sync::Mutex;

    /// CPU-only smoke test: one tiny frame must come back as a full, opaque RGBA buffer.
    ///
    /// The multi-frame pipeline is covered by the end-to-end test in `tests.rs`; this
    /// isolates the render and tone-map step.
    #[test]
    fn render_frame_rgba_produces_a_full_opaque_buffer() {
        let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("Diamond resolves");
        let config = VideoComputeConfig {
            remote: RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        };
        let gpu = GpuBackend::disabled();
        let mut carry = AccumulationCarry::default();
        let cancel = AtomicBool::new(false);
        let outcome = render_frame_rgba(
            &FrameRequest {
                scene: &scene,
                width: 8,
                height: 8,
                samples_per_pixel: 1,
                pose: (0.6, 0.5),
                color_space: ColorSpace::Srgb,
            },
            &config,
            &gpu,
            &mut carry,
            &cancel,
            |_| {},
        );
        let FrameOutcome::Rendered(rgba) = outcome else {
            panic!("expected a rendered frame");
        };
        assert_eq!(rgba.len(), 8 * 8 * 4);
        assert!(
            rgba.chunks(4).all(|px| px[3] == 255),
            "every pixel must be fully opaque"
        );
    }

    #[test]
    fn render_frame_rgba_accepts_wide_gamut_color_spaces_too() {
        let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("Diamond resolves");
        let config = VideoComputeConfig {
            remote: RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        };
        let gpu = GpuBackend::disabled();
        let mut carry = AccumulationCarry::default();
        let cancel = AtomicBool::new(false);
        let outcome = render_frame_rgba(
            &FrameRequest {
                scene: &scene,
                width: 4,
                height: 4,
                samples_per_pixel: 1,
                pose: (0.0, 1.4),
                color_space: ColorSpace::DisplayP3,
            },
            &config,
            &gpu,
            &mut carry,
            &cancel,
            |_| {},
        );
        let FrameOutcome::Rendered(rgba) = outcome else {
            panic!("expected a rendered frame");
        };
        assert_eq!(rgba.len(), 4 * 4 * 4);
    }

    /// The `AccumulationCarry` is reused across frames, not reset.
    ///
    /// With `Both` and no worker configured, the remote probe fails at once, without a
    /// network call (see `probe_remote`'s `NoWorkerConfigured` case), and emits one note.
    /// That note must appear once for the whole sweep, which shows the probe was not
    /// repeated per frame.
    #[test]
    fn a_no_worker_configured_note_is_surfaced_once_not_once_per_frame() {
        let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("Diamond resolves");
        let config = VideoComputeConfig {
            remote: RemoteSelection {
                compute_target: crate::bridge::export_thread::ComputeTarget::Both,
                ..RemoteSelection::local_only()
            },
            local_compute: LocalComputeTarget::Cpu,
        };
        let gpu = GpuBackend::disabled();
        let mut carry = AccumulationCarry::default();
        let cancel = AtomicBool::new(false);
        let mut notes = Vec::new();
        for (cam_yaw, cam_pitch) in [(0.1f32, 0.1f32), (0.2f32, 0.2f32), (0.3f32, 0.3f32)] {
            let notes = &mut notes;
            let outcome = render_frame_rgba(
                &FrameRequest {
                    scene: &scene,
                    width: 4,
                    height: 4,
                    samples_per_pixel: 1,
                    pose: (cam_yaw, cam_pitch),
                    color_space: ColorSpace::Srgb,
                },
                &config,
                &gpu,
                &mut carry,
                &cancel,
                |progress| notes.extend(progress.into_note()),
            );
            assert!(matches!(outcome, FrameOutcome::Rendered(_)));
        }
        assert_eq!(
            notes.len(),
            1,
            "the no-worker-configured note must surface once for the whole carry, not \
             once per frame: {notes:?}"
        );
    }

    /// A sentence every frame produces is said once per sweep, and again by a new carry.
    #[test]
    fn a_note_is_said_once_in_a_sweep() {
        use pleochroma::optics::raytracer::environment::tray_shadow::TrayShadowOff;
        let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("Diamond resolves");
        scene.set_tray_options(true, 0.0);
        scene.backdrop = 0.0;
        assert!(!scene.stone_shadow_enabled());
        let config = VideoComputeConfig {
            remote: RemoteSelection::local_only(),
            local_compute: LocalComputeTarget::Cpu,
        };
        let gpu = GpuBackend::disabled();
        let cancel = AtomicBool::new(false);
        let render = |carry: &mut AccumulationCarry, at: f32, notes: &mut Vec<String>| {
            let outcome = render_frame_rgba(
                &FrameRequest {
                    scene: &scene,
                    width: 4,
                    height: 4,
                    samples_per_pixel: 1,
                    pose: (at, at),
                    color_space: ColorSpace::Srgb,
                },
                &config,
                &gpu,
                carry,
                &cancel,
                |progress| notes.extend(progress.into_note()),
            );
            assert!(matches!(outcome, FrameOutcome::Rendered(_)));
        };

        let mut carry = AccumulationCarry::default();
        let mut notes = Vec::new();
        for at in [0.1_f32, 0.2, 0.3] {
            render(&mut carry, at, &mut notes);
        }
        let expected = [TrayShadowOff::AsLit.message()];
        assert_eq!(
            expected,
            ["Stone shadow needs a studio light with a backdrop."]
        );
        assert_eq!(notes, expected);
        let mut second = Vec::new();
        render(&mut AccumulationCarry::default(), 0.1, &mut second);
        assert_eq!(second, expected);
    }

    /// A "Final picture only" remote that cannot deliver falls back to full data under `Both`.
    ///
    /// The remote here has no certificate bundle, so it fails before any network call. Every
    /// frame still renders, the second one asks once more, and each note appears once.
    #[test]
    fn a_failing_final_picture_is_tried_twice_in_a_sweep() {
        let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("Diamond resolves");
        let config = VideoComputeConfig {
            remote: RemoteSelection {
                compute_target: crate::bridge::export_thread::ComputeTarget::Both,
                worker: Some(crate::settings::WorkerSettings {
                    address: "127.0.0.1:1".to_string(),
                    cert_dir: std::env::temp_dir()
                        .join("no-such-final-picture-bundle")
                        .display()
                        .to_string(),
                    ..crate::settings::WorkerSettings::default()
                }),
                transfer: crate::settings::ExportTransfer::FinalPicture,
                contribute_local: false,
            },
            local_compute: LocalComputeTarget::Cpu,
        };
        let gpu = GpuBackend::disabled();
        let mut carry = AccumulationCarry::default();
        let cancel = AtomicBool::new(false);
        let mut notes = Vec::new();
        for cam_yaw in [0.1_f32, 0.2, 0.3] {
            let notes = &mut notes;
            let outcome = render_frame_rgba(
                &FrameRequest {
                    scene: &scene,
                    width: 4,
                    height: 4,
                    samples_per_pixel: 1,
                    pose: (cam_yaw, 0.2),
                    color_space: ColorSpace::Srgb,
                },
                &config,
                &gpu,
                &mut carry,
                &cancel,
                |progress| notes.extend(progress.into_note()),
            );
            assert!(matches!(outcome, FrameOutcome::Rendered(ref rgba) if rgba.len() == 64));
        }
        assert_eq!(notes.len(), 2, "{notes:?}");
        assert!(notes[0].contains("final picture failed"), "{notes:?}");
    }
}
