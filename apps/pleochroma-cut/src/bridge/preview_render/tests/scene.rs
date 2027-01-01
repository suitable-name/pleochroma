use super::*;

/// Every backdrop comes back from the store as it was set, and a new store holds the one it
/// was given. The store is the test's own: the program's value is shared with other tests.
#[test]
fn the_backdrop_store_gives_back_what_was_set() {
    let store = AtomicBackdrop::new(Backdrop::Grey);
    assert_eq!(store.get(), Backdrop::Grey);
    for backdrop in [
        Backdrop::AsLit,
        Backdrop::White,
        Backdrop::Black,
        Backdrop::Grey,
    ] {
        store.set(backdrop);
        assert_eq!(store.get(), backdrop);
    }
}

/// The catalogue preview scene is a bright white surround (the white tray: uniform walls,
/// bright floor, no black cards, no spot) with an 8 degree head shadow, and the remote
/// scene a worker traces carries the very same settings as the local one.
#[test]
fn the_catalogue_preview_scene_is_the_white_surround_with_an_8_degree_shadow() {
    use pleochroma::geometry::cuts::StandardGemCuts;

    // The preview's shadow is smaller than the live view's default. Both are constants, so the
    // build checks it.
    const _: () =
        assert!(PREVIEW_HEAD_SHADOW_DEG < crate::settings::model::DEFAULT_HEAD_SHADOW_DEG);

    assert_eq!(PREVIEW_LIGHTING_PRESET, LightingPreset::WhiteTray);
    assert!((PREVIEW_HEAD_SHADOW_DEG - 8.0).abs() < f32::EPSILON);

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let job = plain_job(&planes, &material, &effects);
    for view in [PreviewView::Front, PreviewView::Top] {
        let scene = remote_scene(&job, view);
        assert_eq!(scene.lighting_preset, LightingPreset::WhiteTray);
        assert!((scene.head_shadow_deg - 8.0).abs() < f32::EPSILON);
        assert!((scene.exposure - PREVIEW_EXPOSURE).abs() < f32::EPSILON);
    }

    // Relations that make it a white surround rather than a photo tent: brighter walls
    // and floor, and none of the tent's black cards.
    let tray = LightingPreset::WhiteTray.params().tent;
    let tent = LightingPreset::LightTent.params().tent;
    assert!(tray.walls > tent.walls);
    assert!(tray.ground > tent.ground);
    assert!(tray.cards.abs() < f32::EPSILON && tent.cards > 0.0);
}

/// The GPU request of a preview view carries the preview's surface glare and its 8 degree
/// head shadow, not the library defaults.
#[test]
fn the_gpu_environment_of_a_preview_carries_the_glare_and_the_head_shadow() {
    use pleochroma::{geometry::cuts::StandardGemCuts, optics::raytracer::EnvironmentSource};

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let job = plain_job(&planes, &material, &effects);
    let view = ViewScene::new(&job, PreviewView::Top).expect("a fixed pose is a valid camera");
    let EnvironmentSource::Studio {
        head_shadow_deg,
        surface_glare,
        ..
    } = view.lighting()
    else {
        panic!("a preview is lit by the studio rig");
    };
    assert!((head_shadow_deg - PREVIEW_HEAD_SHADOW_DEG).abs() < f32::EPSILON);
    assert!((surface_glare - PREVIEW_SURFACE_GLARE).abs() < f32::EPSILON);
}

/// The remote scene of a preview job carries the job's tools (a worker traces the stone
/// with them), and none for a planar job.
#[test]
fn the_remote_scene_carries_the_jobs_tools() {
    use pleochroma::geometry::{cuts::StandardGemCuts, tool::ToolPrimitive};

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let tool: ToolPrimitive = bytemuck::Zeroable::zeroed();
    let effects = SceneEffects::default();
    let with_tool = PreviewJob {
        tools: std::slice::from_ref(&tool),
        ..plain_job(&planes, &material, &effects)
    };
    let scene = remote_scene(&with_tool, PreviewView::Top);
    assert_eq!(scene.tools.len(), 1);
    let planar = PreviewJob {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        tools: &[],
        ..with_tool
    };
    assert_eq!(
        remote_scene(&planar, PreviewView::Top).tools,
        [] as [pleochroma::geometry::ToolPrimitive; 0]
    );
}

/// The remote scene of a preview job carries the job's frosted-girdle flag, and the finishes
/// the local scene traces follow the same flag.
#[test]
fn the_remote_scene_carries_the_jobs_frosted_girdle() {
    use pleochroma::geometry::cuts::StandardGemCuts;

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let polished = plain_job(&planes, &material, &effects);
    let frosted = PreviewJob {
        girdle_frosted: true,
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        ..polished
    };
    assert!(!remote_scene(&polished, PreviewView::Top).girdle_frosted);
    assert!(remote_scene(&frosted, PreviewView::Top).girdle_frosted);
    // The Ray-Traced catalogue path (`render_view_ray`) builds its scene with the same flag.
    assert!(!pose_scene_of(&polished).girdle_frosted);
    assert!(pose_scene_of(&frosted).girdle_frosted);
}

/// The graphics card, the processor, the Ray-Traced engine and a worker get one light and one
/// pose for one view.
#[test]
fn every_engine_and_a_worker_light_a_preview_the_same_way() {
    use pleochroma::{geometry::cuts::StandardGemCuts, optics::raytracer::EnvironmentSource};

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let job = PreviewJob {
        optics: PreviewOptics::of(Backdrop::Black),
        ..plain_job(&planes, &material, &effects)
    };
    let backdrop = job.optics.radiance();
    for which in [PreviewView::Front, PreviewView::Top] {
        let view = ViewScene::new(&job, which).expect("a fixed pose is a valid camera");
        let lights = [
            view.lighting(),
            view.scene.lighting_for(&view.camera, view.scene.yaw),
            ray::frame_scene(&view.scene, &view.camera, (8, 8), &[]).environment,
        ];
        for light in lights {
            let EnvironmentSource::Studio {
                preset,
                exposure,
                light_yaw,
                light_pitch,
                backdrop: tray,
                surface_glare,
                head_shadow_deg,
                sky_axis,
                tray_shadow,
                tray_mirror,
            } = light
            else {
                panic!("a preview is lit by the studio rig");
            };
            assert_eq!(preset, LightingPreset::WhiteTray);
            assert_eq!(
                [
                    exposure,
                    light_yaw,
                    light_pitch,
                    tray,
                    surface_glare,
                    head_shadow_deg
                ]
                .map(f32::to_bits),
                [1.0, 0.85, 0.95, backdrop, 1.0, 8.0].map(f32::to_bits)
            );
            assert_eq!(sky_axis, Vec3::Y);
            assert!(tray_shadow.is_none() && tray_mirror.is_none());
        }

        let sent = remote_scene(&job, which);
        assert_eq!(sent.lighting_preset, LightingPreset::WhiteTray);
        assert_eq!(
            [
                sent.exposure,
                sent.light_yaw,
                sent.light_pitch,
                sent.backdrop,
                sent.surface_glare,
                sent.head_shadow_deg
            ]
            .map(f32::to_bits),
            [1.0, 0.85, 0.95, backdrop, 1.0, 8.0].map(f32::to_bits)
        );
        assert_eq!(sent.yaw.to_bits(), DEFAULT_POSE.yaw.to_bits());
        assert_eq!(sent.pitch.to_bits(), which.pitch().to_bits());
        assert_eq!(
            sent.distance.to_bits(),
            solid::preview_distance(&planes).to_bits()
        );
        assert_eq!(sent.camera_roll.to_bits(), 0);
        assert_eq!(sent.camera_pan, [0.0, 0.0]);
        assert_eq!(sent.stone_pose, [0.0; 3]);
        assert_eq!(
            sent.environment,
            pleochroma_net::scene::SceneEnvironment::Studio
        );
    }
}

/// The preview pose and light are a standard of their own: the pose is the shared default
/// pose, not the live view's, the light is fixed, and the distance fits the stone.
#[test]
fn the_preview_pose_and_light_are_a_standard_of_their_own() {
    use crate::settings::model::{
        DEFAULT_CAMERA_YAW, DEFAULT_LIGHT_PITCH_DEG, DEFAULT_LIGHT_YAW_DEG,
    };

    let cube = |half: f32| -> Vec<GpuFacetPlane> {
        [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .map(|n| GpuFacetPlane::try_new(n, -half).expect("a valid cube face"))
        .collect()
    };

    assert_eq!(PREVIEW_YAW.to_bits(), DEFAULT_POSE.yaw.to_bits());
    for (preview, value, live, at_least) in [
        (PREVIEW_YAW, 0.60_f32, DEFAULT_CAMERA_YAW, 0.2_f32),
        (
            PREVIEW_LIGHT_YAW,
            0.85,
            DEFAULT_LIGHT_YAW_DEG.to_radians(),
            0.01,
        ),
        (
            PREVIEW_LIGHT_PITCH,
            0.95,
            DEFAULT_LIGHT_PITCH_DEG.to_radians(),
            0.01,
        ),
    ] {
        assert!((preview - value).abs() < 1e-6, "{preview} against {value}");
        assert!((preview - live).abs() > at_least, "{preview} against {live}");
    }

    let small = solid::preview_distance(&cube(0.5));
    let large = solid::preview_distance(&cube(1.0));
    let open = solid::preview_distance(&cube(0.5)[..3]);
    assert!((small - 2.735).abs() < 0.001, "{small}");
    assert!(
        2.0f32.mul_add(-small, large).abs() < 1e-5,
        "{large} against {small}"
    );
    assert_eq!(open.to_bits(), PREVIEW_DISTANCE.to_bits());
    assert!((open - 2.4).abs() < 1e-6, "{open}");
}

/// All three kinds of preview have the bytes the shared PNG writer gives for their pixels.
#[test]
fn every_kind_of_preview_png_is_written_by_the_shared_encoder() {
    use pleochroma::{
        color::ColorSpace,
        geometry::cuts::StandardGemCuts,
        render_setup::encode_png_with_icc,
        renderer::engine::{EngineSpec, RenderEngine},
    };

    let again = |png: &[u8]| {
        let image = image::load_from_memory(png).expect("a PNG").to_rgba8();
        encode_png_with_icc(
            image.as_raw(),
            image.width(),
            image.height(),
            ColorSpace::Srgb,
        )
        .expect("encodes")
    };
    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let job = PreviewJob {
        engine: EngineSpec {
            engine: RenderEngine::RayTraced,
            ..EngineSpec::default()
        },
        ..plain_job(&planes, &material, &effects)
    };
    let (ray, _) = render_view(&job, PreviewView::Top, &AtomicBool::new(false))
        .expect("the engine draws the stone");
    let solid_png = solid::StandIn::new(&planes, &[], 8)
        .and_then(|mut stand_in| stand_in.png(PreviewView::Top))
        .expect("drawn");
    for png in [&ray, &solid_png] {
        assert!(again(png) == *png, "a writer of its own");
        let image = image::load_from_memory(png).expect("a PNG");
        assert_eq!((image.width(), image.height()), (8, 8));
    }

    let accum: Vec<Vec3> = (0..16)
        .map(|i| Vec3::new(0.3, 0.2, 0.1) * (i as f32 + 1.0) * 4.0)
        .collect();
    let finished = finish_view(4, &accum, 4).expect("encodes");
    let written = encode_png_with_icc(&tonemap_to_rgba(&accum, 0.25), 4, 4, ColorSpace::Srgb)
        .expect("encodes");
    assert!(finished == written, "the sums are encoded the same way");
}

/// The one-picture call is the processor's trace of the same view, finished by the shared
/// step.
#[test]
fn render_view_draws_on_the_processor_what_the_stream_would_hand_back_to_it() {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{
            absorption::AbsorptionBand,
            fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        },
    };

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let job = PreviewJob {
        spp: 2,
        ..plain_job(&planes, &material, &effects)
    };
    let view = ViewScene::new(&job, PreviewView::Top).expect("a fixed pose is a valid camera");
    let mut accum = vec![Vec3::ZERO; 64];
    let lost = view
        .trace_on_cpu_into(&mut accum, &AtomicBool::new(false))
        .expect("the view is traced");
    let finished = finish_view(8, &accum, 2).expect("encodes");
    assert_eq!(
        render_view(&job, PreviewView::Top, &AtomicBool::new(false)),
        Some((finished.clone(), lost))
    );
    assert!(render_view(&job, PreviewView::Top, &AtomicBool::new(true)).is_none());

    let glow = std::sync::Arc::new(Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(420.0, 40.0, 0.3)],
        emission: vec![EmissionBand::new(615.0, 25.0, 1.0)],
        quantum_yield: 0.9,
    }]));
    let glowing = PreviewJob {
        physics_color: Some(&glow),
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        ..job
    };
    let (picture, _) = render_view(&glowing, PreviewView::Top, &AtomicBool::new(false))
        .expect("the view is traced");
    assert!(picture != finished, "the color data is drawn");
}

/// The Ray-Traced picture of `stone` drawn from a studio light written out here, without the
/// shared preview scene.
fn written_ray_picture(
    stone: &PoseScene<'_>,
    (yaw, pitch, distance, roll): (f32, f32, f32, f32),
    (width, height): (u32, u32),
    max_bounces: u32,
    backdrop: f32,
) -> Vec<u8> {
    use pleochroma::{
        optics::{
            fluorescence::Fluorescence,
            raytracer::{EnvironmentSource, build_plane_soa},
        },
        renderer::{
            engine::RayOptions,
            frame_scene::{FrameScene, SampleRange},
            whitted::{WhittedPrep, merged_finishes, whitted_pixels_interleaved_geom},
        },
    };

    let camera = Camera::new(yaw, pitch, distance, DEFAULT_FOV_DEG)
        .expect("a valid pose")
        .with_roll(roll);
    let finishes = pleochroma::geometry::facet_finishes_with_frosted(
        stone.planes,
        stone.girdle_frosted,
        stone.frosted,
    );
    let plain = FrameScene {
        camera: &camera,
        width,
        height,
        planes: stone.planes,
        facet_finishes: &finishes,
        material: stone.material,
        max_bounces,
        environment: EnvironmentSource::Studio {
            preset: LightingPreset::WhiteTray,
            exposure: 1.0,
            light_yaw: 0.85,
            light_pitch: 0.95,
            backdrop,
            surface_glare: 1.0,
            tray_shadow: None,
            head_shadow_deg: 8.0,
            sky_axis: Vec3::Y,
            tray_mirror: None,
        },
    }
    .lit_for_viewer();
    let merged = stone.effects.map(|effects| {
        let words = effects.surfaces();
        merged_finishes(&plain, &effects.surface_scene(&words)).into_owned()
    });
    let scene = FrameScene {
        facet_finishes: merged.as_deref().unwrap_or(&finishes),
        ..plain
    };
    let prep = WhittedPrep::new(&scene, Fluorescence::none(), RayOptions::default())
        .expect("the engine draws the scene");
    let sums = whitted_pixels_interleaved_geom(
        &scene,
        stone.tools,
        &build_plane_soa(stone.planes),
        &prep,
        0,
        1,
        SampleRange::new(0, u32::from(prep.taps)),
    );
    tonemap_to_rgba(&sums, 1.0 / f32::from(prep.taps))
}

/// The Ray-Traced picture of the shared preview scene is, byte for byte, the one of the written
/// studio light, frosting and ground facets included.
#[test]
fn the_ray_traced_picture_is_the_one_of_the_written_studio_light() {
    use pleochroma::{
        geometry::cuts::StandardGemCuts, optics::raytracer::surface::FacetSurface,
        renderer::engine::RayOptions,
    };

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let mut words = vec![0; planes.len()];
    words[0] = FacetSurface::ground(0.45, 1.0).packed();
    let ground = SceneEffects {
        facet_surfaces: words,
        ..SceneEffects::default()
    };
    let plain = PoseScene {
        planes: &planes,
        tools: &[],
        frosted: &[],
        girdle_frosted: false,
        material: &material,
        effects: None,
        physics_color: None,
    };
    let frosted = PoseScene {
        frosted: &[0, 5],
        girdle_frosted: true,
        ..plain
    };
    let grounded = PoseScene {
        effects: Some(&ground),
        ..plain
    };
    let pose = (1.1, tilted_pose(1.1).0, 8.0, 0.6);
    let optics = PreviewOptics::of(Backdrop::White);
    let pictures = [plain, frosted, grounded].map(|stone| {
        let shipped = ray::render_rgba_at_pose_ray(
            &stone,
            pose,
            (24, 16),
            (RayOptions::default(), 12),
            optics,
            (1, &|| false),
        )
        .expect("the engine draws the stone");
        let written = written_ray_picture(&stone, pose, (24, 16), 12, optics.radiance());
        assert!(shipped == written, "the shared scene changes a pixel");
        shipped
    });
    assert!(pictures[0] != pictures[1]);
    assert!(pictures[0] != pictures[2]);
    assert!(pictures[1] != pictures[2]);
}

/// A diamond with silk the wire record holds: the one family of the unwireable material, no
/// structure.
fn silk_diamond() -> GemMaterial {
    GemMaterial::diamond().with_inclusions(
        pleochroma::optics::inclusions::CrystalFrame::new(Vec3::Y, Some(Vec3::X)).resolve(&[
            pleochroma::optics::inclusions::Family {
                kind: pleochroma::optics::inclusions::FamilyKind::Needle,
                dir: pleochroma::optics::inclusions::CrystalDir::AlongC,
                sigma: 0.2,
                p: 2,
                lobe: 0.05,
                rho: 0.0,
            },
        ]),
    )
}

/// The Ray-Traced preview draws the ground facets of the record and leaves out the
/// inclusions of the material.
#[test]
fn a_ray_traced_preview_draws_ground_facets_and_no_inclusions() {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::raytracer::surface::FacetSurface,
        renderer::engine::{EngineSpec, RenderEngine},
    };

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let ground = SceneEffects {
        facet_surfaces: vec![FacetSurface::ground(0.45, 1.0).packed(); planes.len()],
        ..SceneEffects::default()
    };
    let silk = silk_diamond();
    let picture = |material: &GemMaterial, effects: &SceneEffects| {
        let job = PreviewJob {
            engine: EngineSpec {
                engine: RenderEngine::RayTraced,
                ..EngineSpec::default()
            },
            size: 24,
            ..plain_job(&planes, material, effects)
        };
        render_view(&job, PreviewView::Top, &AtomicBool::new(false))
            .expect("the engine draws the stone")
            .0
    };
    let plain = picture(&material, &effects);
    assert!(picture(&material, &ground) != plain, "the ground facets show");
    assert!(picture(&silk, &effects) == plain, "the silk is left out");
}

/// The conversion the exports use carries the preview's finishes to a worker, and the
/// inclusions of the material go to the path tracer only.
#[test]
fn a_worker_gets_the_frosting_and_the_inclusions_of_the_job() {
    use pleochroma::{
        geometry::{cuts::StandardGemCuts, facet_finishes_with_frosted},
        renderer::engine::{EngineSpec, RenderEngine},
    };

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let rows: [(bool, &[u32]); 4] = [
        (false, &[]),
        (true, &[]),
        (false, &[0, 5]),
        (true, &[0, 5]),
    ];
    for (girdle_frosted, frosted) in rows {
        let job = PreviewJob {
            frosted,
            girdle_frosted,
            ..plain_job(&planes, &material, &effects)
        };
        let state = remote_scene(&job, PreviewView::Top);
        assert_eq!(
            facet_finishes_with_frosted(&state.planes, state.girdle_frosted, &state.frosted_planes),
            facet_finishes_with_frosted(&planes, girdle_frosted, frosted),
            "{girdle_frosted} {frosted:?}"
        );
        if frosted.is_empty() {
            assert_eq!(state.girdle_frosted, girdle_frosted);
            assert_eq!(state.frosted_planes, [] as [u32; 0]);
        }
    }

    let silk = silk_diamond();
    for (engine, sent) in [
        (RenderEngine::default(), true),
        (RenderEngine::RayTraced, false),
    ] {
        let job = PreviewJob {
            engine: EngineSpec {
                engine,
                ..EngineSpec::default()
            },
            ..plain_job(&planes, &silk, &effects)
        };
        let state = remote_scene(&job, PreviewView::Top);
        assert_eq!(state.effects.material_inclusions.is_some(), sent);
        assert_eq!(state.engine, job.engine);
    }
}

/// A pose that makes no camera is an error of both pose renders, and an empty picture is an
/// empty buffer, both before any trace.
#[test]
fn a_preview_pose_that_makes_no_camera_is_an_error() {
    use pleochroma::{geometry::cuts::StandardGemCuts, renderer::engine::RayOptions};

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let stone = PoseScene {
        planes: &planes,
        tools: &[],
        frosted: &[],
        girdle_frosted: false,
        material: &material,
        effects: None,
        physics_color: None,
    };
    let optics = PreviewOptics::of(Backdrop::Grey);
    let path = |pose, size| render_rgba_at_pose(&stone, pose, size, 1, 4, optics, &|| false);
    let traced = |pose, size| {
        let ray = (RayOptions::default(), 4);
        render_rgba_at_pose_ray(&stone, pose, size, ray, optics, (1, &|| false))
    };

    let bad = (0.6, 0.45, f32::NAN, 0.0);
    assert!(matches!(
        path(bad, (8, 8)),
        Err(PoseRenderError::Camera(CameraError::Distance(d))) if d.is_nan()
    ));
    assert!(matches!(
        traced(bad, (8, 8)),
        Err(ray::RayPoseError::Camera(CameraError::Distance(d))) if d.is_nan()
    ));
    let valid = (0.6, 0.45, PREVIEW_DISTANCE, 0.0);
    for size in [(0, 8), (8, 0)] {
        assert_eq!(path(valid, size).expect("no picture").0, [] as [u8; 0]);
        assert_eq!(traced(valid, size).expect("no picture"), [] as [u8; 0]);
    }
}
