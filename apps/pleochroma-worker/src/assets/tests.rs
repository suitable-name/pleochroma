//! Unit tests for `crate::assets`: the HDR request policy, the decoded-map registry, and the
//! resolve order (decoded, then disk cache, then the client). The end-to-end
//! `NEED_ASSET` -> `ASSET` exchange through the real request loop lives in
//! `crate::serve`'s `tests::hdr_assets`.

use super::*;
use crate::{
    cli::ComputeMode,
    coordinator::{Coordinator, OwnLaneSetup, ViewerSession},
    test_support::{TempDir, scene_in, unique_hdr},
};
use pleochroma::renderer::{
    env_map::{EnvironmentMap, HdrLimits, environment_from_hdr_bytes},
    gpu_backend::GpuBackend,
};
use pleochroma_net::{
    SceneState,
    messages::{
        Backend, PayloadEncoding, RenderCapability, StreamEvent, content_hash, error_codes,
    },
    scene::{HdrEnvironment, SceneEnvironment},
};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

static UNIQUE: AtomicU64 = AtomicU64::new(0);

/// The `HdrEnvironment` naming `bytes` (a `width x height` map).
pub(super) fn environment_of(bytes: &[u8], width: u32, height: u32) -> HdrEnvironment {
    HdrEnvironment {
        content_hash: content_hash(bytes),
        width,
        height,
    }
}

/// A `Read + Write` double: scripted input (then `WouldBlock` while a read timeout is
/// set, EOF otherwise) and captured output.
#[derive(Default)]
pub(super) struct Scripted {
    input: std::io::Cursor<Vec<u8>>,
    pub(super) out: Vec<u8>,
    timeout: bool,
    /// The last value `set_read_timeout` received.
    read_timeout: Option<std::time::Duration>,
    /// Every value `set_write_timeout` received, in order.
    write_timeouts: Vec<Option<std::time::Duration>>,
}

impl std::io::Read for Scripted {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = self.input.read(buf)?;
        if n == 0 && self.timeout {
            return Err(std::io::ErrorKind::WouldBlock.into());
        }
        Ok(n)
    }
}

impl std::io::Write for Scripted {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.out.write(buf)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl crate::stream_emit::TimeoutRead for Scripted {
    fn set_read_timeout(&mut self, duration: Option<std::time::Duration>) -> std::io::Result<()> {
        self.timeout = duration.is_some();
        self.read_timeout = duration;
        Ok(())
    }
}

impl crate::stream_emit::TimeoutWrite for Scripted {
    fn set_write_timeout(&mut self, duration: Option<std::time::Duration>) -> std::io::Result<()> {
        self.write_timeouts.push(duration);
        Ok(())
    }
}

/// A 4 x 4 diamond scene lit by `environment`.
fn scene_for(environment: SceneEnvironment) -> SceneState {
    scene_in(environment, 4, 4)
}

/// A coordinator viewer session: an own lane (`own`), a worker port whose registry
/// holds one idle fake worker advertising `worker_hdr` (`Some`) or none (`None`), and
/// the coordinator's asset cache (`cache`). The far end of the fake worker's
/// connection is returned to keep it open.
fn session(
    own: bool,
    worker_hdr: Option<bool>,
    cache: Option<&Arc<AssetCache>>,
) -> (ViewerSession, Option<std::net::TcpStream>) {
    let own = own.then(|| OwnLaneSetup {
        gpu: Arc::new(GpuBackend::disabled()),
        threads: 1,
        compute_mode: ComputeMode::OnlyCpu,
    });
    let registry = crate::coordinator::Registry::new(crate::coordinator::LivenessConfig::default());
    let far = worker_hdr.map(|hdr| {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let near = std::net::TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let worker_id = registry.allocate_id();
        let info = crate::coordinator::WorkerInfo {
            worker_id,
            capability: RenderCapability {
                backend: Backend::Cpu { threads: 2 },
                max_pixels: 1 << 20,
                min_cadence_ms: 100,
                hdr,
            },
            peer: None,
            label: None,
            fingerprint: None,
            payload_encoding: PayloadEncoding::Raw,
            source_differs: false,
            batch_credits: 0,
        };
        registry.insert(info, Box::new(near), None);
        listener.accept().unwrap().0
    });
    let coordinator = Coordinator::new(Some(registry), own, 0, 1 << 30).with_assets(cache.cloned());
    let session = ViewerSession {
        coordinator: Arc::new(coordinator),
        viewer: Arc::from("test"),
        payload_encoding: PayloadEncoding::Raw,
        link: None,
        advertised: None,
        own_capability: None,
        own_generation: None,
        timeouts: crate::serve::ConnectionTimeouts::default(),
    };
    (session, far)
}

/// The HDR request policy: a plain/joined worker serves HDR exactly with a cache; a
/// coordinator needs its own cache AND a lane that renders HDR (own lane, or a joined
/// worker advertising `hdr`).
#[test]
fn the_policy_serves_hdr_where_a_lane_can_render_it_and_the_map_can_be_held() {
    let dir = TempDir::new("assets-policy");
    let cache = Arc::new(AssetCache::open(dir.path(), 1 << 20).unwrap());
    let hdr = scene_for(SceneEnvironment::Hdr(HdrEnvironment {
        content_hash: [1; 32],
        width: 8,
        height: 4,
    }));
    let studio = scene_for(SceneEnvironment::Studio);

    assert_eq!(hdr_route(&studio, None, None), HdrRoute::NotHdr);
    assert_eq!(hdr_route(&hdr, Some(&cache), None), HdrRoute::Serve);
    for (own, worker_hdr) in [(true, None), (true, Some(false)), (false, Some(true))] {
        let (viewer_session, _far) = session(own, worker_hdr, Some(&cache));
        assert_eq!(
            hdr_route(&hdr, Some(&cache), Some(&viewer_session)),
            HdrRoute::Serve,
            "own={own} worker_hdr={worker_hdr:?}"
        );
        // Studio scenes never need anything.
        assert_eq!(
            hdr_route(&studio, None, Some(&viewer_session)),
            HdrRoute::NotHdr
        );
    }
    let refusals = [
        // A plain worker without a cache.
        (None, None),
        // No own lane and no joined worker at all.
        (Some(session(false, None, Some(&cache))), Some(&cache)),
        // Only a joined worker whose cache is disabled.
        (
            Some(session(false, Some(false), Some(&cache))),
            Some(&cache),
        ),
        // Lanes that could render it, but the coordinator keeps no cache.
        (Some(session(true, Some(true), None)), None),
    ];
    for (viewer_session, assets) in refusals {
        let refused = hdr_route(
            &hdr,
            assets.map(Arc::as_ref),
            viewer_session.as_ref().map(|(s, _)| s),
        );
        let HdrRoute::Refuse(error) = refused else {
            panic!("expected a refusal, got {refused:?}");
        };
        assert_eq!(error.code, error_codes::UNSUPPORTED_REQUEST);
    }
}

/// What a coordinator advertises: `hdr` with a cache and an HDR-capable lane (own, or a
/// joined worker advertising it); never without its own cache.
#[test]
fn a_coordinator_advertises_hdr_when_it_holds_assets_and_a_lane_renders_them() {
    use crate::coordinator::{Capacity, viewer_render_capability};
    let own = |hdr| RenderCapability {
        backend: Backend::Cpu { threads: 4 },
        max_pixels: 100,
        min_cadence_ms: 100,
        hdr,
    };
    let workers = |hdr_workers| Capacity {
        workers: 2,
        threads: 8,
        gpus: 0,
        max_pixels: 100,
        hdr_workers,
    };
    assert!(coordinator_advertises_hdr(
        Some(&own(true)),
        workers(0),
        true
    ));
    assert!(coordinator_advertises_hdr(None, workers(1), true));
    assert!(coordinator_advertises_hdr(
        Some(&own(false)),
        workers(2),
        true
    ));
    assert!(!coordinator_advertises_hdr(
        Some(&own(false)),
        workers(0),
        true
    ));
    assert!(!coordinator_advertises_hdr(None, workers(0), true));
    assert!(!coordinator_advertises_hdr(None, workers(2), false));
    assert!(!coordinator_advertises_hdr(
        Some(&own(true)),
        workers(2),
        false
    ));
    // And the viewer-facing capability follows it.
    let bare = viewer_render_capability(None, Some(workers(1)), true).unwrap();
    assert!(bare.hdr);
    let no_hdr_workers = viewer_render_capability(None, Some(workers(0)), true).unwrap();
    assert!(!no_hdr_workers.hdr);
    let with_own = viewer_render_capability(Some(&own(true)), Some(workers(0)), true).unwrap();
    assert!(with_own.hdr);
    let alone = viewer_render_capability(Some(&own(true)), None, true).unwrap();
    assert!(alone.hdr);
}

/// The registry decodes with the shared builder: the result equals a local decode of
/// the same bytes bit for bit, and a wrong declared size is refused.
#[test]
fn a_registered_map_equals_a_local_decode_bit_for_bit() {
    let bytes = unique_hdr(32, 16);
    let env = environment_of(&bytes, 32, 16);
    let registered = decoded::decode_and_register(&env, &bytes).unwrap();
    let local: EnvironmentMap = environment_from_hdr_bytes(&bytes, HdrLimits::DEFAULT).unwrap();
    assert!(registered.bitwise_eq(&local));
    assert!(Arc::ptr_eq(
        &lookup(&env.content_hash).unwrap(),
        &registered
    ));

    let lying = HdrEnvironment { width: 31, ..env };
    assert!(decoded::decode_and_register(&lying, &bytes).is_err());
    assert!(decoded::decode_and_register(&env, b"not an hdr file").is_err());
}

/// An `IXENVMAP` float asset registers to a map bit-identical to `EnvironmentMap::from_rgb`
/// over the same texels, is told apart from a Radiance file by its magic, and is refused
/// when its declared size lies.
#[test]
fn a_float_asset_registers_the_bit_identical_map() {
    use pleochroma_net::messages::envmap_asset::{encode_envmap_asset, envmap_asset_hash};
    // The call number itself (exact in an f32 up to 2^24 calls), never wrapped: the registry is
    // process-wide, so no two calls may produce the same bytes.
    let tag = (UNIQUE.fetch_add(1, Ordering::Relaxed) + 1) as f32;
    let texels: Vec<[f32; 3]> = (0..24_u32)
        .map(|i| {
            [
                (i as f32).mul_add(0.37, tag),
                0.2 + (i % 5) as f32,
                1.0 / (1.0 + i as f32),
            ]
        })
        .collect();
    let bytes = encode_envmap_asset(6, 4, &texels).unwrap();
    let env = environment_of(&bytes, 6, 4);
    assert_eq!(env.content_hash, envmap_asset_hash(6, 4, &texels).unwrap());

    let registered = decoded::decode_and_register(&env, &bytes).unwrap();
    let local = EnvironmentMap::from_rgb(6, 4, texels).unwrap();
    assert!(registered.bitwise_eq(&local));

    let lying = HdrEnvironment { width: 5, ..env };
    assert!(decoded::decode_and_register(&lying, &bytes).is_err());
    // Truncated bytes are refused by the float codec, not misread as Radiance.
    assert!(decoded::decode_and_register(&env, &bytes[..bytes.len() - 4]).is_err());
}

/// An HDR scene whose map nobody resolved panics in the tracer instead of rendering
/// with the studio rig.
#[test]
fn tracing_an_unresolved_hdr_scene_never_falls_back_to_the_studio_rig() {
    let unresolved = scene_for(SceneEnvironment::Hdr(HdrEnvironment {
        content_hash: [0xEE; 32],
        width: 8,
        height: 4,
    }));
    let result = std::panic::catch_unwind(|| resolved_hdr_map(&unresolved));
    assert!(result.is_err());
    assert!(resolved_hdr_map(&scene_for(SceneEnvironment::Studio)).is_none());
}

/// A map already in the on-disk cache (but not decoded in this process) is resolved
/// without asking the client: nothing but at most heartbeats is written.
#[test]
fn a_map_in_the_disk_cache_is_resolved_without_need_asset() {
    let dir = TempDir::new("assets-disk");
    let cache = AssetCache::open(dir.path(), 1 << 24).unwrap();
    let bytes = unique_hdr(16, 8);
    let env = environment_of(&bytes, 16, 8);
    cache.put(&env.content_hash, &bytes).unwrap();

    let mut stream = Scripted::default();
    let fetched = ensure_environment(
        &mut stream,
        &cache,
        Pending {
            request_id: 5,
            cadence_ms: 100,
            hdr: &env,
        },
        &crate::serve::ConnectionTimeouts::default(),
    )
    .unwrap();
    let Fetched::Ready(map) = fetched else {
        panic!("expected the cached map to resolve");
    };
    assert_eq!((map.width(), map.height()), (16, 8));
    let mut written = std::io::Cursor::new(stream.out);
    while usize::try_from(written.position()).expect("the output is held in memory")
        < written.get_ref().len()
    {
        let (event, _) = pleochroma_net::messages::read_stream_event(&mut written).unwrap();
        assert!(
            matches!(event, StreamEvent::Progress(_)),
            "unexpected {event:?}"
        );
    }
}

/// Resolving a map bounds its own writes and then puts the connection's standing write timeout
/// back, never "blocking": `ensure_environment` and `ensure_held` alike.
#[test]
fn resolving_a_map_restores_the_standing_write_timeout() {
    let dir = TempDir::new("assets-standing");
    let cache = Arc::new(AssetCache::open(dir.path(), 1 << 24).unwrap());
    let bytes = unique_hdr(16, 8);
    let env = environment_of(&bytes, 16, 8);
    cache.put(&env.content_hash, &bytes).unwrap();
    let pending = || Pending {
        request_id: 5,
        cadence_ms: 100,
        hdr: &env,
    };
    let timeouts = crate::serve::ConnectionTimeouts::default();
    let standing = Some(timeouts.standing_write);

    let mut stream = Scripted::default();
    ensure_environment(&mut stream, &cache, pending(), &timeouts).unwrap();
    assert_eq!(stream.write_timeouts.len(), 2, "its own bound, then back");
    assert_eq!(stream.write_timeouts.last(), Some(&standing));

    let mut stream = Scripted::default();
    ensure_held(&mut stream, &cache, pending(), false, &timeouts).unwrap();
    assert_eq!(stream.write_timeouts.len(), 2, "its own bound, then back");
    assert_eq!(stream.write_timeouts.last(), Some(&standing));
}

/// A held asset owns its bytes as a plain field (no cache handle, no lazy
/// re-read): with the cache dropped and its files gone from the disk, the asset still gives the
/// bytes it was resolved with, and the decoded map of the own lane stays.
#[test]
fn a_held_asset_reads_its_bytes_without_the_cache() {
    let dir = TempDir::new("assets-held-alone");
    let cache = Arc::new(AssetCache::open(dir.path(), 1 << 24).unwrap());
    let bytes = unique_hdr(16, 8);
    let env = environment_of(&bytes, 16, 8);
    cache.put(&env.content_hash, &bytes).unwrap();
    let mut stream = Scripted::default();
    let timeouts = crate::serve::ConnectionTimeouts::default();
    let Fetched::Ready(held) = ensure_held(
        &mut stream,
        &cache,
        Pending {
            request_id: 5,
            cadence_ms: 100,
            hdr: &env,
        },
        true,
        &timeouts,
    )
    .unwrap() else {
        panic!("the cached map is held");
    };

    drop(cache);
    for entry in std::fs::read_dir(dir.path()).unwrap().flatten() {
        if entry.path().is_file() {
            std::fs::remove_file(entry.path()).unwrap();
        }
    }
    assert_eq!(held.bytes().as_slice(), bytes.as_slice());
    assert_eq!(held.content_hash(), env.content_hash);
    let map = held.map().expect("the own lane's decoded map is held");
    assert_eq!((map.width(), map.height()), (16, 8));
}

/// While a request waits for its HDR map, a `PING` gets its `PONG` and a request is refused with
/// `REQUEST_IN_FLIGHT` in its own reply family, naming its id: nothing is ignored.
#[test]
fn a_message_during_the_wait_for_a_map_is_answered_not_ignored() {
    use pleochroma_net::messages::{
        Cancel, ClientMessage, TiltCurvesRequest, TiltCurvesResponse, read_stream_event,
        write_message,
    };

    let dir = TempDir::new("assets-in-flight");
    let cache = AssetCache::open(dir.path(), 1 << 24).unwrap();
    let bytes = unique_hdr(16, 8);
    let env = environment_of(&bytes, 16, 8);
    let mut input = Vec::new();
    write_message(&mut input, &ClientMessage::Ping { nonce: 3 }).unwrap();
    write_message(
        &mut input,
        &ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
            request_id: 9,
            scene: scene_for(SceneEnvironment::Studio),
            model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
        })),
    )
    .unwrap();
    // The cancel of the waiting request ends the wait, so no asset is needed.
    write_message(&mut input, &ClientMessage::Cancel(Cancel { request_id: 5 })).unwrap();
    let mut stream = Scripted {
        input: std::io::Cursor::new(input),
        ..Scripted::default()
    };

    let fetched = ensure_environment(
        &mut stream,
        &cache,
        Pending {
            request_id: 5,
            cadence_ms: 100,
            hdr: &env,
        },
        &crate::serve::ConnectionTimeouts::default(),
    )
    .unwrap();
    assert!(matches!(fetched, Fetched::Superseded(None)));

    let mut written = std::io::Cursor::new(stream.out);
    let (need, _) = read_stream_event(&mut written).unwrap();
    assert!(matches!(need, StreamEvent::NeedAsset { .. }), "{need:?}");
    let (pong, _) = read_stream_event(&mut written).unwrap();
    assert_eq!(pong, StreamEvent::Pong { nonce: 3 });
    match crate::test_support::wire::read_reply::<_, TiltCurvesResponse>(&mut written) {
        TiltCurvesResponse::Error(error) => {
            assert_eq!(error.code, error_codes::REQUEST_IN_FLIGHT);
            assert_eq!(error.request_id, Some(9));
        }
        other => panic!("expected a refusal, got {other:?}"),
    }
}

/// The studio environment a worker builds carries the scene's surface glare, and an
/// HDR map ignores it (reads back as the unscaled `1.0`).
#[test]
fn environment_source_carries_the_scenes_surface_glare() {
    let mut studio = scene_for(SceneEnvironment::Studio);
    studio.surface_glare = 0.0;
    let env = environment_source(&studio, None);
    assert_eq!(env.surface_glare().to_bits(), 0.0f32.to_bits());

    studio.surface_glare = 0.35;
    let env = environment_source(&studio, None);
    assert_eq!(env.surface_glare().to_bits(), 0.35f32.to_bits());

    studio.surface_glare = 1.0;
    let env = environment_source(&studio, None);
    assert_eq!(env.surface_glare().to_bits(), 1.0f32.to_bits());

    let bytes = unique_hdr(16, 8);
    let map = environment_from_hdr_bytes(&bytes, HdrLimits::DEFAULT).unwrap();
    studio.surface_glare = 0.0;
    let hdr = environment_source(&studio, Some(&map));
    assert_eq!(hdr.surface_glare().to_bits(), 1.0f32.to_bits());
}

/// An HDR map is lit at the scene's exposure, so a worker's raw sums and final pictures carry
/// it exactly as the viewer's own render does, like the studio rig.
#[test]
fn environment_source_lights_an_hdr_map_at_the_scenes_exposure() {
    let mut state = scene_for(SceneEnvironment::Studio);
    state.exposure = 2.75;
    assert_eq!(
        environment_source(&state, None).exposure().to_bits(),
        2.75f32.to_bits()
    );
    let bytes = unique_hdr(16, 8);
    let map = environment_from_hdr_bytes(&bytes, HdrLimits::DEFAULT).unwrap();
    let exposed = environment_source(&state, Some(&map));
    assert!(
        exposed
            .hdr_map()
            .is_some_and(|m| std::ptr::eq(m, &raw const map))
    );
    assert_eq!(exposed.exposure().to_bits(), 2.75f32.to_bits());
}

/// An HDR map is turned by the scene's orientation for the scene's own camera yaw; an
/// unturned scene and the studio rig keep the identity rotation.
#[test]
fn environment_source_turns_an_hdr_map_by_the_scenes_orientation() {
    use pleochroma::renderer::env_map::{EnvRotation, HdrOrientation};

    let bytes = unique_hdr(16, 8);
    let map = environment_from_hdr_bytes(&bytes, HdrLimits::DEFAULT).unwrap();
    let mut state = scene_for(SceneEnvironment::Studio);
    state.yaw = 0.4;
    assert!(
        environment_source(&state, Some(&map))
            .hdr_rotation()
            .is_identity()
    );

    state.hdr_orientation = HdrOrientation {
        yaw: 0.5,
        follows_camera: false,
    };
    let fixed = environment_source(&state, Some(&map)).hdr_rotation();
    assert_eq!(fixed, EnvRotation::from_yaw(0.5));

    state.hdr_orientation = HdrOrientation {
        yaw: 0.5,
        follows_camera: true,
    };
    let following = environment_source(&state, Some(&map)).hdr_rotation();
    assert_eq!(following, state.hdr_orientation.rotation_for(state.yaw));
    assert_ne!(following, fixed, "the camera yaw is added");

    assert!(
        environment_source(&state, None)
            .hdr_rotation()
            .is_identity(),
        "the studio rig has no map to turn"
    );
}

/// The studio environment a worker builds carries the scene's head-shadow radius.
#[test]
fn environment_source_carries_the_scenes_head_shadow() {
    let mut studio = scene_for(SceneEnvironment::Studio);
    assert_eq!(studio.head_shadow_deg.to_bits(), 16.0f32.to_bits());
    assert_eq!(
        environment_source(&studio, None)
            .head_shadow_deg()
            .to_bits(),
        16.0f32.to_bits()
    );
    studio.head_shadow_deg = 0.0;
    assert_eq!(
        environment_source(&studio, None)
            .head_shadow_deg()
            .to_bits(),
        0.0f32.to_bits()
    );
    studio.head_shadow_deg = 24.0;
    assert_eq!(
        environment_source(&studio, None)
            .head_shadow_deg()
            .to_bits(),
        24.0f32.to_bits()
    );
}

/// The lighting of a traced frame has its zenith at the viewer under the Grading
/// tray and in the Contrast view, at two tilts and a table-down pose, whatever the roll and the
/// pan, and over the table under a lighting that describes a room and with an HDR map. Fails if
/// `environment_for` hands out the light fixed to the stone or turns it about something else.
#[test]
fn a_tilted_frame_is_lit_about_its_camera() {
    use crate::test_support::{tilted_scene, to_the_eye};
    use glam::Vec3;
    use pleochroma::optics::raytracer::LightingPreset;

    let axis_of = |scene: &SceneState, map: Option<&EnvironmentMap>| {
        let camera = crate::render_core::scene_camera(scene).unwrap();
        environment_for(scene, map, TrayRef::default(), &camera).sky_axis()
    };
    for preset in [LightingPreset::IsoHemisphere, LightingPreset::Aset] {
        for pitch in [0.9, 1.4, -0.9] {
            let mut scene = tilted_scene(preset);
            scene.pitch = pitch;
            let want = to_the_eye(scene.yaw, pitch);
            assert!((want - Vec3::Y).length() > 0.1, "premise: tilted");
            let axis = axis_of(&scene, None);
            assert!((axis - want).length() < 1e-6, "{preset:?} {pitch}: {axis}");
            (scene.camera_roll, scene.camera_pan) = (0.7, [0.3, -0.2]);
            let moved = axis_of(&scene, None);
            assert!((moved - want).length() < 1e-6, "roll and pan: {moved}");
        }
    }
    for preset in [LightingPreset::LightTent, LightingPreset::Daylight] {
        assert_eq!(axis_of(&tilted_scene(preset), None), Vec3::Y, "{preset:?}");
    }
    let map = environment_from_hdr_bytes(&unique_hdr(16, 8), HdrLimits::DEFAULT).unwrap();
    let scene = tilted_scene(LightingPreset::Aset);
    assert_eq!(
        axis_of(&scene, Some(&map)),
        Vec3::Y,
        "an HDR map does not turn"
    );
}

/// The wait for a requested map as the loop sees it: the client's messages and the waits.
fn wait_for_map(
    messages: &[pleochroma_net::messages::ClientMessage],
    waits: &fetch::Waits,
) -> (Fetched<Vec<u8>>, Vec<u8>) {
    let dir = TempDir::new("assets-wait");
    let cache = AssetCache::open(dir.path(), 1 << 24).unwrap();
    let bytes = unique_hdr(16, 8);
    let env = environment_of(&bytes, 16, 8);
    let mut input = Vec::new();
    for message in messages {
        pleochroma_net::messages::write_message(&mut input, message).unwrap();
    }
    let mut stream = Scripted {
        input: std::io::Cursor::new(input),
        ..Scripted::default()
    };
    let fetched = fetch::request_within(
        &mut stream,
        &cache,
        Pending {
            request_id: 5,
            cadence_ms: 100,
            hdr: &env,
        },
        waits,
        crate::blocks::clock::SystemClock,
    )
    .unwrap();
    (fetched, stream.out)
}

/// The wait for a map ends at its deadline however busy the client keeps the
/// connection: a `PING` before the cancel is not read first.
#[test]
fn a_client_that_keeps_sending_messages_cannot_extend_the_wait_for_a_map() {
    use pleochroma_net::messages::{Cancel, ClientMessage, read_stream_event};
    let waits = fetch::Waits {
        asset: std::time::Duration::ZERO,
        heartbeat: std::time::Duration::from_secs(3600),
        idle: std::time::Duration::from_secs(300),
        write: std::time::Duration::from_secs(10),
        replies: crate::serve::ConnectionTimeouts::default()
            .replies(std::time::Duration::from_secs(10)),
    };
    let (fetched, out) = wait_for_map(
        &[
            ClientMessage::Ping { nonce: 1 },
            ClientMessage::Cancel(Cancel { request_id: 5 }),
        ],
        &waits,
    );
    let Fetched::Failed(error) = fetched else {
        panic!("a wait whose time is up must fail, not go on reading");
    };
    assert_eq!(error.code, error_codes::ASSET_FAILED);
    // Nothing but the request for the map was written: the ping was not even read.
    let mut written = std::io::Cursor::new(out);
    assert!(matches!(
        read_stream_event(&mut written).unwrap().0,
        StreamEvent::NeedAsset { .. }
    ));
    assert!(read_stream_event(&mut written).is_err());
}

/// The heartbeat is written when it is due, also while the client's messages arrive
/// back to back.
#[test]
fn the_heartbeat_is_written_while_the_client_keeps_sending_messages() {
    use pleochroma_net::messages::{Cancel, ClientMessage, read_stream_event};
    let waits = fetch::Waits {
        asset: std::time::Duration::from_secs(3600),
        heartbeat: std::time::Duration::ZERO,
        idle: std::time::Duration::from_secs(300),
        write: std::time::Duration::from_secs(10),
        replies: crate::serve::ConnectionTimeouts::default()
            .replies(std::time::Duration::from_secs(10)),
    };
    let (fetched, out) = wait_for_map(
        &[
            ClientMessage::Ping { nonce: 1 },
            ClientMessage::Cancel(Cancel { request_id: 5 }),
        ],
        &waits,
    );
    assert!(matches!(fetched, Fetched::Superseded(None)));
    let mut written = std::io::Cursor::new(out);
    assert!(matches!(
        read_stream_event(&mut written).unwrap().0,
        StreamEvent::NeedAsset { .. }
    ));
    assert!(
        matches!(
            read_stream_event(&mut written).unwrap().0,
            StreamEvent::Progress(_)
        ),
        "the heartbeat comes before the ping is answered"
    );
}

/// The stream of an `ASSET` message for `bytes` under `hash`: the header is already read.
fn asset_on_the_wire(
    bytes: &[u8],
    hash: &pleochroma_net::messages::ContentHash,
) -> (Scripted, pleochroma_net::messages::AssetHeader) {
    use pleochroma_net::messages::{ClientMessage, read_message, write_asset_message_with_hash};
    let mut input = Vec::new();
    write_asset_message_with_hash(&mut input, bytes, hash).unwrap();
    let mut cursor = std::io::Cursor::new(input);
    let ClientMessage::Asset(header) = read_message::<_, ClientMessage>(&mut cursor).unwrap()
    else {
        panic!("an ASSET message");
    };
    let stream = Scripted {
        input: cursor,
        ..Scripted::default()
    };
    (stream, header)
}

/// The one reader of an uploaded asset verifies it, bounds the whole payload by a
/// deadline, and puts the connection's read timeout back.
#[test]
fn an_uploaded_asset_is_read_verified_and_the_read_timeout_is_put_back() {
    let bytes = unique_hdr(16, 8);
    let (mut stream, header) = asset_on_the_wire(&bytes, &content_hash(&bytes));
    let idle = std::time::Duration::from_millis(321);
    let read = fetch::read_within(
        &mut stream,
        &header,
        std::time::Duration::from_secs(60),
        idle,
    );
    assert_eq!(read.unwrap().unwrap(), bytes);
    assert_eq!(
        stream.read_timeout,
        Some(idle),
        "the connection's own idle bound is armed again, not the production constant"
    );

    let (mut stream, header) = asset_on_the_wire(&bytes, &[7; 32]);
    let sentence = fetch::read_within(
        &mut stream,
        &header,
        std::time::Duration::from_secs(60),
        idle,
    )
    .unwrap()
    .unwrap_err();
    assert_ne!(sentence, "");
}

/// The payload has one deadline for the whole exchange; when it is used up the
/// connection ends instead of reading on.
#[test]
fn an_asset_payload_that_outlives_its_deadline_ends_the_connection() {
    let bytes = unique_hdr(16, 8);
    let (mut stream, header) = asset_on_the_wire(&bytes, &content_hash(&bytes));
    let idle = std::time::Duration::from_secs(300);
    assert!(fetch::read_within(&mut stream, &header, std::time::Duration::ZERO, idle).is_err());
}

/// The budget of a payload is its base plus its length at the floor rate.
#[test]
fn the_payload_budget_grows_with_the_length_at_the_floor_rate() {
    let base = payload_budget(0);
    assert_eq!(
        payload_budget(PAYLOAD_MIN_RATE * 10),
        base + std::time::Duration::from_secs(10)
    );
    assert!(payload_budget(u64::from(u32::MAX)) > base);
}
