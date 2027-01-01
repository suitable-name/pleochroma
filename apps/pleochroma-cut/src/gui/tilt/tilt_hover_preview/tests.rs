use super::{
    Delivery, HOVER_EDGE, INSPECT_EDGE, Landed, Prepared, Request, SAMPLES, camera_pose_for_hover,
    draw, landed, omitted_effects_note, picture_status, prepare, serve, status_line,
    tilt_views_note, unavailable,
};
use crate::{
    bridge::{
        export_thread::{SceneSnapshot, batch::render_batch_with_threads},
        optical_overlay::export,
        preview_render::PoseRenderError,
        render_thread::{PictureSwitches, PlanesOwner, RenderContext},
        solve_note::SOLVE_NOTE,
    },
    gui::editor::{FinishedStoneJob, Withheld},
};
use pleochroma::{
    color::metrics::{OpticalImageRequest, PROFILE_AZIMUTHS_DEG, evaluate_optical_image},
    geometry::tool::StoneGeometry,
    optics::{
        inclusions::{bragg::StructureSpec, spec::InclusionSpec},
        materials::MaterialProblem,
        raytracer::{
            Camera, DEFAULT_FOV_DEG, EnvironmentSource, LightingPreset, surface::FacetSurface,
            transport::PreparedMaterialError,
        },
    },
    renderer::{
        engine::{EngineSpec, RayOptions, RenderEngine},
        env_map::EnvironmentMap,
        optical_overlay::{OpticalPresentation, composite_optical, optical_rgba},
        tonemap::tonemap_to_rgba,
    },
};
use pleochroma_cut_core::optimize::canonical_environment;
use pleochroma_net::scene::effects::SceneEffects;
use std::{
    collections::HashSet,
    num::NonZero,
    sync::{Arc, Condvar, Mutex},
    thread::ThreadId,
    time::Duration,
};

/// Fails if the hover preview drops the failed field solves (no pixel is
/// reported).
#[test]
fn a_failed_solve_is_reported_by_the_hover_preview() {
    use pleochroma::optics::{
        materials::GemMaterial,
        raytracer::{FieldSolveFailures, InjectedFieldSolveFailure, PixelSolveFailures},
    };
    // A companion channel of a uniaxial stone; one bounce, so a hitting sample solves once.
    const FAILED: usize = 3;
    let mut scene = SceneSnapshot::capture(&std::sync::Mutex::new(RenderContext::default()))
        .expect("Diamond resolves");
    scene.material = GemMaterial::by_name("Zircon").expect("built-in material");
    scene.max_bounces = 1;
    let pose: [f32; 2] = camera_pose_for_hover(0, 0.0).into();
    let run = || super::render(&mut scene.clone(), pose, 9, &|| false).expect("drawn");
    let (clean, report) = run();
    assert!(report.is_clean(), "control: no solve fails");

    let _injected = InjectedFieldSolveFailure::channel(FAILED);
    let (faulty, report) = run();
    let mut once_per_sample = FieldSolveFailures::NONE;
    once_per_sample.record(FAILED);
    once_per_sample.record(FAILED);
    assert_eq!(
        report.pixel(40),
        Some(&PixelSolveFailures {
            samples: 2,
            channels: once_per_sample,
        })
    );
    assert!(report.pixel(0).is_none(), "a miss solves nothing");
    let lost: u64 = report.pixels().map(|(_, p)| u64::from(p.samples)).sum();
    assert_eq!(report.solve_count(), lost, "one solve per lost sample");
    for (pixel, (now, before)) in (0u32..).zip(faulty.chunks(4).zip(clean.chunks(4))) {
        if report.pixel(pixel).is_none() {
            assert_eq!(now, before, "pixel {pixel}");
        }
    }
}

/// Positive tilt stays on the axis's own (positive) azimuth, pitch equal to
/// `90 - tilt` (tilt is measured away from table-up, not camera elevation).
#[test]
fn positive_tilt_uses_the_axis_own_azimuth() {
    let (yaw, pitch) = camera_pose_for_hover(1, 30.0);
    assert!((yaw - PROFILE_AZIMUTHS_DEG[1].to_radians()).abs() < 1e-6);
    assert!((pitch - (90.0 - 30.0f32).to_radians()).abs() < 1e-6);
}

/// Negative tilt stays on the same meridian and carries on over the pole: same azimuth,
/// pitch `90 - tilt` (past 90 degrees). The eye is where the measured curve's opposite
/// azimuth at `90 - |tilt|` puts it.
#[test]
fn negative_tilt_carries_on_over_the_pole() {
    let (yaw, pitch) = camera_pose_for_hover(2, -25.0);
    assert!((yaw - PROFILE_AZIMUTHS_DEG[2].to_radians()).abs() < 1e-6);
    assert!((pitch - (90.0 + 25.0f32).to_radians()).abs() < 1e-6);

    let over_the_pole =
        Camera::new(yaw, pitch, 3.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera");
    let opposite = Camera::new(
        (PROFILE_AZIMUTHS_DEG[2] + 180.0).to_radians(),
        (90.0 - 25.0f32).to_radians(),
        3.0,
        DEFAULT_FOV_DEG,
    )
    .expect("a fixed pose is a valid camera");
    assert!((over_the_pole.origin - opposite.origin).length() < 1e-5);
    assert!((over_the_pole.forward - opposite.forward).length() < 1e-5);
}

/// Across table-up the picture must not turn: the image basis one small step either side of
/// tilt 0 is nearly the same on every sweep axis.
#[test]
fn crossing_table_up_does_not_turn_the_picture() {
    for axis in 0..PROFILE_AZIMUTHS_DEG.len() {
        let camera = |tilt: f32| {
            let (yaw, pitch) = camera_pose_for_hover(axis, tilt);
            Camera::new(yaw, pitch, 3.0, DEFAULT_FOV_DEG).expect("a fixed pose is a valid camera")
        };
        for (before, after) in [(-0.5_f32, 0.5_f32), (-0.5, 0.0), (0.0, 0.5)] {
            let (a, b) = (camera(before), camera(after));
            assert!(
                a.right.dot(b.right) > 0.99,
                "axis {axis}: right turned ({before} -> {after})"
            );
            assert!(
                a.up.dot(b.up) > 0.99,
                "axis {axis}: up turned ({before} -> {after})"
            );
        }
    }
}

/// The shared table-up point: `tilt_deg == 0` must resolve to pitch 90°
/// (table-up), on the axis's own positive azimuth.
#[test]
fn zero_tilt_is_table_up_on_the_positive_azimuth() {
    let (yaw, pitch) = camera_pose_for_hover(0, 0.0);
    assert!((yaw - PROFILE_AZIMUTHS_DEG[0].to_radians()).abs() < 1e-6);
    assert!((pitch - 90.0f32.to_radians()).abs() < 1e-6);
}

/// The two edge-on extremes: `tilt_deg == +90` is pitch 0 deg and `-90` is pitch 180 deg
/// (edge-on/profile from the far side, reached over the pole), both on the axis's azimuth.
#[test]
fn extreme_tilt_is_edge_on() {
    let (positive_yaw, positive_pitch) = camera_pose_for_hover(3, 90.0);
    assert!((positive_yaw - PROFILE_AZIMUTHS_DEG[3].to_radians()).abs() < 1e-6);
    assert!(positive_pitch.abs() < 1e-6);

    let (negative_yaw, negative_pitch) = camera_pose_for_hover(3, -90.0);
    assert!((negative_yaw - PROFILE_AZIMUTHS_DEG[3].to_radians()).abs() < 1e-6);
    assert!((negative_pitch - 180.0f32.to_radians()).abs() < 1e-6);
}

/// Every hover frame keeps the live view's framing: the swept camera carries the scene's roll
/// and pan.
#[test]
fn the_hover_camera_keeps_the_scenes_roll_and_pan() {
    let scene = SceneSnapshot::capture(&std::sync::Mutex::new(RenderContext {
        camera_roll: 0.4,
        camera_pan: [0.3, -0.2],
        ..RenderContext::default()
    }))
    .expect("the default material resolves");
    let (yaw, pitch) = camera_pose_for_hover(1, 30.0);
    let camera = super::hover_camera(&scene, [yaw, pitch]).expect("the default scene has a camera");
    let expected = Camera::new(yaw, pitch, scene.distance, DEFAULT_FOV_DEG)
        .expect("the default scene has a camera")
        .with_roll(0.4)
        .with_pan([0.3, -0.2]);
    assert_eq!(camera.origin, expected.origin);
    assert_eq!(camera.right, expected.right);
    assert_eq!(camera.up, expected.up);
}

/// The longest a step of a handshake may take before the test fails instead of hanging. No
/// step waits for time to pass.
pub(super) const GUARD: Duration = Duration::from_secs(60);

/// A request numbered `serial` for the scene of `ctx`.
pub(super) fn request_for(serial: u64, ctx: &Mutex<RenderContext>) -> Request {
    Request {
        serial,
        generation: RenderContext::lock(ctx).scene_generation(),
        axis: 0,
        tilt: 10.0,
        finished: None,
        diagnostics: None,
        inspect: false,
    }
}

/// Every class layer and the energy shade, at full opacity.
fn every_layer() -> OpticalPresentation {
    OpticalPresentation {
        layers: [true; 4],
        opacity: 1.0,
        ..OpticalPresentation::default()
    }
}

/// The default scene lit by `preset` with a head of `head_deg`, asking for the diagnostics.
fn lit_scene(preset: LightingPreset, head_deg: f32) -> SceneSnapshot {
    let mut scene = SceneSnapshot::capture(&Mutex::new(RenderContext {
        lighting_preset: preset,
        head_shadow_deg: head_deg,
        ..RenderContext::default()
    }))
    .expect("the default material resolves");
    scene.optical_diagnostics = Some(every_layer());
    scene
}

/// The hover preview's class picture of `scene` at `pose`, over a white picture of 48 px.
fn hover_classes(scene: &SceneSnapshot, pose: [f32; 2]) -> Vec<u8> {
    let mut rgba = vec![255; 48 * 48 * 4];
    let status = super::overlay_diagnostics(scene, every_layer(), pose, 48, &mut rgba, || false)
        .expect("measured");
    assert!(!status.starts_with("Diagnostics unavailable"), "{status}");
    rgba
}

/// The class picture of `scene` under `environment`, asked of the analysis directly.
fn classes_under(
    scene: &SceneSnapshot,
    pose: [f32; 2],
    environment: EnvironmentSource<'_>,
) -> Vec<u8> {
    let camera = Camera::new(pose[0], pose[1], scene.distance, DEFAULT_FOV_DEG)
        .expect("a valid camera")
        .with_roll(scene.camera_roll)
        .with_pan(scene.camera_pan);
    let request = OpticalImageRequest {
        camera: &camera,
        width: 48,
        height: 48,
        samples: 1,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry {
            planes: &scene.active_planes,
            tools: &scene.tools,
        },
        finishes: &scene.facet_finishes,
        material: &scene.material,
        environment,
        want_fire: true,
        want_scintillation: false,
        pose: Some([pose[0], pose[1], scene.distance]),
    };
    let map = evaluate_optical_image(&request, || false).expect("measured");
    let mut rgba = vec![255; 48 * 48 * 4];
    composite_optical(&mut rgba, &optical_rgba(&map, every_layer()));
    rgba
}

/// Under the Grading tray and in the Contrast view the hover picture is the one of the shared
/// batch with the hover camera and the scene at the yaw of the pose.
#[test]
fn a_tilted_frame_is_lit_about_its_camera() {
    let pose: [f32; 2] = camera_pose_for_hover(1, 40.0).into();
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        let mut copy = lit_scene(preset, 16.0);
        copy.yaw = pose[0];
        copy.pitch = pose[1];
        let camera = super::hover_camera(&copy, pose).expect("a valid camera");
        let mut accum = vec![glam::Vec3::ZERO; 32 * 32];
        render_batch_with_threads(
            (32, 32),
            2,
            0,
            &camera,
            &copy,
            &mut accum,
            (2, &|| false),
        )
        .expect("prepared");
        let wanted = tonemap_to_rgba(&accum, 0.5);
        let drawn = super::render(&mut lit_scene(preset, 16.0), pose, 32, &|| false)
            .expect("drawn")
            .0;
        assert_eq!(drawn, wanted, "{preset:?}");
    }
}

/// Two lightings give the same class picture under the preview. Fails when the classes
/// follow the preset or the head shadow of the view.
#[test]
fn the_hover_classes_do_not_follow_the_lighting() {
    let tent = lit_scene(LightingPreset::LightTent, 16.0);
    let spot = lit_scene(LightingPreset::DarkSpotlight, 35.0);
    let pose: [f32; 2] = camera_pose_for_hover(1, 30.0).into();
    let classes = hover_classes(&tent, pose);
    assert!(classes.iter().any(|&byte| byte != 255), "classes are drawn");
    assert_eq!(hover_classes(&spot, pose), classes);
}

/// At a tilt of 30 degrees the picture follows the user's light while the classes are
/// those of the tilt standard. Fails when either takes the other's light.
#[test]
fn beauty_and_class_inputs_are_independent() {
    let spot = lit_scene(LightingPreset::DarkSpotlight, 35.0);
    let tent = lit_scene(LightingPreset::LightTent, 16.0);
    let pose: [f32; 2] = camera_pose_for_hover(1, 30.0).into();
    let standard = classes_under(&spot, pose, canonical_environment());
    assert!(
        standard.iter().any(|&byte| byte != 255),
        "classes are drawn"
    );
    assert_eq!(hover_classes(&spot, pose), standard);
    let viewed = export::diagnostic_environment(&spot, pose[0], export::ClassLight::Viewed);
    assert_ne!(
        classes_under(&spot, pose, viewed),
        standard,
        "control: this light would give other classes"
    );
    let beauty = |scene: &SceneSnapshot| super::render(&mut scene.clone(), pose, 24, &|| false);
    assert_ne!(
        beauty(&spot).expect("drawn").0,
        beauty(&tent).expect("drawn").0,
        "the picture is lit by the user's lighting"
    );
}

/// A plain picture names no classes; the diagnostics line says which light the classes and the
/// picture have.
#[test]
fn the_status_of_a_plain_picture_names_no_classes() {
    assert_eq!(
        picture_status(),
        "Finished stone under your lighting, 2 samples per pixel."
    );
    assert!(picture_status().contains(&format!(" {SAMPLES} samples per pixel")));
    assert!(super::diagnostics_status().ends_with(
        "Finished geometry; classes under the grading tray, head shadow 16\u{b0}; picture \
         under your lighting."
    ));
}

/// What a tilt view leaves out is named once per effect, the shadow first, and nothing is
/// said when nothing is left out.
#[test]
fn the_tilt_note_names_each_omitted_effect_and_is_silent_without_one() {
    assert_eq!(omitted_effects_note(false, false), None);
    assert_eq!(
        omitted_effects_note(true, false).as_deref(),
        Some("Tilt views do not show the stone shadow.")
    );
    assert_eq!(
        omitted_effects_note(false, true).as_deref(),
        Some("Tilt views do not show the tray reflection.")
    );
    assert_eq!(
        omitted_effects_note(true, true).as_deref(),
        Some(
            "Tilt views do not show the stone shadow. \
             Tilt views do not show the tray reflection."
        )
    );
}

/// The note reads the scene's effective effects, not the switches: a plain scene says nothing,
/// a glossy tray and a shadow each add their sentence, and a light without a tray draws neither.
#[test]
fn the_tilt_note_follows_the_scenes_effective_effects() {
    let capture = |lighting_preset: LightingPreset, on: bool| {
        let mut context = RenderContext {
            lighting_preset,
            ..RenderContext::default()
        };
        if on {
            context.switches = PictureSwitches {
                stone_shadow: true,
                ..Default::default()
            };
            context.tray_reflection = 0.04;
        }
        SceneSnapshot::capture(&Mutex::new(context)).expect("Diamond resolves")
    };
    let studio = RenderContext::default().lighting_preset;
    assert_eq!(tilt_views_note(&capture(studio, false)), None);
    assert_eq!(
        tilt_views_note(&capture(studio, true)).as_deref(),
        Some(
            "Tilt views do not show the stone shadow. \
             Tilt views do not show the tray reflection."
        )
    );
    assert_eq!(
        tilt_views_note(&capture(LightingPreset::IsoHemisphere, true)),
        None
    );
}

/// The line is the diagnostics or the plain status, then the note, then the lost light.
#[test]
fn the_line_of_a_picture_carries_its_notes_in_order() {
    let shadow = "Tilt views do not show the stone shadow.";
    let text = |words: &str| Some(words.to_owned());
    let plain = picture_status();
    assert_eq!(status_line(None, None, false), plain);
    assert_eq!(
        status_line(None, text(shadow), false),
        format!("{plain} {shadow}")
    );
    assert_eq!(
        status_line(text("Draft."), None, true),
        format!("Draft. {SOLVE_NOTE}.")
    );
    assert_eq!(
        status_line(None, text("N."), true),
        format!("{plain} N. {SOLVE_NOTE}.")
    );
}

/// A context lit by a map of 4 by 2 texels that turns with the camera.
pub(super) fn turning_map_context() -> Arc<Mutex<RenderContext>> {
    let texels = (0..8_u8)
        .map(|texel| {
            let rising = f32::from(texel) * 0.2;
            [rising, 0.1, f32::from(texel).mul_add(-0.2, 1.6)]
        })
        .collect();
    let map = Arc::new(EnvironmentMap::from_rgb(4, 2, texels).expect("4 by 2 texels"));
    let mut context = RenderContext {
        env_map: Some(map),
        ..RenderContext::default()
    };
    context.follows.hdr_follows_camera = true;
    Arc::new(Mutex::new(context))
}

/// The map is turned while the preview renders. The frame keeps the turn of its own
/// request, in the picture and in its caption, and the window asks for it again.
#[test]
fn a_map_turned_during_a_request_leaves_the_frame_its_own_inputs() {
    let ctx = turning_map_context();
    let pose: [f32; 2] = camera_pose_for_hover(0, 10.0).into();
    let mut before = SceneSnapshot::capture(&ctx).expect("the default material resolves");
    let expected = super::render(&mut before, pose, HOVER_EDGE, &|| false)
        .expect("drawn")
        .0;

    let request = request_for(1, &ctx);
    let generation = request.generation;
    let Ok(prepared) = prepare(request, &ctx, &|| false) else {
        panic!("the request is prepared");
    };
    RenderContext::lock(&ctx).hdr_yaw = 2.0;
    let delivery = draw(prepared, &|| false).expect("a picture");
    assert_ne!(
        RenderContext::lock(&ctx).scene_generation(),
        generation,
        "test premise: the turn is a new scene"
    );
    let scene = RenderContext::lock(&ctx).scene_generation();
    assert_eq!(landed(&delivery, 1, scene), Landed::AskAgain);
    let Delivery::Picture { rgba, status, .. } = delivery else {
        panic!("a picture");
    };
    assert_eq!(rgba, expected);
    assert!(status.starts_with(&picture_status()), "{status}");
    let mut after = SceneSnapshot::capture(&ctx).expect("the default material resolves");
    assert_ne!(
        super::render(&mut after, pose, HOVER_EDGE, &|| false)
            .expect("drawn")
            .0,
        expected,
        "control: the turned map gives another picture"
    );
}

/// A hover with no finished stone says why, and speaks of no export.
#[test]
fn a_hover_without_a_stone_speaks_of_no_export() {
    assert_eq!(unavailable(&Withheld::Busy), "the editor was busy.");

    let ctx = Mutex::new(RenderContext::default());
    let request = Request {
        finished: Some(FinishedStoneJob::unsolvable_for_test()),
        ..request_for(1, &ctx)
    };
    let delivered = Mutex::new(Vec::new());
    serve(request, &|| false, &ctx, &|delivery| {
        delivered.lock().expect("unpoisoned").push(delivery);
    });
    let delivered = delivered.into_inner().expect("unpoisoned");
    let [
        Delivery::Unavailable {
            serial: told,
            message,
        },
    ] = delivered.as_slice()
    else {
        panic!("one refusal is delivered");
    };
    assert_eq!(*told, 1);
    assert!(
        message.starts_with("the design does not solve ("),
        "{message}"
    );
    assert!(message.ends_with(")."), "{message}");
    assert!(!message.to_ascii_lowercase().contains("export"), "{message}");
}

/// A scene of the built-in `material`.
fn scene_of(material: &str) -> SceneSnapshot {
    SceneSnapshot::capture(&Mutex::new(RenderContext {
        material_name: material.to_owned(),
        ..RenderContext::default()
    }))
    .expect("a built-in material")
}

/// Silk, play-of-color and a ground finish each change the hover picture.
#[test]
fn the_hover_picture_draws_inclusions_play_of_color_and_the_surface_finish() {
    let pose: [f32; 2] = camera_pose_for_hover(1, 30.0).into();
    let picture = |scene: &SceneSnapshot| {
        super::render(&mut scene.clone(), pose, 48, &|| false)
            .expect("drawn")
            .0
    };

    let sapphire = scene_of("Sapphire");
    let mut silk = sapphire.clone();
    silk.effects.inclusions = Some(InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density: 0.35,
        turn_deg: None,
        sheen: None,
        color: None,
    });
    let labradorite = scene_of("Labradorite");
    let mut structure = labradorite.clone();
    structure.effects.structure =
        Some(StructureSpec::default_for("Labradorite").expect("labradorite has a default"));
    let diamond = scene_of("Diamond");
    let mut ground = diamond.clone();
    ground.effects.facet_surfaces =
        vec![FacetSurface::ground(0.3, 1.0).packed(); ground.active_planes.len()];

    for (plain, with) in [(&sapphire, &silk), (&labradorite, &structure)] {
        assert!(plain.traced_material().inclusions.is_none(), "premise");
        assert!(with.traced_material().inclusions.is_some(), "premise");
    }
    for (name, plain, with) in [
        ("silk", &sapphire, &silk),
        ("structure", &labradorite, &structure),
        ("ground", &diamond, &ground),
    ] {
        let (bare, changed) = (picture(plain), picture(with));
        assert_eq!(bare.len(), 48 * 48 * 4, "{name}");
        assert_eq!(changed.len(), 48 * 48 * 4, "{name}");
        assert_ne!(changed, bare, "{name}");
    }
    assert_eq!(picture(&sapphire), picture(&sapphire), "repeatable");
}

/// The scene is captured for the engine that draws the picture, not for the engine of the view.
#[test]
fn the_effects_are_captured_while_the_view_is_ray_traced() {
    let words = vec![
        FacetSurface::ground(0.3, 1.0).packed();
        RenderContext::default().active_planes.len()
    ];
    let silk = InclusionSpec {
        preset: "Fine Silk".to_owned(),
        density: 0.35,
        turn_deg: None,
        sheen: None,
        color: None,
    };
    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 1,
            fire: false,
        },
    };
    for engine in [ray, EngineSpec::default()] {
        let ctx = Mutex::new(RenderContext {
            engine,
            planes_owner: PlanesOwner::Job { job_id: 1 },
            scene_effects: SceneEffects {
                facet_surfaces: words.clone(),
                inclusions: Some(silk.clone()),
                ..SceneEffects::default()
            },
            ..RenderContext::default()
        });
        if engine.is_ray() {
            let viewed = SceneSnapshot::capture_finished(&ctx, None).expect("captures");
            assert!(viewed.effects.inclusions.is_none(), "control");
        }
        let request = Request {
            tilt: 30.0,
            axis: 1,
            ..request_for(1, &ctx)
        };
        let Ok(prepared) = prepare(request, &ctx, &|| false) else {
            panic!("the scene is prepared");
        };
        assert_eq!(prepared.scene.effects.facet_surfaces, words);
        assert_eq!(prepared.scene.effects.inclusions.as_ref(), Some(&silk));
        assert!(!prepared.scene.engine.is_ray());
    }
}

/// `render` writes the yaw of the pose into the scene before the batch takes its lighting.
#[test]
fn the_light_follows_the_swept_pose_and_not_the_main_view() {
    let ctx = turning_map_context();
    let mut near = SceneSnapshot::capture(&ctx).expect("captures");
    near.yaw = 0.0;
    let mut far = near.clone();
    far.yaw = 2.0;
    let one: [f32; 2] = camera_pose_for_hover(1, 30.0).into();
    let three: [f32; 2] = camera_pose_for_hover(3, 30.0).into();
    let picture = |scene: &mut SceneSnapshot, pose| {
        super::render(scene, pose, 48, &|| false).expect("drawn").0
    };

    let a = picture(&mut near, one);
    let b = picture(&mut far, one);
    assert_eq!(a, b);
    assert_eq!(far.yaw.to_bits(), one[0].to_bits());
    let c = picture(&mut far, three);
    assert_ne!(c, a);
    assert_eq!(near.yaw.to_bits(), one[0].to_bits());
    assert_eq!(far.yaw.to_bits(), three[0].to_bits());
}

/// The default scene with no camera: its distance is not a number.
fn scene_without_camera() -> SceneSnapshot {
    let mut scene = scene_of("Diamond");
    scene.distance = f32::NAN;
    scene
}

/// A refused camera, a refused material and a stop are three ends.
#[test]
fn a_picture_without_a_camera_or_a_material_says_which() {
    let good = scene_of("Diamond");
    let pose: [f32; 2] = camera_pose_for_hover(0, 10.0).into();

    let error = super::render(&mut scene_without_camera(), pose, 16, &|| false)
        .expect_err("no camera");
    assert!(matches!(error, PoseRenderError::Camera(_)), "{error}");
    assert!(error.to_string().starts_with("the camera is not valid: "));

    let mut unusable = good.clone();
    unusable.material = good.material.clone().with_scattering(0.5, f32::NAN);
    let error = super::render(&mut unusable, pose, 16, &|| false).expect_err("no material");
    assert_eq!(
        error,
        PoseRenderError::Material(PreparedMaterialError::Material(
            MaterialProblem::ScatteringAsymmetry
        ))
    );
    assert!(
        error
            .to_string()
            .starts_with("the material cannot be prepared: ")
    );

    let mut stopped = good;
    let error = super::render(&mut stopped, pose, 16, &|| true).expect_err("stopped");
    assert_eq!(error, PoseRenderError::Cancelled);
}

/// `draw` hands a refusal on as a reason and is silent for a stop.
#[test]
fn a_failed_picture_is_delivered_as_a_reason() {
    let prepared = |scene: SceneSnapshot| Prepared {
        serial: 7,
        generation: 0,
        scene,
        pose: camera_pose_for_hover(0, 10.0).into(),
        edge: 16,
        diagnostics: None,
    };

    let Some(Delivery::Unavailable { serial, message }) =
        draw(prepared(scene_without_camera()), &|| false)
    else {
        panic!("the refusal is delivered");
    };
    assert_eq!(serial, 7);
    assert!(message.starts_with("the camera is not valid: "), "{message}");

    assert!(draw(prepared(scene_of("Diamond")), &|| true).is_none());

    let Some(Delivery::Picture {
        serial,
        edge,
        rgba,
        status,
        ..
    }) = draw(prepared(scene_of("Diamond")), &|| false)
    else {
        panic!("a picture");
    };
    assert_eq!((serial, edge, rgba.len()), (7, 16, 16 * 16 * 4));
    assert!(status.starts_with(&picture_status()), "{status}");
}

/// The rows of the inspected picture are shared among the cores.
#[test]
fn the_inspected_picture_is_traced_on_several_threads() {
    if std::thread::available_parallelism().map_or(1, NonZero::get) < 2 {
        return;
    }
    let seen = (Mutex::new(HashSet::<ThreadId>::new()), Condvar::new());
    let stop = || {
        let (ids, arrived) = &seen;
        let mut held = ids.lock().expect("unpoisoned");
        held.insert(std::thread::current().id());
        arrived.notify_all();
        // The first thread waits for a second one.
        drop(
            arrived
                .wait_timeout_while(held, GUARD, |ids| ids.len() < 2)
                .expect("unpoisoned"),
        );
        true
    };
    let answer = super::render(
        &mut scene_of("Diamond"),
        camera_pose_for_hover(0, 10.0).into(),
        INSPECT_EDGE,
        &stop,
    );
    assert!(matches!(answer, Err(PoseRenderError::Cancelled)));
    assert!(seen.0.lock().expect("unpoisoned").len() >= 2);
}

/// The two pictures have their sizes and the named samples.
#[test]
fn the_two_pictures_have_their_sizes_and_the_named_samples() {
    assert_eq!((SAMPLES, HOVER_EDGE, INSPECT_EDGE), (2, 96, 360));
    let ctx = Mutex::new(RenderContext::default());
    for (inspect, edge) in [(false, 96), (true, 360)] {
        let request = Request {
            inspect,
            ..request_for(1, &ctx)
        };
        let Ok(prepared) = prepare(request, &ctx, &|| false) else {
            panic!("the scene is prepared");
        };
        assert_eq!(prepared.edge, edge);
    }
}

/// An out-of-range axis index falls back to azimuth 0 rather than panicking --
/// `PROFILE_AZIMUTHS_DEG.get(axis_index)` is `None` past index 3.
#[test]
fn out_of_range_axis_index_falls_back_to_azimuth_zero() {
    let (yaw, _pitch) = camera_pose_for_hover(99, 10.0);
    assert!((yaw - 0.0f32.to_radians()).abs() < 1e-6);
}
