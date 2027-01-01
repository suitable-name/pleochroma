use super::*;
use crate::{
    bridge::{
        preview_wait::{ProgressWatch, RemoteShortfall},
        remote::remote_render::RemoteUpdate,
    },
    settings::WorkerSettings,
};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};

mod scene;

/// A path-traced job of a plain stone: 8 pixels, 1 sample, 4 bounces, on the backdrop set now.
pub(super) fn plain_job<'a>(
    planes: &'a [GpuFacetPlane],
    material: &'a GemMaterial,
    effects: &'a SceneEffects,
) -> PreviewJob<'a> {
    PreviewJob {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        planes,
        tools: &[],
        frosted: &[],
        girdle_frosted: false,
        effects,
        material,
        physics_color: None,
        size: 8,
        spp: 1,
        max_bounces: 4,
        optics: PreviewOptics::current(),
        distance: solid::preview_distance(planes),
    }
}

/// The wire form of the scene a worker is to draw for `job`'s `view`.
pub(super) fn remote_scene(job: &PreviewJob<'_>, view: PreviewView) -> pleochroma_net::SceneState {
    export_thread::scene_state_for_job(&remote_snapshot(job, view), job.size, job.size)
}

#[test]
fn classify_maps_terminal_and_progress_updates() {
    assert!(matches!(
        classify(RemoteUpdate::Done {
            request_id: 1,
            cancelled: false
        }),
        Step::Terminal(Ok(()))
    ));
    assert!(matches!(
        classify(RemoteUpdate::Done {
            request_id: 1,
            cancelled: true
        }),
        Step::Terminal(Err(RemoteShortfall::Cancelled))
    ));
    assert!(matches!(
        classify(RemoteUpdate::Failed {
            request_id: 1,
            cause: crate::bridge::remote::remote_render::FailureCause::Down(
                crate::bridge::remote::remote_render::Down::Request
            ),
            message: "x".to_owned()
        }),
        Step::Terminal(Err(RemoteShortfall::Failed(_)))
    ));
    assert!(matches!(
        classify(RemoteUpdate::Progress {
            request_id: 1,
            samples_done: 7,
            rows_done: 3
        }),
        Step::Progress {
            samples: 7,
            rows: 3
        }
    ));
    assert!(matches!(
        classify(RemoteUpdate::Frame {
            request_id: 1,
            samples_done: 7
        }),
        Step::Progress {
            samples: 7,
            rows: 0
        }
    ));
    assert!(matches!(
        classify(RemoteUpdate::Preview { request_id: 1 }),
        Step::Ignore
    ));
}

#[test]
fn preparing_restarts_the_stall_clock_and_is_credited_back_to_the_wall_clock() {
    let start = Instant::now();
    let stall = Duration::from_secs(60);
    let wall = Duration::from_secs(300);
    assert!(matches!(
        classify(RemoteUpdate::Preparing {
            request_id: 1,
            done: 3,
            total: 40
        }),
        Step::Preparing
    ));
    let mut watch = ProgressWatch::new(start);
    watch.preparing(start + Duration::from_secs(50));
    assert!(
        watch
            .verdict(start + Duration::from_secs(100), stall, wall)
            .is_none()
    );
    assert!(matches!(
        // 351 s since the request, 50 s of it preparing: 301 s of real time.
        watch.verdict(start + Duration::from_secs(351), stall, wall),
        Some(RemoteShortfall::WallClock { .. })
    ));
}

#[test]
fn preview_view_pitch_matches_the_documented_front_and_top_convention() {
    assert_eq!(PreviewView::Front.pitch(), 0.0);
    assert!((PreviewView::Top.pitch() - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
}

/// `Camera::new`'s own origin formula (`d*sin(pitch)` for the Y component) must
/// place `PreviewView::Top`'s camera directly overhead -- pins the actual
/// consequence of the pitch convention above, not just the raw angle.
#[test]
fn top_pitch_places_the_camera_directly_overhead() {
    let camera = Camera::new(
        0.0,
        PreviewView::Top.pitch(),
        PREVIEW_DISTANCE,
        DEFAULT_FOV_DEG,
    )
    .expect("a fixed pose is a valid camera");
    assert!((camera.origin.x).abs() < 1e-3);
    assert!((camera.origin.y - PREVIEW_DISTANCE).abs() < 1e-3);
    assert!((camera.origin.z).abs() < 1e-3);
}

/// `Front`'s pitch must place the camera ON the horizontal plane (zero Y), for any
/// yaw -- an edge-on/profile view by construction, not merely "not the top pole".
#[test]
fn front_pitch_places_the_camera_on_the_horizontal_plane() {
    for yaw in [0.0, 0.6, 3.0] {
        let camera = Camera::new(
            yaw,
            PreviewView::Front.pitch(),
            PREVIEW_DISTANCE,
            DEFAULT_FOV_DEG,
        )
        .expect("a fixed pose is a valid camera");
        assert!((camera.origin.y).abs() < 1e-3, "yaw={yaw}");
    }
}

#[test]
fn ri_candidates_covers_every_unzoned_built_in_material_with_a_finite_ri() {
    let candidates = ri_candidates();
    let unzoned: Vec<String> = GemMaterial::all_materials()
        .into_iter()
        .filter(is_unzoned)
        .map(|material| material.name)
        .collect();
    assert_eq!(
        candidates
            .iter()
            .map(|c| c.name.clone())
            .collect::<Vec<_>>(),
        unzoned
    );
    assert!(
        !candidates.iter().any(|c| c.name == "Ametrine"),
        "a zoned built-in is never the write-once guess for a nameless design"
    );
    for c in &candidates {
        assert!(
            c.refractive_index.is_finite() && c.refractive_index > 1.0,
            "material {:?} produced an implausible RI {}",
            c.name,
            c.refractive_index
        );
    }
}

/// `ri_candidates` must agree with this crate's own documented convention
/// (`material.dispersion.evaluate(589.3)`, the sodium D line every other RI-reading
/// call site in `pleochroma::optics::materials` uses) for a material whose RI is
/// well known -- Diamond's is ~2.417.
#[test]
fn ri_candidates_evaluates_at_the_sodium_d_line() {
    let candidates = ri_candidates();
    let diamond = candidates
        .iter()
        .find(|c| c.name == "Diamond")
        .expect("Diamond is a built-in material");
    assert!(
        (diamond.refractive_index - 2.417).abs() < 0.01,
        "got {}",
        diamond.refractive_index
    );
}

/// A remote preview at 8192 x 8192 (768 MiB of radiance, more than one wire
/// message holds) is a `RemoteShortfall::Failed` naming the size, before any connection is
/// tried, so `Accumulator::new` never sees that size.
#[test]
fn an_oversized_remote_preview_fails_without_a_panic() {
    use pleochroma::geometry::cuts::StandardGemCuts;

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let job = PreviewJob {
        size: 8192,
        ..plain_job(&planes, &material, &effects)
    };
    let result = render_view_remote_checked(
        &job,
        PreviewView::Top,
        &WorkerSettings::default(),
        &AtomicBool::new(false),
    );
    let Err(RemoteShortfall::Failed(message)) = result else {
        panic!("expected a failed preview, got {result:?}");
    };
    assert!(message.contains("8192x8192"), "{message}");
}

#[test]
fn render_view_produces_a_decodable_png_at_the_requested_size() {
    use pleochroma::geometry::cuts::StandardGemCuts;

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let job = plain_job(&planes, &material, &effects);
    let (png, _) =
        render_view(&job, PreviewView::Top, &AtomicBool::new(false)).expect("render must succeed");

    // A cancelled CPU preview has no picture, in both engines.
    let raised = AtomicBool::new(true);
    assert!(render_view(&job, PreviewView::Top, &raised).is_none());
    let ray_job = PreviewJob {
        engine: pleochroma::renderer::engine::EngineSpec {
            engine: pleochroma::renderer::engine::RenderEngine::RayTraced,
            ..pleochroma::renderer::engine::EngineSpec::default()
        },
        ..job
    };
    assert!(render_view(&ray_job, PreviewView::Top, &AtomicBool::new(false)).is_some());
    assert!(render_view(&ray_job, PreviewView::Top, &raised).is_none());

    let decoded = image::load_from_memory(&png).expect("must be a valid PNG");
    assert_eq!(decoded.width(), 8);
    assert_eq!(decoded.height(), 8);
}

/// A plain job of `size` pixels and 2 samples with one bounce: a sample that hits the stone
/// solves exactly one crystal boundary.
#[cfg(feature = "gpu")]
fn one_bounce_job<'a>(
    planes: &'a [GpuFacetPlane],
    material: &'a GemMaterial,
    effects: &'a SceneEffects,
    size: u32,
) -> PreviewJob<'a> {
    PreviewJob {
        size,
        spp: 2,
        max_bounces: 1,
        ..plain_job(planes, material, effects)
    }
}

/// The report beside a picture is that of the engine that traced it: the card's for a streamed
/// picture, the processor's for one it draws itself. Fails when a card picture comes with a
/// clean report, or a processor picture carries anything but the processor's losses.
#[cfg(feature = "gpu")]
#[test]
fn a_streamed_preview_reports_the_losses_of_the_engine_that_traced_it() {
    use crate::bridge::gpu_test_support::adapter_or_skip;
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::raytracer::{FieldSolveFailures, InjectedFieldSolveFailure, PixelSolveFailures},
        renderer::gpu_backend::{GpuBackend, StreamConfig, StreamItem, StreamOutcome},
    };

    const SIZE: u32 = 16;
    const CENTRE: u32 = 8 * SIZE + 8;
    let gpu = std::sync::Arc::new(GpuBackend::acquire());
    if !adapter_or_skip(&gpu) {
        return;
    }
    assert!(gpu.count_channel_three_as_failed());
    let stream = gpu
        .open_stream(StreamConfig::default())
        .expect("a stream opens");
    let planes = StandardGemCuts::standard_round_brilliant();
    let effects = pleochroma_net::scene::effects::SceneEffects::default();
    let zircon = GemMaterial::by_name("Zircon").expect("a built-in material");
    let diamond = GemMaterial::by_name("Diamond").expect("a built-in material");
    let streamed = |id: u64, material: &GemMaterial| {
        let job = one_bounce_job(&planes, material, &effects, SIZE);
        let view = prepare_view(&job, PreviewView::Top).expect("a valid camera");
        let picture = view.picture.expect("the card takes the view");
        stream
            .submit(StreamItem::new(id, picture, 0, 2))
            .expect("the stream admits the picture");
        let outcome = stream
            .outcomes()
            .recv_timeout(Duration::from_secs(120))
            .expect("an outcome arrives");
        let StreamOutcome::Done { lost, .. } = outcome else {
            panic!("the picture was not traced: {outcome:?}");
        };
        lost
    };
    // Both samples of the centre pixel lose `channel`.
    let twice = |channel| {
        let mut failures = FieldSolveFailures::NONE;
        failures.record(channel);
        failures.record(channel);
        PixelSolveFailures {
            samples: 2,
            channels: failures,
        }
    };

    assert_eq!(streamed(0, &zircon).pixel(CENTRE), Some(&twice(3)));
    assert!(streamed(1, &diamond).is_clean(), "control: no crystal solve");

    // The processor fails another channel.
    let _injected = InjectedFieldSolveFailure::channel(1);
    let job = one_bounce_job(&planes, &zircon, &effects, SIZE);
    let view = ViewScene::new(&job, PreviewView::Top).expect("a valid camera");
    let (_, traced) = view
        .trace_on_cpu(&AtomicBool::new(false))
        .expect("the view is traced");
    let (_, drawn) =
        render_view(&job, PreviewView::Top, &AtomicBool::new(false)).expect("a picture");
    assert_eq!(traced.pixel(CENTRE), Some(&twice(1)));
    assert_eq!(traced, drawn);
    drop(stream);
}

/// The pitch 40 degrees away from table up, and the direction to the eye of the orbit camera
/// at `yaw` and that pitch, `(cos p sin y, sin p, cos p cos y)`.
fn tilted_pose(yaw: f32) -> (f32, Vec3) {
    let pitch = std::f32::consts::FRAC_PI_2 - 40.0_f32.to_radians();
    let eye = Vec3::new(
        pitch.cos() * yaw.sin(),
        pitch.sin(),
        pitch.cos() * yaw.cos(),
    );
    (pitch, eye)
}

/// The GPU request of a library preview is lit about the view's camera. Under the
/// Grading tray and in the Contrast view the axis is the direction to the eye; under the Light
/// Tent and the previews' own White Tray it is `+Y`. Fails when the request keeps the lighting
/// fixed to the stone.
#[test]
fn a_tilted_frame_is_lit_about_its_camera() {
    use pleochroma::geometry::cuts::StandardGemCuts;

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = pleochroma_net::scene::effects::SceneEffects::default();
    let job = plain_job(&planes, &material, &effects);
    let mut view = ViewScene::new(&job, PreviewView::Top).expect("a fixed pose is a valid camera");
    let (pitch, eye) = tilted_pose(PREVIEW_YAW);
    view.camera = Camera::new(PREVIEW_YAW, pitch, view.scene.distance, DEFAULT_FOV_DEG)
        .expect("a valid pose");
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        view.scene.lighting_preset = preset;
        let axis = view.lighting().sky_axis();
        assert!(
            (axis - eye).length() < 1e-6,
            "{preset:?}: {axis} against {eye}"
        );
        assert_eq!(view.scene.environment_at(0.0).sky_axis(), Vec3::Y, "control");
    }
    for preset in [LightingPreset::LightTent, PREVIEW_LIGHTING_PRESET] {
        view.scene.lighting_preset = preset;
        let axis = view.lighting().sky_axis();
        assert_eq!(axis, Vec3::Y, "{preset:?}");
    }
}

/// The Ray-Traced frame is lit about its camera under every preset it is asked for. Fails when
/// `frame_scene` keeps a viewer lighting fixed to the stone, or turns a lighting of the room.
#[test]
fn a_tilted_pose_preview_is_lit_about_its_camera() {
    use pleochroma::geometry::cuts::StandardGemCuts;

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = SceneEffects::default();
    let (pitch, eye) = tilted_pose(1.1);
    let job = plain_job(&planes, &material, &effects);
    let mut scene = studio_scene(
        &pose_scene_of(&job),
        (1.1, pitch, PREVIEW_DISTANCE, 0.6),
        4,
        PreviewOptics::of(Backdrop::Grey),
    );
    for (preset, turns) in [
        (LightingPreset::IsoHemisphere, true),
        (LightingPreset::Aset, true),
        (LightingPreset::LightTent, false),
        (PREVIEW_LIGHTING_PRESET, false),
    ] {
        scene.lighting_preset = preset;
        let camera = scene_camera(&scene).expect("a valid pose");
        let frame = ray::frame_scene(&scene, &camera, (8, 8), &[]);
        assert_eq!(frame.environment.lighting_preset(), Some(preset));
        let axis = frame.environment.sky_axis();
        if turns {
            assert!(
                (axis - eye).length() < 1e-6,
                "{preset:?}: {axis} against {eye}"
            );
        } else {
            assert_eq!(axis, Vec3::Y, "{preset:?}");
        }
    }
}

/// A catalogue preview draws the physics color data of its material, on
/// this computer and in the scene a worker traces, as the viewport does. Fails when a preview
/// traces or sends the stone without it.
#[test]
fn a_preview_draws_the_physics_color_data_of_its_job() {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{
            absorption::AbsorptionBand,
            fluorescence::{EmissionBand, Fluorescence, FluorescentEmitter},
        },
    };

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = pleochroma_net::scene::effects::SceneEffects::default();
    let glow = std::sync::Arc::new(Fluorescence::new(vec![FluorescentEmitter {
        excitation: vec![AbsorptionBand::new(420.0, 40.0, 0.3)],
        emission: vec![EmissionBand::new(615.0, 25.0, 1.0)],
        quantum_yield: 0.9,
    }]));
    let plain = PreviewJob {
        size: 24,
        spp: 8,
        max_bounces: 8,
        ..plain_job(&planes, &material, &effects)
    };
    let glowing = PreviewJob {
        engine: pleochroma::renderer::engine::EngineSpec::default(),
        physics_color: Some(&glow),
        ..plain
    };
    let picture = |job: &PreviewJob<'_>| {
        render_view(job, PreviewView::Top, &AtomicBool::new(false))
            .expect("renders")
            .0
    };
    assert!(
        picture(&plain) == picture(&plain),
        "control: the picture repeats"
    );
    assert!(
        picture(&plain) != picture(&glowing),
        "the color data is drawn"
    );
    // The Ray-Traced thumbnail gets the job's effects and color data (and so refuses it).
    assert!(pose_scene_of(&plain).effects.is_some());
    assert!(pose_scene_of(&glowing).physics_color.is_some());
    assert!(pose_scene_of(&plain).physics_color.is_none());
    assert_eq!(remote_scene(&glowing, PreviewView::Top).fluorescence, *glow);
    assert!(
        remote_scene(&plain, PreviewView::Top)
            .fluorescence
            .is_empty()
    );
}

/// The live render's default rig is the light tent; the catalogue previews use the white
/// surround.
#[test]
fn the_live_default_lighting_is_still_the_light_tent() {
    use crate::settings::model::{AppSettings, DEFAULT_LIGHTING_RIG};

    assert_eq!(
        LightingPreset::from_label(DEFAULT_LIGHTING_RIG),
        LightingPreset::LightTent
    );
    assert_eq!(
        LightingPreset::from_label(&AppSettings::default().lighting_rig),
        LightingPreset::LightTent
    );
    assert_eq!(LightingPreset::default(), LightingPreset::LightTent);
    assert_ne!(PREVIEW_LIGHTING_PRESET, LightingPreset::LightTent);
}

/// Both views of one job, the local scene and the remote scene all carry
/// the backdrop radiance the JOB resolved, not the process-wide setting read again per view; and
/// two jobs resolved on different backdrops draw on different trays.
#[test]
fn both_views_of_a_job_use_the_backdrop_the_job_resolved() {
    use pleochroma::geometry::cuts::StandardGemCuts;

    let planes = StandardGemCuts::standard_round_brilliant();
    let material = GemMaterial::diamond();
    let effects = pleochroma_net::scene::effects::SceneEffects::default();
    let job_on = |backdrop: Backdrop| PreviewJob {
        optics: PreviewOptics::of(backdrop),
        ..plain_job(&planes, &material, &effects)
    };
    let (white, black) = (job_on(Backdrop::White), job_on(Backdrop::Black));
    assert!(
        (white.optics.radiance() - black.optics.radiance()).abs() > f32::EPSILON,
        "the two trays differ, so the test can tell them apart"
    );
    for job in [&white, &black] {
        for view in [PreviewView::Front, PreviewView::Top] {
            let local = ViewScene::new(job, view).expect("a fixed pose is a valid camera");
            assert!((local.scene.backdrop - job.optics.radiance()).abs() < f32::EPSILON);
            let remote = remote_scene(job, view);
            assert!((remote.backdrop - job.optics.radiance()).abs() < f32::EPSILON);
        }
    }
}

/// The cache key is derived from the same optics the pictures were drawn
/// with: a job on one backdrop is stored under that backdrop's name, whatever the global
/// Preview Backdrop is when the key is built.
#[test]
fn the_cache_key_of_a_job_names_the_backdrop_it_was_drawn_on() {
    let kind = CacheKind::Preview {
        size: 8,
        spp: 1,
        max_bounces: 4,
    };
    let material = || FingerprintMaterial::picked(Some("Diamond"));
    let white = cache_fingerprint_with(PreviewOptics::of(Backdrop::White), kind, material());
    let black = cache_fingerprint_with(PreviewOptics::of(Backdrop::Black), kind, material());
    assert!(white.contains("backdrop=white;"), "{white}");
    assert!(black.contains("backdrop=black;"), "{black}");
    assert_ne!(white, black);
    assert_eq!(
        cache_fingerprint(kind, material()),
        cache_fingerprint_with(PreviewOptics::current(), kind, material()),
        "the global entry point is the current optics"
    );
}
