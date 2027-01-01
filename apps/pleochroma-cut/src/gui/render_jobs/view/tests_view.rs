//! Tests of Load Job View: the exposure and tray inverses, what a view shows, what ends it, and
//! that the one disk pin keeps the cutter's own look out of reach of the controls.
//!
//! Everything here runs without a window: the pure decisions, the render context and the settings
//! rewrite. The window half (the banner, the controls, the second Load) is the UI harness's.

mod effects;
mod pins;

use crate::gui::view_modes::EditViewMode;
use super::{
    capture::capture_update,
    load::{
        BackdropShown, JobLook, apply_exact_light, apply_to_context, backdrop_shown,
        exposure_shown, look_from_job,
    },
    session::{CtxLook, EndReason, HdrState, give_back},
};
use crate::{
    bridge::{
        export_thread::{
            AccumulationCarry, ExportParams, RemoteSelection, RenderSetup, RenderedImage,
            SceneSnapshot, render_image_rgba,
        },
        render_thread::{PlanesOwner, RenderContext},
    },
    gui::render_jobs::convert::{self, StillJobInputs},
    settings::{
        LocalComputeTarget,
        model::{Backdrop, EXPOSURE_RANGE, LightingValues},
    },
};
use pleochroma::{
    color::ColorSpace,
    geometry::cuts::StandardGemCuts,
    optics::{
        absorption::AbsorptionBand,
        fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        inclusions::{
            CrystalDir, CrystalFrame, Family, FamilyKind,
            bragg::{StructureKind, StructureSpec},
        },
        materials::GemMaterial,
        raytracer::{LightingPreset, metered_exposure},
    },
    render_setup::StonePose,
    renderer::{engine::EngineSpec, gpu_backend::GpuBackend},
};
use pleochroma_net::scene::effects::{EdgeSpec, SceneEffects};
use pleochroma_render_jobs::{
    JobKind, RenderJobFile, codec,
    job::{DesignInfo, format_for},
    job_view::subtitle_text,
};
use std::{
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64},
    },
};

/// A context with a look of its own: camera, pose, material, size, edges and lighting.
pub(super) fn lit_context(material: &str, yaw: f32) -> RenderContext {
    RenderContext {
        yaw,
        pitch: 0.7,
        camera_roll: 0.2,
        camera_pan: [0.1, -0.05],
        distance: 5.5,
        stone_pose: StonePose::from_array([30.0, 10.0, 5.0]),
        material_name: material.to_owned(),
        exposure: 1.337,
        max_bounces: 24,
        edge_rounding_radius: 0.01,
        stone_width_mm: 9.0,
        switches: crate::bridge::render_thread::PictureSwitches {
            stone_shadow: true,
            ..Default::default()
        },
        tray_reflection: 0.04,
        head_shadow_deg: 12.0,
        ..RenderContext::default()
    }
}

/// The scene `ctx` shows, as a still job freezes it, with the scene itself.
pub(super) fn job_from(ctx: RenderContext) -> (RenderJobFile, SceneSnapshot) {
    let scene = SceneSnapshot::capture(&Mutex::new(ctx)).expect("the scene captures");
    let remote = RemoteSelection::local_only();
    let job = convert::build_still_job(
        &StillJobInputs {
            scene: &scene,
            params: ExportParams {
                engine: EngineSpec::default(),
                width: 16,
                height: 16,
                samples_per_pixel: 2,
                max_bounces: scene.max_bounces,
            },
            color_space: ColorSpace::Srgb,
            remote: &remote,
            output: Path::new("job.png"),
            label: "Test".to_owned(),
            design: DesignInfo {
                title: "Pentalume".to_owned(),
                material: "Sapphire".to_owned(),
                ..DesignInfo::default()
            },
            preset_label: String::new(),
            adaptive: None,
            path_cache: None,
        },
        0,
    )
    .expect("the still job builds");
    (job, scene)
}

/// What the lighting session puts in the context for the look of a view.
pub(super) fn show_lighting(ctx: &mut RenderContext, lighting: &LightingValues) {
    ctx.lighting_preset = LightingPreset::from_label(&lighting.lighting_rig);
    ctx.surface_glare = lighting.surface_glare;
    ctx.backdrop = lighting.backdrop;
    ctx.head_shadow_deg = lighting.head_shadow_deg;
    ctx.switches.stone_shadow = lighting.stone_shadow;
    ctx.tray_reflection = lighting.tray_reflection;
    ctx.follows.hdr_follows_camera = lighting.env_map_follows_camera;
}

fn fluorescent_silk_job() -> RenderJobFile {
    let families = [Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    }];
    let structure = StructureSpec::default_for("Labradorite").expect("known structure");
    let material = GemMaterial::new_custom("Frozen Schiller", 1.56, 0.012, 0.008, [0.0; 3])
        .with_inclusions(CrystalFrame::new(glam::Vec3::Y, Some(glam::Vec3::X)).resolve(&families))
        .with_structure_spec_as(StructureKind::Labradorite, &structure);
    let mut ctx = lit_context(&material.name, 0.18);
    ctx.active_planes = Arc::new(StandardGemCuts::standard_round_brilliant());
    ctx.material_override = Some(material);
    ctx.max_bounces = 20;
    ctx.stone_pose = StonePose::default();
    ctx.camera_pan = [0.0; 2];
    ctx.distance = 3.8;
    ctx.switches.stone_shadow = false;
    ctx.tray_reflection = 0.0;
    ctx.scene_effects = SceneEffects {
        edge: EdgeSpec {
            width: 0.008,
            alpha: 0.12,
            halo_rq_nm: 0.0,
        },
        ..SceneEffects::default()
    };
    ctx.faceting_machine.arm_offset_deg = 22.0;
    let (mut job, _) = job_from(ctx);
    job.design.material = job.scene.material.name.clone();
    job.scene.fluorescence = Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(420.0, 40.0, 0.3)],
        emission: vec![EmissionBand::new(615.0, 25.0, 1.0)],
        quantum_yield: 0.45,
    }]);
    if let JobKind::Still(still) = &mut job.kind {
        still.preset_label = "Daylight".to_string();
    }
    job.scene.exposure = 1.12345;
    job.scene.backdrop = 0.41;
    job.format = format_for(&job);
    let text = codec::to_text(&job).expect("a frozen material encodes");
    codec::from_text(&text).expect("the saved job decodes")
}

fn cpu_picture(scene: &SceneSnapshot) -> Vec<u8> {
    let gpu = GpuBackend::disabled();
    match render_image_rgba(
        RenderSetup {
            scene,
            pose: (scene.yaw, scene.pitch),
            params: ExportParams {
                engine: scene.engine,
                width: 16,
                height: 16,
                samples_per_pixel: 4,
                max_bounces: scene.max_bounces,
            },
            gpu: &gpu,
            local_compute: LocalComputeTarget::Cpu,
        },
        ColorSpace::Srgb,
        &RemoteSelection::local_only(),
        &mut AccumulationCarry::default(),
        &AtomicBool::new(false),
        |_| {},
    ) {
        RenderedImage::Rgba(pixels) => pixels,
        RenderedImage::Failed(error) => panic!("test render failed: {error}"),
        RenderedImage::Cancelled => panic!("test render was cancelled"),
    }
}

#[test]
fn a_camera_update_keeps_the_frozen_scatterers_emitters_machine_and_preview() {
    let job = fluorescent_silk_job();
    assert!(
        job.scene.material.inclusions.is_none(),
        "the raw material omits the set"
    );
    assert!(
        job.scene.effects.material_inclusions.is_some(),
        "the effects carry the set"
    );
    assert_eq!(job.scene.effects.machine.arm_offset_deg, 22.0);
    let mut ctx = lit_context("Diamond", -0.5);
    let look = look_from_job(&job, 3);
    assert!(apply_to_context(&mut ctx, 3, &job, &look));
    show_lighting(&mut ctx, &look.lighting);
    apply_exact_light(&mut ctx, &look);
    let mut local_machine = ctx.faceting_machine;
    local_machine.arm_offset_deg = 7.0;
    ctx.set_faceting_machine(local_machine);
    assert!(
        ctx.custom_materials
            .iter()
            .all(|material| material.name != job.scene.material.name)
    );
    let baseline = convert::snapshot_from_job(&job, None);
    let ctx = Mutex::new(ctx);
    let preview = SceneSnapshot::capture_finished(&ctx, None).expect("capture the loaded view");
    assert_eq!(preview.fluorescence, baseline.fluorescence);
    assert_eq!(preview.effects, baseline.effects);
    assert_eq!(preview.traced_material(), baseline.traced_material());
    assert!(preview.traced_material().scatters());
    assert_eq!(preview.exposure.to_bits(), job.scene.exposure.to_bits());
    assert_eq!(preview.backdrop.to_bits(), job.scene.backdrop.to_bits());
    assert_eq!(cpu_picture(&preview), cpu_picture(&baseline));
    RenderContext::lock(&ctx).yaw += 0.31;
    let updated = capture_update(&ctx, &job, HdrState::Studio, EditViewMode::PathTraced, 1024)
        .expect("camera update");
    let reloaded = codec::from_text(&codec::to_text(&updated).unwrap()).unwrap();
    let mut camera_only = job.clone();
    camera_only.scene.yaw = reloaded.scene.yaw;
    assert_ne!(camera_only.scene.yaw, job.scene.yaw);
    assert_eq!(reloaded.scene, camera_only.scene);
    assert_eq!(
        reloaded.kind, camera_only.kind,
        "camera edits keep the lighting preset label"
    );
    assert_eq!(reloaded.scene.max_bounces, 20);
    assert!(reloaded.scene.material.inclusions.is_none());
    assert!(reloaded.scene.traced_material().scatters());
    let moved_preview =
        SceneSnapshot::capture_finished(&ctx, None).expect("capture the moved view");
    assert_eq!(
        cpu_picture(&moved_preview),
        cpu_picture(&convert::snapshot_from_job(&reloaded, None)),
    );
    {
        let mut ctx = RenderContext::lock(&ctx);
        ctx.stone_width_mm += 1.0;
        ctx.light_yaw += 0.4;
    }
    let edited = capture_update(&ctx, &job, HdrState::Studio, EditViewMode::PathTraced, 1024)
        .expect("intentional edits");
    assert!(matches!(&edited.kind, JobKind::Still(still) if still.preset_label.is_empty()));
    assert_ne!(
        edited.scene.light_yaw.to_bits(),
        job.scene.light_yaw.to_bits()
    );
    assert_ne!(
        edited.scene.material.absorption_path_scale.to_bits(),
        job.scene.material.absorption_path_scale.to_bits()
    );
    assert_eq!(edited.scene.fluorescence, job.scene.fluorescence);
    assert_eq!(edited.scene.effects, job.scene.effects);
}

/// Updates a job from a view under `preset` that has both tray switches on, and returns the
/// job with the tray choice the app holds afterwards.
fn captured_with_both_switches(preset: LightingPreset) -> (RenderJobFile, bool, f32) {
    let (job, _) = job_from(lit_context("Sapphire", 1.1));
    let mut live = lit_context("Sapphire", 1.1);
    live.lighting_preset = preset;
    let ctx = Mutex::new(live);
    let updated = capture_update(&ctx, &job, HdrState::Studio, EditViewMode::PathTraced, 1024)
        .expect("the view captures");
    let live = RenderContext::lock(&ctx);
    let kept = (live.switches.stone_shadow, live.tray_reflection);
    drop(live);
    (updated, kept.0, kept.1)
}

/// The job of a capture under `preset` passes the job rule without either option, and
/// the app still holds the choice. A Light Tent capture keeps both.
fn assert_the_capture_drops_both_under(preset: LightingPreset) {
    let (job, shadow, reflection) = captured_with_both_switches(preset);
    assert_eq!(job.scene.lighting_preset, preset);
    assert!(!job.scene.stone_shadow);
    assert_eq!(job.scene.tray_reflection.to_bits(), 0.0_f32.to_bits());
    assert_eq!(job.validate(), Ok(()));
    assert!(shadow, "the app keeps the switch");
    assert_eq!(reflection.to_bits(), 0.04_f32.to_bits());

    let (tent, _, _) = captured_with_both_switches(LightingPreset::LightTent);
    assert!(tent.scene.stone_shadow);
    assert_eq!(tent.scene.tray_reflection.to_bits(), 0.04_f32.to_bits());
}

/// Fails when the capture writes the switches into the job under the Grading tray.
#[test]
fn a_capture_under_the_grading_tray_gives_a_valid_job() {
    assert_the_capture_drops_both_under(LightingPreset::IsoHemisphere);
}

/// Fails when the capture writes the switches into the job in the Contrast view.
#[test]
fn a_capture_in_the_contrast_view_gives_a_valid_job() {
    assert_the_capture_drops_both_under(LightingPreset::Aset);
}

/// A job captured from a view holds the view's camera pitch bit for bit.
#[test]
fn a_captured_job_keeps_the_pitch_of_the_view() {
    let stop = 1.48_f32;
    let pole = std::f32::consts::FRAC_PI_2;
    let (job, _) = job_from(lit_context("Sapphire", 1.1));
    for pitch in [stop, -stop, stop.next_up(), 0.0, pole, -pole] {
        let mut live = lit_context("Sapphire", 1.1);
        live.pitch = pitch;
        let live = Mutex::new(live);
        let updated = capture_update(&live, &job, HdrState::Studio, EditViewMode::PathTraced, 1024)
            .expect("the view captures");
        assert_eq!(updated.scene.pitch.to_bits(), pitch.to_bits(), "{pitch}");
    }
}

/// The exposure inverse gives the compensation back under a tray rig, under a preset of the
/// `physical-color` feature (which the meter leaves alone) and for an HDR map (which is unmetered); a value outside the slider is shown
/// clamped and flagged.
#[test]
fn the_exposure_inverse_round_trips_for_a_tray_rig_a_uv_lamp_and_an_hdr_map() {
    for preset in LightingPreset::ALL {
        for (yaw, pitch) in [(0.84f32, 1.2f32), (5.24, 0.45)] {
            let factor = metered_exposure(1.0, preset, yaw, pitch);
            for compensation in [0.2f32, 0.75, 1.0, 1.337, 2.5, 5.0] {
                let frozen = metered_exposure(compensation, preset, yaw, pitch);
                let shown = exposure_shown(frozen, factor);
                assert!(!shown.clamped, "{preset:?} at {compensation}");
                assert!(
                    (shown.value - compensation).abs() <= 1.0e-4,
                    "{preset:?} at {compensation}: {}",
                    shown.value
                );
            }
        }
    }
    let hdr = exposure_shown(1.337, 1.0);
    assert!((hdr.value - 1.337).abs() <= 1.0e-4 && !hdr.clamped);

    let high = exposure_shown(20.0, 1.0);
    assert!(high.clamped);
    assert_eq!(high.value.to_bits(), EXPOSURE_RANGE.1.to_bits());
    let low = exposure_shown(0.01, 1.0);
    assert!(low.clamped);
    assert_eq!(low.value.to_bits(), EXPOSURE_RANGE.0.to_bits());
}

/// A frozen tray radiance gives its tray back; a literal value picks the nearest tray and says so;
/// As Lit is only ever the exact zero.
#[test]
fn the_backdrop_picks_the_nearest_tray_and_never_falls_back_to_as_lit() {
    for preset in LightingPreset::ALL {
        let (yaw, pitch) = (0.84f32, 1.2f32);
        for tray in [Backdrop::Grey, Backdrop::White, Backdrop::Black] {
            let level = tray.resolve(preset, yaw, pitch);
            if level <= 0.0 {
                continue;
            }
            assert_eq!(
                backdrop_shown(level, preset, yaw, pitch),
                BackdropShown {
                    choice: tray,
                    exact: true
                },
                "{preset:?} {tray:?}"
            );
        }
        let white = Backdrop::White.resolve(preset, yaw, pitch);
        if white > 0.0 {
            let literal = backdrop_shown(white * 0.5, preset, yaw, pitch);
            assert_ne!(literal.choice, Backdrop::AsLit, "{preset:?}");
            assert!(!literal.exact, "{preset:?}");
            // Far below every tray: still a tray, not As Lit.
            assert_ne!(
                backdrop_shown(white * 1.0e-6, preset, yaw, pitch).choice,
                Backdrop::AsLit
            );
        }
    }
    let preset = LightingPreset::default();
    assert_eq!(
        backdrop_shown(0.0, preset, 0.8, 1.2),
        BackdropShown {
            choice: Backdrop::AsLit,
            exact: true
        }
    );
    let broken = backdrop_shown(f32::NAN, preset, 0.8, 1.2);
    assert_eq!(broken.choice, Backdrop::White);
    assert!(!broken.exact);
}

/// The banner's subtitle names the design and the material, and a video what it shows.
#[test]
fn the_banner_names_the_material_that_renders() {
    let (mut job, _) = job_from(lit_context("Sapphire", 0.3));
    for record in ["Quartz", "", "Sapphire"] {
        job.design.material = record.into();
        assert_eq!(
            look_from_job(&job, 3).subtitle,
            "Pentalume \u{b7} Sapphire",
            "{record:?}"
        );
    }
}

#[test]
fn the_subtitle_names_the_design_the_material_and_a_videos_pose() {
    assert_eq!(
        subtitle_text("Pentalume", "Sapphire", false),
        "Pentalume \u{b7} Sapphire"
    );
    assert_eq!(
        subtitle_text("Pentalume", "Sapphire", true),
        "Pentalume \u{b7} Sapphire \u{b7} tilt video, shown face up"
    );
    assert_eq!(subtitle_text("", "Sapphire", false), "Sapphire");
    assert_eq!(subtitle_text("  ", "", true), "tilt video, shown face up");
    assert_eq!(subtitle_text("", "", false), "");
}

/// A view shows what the capture froze: showing a job on a fresh context and capturing again finds
/// the same scene, so Update from the unchanged view has nothing to write.
#[test]
fn a_view_shows_the_frozen_scene_and_a_new_capture_finds_it_unchanged() {
    // The look is worked out on the library's reader and shown on the window thread.
    const fn is_send<T: Send>() {}
    is_send::<JobLook>();

    let (job, frozen) = job_from(lit_context("Sapphire", 1.1));
    let look = look_from_job(&job, 7);
    assert_eq!(look.title, "Showing the view of job 7");
    assert_eq!(look.subtitle, "Pentalume \u{b7} Sapphire");
    assert!(look.notes.is_empty(), "{:?}", look.notes);

    let mut shown = lit_context("Ruby", 2.2);
    shown.stone_width_mm = 0.0;
    shown.edge_rounding_radius = 0.0;
    assert!(apply_to_context(&mut shown, 7, &job, &look));
    show_lighting(&mut shown, &look.lighting);
    let owner = apply_exact_light(&mut shown, &look);
    assert_eq!(owner, PlanesOwner::Job { job_id: 7 });
    assert_eq!(shown.planes_owner, owner);

    let again = SceneSnapshot::capture(&Mutex::new(shown)).expect("the view captures");
    assert_eq!(again.yaw.to_bits(), frozen.yaw.to_bits());
    assert_eq!(again.pitch.to_bits(), frozen.pitch.to_bits());
    assert_eq!(again.camera_roll.to_bits(), frozen.camera_roll.to_bits());
    assert_eq!(again.camera_pan, frozen.camera_pan);
    assert_eq!(again.distance.to_bits(), frozen.distance.to_bits());
    assert_eq!(again.stone_pose.to_array(), frozen.stone_pose.to_array());
    assert_eq!(again.max_bounces, frozen.max_bounces);
    assert_eq!(again.light_yaw.to_bits(), frozen.light_yaw.to_bits());
    assert_eq!(again.light_pitch.to_bits(), frozen.light_pitch.to_bits());
    assert_eq!(again.exposure.to_bits(), frozen.exposure.to_bits());
    assert_eq!(again.backdrop.to_bits(), frozen.backdrop.to_bits());
    assert_eq!(
        again.head_shadow_deg.to_bits(),
        frozen.head_shadow_deg.to_bits()
    );
    assert_eq!(again.tray, frozen.tray);
    assert_eq!(again.active_planes, frozen.active_planes);
    assert_eq!(again.tools, frozen.tools);
    // The material is the job's own, with the stone size read back from its absorption scale.
    let (mut got, mut want) = (again.material, frozen.material);
    let scale_gap = (got.absorption_path_scale - want.absorption_path_scale).abs();
    assert!(
        scale_gap <= want.absorption_path_scale * 1.0e-3,
        "scale gap {scale_gap}"
    );
    got.absorption_path_scale = want.absorption_path_scale;
    want.name.clone_from(&got.name);
    assert_eq!(got, want);
}

/// A frozen exposure outside the slider's range is shown clamped, with a note in the banner.
#[test]
fn an_exposure_outside_the_slider_is_clamped_with_a_note() {
    let (mut job, _) = job_from(lit_context("Sapphire", 1.1));
    job.scene.exposure = 60.0;
    let look = look_from_job(&job, 3);
    assert_eq!(look.exposure.to_bits(), EXPOSURE_RANGE.1.to_bits());
    assert_eq!(look.notes.len(), 1, "{:?}", look.notes);
    assert!(
        look.notes[0].contains("Exposure slider"),
        "{}",
        look.notes[0]
    );
}

/// A tray radiance that is none of the trays shows the nearest tray and says so.
#[test]
fn a_literal_tray_radiance_picks_the_nearest_tray_with_a_note() {
    let (mut job, _) = job_from(lit_context("Sapphire", 1.1));
    job.scene.backdrop *= 0.55;
    let look = look_from_job(&job, 3);
    assert_ne!(look.lighting.backdrop, Backdrop::AsLit);
    assert_eq!(look.notes.len(), 1, "{:?}", look.notes);
    assert!(look.notes[0].contains("tray"), "{}", look.notes[0]);
}

/// Ending a view puts back the stone, the material, the camera and the render settings the cutter
/// had, also when the editor owned the stone, and the editor's own material comes back with it.
#[test]
fn ending_a_view_puts_the_cutters_stone_material_and_camera_back() {
    let (job, _) = job_from(lit_context("Ruby", 2.2));
    let mut ctx = lit_context("Sapphire", 1.1);
    ctx.planes_owner = PlanesOwner::Editor { generation: 3 };
    ctx.editor_generation = Some(Arc::new(AtomicU64::new(3)));
    let planes = Arc::clone(&ctx.active_planes);
    ctx.set_design_physics(
        None,
        None,
        None,
        EdgeSpec {
            width: 0.008,
            alpha: 0.12,
            halo_rq_nm: 0.0,
        },
    );
    ctx.width = 640;
    ctx.height = 480;
    ctx.target_samples = 64;
    let had = CtxLook::capture(&mut ctx);

    let look = look_from_job(&job, 9);
    assert!(apply_to_context(&mut ctx, 9, &job, &look));
    // The quality picked during the view.
    ctx.width = 1920;
    ctx.height = 1080;
    ctx.target_samples = 1024;
    let mut machine = ctx.faceting_machine;
    machine.arm_offset_deg = 7.0;
    ctx.set_faceting_machine(machine);
    // A late background solve of the editor's design must not replace the job's stone.
    assert!(ctx.library_took_over_since(3));
    assert_eq!(ctx.planes_owner, PlanesOwner::Job { job_id: 9 });
    assert_eq!(ctx.material_name, "Ruby");
    assert!(ctx.material_override.is_some());
    assert!(ctx.job_design.is_some());

    had.restore(&mut ctx);
    assert_eq!(ctx.planes_owner, PlanesOwner::Editor { generation: 3 });
    assert!(Arc::ptr_eq(&ctx.active_planes, &planes));
    assert_eq!(ctx.material_name, "Sapphire");
    assert!(ctx.material_override.is_none());
    assert!(ctx.editor_material_stash.is_none());
    assert!(ctx.job_design.is_none());
    assert!(!ctx.library_took_over_since(3));
    assert_eq!(
        ctx.scene_effects.machine.arm_offset_deg.to_bits(),
        7.0f32.to_bits()
    );
    assert_eq!(ctx.yaw.to_bits(), 1.1f32.to_bits());
    assert_eq!(ctx.distance.to_bits(), 5.5f32.to_bits());
    assert_eq!(ctx.stone_pose.to_array(), [30.0, 10.0, 5.0]);
    assert_eq!(ctx.max_bounces, 24);
    assert_eq!(ctx.stone_width_mm.to_bits(), 9.0f32.to_bits());
    assert_eq!(ctx.edge_rounding_radius.to_bits(), 0.01f32.to_bits());
    assert_eq!((ctx.width, ctx.height, ctx.target_samples), (640, 480, 64));
    assert!(ctx.dirty);
}

/// A second job's view replaces the first on the same context, and one restore still brings back
/// the look the cutter had before the first.
#[test]
fn a_second_view_replaces_the_first_and_one_restore_brings_back_the_cutters_look() {
    let (first, _) = job_from(lit_context("Ruby", 2.2));
    let (second, _) = job_from(lit_context("Emerald", 0.4));
    let mut ctx = lit_context("Sapphire", 1.1);
    let had = CtxLook::capture(&mut ctx);
    for (id, job) in [(1, &first), (2, &second)] {
        let look = look_from_job(job, id);
        assert!(apply_to_context(&mut ctx, id, job, &look));
    }
    assert_eq!(ctx.planes_owner, PlanesOwner::Job { job_id: 2 });
    assert_eq!(ctx.material_name, "Emerald");
    had.restore(&mut ctx);
    assert_eq!(ctx.material_name, "Sapphire");
    assert_eq!(ctx.yaw.to_bits(), 1.1f32.to_bits());
}

/// A material saved during a job view sizes the list for the job's stone; ending the view puts
/// the width back and sizes the zones for it.
#[test]
fn a_job_view_that_ends_leaves_the_zones_at_the_width_from_before() {
    use crate::gui::rough_colour::{
        material_zones::size_relative_materials, test_store::watermelon,
    };
    use pleochroma::optics::{materials::GemMaterial, zoning::ZoneShape};
    use pleochroma_cut_core::rough_plan::zoned_plan::make_relative;

    let unit = make_relative(&watermelon(), 6.0).expect("a unit rod");
    let mut layered = GemMaterial::diamond();
    layered.name = "Layered".to_owned();
    let mut ctx = lit_context("Sapphire", 1.1);
    ctx.custom_materials = Arc::new(vec![layered]);
    ctx.stone_width_mm = 7.0;
    ctx.relative_zones.set("Layered", Some(unit.clone()));
    size_relative_materials(&mut ctx);
    let had = CtxLook::capture(&mut ctx);

    ctx.stone_width_mm = 14.0;
    ctx.relative_zones.set("Layered", Some(unit));
    size_relative_materials(&mut ctx);
    had.restore(&mut ctx);
    size_relative_materials(&mut ctx);

    assert_eq!(ctx.stone_width_mm.to_bits(), 7.0f32.to_bits());
    let zoning = ctx.custom_materials[0].zoning.as_ref().expect("zones");
    let ZoneShape::CoaxialCylinder { r_out, .. } = zoning.zones[0].shape else {
        panic!("the rod is a cylinder");
    };
    assert!((r_out - 3.5).abs() < 1e-9, "{r_out}");
}

/// A material saved while a job was on view: the library row gets it with its own index, the
/// open design's override is the one from before.
#[test]
fn a_job_view_gives_back_a_fresh_material() {
    use crate::bridge::render_thread::{DesignFileMaterial, RowMaterial};
    use pleochroma_cut_core::material::MaterialSelection;

    let layered = |dispersion| {
        GemMaterial::new_custom("Layered", 1.70, dispersion, 0.0, [0.0; 3])
    };
    let mut selection = MaterialSelection {
        name: Some("Layered".to_owned()),
        ..MaterialSelection::none()
    };
    selection.refractive_index_override = Some(1.60);
    let row = RowMaterial {
        file: DesignFileMaterial {
            selection: Some(selection.clone()),
            ..DesignFileMaterial::default()
        },
        ..RowMaterial::default()
    };
    for owner in [
        PlanesOwner::Catalogue { entry_id: 3 },
        PlanesOwner::Editor { generation: 1 },
    ] {
        let mut ctx = lit_context("Sapphire", 1.1);
        ctx.custom_materials = Arc::new(vec![layered(0.02)]);
        ctx.planes_owner = owner;
        ctx.catalogue_row = Some(Arc::new(row.clone()));
        ctx.material_name = "Layered".to_owned();
        ctx.material_override = Some(selection.apply_overrides(layered(0.02)));
        let before = ctx.material_override.clone();
        let had = CtxLook::capture(&mut ctx);
        ctx.custom_materials = Arc::new(vec![layered(0.05)]);

        give_back(had, &mut ctx);

        let shown = ctx.material_override.as_ref().expect("an override");
        if owner == (PlanesOwner::Catalogue { entry_id: 3 }) {
            assert!((shown.dispersion.n_d() - 1.60).abs() < 1e-4);
            let fresh = selection.apply_overrides(layered(0.05));
            assert_eq!(
                shown.dispersion.delta_f_c().to_bits(),
                fresh.dispersion.delta_f_c().to_bits()
            );
        } else {
            assert_eq!(ctx.material_override, before);
        }
    }
}

/// The view's body color must not tint the job's own material, and it comes back after the view.
#[test]
fn the_cutters_view_color_stays_off_the_jobs_stone_and_returns() {
    use crate::bridge::render_thread::ViewColor;
    let (job, _) = job_from(lit_context("Ruby", 2.2));
    let mut ctx = lit_context("Sapphire", 1.1);
    ctx.view_body_color = Some(ViewColor::triple_only([0.4, 0.2, 0.1]));
    let had = CtxLook::capture(&mut ctx);
    let look = look_from_job(&job, 4);
    assert!(apply_to_context(&mut ctx, 4, &job, &look));
    assert!(ctx.view_body_color.is_none());
    had.restore(&mut ctx);
    assert_eq!(
        ctx.view_body_color,
        Some(ViewColor::triple_only([0.4, 0.2, 0.1]))
    );
}

/// A design's opening and a chosen lighting show no saved lighting afterwards (the opening shows
/// its own, the choice is the new normal look); every other ending does.
#[test]
fn the_endings_that_show_the_designs_saved_lighting_again() {
    for reason in [
        EndReason::BackToMyView,
        EndReason::LibrarySelected,
        EndReason::EditorEdit,
        EndReason::JobDeleted,
    ] {
        assert!(reason.shows_design_lighting_again(), "{reason:?}");
    }
    for reason in [EndReason::DesignOpened, EndReason::LightingChosen] {
        assert!(!reason.shows_design_lighting_again(), "{reason:?}");
    }
}

#[test]
fn request_numbers_move_on_and_never_start_again() {
    let generation = super::session::generation();
    super::session::release_window_state();
    crate::gui::window_local::release_all();
    assert!(super::session::generation() > generation);
}
