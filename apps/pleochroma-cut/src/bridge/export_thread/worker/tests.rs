//! Tests of the shared render core: the CPU path against `render_batch`, the Ray-Traced
//! shares, the choice of the transfer and the refusals.

use super::{
    core::{RenderSetup, prepare_traced_material, render_accumulation},
    types::{Accumulation, AccumulationCarry, AccumulationOutcome},
};
use crate::{
    bridge::{
        export_thread::{
            ExportProgress,
            batch::render_batch,
            params::{ComputeTarget, ExportParams},
            scene_snapshot::SceneSnapshot,
        },
        render_thread::RenderContext,
    },
    settings::LocalComputeTarget,
};
use glam::Vec3;
use pleochroma::{
    optics::raytracer::{Camera, DEFAULT_FOV_DEG},
    renderer::gpu_backend::GpuBackend,
};
use std::sync::{Mutex, atomic::AtomicBool};

/// A still whose diagnostic pass failed says why, and only a cancelled pass is a cancel.
#[test]
fn a_still_reads_the_error_of_the_pass_and_not_the_flag() {
    use crate::bridge::{export_thread::ExportOutcome, optical_overlay::export::DiagnosticError};
    let outcome = super::export::diagnostics_outcome;
    assert!(matches!(
        outcome(DiagnosticError::Failed("x".to_owned())),
        ExportOutcome::Failed(reason) if reason.message == "x"
    ));
    assert!(matches!(
        outcome(DiagnosticError::Refused("y")),
        ExportOutcome::Failed(reason) if reason.message == "y"
    ));
    assert!(matches!(
        outcome(DiagnosticError::Cancelled),
        ExportOutcome::Cancelled
    ));
}

/// A traced material the preparation refuses
/// ends the render with a message naming it (what `with_export_ctx` hands to its callback as
/// `Err`), and a valid material prepares.
#[test]
fn a_traced_material_the_preparation_refuses_ends_the_render_with_a_message() {
    let good = pleochroma::optics::materials::GemMaterial::diamond();
    assert!(prepare_traced_material(&good).is_ok());
    let broken = good.with_scattering(0.5, f32::NAN);
    let message = prepare_traced_material(&broken)
        .err()
        .expect("a NaN scattering asymmetry is refused");
    assert_eq!(
        message,
        "The material \"Diamond\" cannot be rendered: the scattering asymmetry g must be finite \
         with |g| < 1."
    );
}

/// The shared core's CPU-only path (`ComputeTarget::LocalOnly`,
/// `LocalComputeTarget::Cpu`) must trace exactly the samples `batch::render_batch` traces for
/// the same scene, pose and seed. Both start from an all-zero accumulation buffer and
/// `samples_already_done == 0`.
#[test]
fn render_accumulation_cpu_only_path_matches_render_batch_directly() {
    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let (width, height, spp) = (8u32, 8u32, 4u32);
    let (cam_yaw, cam_pitch) = (0.3f32, 0.2f32);
    let via_core = core_cpu_accumulation(&scene, (width, height, spp), (cam_yaw, cam_pitch));

    let camera = Camera::new(cam_yaw, cam_pitch, scene.distance, DEFAULT_FOV_DEG)
        .expect("the test pose is a valid camera")
        .with_roll(scene.camera_roll)
        .with_pan(scene.camera_pan);
    let mut via_batch = vec![Vec3::ZERO; (width * height) as usize];
    render_batch(width, height, spp, 0, &camera, &scene, &mut via_batch)
        .expect("the test material prepares");

    assert_eq!(
        via_core, via_batch,
        "the shared core's CPU-only path must be bit-identical to a direct \
         render_batch call for the same scene/pose/seed"
    );
}

/// The shared core traces the snapshot's pan: a panned scene equals `render_batch` with the
/// panned camera and differs from the centred picture.
#[test]
fn render_accumulation_traces_the_snapshots_pan() {
    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext {
        camera_pan: [0.3, -0.2],
        ..RenderContext::default()
    }))
    .expect("Diamond resolves");
    let (width, height, spp) = (8u32, 8u32, 4u32);
    let (cam_yaw, cam_pitch) = (0.3f32, 0.2f32);
    let via_core = core_cpu_accumulation(&scene, (width, height, spp), (cam_yaw, cam_pitch));

    let centred = Camera::new(cam_yaw, cam_pitch, scene.distance, DEFAULT_FOV_DEG)
        .expect("the test pose is a valid camera")
        .with_roll(scene.camera_roll);
    let panned = Camera::new(cam_yaw, cam_pitch, scene.distance, DEFAULT_FOV_DEG)
        .expect("the test pose is a valid camera")
        .with_roll(scene.camera_roll)
        .with_pan(scene.camera_pan);
    let mut via_panned = vec![Vec3::ZERO; (width * height) as usize];
    render_batch(width, height, spp, 0, &panned, &scene, &mut via_panned)
        .expect("the test material prepares");
    let mut via_centred = vec![Vec3::ZERO; (width * height) as usize];
    render_batch(width, height, spp, 0, &centred, &scene, &mut via_centred)
        .expect("the test material prepares");

    assert_eq!(via_core, via_panned, "the export draws the panned picture");
    assert_ne!(via_core, via_centred, "and not the centered one");
}

/// Each frame of the export core is lit about its own camera. Two tilts at yaws that
/// differ from the frozen scene's, under the Grading tray: the core's picture is the batch's
/// for that camera (whose lighting `batch::tests` pins against the orbit's definition). Fails
/// when the core lights a frame with the lighting fixed to the stone or about another camera.
#[test]
fn the_export_core_lights_each_frame_about_its_camera() {
    let mut scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    scene.lighting_preset = pleochroma::optics::raytracer::LightingPreset::IsoHemisphere;
    let (width, height, spp) = (8u32, 8u32, 4u32);
    for (cam_yaw, tilt) in [(1.1_f32, 30.0_f32), (2.0, 40.0)] {
        let cam_pitch = std::f32::consts::FRAC_PI_2 - tilt.to_radians();
        let via_core = core_cpu_accumulation(&scene, (width, height, spp), (cam_yaw, cam_pitch));
        let camera = Camera::new(cam_yaw, cam_pitch, scene.distance, DEFAULT_FOV_DEG)
            .expect("the test pose is a valid camera");
        let mut via_batch = vec![Vec3::ZERO; (width * height) as usize];
        render_batch(width, height, spp, 0, &camera, &scene, &mut via_batch)
            .expect("the test material prepares");
        assert_eq!(via_core, via_batch, "tilt {tilt}");
    }
}

/// The lightings of the room through the export core, at a frame yaw that differs from
/// the frozen one: the Light Tent, a map fixed to the stone and a map that follows the camera.
/// Each frame is the batch's picture of a scene frozen at the frame's yaw; a following map
/// gives another picture at the frozen yaw. Fails when the core turns a following map by the
/// frozen yaw instead of the frame's.
#[test]
fn the_export_core_keeps_room_lighting_and_turns_a_map_by_the_frame_yaw() {
    let texels = (0..8_u8)
        .map(|texel| {
            [
                f32::from(texel) * 0.2,
                0.1,
                f32::from(texel).mul_add(-0.2, 1.6),
            ]
        })
        .collect();
    let map = std::sync::Arc::new(
        pleochroma::renderer::env_map::EnvironmentMap::from_rgb(4, 2, texels)
            .expect("4 by 2 texels"),
    );
    let (width, height, spp) = (8u32, 8u32, 4u32);
    let (cam_yaw, cam_pitch) = (2.0_f32, 0.9_f32);
    for (lit_by_map, follows) in [(false, false), (true, false), (true, true)] {
        let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
            .expect("Diamond resolves");
        scene.env_map = lit_by_map.then(|| std::sync::Arc::clone(&map));
        scene.hdr_orientation.follows_camera = follows;
        let via_core = core_cpu_accumulation(&scene, (width, height, spp), (cam_yaw, cam_pitch));
        let camera = Camera::new(cam_yaw, cam_pitch, scene.distance, DEFAULT_FOV_DEG)
            .expect("the test pose is a valid camera");
        let batch = |scene: &SceneSnapshot| {
            let mut accum = vec![Vec3::ZERO; (width * height) as usize];
            render_batch(width, height, spp, 0, &camera, scene, &mut accum)
                .expect("the test material prepares");
            accum
        };
        let mut at_frame_yaw = scene.clone();
        at_frame_yaw.yaw = cam_yaw;
        assert_eq!(
            via_core,
            batch(&at_frame_yaw),
            "map {lit_by_map}, follows {follows}"
        );
        if follows {
            assert_ne!(via_core, batch(&scene), "control: the frozen yaw differs");
        }
    }
}

/// The CPU-only accumulation (`ComputeTarget::LocalOnly`, `LocalComputeTarget::Cpu`) of `scene`
/// at `(cam_yaw, cam_pitch)` through the shared core, from an all-zero buffer.
fn core_cpu_accumulation(
    scene: &SceneSnapshot,
    (width, height, spp): (u32, u32, u32),
    (cam_yaw, cam_pitch): (f32, f32),
) -> Vec<Vec3> {
    let params = ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        width,
        height,
        samples_per_pixel: spp,
        max_bounces: scene.max_bounces,
    };
    let gpu = GpuBackend::disabled();
    let mut carry = AccumulationCarry::default();
    let cancel = AtomicBool::new(false);
    let outcome = render_accumulation(
        RenderSetup {
            scene,
            pose: (cam_yaw, cam_pitch),
            params,
            gpu: &gpu,
            local_compute: LocalComputeTarget::Cpu,
        },
        ComputeTarget::LocalOnly,
        None,
        &mut carry,
        &cancel,
        |_| {},
    );
    match outcome {
        AccumulationOutcome::Completed(Accumulation { accum, .. }) => accum,
        AccumulationOutcome::Cancelled | AccumulationOutcome::Failed(_) => {
            panic!("expected a completed accumulation")
        }
    }
}

/// Ray export parts with absolute AA tap indices sum to the whole render.
#[test]
fn ray_export_parts_reassemble_the_whole_without_hybrid_calibration() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    use std::sync::atomic::{AtomicU32, Ordering};
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("scene");
    scene.engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 8,
            fire: true,
        },
    };
    let params = ExportParams {
        engine: scene.engine,
        width: 8,
        height: 8,
        samples_per_pixel: 8,
        max_bounces: scene.max_bounces,
    };
    let gpu = GpuBackend::disabled();
    let stop = AtomicBool::new(false);
    let mut carry = AccumulationCarry::default();
    let outcome = render_accumulation(
        RenderSetup {
            scene: &scene,
            pose: (0.3, 0.2),
            params,
            gpu: &gpu,
            local_compute: LocalComputeTarget::Cpu,
        },
        ComputeTarget::LocalOnly,
        None,
        &mut carry,
        &stop,
        |_| {},
    );
    let AccumulationOutcome::Completed(whole) = outcome else {
        panic!("Ray render completes")
    };
    assert_eq!(whole.samples_per_pixel, 8);
    assert!(carry.hybrid_frac.is_none());
    let mut sums = vec![Vec3::ZERO; 64];
    let mut ray_gpu = None;
    let mut without_share = 0;
    for (first, count) in [(0, 3), (3, 2), (5, 3)] {
        let done = AtomicU32::new(0);
        let mut hybrid = None;
        let part = super::core::render_local_share(
            RenderSetup {
                scene: &scene,
                pose: (0.3, 0.2),
                params,
                gpu: &gpu,
                local_compute: LocalComputeTarget::Cpu,
            },
            first,
            count,
            &mut super::core::ShareCarry {
                hybrid_frac: &mut hybrid,
                ray_gpu: &mut ray_gpu,
                without_share: &mut without_share,
            },
            &stop,
            &done,
            &mut false,
        );
        let super::core::LocalShareEnd::Done(part) = part else {
            panic!("the claim completes")
        };
        assert_eq!(done.load(Ordering::Relaxed), count);
        assert!(hybrid.is_none());
        for (sum, value) in sums.iter_mut().zip(part) {
            *sum += value;
        }
    }
    assert!(ray_gpu.is_none(), "the CPU alone needs no backend");
    for (whole, assembled) in whole.accum.iter().zip(sums) {
        assert!(
            (*whole - assembled).abs().max_element() <= 1.0e-5 * whole.abs().max_element().max(1.0)
        );
    }
}

#[derive(Debug, Default)]
struct CountingSink(Mutex<Vec<(u32, Vec<Vec3>)>>);

impl super::taps::RawTapSink for CountingSink {
    fn linear_image(&self, image: &super::taps::LinearImage<'_>) {
        assert_eq!(image.kind, super::taps::LinearImageKind::Final);
        self.0
            .lock()
            .unwrap()
            .push((image.samples_per_pixel, image.sums.to_vec()));
    }
}

#[test]
fn final_picture_selection_honors_the_direct_api_offset_and_linear_sink() {
    use super::{
        final_picture::{RenderedImage, render_image_rgba},
        taps::RenderTaps,
    };
    use crate::{
        bridge::export_thread::params::RemoteSelection,
        settings::{ExportTransfer, WorkerSettings},
    };
    use pleochroma::color::ColorSpace;
    use std::sync::Arc;

    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("scene");
    let (width, height, samples, first) = (8, 8, 4, 33);
    let params = ExportParams {
        engine: scene.engine,
        width,
        height,
        samples_per_pixel: samples,
        max_bounces: scene.max_bounces,
    };
    let (yaw, pitch) = (0.3, 0.2);
    let camera = Camera::new(yaw, pitch, scene.distance, DEFAULT_FOV_DEG)
        .unwrap()
        .with_roll(scene.camera_roll)
        .with_pan(scene.camera_pan);
    let mut reference = vec![Vec3::ZERO; (width * height) as usize];
    render_batch(
        width,
        height,
        samples,
        first,
        &camera,
        &scene,
        &mut reference,
    )
    .expect("the test material prepares");

    let sink = Arc::new(CountingSink::default());
    let mut carry = AccumulationCarry::with_taps(RenderTaps {
        sample_offset: first,
        sink: Some(sink.clone()),
        ..RenderTaps::default()
    });
    let remote = RemoteSelection {
        compute_target: ComputeTarget::Both,
        worker: Some(WorkerSettings {
            address: String::new(),
            ..WorkerSettings::default()
        }),
        transfer: ExportTransfer::FinalPicture,
        contribute_local: false,
    };
    let mut notes = Vec::new();
    let outcome = render_image_rgba(
        RenderSetup {
            scene: &scene,
            pose: (yaw, pitch),
            params,
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ColorSpace::Srgb,
        &remote,
        &mut carry,
        &AtomicBool::new(false),
        |tick| notes.extend(tick.into_note()),
    );
    assert!(matches!(outcome, RenderedImage::Rgba(_)));
    assert!(
        notes
            .iter()
            .all(|note| !note.contains("final picture failed")),
        "{notes:?}"
    );
    assert_eq!(sink.0.lock().unwrap().as_slice(), &[(samples, reference)]);
}

#[test]
fn remote_only_calibration_failure_does_not_render_or_publish_locally() {
    use super::{
        final_picture::{RenderedImage, render_image_rgba},
        taps::RenderTaps,
    };
    use crate::{
        bridge::export_thread::{
            params::RemoteSelection,
            remote::{REMOTE_CALIBRATION_SAMPLES, REMOTE_MIN_SPP, RemoteCapability},
        },
        settings::ExportTransfer,
    };
    use crate::bridge::remote::scripted_peer::{ScriptedPeer, welcome_as};
    use pleochroma::color::ColorSpace;
    use pleochroma_net::messages::{
        Backend, ClientMessage, ErrorMsg, StreamEvent, error_codes, read_control_message,
        write_stream_event,
    };
    use std::{io::Write as _, sync::Arc};

    let scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).unwrap();
    // A coordinator that refuses every request for good.
    let peer = ScriptedPeer::start(
        |hello| welcome_as(hello, Backend::Cpu { threads: 1 }, false),
        |_, stream| {
            while let Ok(ClientMessage::RenderRequest(request)) = read_control_message(stream) {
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
    let worker = peer.worker().clone();
    let sink = Arc::new(CountingSink::default());
    let mut carry = AccumulationCarry::with_taps(RenderTaps {
        sink: Some(sink.clone()),
        ..RenderTaps::default()
    });
    carry.remote_probed = true;
    carry.remote_capability = Some(RemoteCapability {
        worker: worker.clone(),
        max_pixels: 64,
        hdr: false,
        coordinator: false,
        zoning: false,
    });
    let outcome = render_image_rgba(
        RenderSetup {
            scene: &scene,
            pose: (0.3, 0.2),
            params: ExportParams {
                engine: scene.engine,
                width: 8,
                height: 8,
                samples_per_pixel: REMOTE_MIN_SPP.max(REMOTE_CALIBRATION_SAMPLES),
                max_bounces: scene.max_bounces,
            },
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::CpuGpu,
        },
        ColorSpace::Srgb,
        &RemoteSelection {
            compute_target: ComputeTarget::RemoteOnly,
            worker: Some(worker),
            transfer: ExportTransfer::FullData,
            contribute_local: false,
        },
        &mut carry,
        &AtomicBool::new(false),
        |_| panic!("render progress is forbidden after the probe fails"),
    );
    assert!(
        matches!(outcome, RenderedImage::Failed(reason) if reason.contains("rejected this export"))
    );
    assert!(sink.0.lock().unwrap().is_empty());
    assert!(carry.hybrid_frac.is_none());
}

#[test]
fn a_ray_override_refuses_diagnostics_before_rendering_a_path_snapshot() {
    use pleochroma::renderer::{engine::RenderEngine, optical_overlay::OpticalPresentation};
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("scene");
    scene.optical_diagnostics = Some(OpticalPresentation::default());
    assert!(!scene.engine.is_ray());
    let params = ExportParams {
        engine: pleochroma::renderer::engine::EngineSpec {
            engine: RenderEngine::RayTraced,
            ..Default::default()
        },
        width: 8,
        height: 8,
        samples_per_pixel: 8,
        max_bounces: scene.max_bounces,
    };
    let outcome = super::final_picture::render_image_rgba(
        RenderSetup {
            scene: &scene,
            pose: (scene.yaw, scene.pitch),
            params,
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        pleochroma::color::ColorSpace::Srgb,
        &crate::bridge::export_thread::params::RemoteSelection::local_only(),
        &mut AccumulationCarry::default(),
        &AtomicBool::new(false),
        |_| {},
    );
    let super::final_picture::RenderedImage::Failed(reason) = outcome else {
        panic!("diagnostics are refused")
    };
    assert_eq!(reason, "Optical Diagnostics require Path-Traced rendering.");

    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("refused.png");
    let remote = crate::bridge::export_thread::params::RemoteSelection::local_only();
    let outcome = super::run_export(
        super::StillExport {
            scene: &scene,
            params,
            color_space: pleochroma::color::ColorSpace::Srgb,
            output_path: &path,
            remote: &remote,
            local_compute: LocalComputeTarget::Cpu,
        },
        &AtomicBool::new(false),
        |_| {},
    );
    assert!(matches!(
        outcome,
        crate::bridge::export_thread::ExportOutcome::Failed(ref failure)
            if failure.message == "Optical Diagnostics require Path-Traced rendering."
    ));
    assert!(!path.exists());
}

/// The still export looks at its refusals, then at the cancel flag, and only then starts the
/// graphics adapter.
#[test]
fn a_cancelled_export_acquires_no_graphics_backend() {
    use crate::bridge::export_thread::{ExportOutcome, params::RemoteSelection};
    use pleochroma::renderer::{engine::RenderEngine, optical_overlay::OpticalPresentation};

    let scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("still.png");
    let remote = RemoteSelection::local_only();
    let calls = std::cell::Cell::new(0);
    let export = |scene: &SceneSnapshot, engine, cancelled: bool| {
        super::export::run_export_on(
            super::StillExport {
                scene,
                params: ExportParams {
                    engine,
                    width: 8,
                    height: 8,
                    samples_per_pixel: crate::bridge::export_thread::batch::HYBRID_MIN_SPP,
                    max_bounces: scene.max_bounces,
                },
                color_space: pleochroma::color::ColorSpace::Srgb,
                output_path: &path,
                remote: &remote,
                local_compute: LocalComputeTarget::CpuGpu,
            },
            &super::taps::RenderTaps::default(),
            &AtomicBool::new(cancelled),
            |_| {},
            |_, _| {
                calls.set(calls.get() + 1);
                GpuBackend::disabled()
            },
        )
    };

    let cancelled = export(&scene, scene.engine, true);
    assert!(
        matches!(cancelled, ExportOutcome::Cancelled),
        "{cancelled:?}"
    );
    assert_eq!(calls.get(), 0, "cancelled before the start");

    let completed = export(&scene, scene.engine, false);
    assert!(
        matches!(completed, ExportOutcome::Completed(_)),
        "{completed:?}"
    );
    assert_eq!(calls.get(), 1, "an ordinary export");

    let mut marked = scene;
    marked.optical_diagnostics = Some(OpticalPresentation::default());
    let ray = pleochroma::renderer::engine::EngineSpec {
        engine: RenderEngine::RayTraced,
        ..Default::default()
    };
    let refused = export(&marked, ray, true);
    assert!(
        matches!(
            refused,
            ExportOutcome::Failed(ref failure)
                if failure.message == "Optical Diagnostics require Path-Traced rendering."
        ),
        "{refused:?}"
    );
    assert_eq!(calls.get(), 1, "a refused export");

    let refused = export(&marked, marked.engine, false);
    assert!(
        matches!(
            refused,
            ExportOutcome::Failed(ref failure)
                if failure.message.contains("too small for the Optical Diagnostics legend")
        ),
        "{refused:?}"
    );
    assert_eq!(calls.get(), 1, "a picture without room for the legend");
}

/// The module doc of the worker names the function a video calls.
#[test]
fn the_worker_doc_names_what_the_video_calls() {
    let folded = |source: &str| {
        source
            .lines()
            .map(|line| {
                let line = line.trim();
                line.strip_prefix("///")
                    .or_else(|| line.strip_prefix("//!"))
                    .unwrap_or(line)
            })
            .flat_map(str::split_whitespace)
            .collect::<Vec<_>>()
            .join(" ")
            .to_lowercase()
    };
    let worker = include_str!("mod.rs");
    let video = include_str!("../../../gui/tilt/video_export/render.rs");
    for source in [
        worker,
        include_str!("types.rs"),
        include_str!("final_picture.rs"),
        include_str!("final_picture/share_thread.rs"),
        video,
    ] {
        assert!(!folded(source).contains(concat!("only ", "reachable")));
    }
    assert!(video.contains("match render_image_rgba("));
    assert!(!video.contains("render_accumulation("));
    let module_doc: Vec<&str> = worker
        .lines()
        .filter(|line| line.starts_with("//!"))
        .collect();
    let module_doc = folded(&module_doc.join("\n"));
    assert!(module_doc.contains("for every frame of the tilt video"));
    assert!(!module_doc.contains("calls [`render_accumulation`] directly"));
}

/// A shadow that is refused after its stage opened closes the stage, says why once and then
/// sends only ticks.
#[test]
fn a_refused_shadow_ends_its_stage_and_is_no_note() {
    let mut scene =
        SceneSnapshot::capture(&Mutex::new(RenderContext::default())).expect("Diamond resolves");
    scene.backdrop = 0.5;
    scene.env_map = None;
    // The options of a stone that is not closed, on a scene whose planes still render.
    scene.tray = crate::bridge::export_thread::TrayOptions::of(true, 0.0, &[], &[]);
    assert!(scene.stone_shadow_enabled());

    let mut seen = Vec::new();
    let outcome = render_accumulation(
        RenderSetup {
            scene: &scene,
            pose: (0.3, 0.2),
            params: ExportParams {
                engine: scene.engine,
                width: 8,
                height: 8,
                samples_per_pixel: 4,
                max_bounces: scene.max_bounces,
            },
            gpu: &GpuBackend::disabled(),
            local_compute: LocalComputeTarget::Cpu,
        },
        ComputeTarget::LocalOnly,
        None,
        &mut AccumulationCarry::default(),
        &AtomicBool::new(false),
        |message| seen.push(message),
    );

    assert!(matches!(outcome, AccumulationOutcome::Completed(_)));
    let words: Vec<String> = seen
        .into_iter()
        .map(|message| match message {
            ExportProgress::Shadow { fraction } => format!("shadow {fraction}"),
            ExportProgress::Tracing(tick) => format!("tick {}", tick.samples_done),
            ExportProgress::Diagnostics { .. } => "diagnostics".to_owned(),
            ExportProgress::Note(text) => format!("note {text}"),
            ExportProgress::LostLight => "lost light".to_owned(),
        })
        .collect();
    assert_eq!(
        words[..3],
        [
            "shadow 0",
            "shadow 1",
            "note Stone shadow needs a closed, nondegenerate stone."
        ],
        "{words:?}"
    );
    assert!(
        words[3..].iter().all(|word| word.starts_with("tick ")),
        "{words:?}"
    );
    assert_eq!(words.last().map(String::as_str), Some("tick 4"));
    assert!(!words.iter().any(|word| word.starts_with("note Computing")));
}
