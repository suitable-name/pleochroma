use super::*;
use pleochroma::{
    geometry::{cuts::StandardGemCuts, tool::ToolPrimitive},
    optics::raytracer::LightingPreset,
    render_setup::Backdrop,
};
use pleochroma_net::messages;
use pleochroma_web_core::scene::{
    CameraSpec, FinishSpec, LightingSpec, MaterialSpec, SceneSpec, planes_to_data,
};

fn spec(hdr_id: Option<u64>) -> GeometrySceneSpec {
    GeometrySceneSpec {
        scene: SceneSpec {
            planes: planes_to_data(&StandardGemCuts::standard_round_brilliant()),
            finishes: FinishSpec::AllPolished,
            material: MaterialSpec::catalogue("Diamond"),
            camera: CameraSpec {
                yaw: 0.25,
                pitch: 0.75,
                distance: 3.25,
            },
            lighting: LightingSpec::new(
                LightingPreset::Daylight,
                1.25,
                0.3,
                0.4,
                Backdrop::Grey,
                12.0,
            )
            .with_surface_glare(0.6),
            max_bounces: 4,
            width: 8,
            height: 6,
            hdr_id,
        },
        tools: vec![ToolPrimitive::ball(glam::Vec3::new(0.0, 0.3, 0.0), 0.1)],
    }
}

fn map(width: usize, height: usize) -> Arc<EnvironmentMap> {
    let texels = (0..width * height)
        .map(|i| {
            let t = i as f32 / (width * height) as f32;
            [t.mul_add(3.0, 0.125), 0.5, (t * 9.0).cos().abs()]
        })
        .collect();
    Arc::new(EnvironmentMap::from_rgb(width, height, texels).unwrap())
}

#[test]
fn wire_scene_preserves_resolved_tools_material_pose_and_lighting() {
    let spec = spec(None);
    let built = spec.build(None).unwrap();
    let wire = scene_state(&spec, &built, None);
    assert_eq!(wire.tools, spec.tools);
    assert_eq!(wire.material, *built.material());
    assert_eq!(wire.planes, built.planes());
    assert_eq!((wire.yaw, wire.pitch, wire.distance), (0.25, 0.75, 3.25));
    // The studio rig travels at its metered exposure, the one the phone renders with.
    assert_eq!(
        (wire.exposure, wire.surface_glare, wire.head_shadow_deg),
        (spec.scene.lighting.metered_exposure(), 0.6, 12.0)
    );
    assert_ne!(wire.exposure.to_bits(), 1.25_f32.to_bits());
    assert_eq!(wire.environment, SceneEnvironment::Studio);
    assert!(wire.engine.is_default());
}

#[test]
fn the_wire_backdrop_is_the_tray_radiance_under_the_scenes_own_rig() {
    let spec = spec(None);
    let built = spec.build(None).unwrap();
    let lighting = &spec.scene.lighting;
    let wire = scene_state(&spec, &built, None);
    // Grey under the spec's preset and pose (exposure 1), not a fixed card level.
    let tray = Backdrop::Grey.resolve(
        LightingPreset::Daylight,
        lighting.light_yaw,
        lighting.light_pitch,
    );
    assert!(tray > 0.0);
    assert_eq!(wire.backdrop.to_bits(), tray.to_bits());
    // As Lit stays the preset's own ground (the value 0.0 means exactly that on the wire).
    let mut as_lit = spec.clone();
    as_lit.scene.lighting.backdrop_index = Backdrop::AsLit.index();
    let wire = scene_state(&as_lit, &as_lit.build(None).unwrap(), None);
    assert_eq!(wire.backdrop.to_bits(), 0.0f32.to_bits());
}

#[test]
fn the_remote_scene_carries_the_exact_image_engine_and_tap_options() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let spec = spec(None);
    let mut built = spec.build(None).unwrap();
    let engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: false,
        },
    };
    built.set_engine(engine).unwrap();
    let wire = scene_state(&spec, &built, None);
    assert_eq!(wire.engine, engine);
    assert_eq!(wire.tools, spec.tools);
    assert_eq!(wire.material, *built.material());
    assert!(!wire.engine.denoises());
}

/// A custom stone with silk along its c axis and a labradorite-like structure.
fn silky_custom() -> pleochroma::optics::materials::GemMaterial {
    use pleochroma::optics::{
        inclusions::{
            CrystalDir, CrystalFrame, Family, FamilyKind,
            bragg::{StructureKind, StructureSpec},
        },
        materials::GemMaterial,
    };
    let families = [Family {
        kind: FamilyKind::Needle,
        dir: CrystalDir::AlongC,
        sigma: 0.2,
        p: 2,
        lobe: 0.05,
        rho: 0.0,
    }];
    GemMaterial::new_custom("My Schiller", 1.56, 0.012, 0.008, [0.0; 3])
        .with_inclusions(CrystalFrame::new(glam::Vec3::Y, None).resolve(&families))
        .with_structure_spec_as(
            StructureKind::Labradorite,
            &StructureSpec::default_for("Labradorite").expect("labradorite has a default"),
        )
}

#[test]
fn the_remote_scene_carries_the_designs_render_physics_and_a_plain_design_carries_none() {
    use pleochroma::optics::inclusions::spec::InclusionSpec;
    use pleochroma_web_core::scene::{EdgeSpec, EffectsSpec};
    let mut spec = spec(None);
    spec.scene.material = MaterialSpec::catalogue("Sapphire");

    let plain = DesignScene::plain(spec.clone())
        .build_with_customs(None, &[])
        .unwrap();
    assert!(scene_state(&spec, &plain, None).effects.is_none());

    let effects = EffectsSpec {
        inclusions: Some(InclusionSpec {
            preset: "Fine Silk".to_owned(),
            density: 0.35,
            turn_deg: None,
            sheen: None,
            color: None,
        }),
        edge: EdgeSpec {
            width: 0.01,
            alpha: 0.3,
            halo_rq_nm: 0.0,
        },
        ..EffectsSpec::default()
    };
    let built = DesignScene::new(spec.clone(), effects.clone())
        .build_with_customs(None, &[])
        .unwrap();
    assert!(
        built.material().inclusions.is_some(),
        "the local preview applies the record too"
    );
    let wire = scene_state(&spec, &built, None);
    assert_eq!(wire.effects.inclusions, effects.inclusions);
    assert_eq!(wire.effects.edge.width.to_bits(), 0.01f32.to_bits());
    assert!(wire.effects.validate(wire.planes.len()).is_ok());
    // What the worker receives has lost the material's own set (it is `serde(skip)`), and
    // traces the silk from the record.
    let mut received = wire;
    received.material.inclusions = None;
    assert!(received.traced_material().inclusions.is_some());
}

#[test]
fn a_custom_materials_own_silk_reaches_the_worker_in_the_wire_scene() {
    let custom = silky_custom();
    let mut spec = spec(None);
    spec.scene.material = MaterialSpec {
        custom_materials: vec![custom],
        ..MaterialSpec::catalogue("My Schiller")
    };
    let built = DesignScene::plain(spec.clone())
        .build_with_customs(None, &[])
        .unwrap();
    let local = built
        .material()
        .inclusions
        .expect("the preview carries the set");
    let wire = scene_state(&spec, &built, None);
    assert!(wire.effects.material_inclusions.is_some());
    let mut received = wire;
    received.material.inclusions = None;
    let traced = received.traced_material();
    let rebuilt = traced.inclusions.expect("the worker rebuilds the set");
    assert_eq!(rebuilt.families().len(), local.families().len());
    for (a, b) in rebuilt.families().iter().zip(local.families()) {
        assert_eq!(
            (a.kind, a.sigma, a.p, a.lobe),
            (b.kind, b.sigma, b.p, b.lobe)
        );
        assert!((a.dir - b.dir).length() < 1e-6);
    }
    assert_eq!(rebuilt.structure(), local.structure());
}

#[test]
fn the_plain_image_engine_sends_no_render_physics() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let mut spec = spec(None);
    spec.scene.material = MaterialSpec {
        custom_materials: vec![silky_custom()],
        ..MaterialSpec::catalogue("My Schiller")
    };
    let mut built = DesignScene::plain(spec.clone())
        .build_with_customs(None, &[])
        .unwrap();
    built
        .set_engine(EngineSpec {
            engine: RenderEngine::RayTraced,
            ray: RayOptions {
                aa_taps: 4,
                fire: false,
            },
        })
        .unwrap();
    assert!(scene_state(&spec, &built, None).effects.is_none());
}

#[test]
fn all_remote_output_modes_stop_at_the_selected_aa_tap_count() {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let ray = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: true,
        },
    };
    assert!(check_sample_target(ray, 0).is_err());
    assert!(check_sample_target(ray, 1).is_ok());
    assert!(check_sample_target(ray, 4).is_ok());
    assert!(check_sample_target(ray, 5).is_err());
    assert!(check_sample_target(EngineSpec::default(), 4096).is_ok());
}

#[test]
fn a_studio_scene_needs_no_asset() {
    let map = map(8, 4);
    assert!(
        HdrAsset::prepare(&spec(None), Some(&map))
            .unwrap()
            .is_none()
    );
}

#[test]
fn an_hdr_scene_names_the_effective_map_by_the_hash_of_its_asset_bytes() {
    let map = map(16, 8);
    let asset = HdrAsset::prepare(&spec(Some(1)), Some(&map))
        .unwrap()
        .expect("an HDR scene has an asset");
    let environment = asset.environment();
    assert_eq!((environment.width, environment.height), (16, 8));
    // The scene's hash is the SHA-256 of exactly the bytes that would be uploaded.
    let bytes = encode_envmap_asset(16, 8, map.texels()).unwrap();
    assert_eq!(environment.content_hash, messages::content_hash(&bytes));
    // And those bytes decode to the same texels bit for bit.
    let (width, height, texels) = messages::envmap_asset::decode_envmap_asset(&bytes).unwrap();
    assert_eq!((width, height), (16, 8));
    let back = EnvironmentMap::from_rgb(16, 8, texels).unwrap();
    assert!(back.bitwise_eq(&map));
    let wire = scene_state(
        &spec(Some(1)),
        &spec(Some(1)).build(Some(Arc::clone(&map))).unwrap(),
        Some(environment),
    );
    assert_eq!(wire.environment, SceneEnvironment::Hdr(environment));
}

#[test]
fn an_hdr_scene_carries_the_map_turn_and_a_studio_scene_the_default() {
    let map = map(8, 4);
    let mut turned = spec(Some(1));
    turned.scene.lighting = turned.scene.lighting.with_hdr_turn(90.0, true);
    let asset = HdrAsset::prepare(&turned, Some(&map)).unwrap().unwrap();
    let wire = scene_state(
        &turned,
        &turned.build(Some(Arc::clone(&map))).unwrap(),
        Some(asset.environment()),
    );
    assert_eq!(
        wire.hdr_orientation.yaw.to_bits(),
        90.0_f32.to_radians().to_bits()
    );
    assert!(wire.hdr_orientation.follows_camera);

    // A studio rig has no map to turn: the default, whatever the lighting spec holds.
    let mut studio = spec(None);
    studio.scene.lighting = studio.scene.lighting.with_hdr_turn(90.0, true);
    let wire = scene_state(&studio, &studio.build(None).unwrap(), None);
    assert_eq!(
        wire.hdr_orientation,
        pleochroma::renderer::env_map::HdrOrientation::default()
    );
}

#[test]
fn an_hdr_scene_without_its_map_is_refused_and_nothing_is_substituted() {
    let error = HdrAsset::prepare(&spec(Some(1)), None).err().unwrap();
    assert!(error.contains("not loaded"), "{error}");
}

#[test]
fn the_hash_follows_the_texels() {
    let a = HdrAsset::prepare(&spec(Some(1)), Some(&map(8, 4)))
        .unwrap()
        .unwrap();
    let b = HdrAsset::prepare(&spec(Some(1)), Some(&map(4, 8)))
        .unwrap()
        .unwrap();
    assert_ne!(a.environment().content_hash, b.environment().content_hash);
}

#[test]
fn transport_loss_is_an_interruption_and_a_protocol_fault_is_not() {
    let lost = NetError::Framing(FramingError::Io(std::io::Error::from(
        std::io::ErrorKind::ConnectionReset,
    )));
    assert!(matches!(net_error(&lost), RunError::Interrupted(_)));
    let truncated = NetError::Framing(FramingError::TruncatedFrame);
    assert!(matches!(net_error(&truncated), RunError::Interrupted(_)));
    let huge = NetError::Framing(FramingError::FrameTooLarge { len: 9, max: 1 });
    assert!(matches!(net_error(&huge), RunError::Failed(_)));
    assert_eq!(String::from(RunError::Failed("x".into())), "x");
}

#[test]
fn no_render_capacity_says_to_try_again_later_and_a_validation_refusal_does_not() {
    let error = |code: u32| ErrorMsg {
        code,
        message: "the worker's text".to_owned(),
        request_id: None,
    };
    let busy = refusal(&error(error_codes::NO_RENDER_CAPACITY));
    assert!(
        matches!(&busy, RunError::Failed(text) if text.contains("Try again later")),
        "{busy:?}"
    );
    let invalid = refusal_message(&error(error_codes::VALIDATION_FAILED));
    assert!(invalid.contains("invalid"), "{invalid}");
    assert!(invalid.contains("the worker's text"), "{invalid}");
    assert!(!invalid.contains("Try again later"), "{invalid}");
    assert_eq!(
        refusal_message(&error(error_codes::LIBRARY_FAILED)),
        "the worker's text"
    );
}

#[test]
fn a_metered_network_refuses_heavy_sessions_unless_allowed() {
    let platform = crate::platform_mock::MockPlatform::default();
    let mut settings = RemoteSettings::default();
    // Unknown metering (the default, and the desktop preview) never refuses.
    assert!(metered_refusal(&platform, &settings, true).is_ok());
    platform.set_network_metered(Some(false));
    assert!(metered_refusal(&platform, &settings, true).is_ok());
    platform.set_network_metered(Some(true));
    let error = metered_refusal(&platform, &settings, true).unwrap_err();
    assert!(error.contains("Allow Metered Networks"), "{error}");
    // A light session (DisplayOnly, studio lighting) is not blocked.
    assert!(metered_refusal(&platform, &settings, false).is_ok());
    settings.allow_metered = true;
    assert!(metered_refusal(&platform, &settings, true).is_ok());
}

/// A Ray-Traced wire scene whose material carries color zones.
fn ray_zoned_scene() -> SceneState {
    use pleochroma::renderer::engine::{EngineSpec, RayOptions, RenderEngine};
    let spec = spec(None);
    let built = spec.build(None).unwrap();
    let mut wire = scene_state(&spec, &built, None);
    wire.engine = EngineSpec {
        engine: RenderEngine::RayTraced,
        ray: RayOptions {
            aa_taps: 4,
            fire: false,
        },
    };
    wire.material.zoning = Some(pleochroma::optics::materials::ametrine_zoning());
    wire
}

/// A Ray-Traced scene with color zones needs an endpoint that advertises
/// zoning, like a Path-Traced one; the Ray-Traced engine renders the zones.
#[test]
fn a_ray_traced_zoned_scene_needs_an_endpoint_with_zoning() {
    let scene = ray_zoned_scene();
    assert!(zoning_refusal(&scene, false).is_some());
    assert!(zoning_refusal(&scene, true).is_none());
    let plain = scene_state(&spec(None), &spec(None).build(None).unwrap(), None);
    assert!(zoning_refusal(&plain, false).is_none());
}

/// A server job refuses color zones for the Ray-Traced engine too.
#[test]
fn a_ray_traced_zoned_scene_is_refused_as_a_server_job() {
    let scene = ray_zoned_scene();
    let refusal = super::super::jobs::job_zoning_refusal(&scene).expect("refused");
    assert!(refusal.contains("color-zoned"), "{refusal}");
}

#[test]
fn the_waiting_report_names_the_computer() {
    assert_eq!(
        waiting_report("Studio PC"),
        "Remote · Waiting for Studio PC..."
    );
    assert_eq!(
        waiting_report("  "),
        "Remote · Waiting for the remote computer..."
    );
    assert_eq!(
        waiting_report(""),
        "Remote · Waiting for the remote computer..."
    );
}

#[test]
fn the_preparing_report_shows_counts_only_when_the_total_is_known() {
    assert_eq!(
        preparing_report("Studio PC", 12, 40),
        "Remote · Preparing Studio PC's graphics card... 12 of 40"
    );
    assert_eq!(
        preparing_report("Studio PC", 0, 0),
        "Remote · Preparing Studio PC's graphics card..."
    );
    assert_eq!(
        preparing_report("", 3, 8),
        "Remote · Preparing the remote computer's graphics card... 3 of 8"
    );
    // A count past the total never reads as more than the total.
    assert_eq!(
        preparing_report("Studio PC", 50, 40),
        "Remote · Preparing Studio PC's graphics card... 40 of 40"
    );
}

/// A connection that answers with fixed bytes and keeps nothing written to it.
struct Scripted(std::io::Cursor<Vec<u8>>);

impl std::io::Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        self.0.read(buf)
    }
}

impl std::io::Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::remote::ReplyStream for Scripted {
    fn expect_within(&mut self, _: std::time::Duration) {}
}

/// The wire bytes of `events`, each with its payload, as a computer sends them.
fn scripted(events: &[(StreamEvent, Option<&[u8]>)]) -> Scripted {
    let mut bytes = Vec::new();
    for (event, payload) in events {
        messages::write_stream_event(&mut bytes, event, *payload).expect("a reply encodes");
    }
    Scripted(std::io::Cursor::new(bytes))
}

fn done(samples: u32) -> StreamEvent {
    StreamEvent::Done(messages::Done {
        request_id: REQUEST_ID,
        cancelled: false,
        stats: messages::Stats {
            samples_done: samples,
            requested_cadence_ms: 0,
            effective_cadence_ms: 0,
            reclaimed_samples: 0,
        },
    })
}

fn welcome() -> Welcome {
    Welcome::new(
        [0xA5; 8],
        [0xA5; 8],
        None,
        true,
        false,
        None,
        messages::PayloadEncoding::Raw,
    )
}

/// What the live receive loop reports for a two-sample render whose one frame says `lost`,
/// from the reply's wire bytes.
pub fn live_updates(lost: messages::LostLight) -> Vec<FrameUpdate> {
    let spec = spec(None);
    let built = spec.build(None).expect("the scene builds");
    let (width, height) = (built.width(), built.height());
    let raw =
        pleochroma_net::radiance::encode(&vec![glam::Vec3::ONE; width as usize * height as usize]);
    let header = messages::FrameHeader::for_payload_sized(REQUEST_ID, 0, 2, (width, height), &raw)
        .with_lost(lost);
    let mut stream = scripted(&[(StreamEvent::Frame(header), Some(&raw)), (done(2), None)]);
    let mut accumulator = pleochroma_net::client::Accumulator::new(width, height);
    accumulator.begin_request_contiguous(REQUEST_ID, 0, 2);
    let updates = std::cell::RefCell::new(Vec::new());
    receive(
        &mut stream,
        &mut welcome(),
        &mut accumulator,
        &built,
        None,
        2,
        false,
        false,
        &ComputePolicy::new(1),
        &|| false,
        &|update| updates.borrow_mut().push(update),
        &Notices {
            report: &|_| {},
            label: "Remote",
            name: "Studio PC",
        },
    )
    .expect("the scripted render ends");
    updates.into_inner()
}

/// What a finished-picture export says after a reply whose picture says `lost`, from the
/// reply's wire bytes.
pub fn export_warning(lost: messages::LostLight) -> Option<String> {
    use crate::remote::final_image::{ReceiveContext, finished_picture, receive, with_warning};
    let (width, height) = (2, 2);
    let png = pleochroma_net::display::encode_rgba8(
        messages::DisplayEncoding::Png,
        width,
        height,
        &[7_u8; 16],
    )
    .expect("encodes");
    let header = messages::FinalImageHeader {
        request_id: REQUEST_ID,
        width,
        height,
        samples_done: 4,
        encoding: messages::DisplayEncoding::Png,
        payload_len: u32::try_from(png.len()).expect("a test PNG fits u32"),
        lost,
    };
    let mut stream = scripted(&[
        (StreamEvent::FinalImage(header), Some(&png)),
        (done(4), None),
    ]);
    let mut accumulator = pleochroma_net::client::Accumulator::new(width, height);
    accumulator.begin_request(REQUEST_ID);
    let policy = ComputePolicy::new(1);
    receive(
        &mut stream,
        &mut welcome(),
        &mut accumulator,
        &ReceiveContext {
            asset: None,
            samples: 4,
            policy: &policy,
            cancelled: &|| false,
            progress: &|_| {},
        },
    )
    .expect("the scripted export ends");
    let color = pleochroma::color::ColorSpace::Srgb;
    let finished = finished_picture(&accumulator, (width, height), 4, color, &policy, &|| false)
        .expect("the picture encodes");
    with_warning(finished).1
}

fn capacity() -> RenderCapability {
    RenderCapability {
        backend: Backend::Coordinator {
            workers: 1,
            threads: 4,
            gpus: 1,
        },
        max_pixels: 1 << 20,
        min_cadence_ms: 100,
        hdr: false,
    }
}

/// A `CAPABILITY_CHANGED` with `render: Some(..)` during a request is build-checked like
/// the desktop connection does: a peer whose build differs is refused and the kept welcome
/// stays unchanged, withdrawn capacity ends the request, and other events are no change.
#[test]
fn a_capacity_change_during_a_request_is_build_checked_and_withdrawal_ends_it() {
    let mut welcome = Welcome::new(
        [0xA5; 8],
        [0xA5; 8],
        None,
        true,
        false,
        None,
        pleochroma_net::messages::PayloadEncoding::Raw,
    );
    let gained = StreamEvent::CapabilityChanged {
        render: Some(capacity()),
    };
    let refused = take_capability_change(&mut welcome, &gained);
    assert!(matches!(refused, Err(RunError::Failed(_))), "{refused:?}");
    assert_eq!(welcome.render, None);

    let withdrawn = StreamEvent::CapabilityChanged { render: None };
    assert_eq!(
        take_capability_change(&mut welcome, &withdrawn),
        Err(RunError::Failed(
            "Remote render capacity was withdrawn.".into()
        ))
    );
    assert_eq!(
        take_capability_change(&mut welcome, &StreamEvent::Pong { nonce: 1 }),
        Ok(())
    );
}
