//! Tests driving a real `RenderRequest` over a real loopback `TcpStream`: correctly
//! sized reply buffers, CPU/GPU numeric parity, and the hybrid CPU+GPU split.

use super::fixtures::{
    connect_client, final_only, read_stream_until_done, test_db, tiny_scene,
    tiny_scene_without_dispersion,
};
#[cfg(feature = "gpu")]
use crate::test_support::adapter::require_gpu;
use crate::{
    cli::ComputeMode,
    render_core::{
        self,
        hybrid::{
            finalize_split_cache, job_key,
            observe::{Engine, EngineRange, RequestProbe},
            seed_split_for_test,
        },
    },
    serve::{handle_connection, handle_connection_with_gpu},
    test_support::{assert_radiance_close, trace::observed},
};
use glam::Vec3;
use pleochroma::renderer::gpu_backend::GpuBackend;
use pleochroma_net::{
    SceneState, handshake,
    messages::{Backend, ClientMessage, RenderRequest, StreamEvent, Welcome},
};
use std::{net::TcpListener, sync::Arc};

/// A real `RenderRequest` over a real loopback `TcpStream`, driven through
/// `handle_connection` directly, without the accept loop: request goes in, a
/// correctly-sized summed radiance buffer comes back.
#[test]
fn serve_round_trip_over_a_loopback_socket_returns_a_correctly_sized_buffer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();

    let server = crate::blocks::thread_start::spawn_named("test-roundtrip-server", move || {
        let (stream, _) = listener.accept().unwrap();
        handle_connection(stream, 2, &test_db()).unwrap();
    })
    .expect("the server thread starts");

    let mut client = connect_client(addr);
    pleochroma_net::messages::write_message(&mut client, &handshake::local_hello()).unwrap();
    let welcome: Welcome = pleochroma_net::messages::read_message(&mut client).unwrap();
    assert!(matches!(
        welcome.render.as_ref().unwrap().backend,
        Backend::Cpu { .. }
    ));

    let scene = tiny_scene();
    let request = RenderRequest {
        intent: pleochroma_net::messages::RequestIntent::Batch,
        request_id: 5,
        scene,
        first_sample: 10,
        samples: 3,
        stream: final_only(0),
    };
    pleochroma_net::messages::write_message(
        &mut client,
        &ClientMessage::RenderRequest(Box::new(request)),
    )
    .unwrap();

    let events = read_stream_until_done(&mut client);
    let frames: Vec<_> = events
        .iter()
        .filter_map(|(e, p)| match e {
            StreamEvent::Frame(h) => Some((h, p.as_ref().unwrap())),
            _ => None,
        })
        .collect();
    assert_eq!(frames.len(), 1);
    let (header, payload) = frames[0];
    assert_eq!(header.request_id, 5);
    assert_eq!(header.first_sample, 10);
    assert_eq!(header.samples, 3);
    assert_eq!(
        payload.len(),
        4 * 4 * pleochroma_net::radiance::BYTES_PER_PIXEL
    );

    drop(client); // close the connection so handle_connection's read loop sees EOF and returns
    server.join().unwrap();
}

#[test]
fn serve_round_trip_result_matches_tracing_the_same_range_directly() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let scene = tiny_scene();
    let scene_for_server = scene.clone();

    let server = crate::blocks::thread_start::spawn_named("test-roundtrip-server", move || {
        let (stream, _) = listener.accept().unwrap();
        handle_connection(stream, 2, &test_db()).unwrap();
    })
    .expect("the server thread starts");

    let mut client = connect_client(addr);
    pleochroma_net::messages::write_message(&mut client, &handshake::local_hello()).unwrap();
    let _welcome: Welcome = pleochroma_net::messages::read_message(&mut client).unwrap();

    let request = RenderRequest {
        intent: pleochroma_net::messages::RequestIntent::Batch,
        request_id: 6,
        scene: scene.clone(),
        first_sample: 0,
        samples: 4,
        stream: final_only(0),
    };
    pleochroma_net::messages::write_message(
        &mut client,
        &ClientMessage::RenderRequest(Box::new(request)),
    )
    .unwrap();
    let events = read_stream_until_done(&mut client);
    let (_header, payload) = events
        .iter()
        .find_map(|(e, p)| match e {
            StreamEvent::Frame(h) => Some((h, p.as_ref().unwrap())),
            _ => None,
        })
        .unwrap();
    drop(client);
    server.join().unwrap();

    let over_the_wire =
        pleochroma_net::radiance::decode(payload, scene.width, scene.height).unwrap();
    let direct = render_core::trace_samples(&scene_for_server, 0, 4, 2);
    // Relative tolerance, not bit-exact: the server sub-batches internally
    // (`stream_emit::tracer::run_tracer`) and sums sub-batches, rather than tracing the whole
    // range in one call like `direct` does, and float addition isn't associative.
    assert_radiance_close(&over_the_wire, &direct, 1e-3, "wire vs direct trace");
}

/// GPU counterpart to `serve_round_trip_over_a_loopback_socket_returns_a_correctly_sized_buffer`:
/// acquires a real [`pleochroma::renderer::gpu_backend::GpuBackend`] and drives
/// `handle_connection_with_gpu` over a real loopback socket. With a usable adapter this
/// proves `WELCOME` reports `Backend::Gpu` and the request still comes back correctly
/// sized. With no usable adapter the test prints a skip line (and fails when
/// `PLEOCHROMA_REQUIRE_GPU=1`), so a green run on a machine without one is never silent.
#[cfg(feature = "gpu")]
#[test]
fn serve_round_trip_over_gpu_reports_backend_gpu_and_a_correctly_sized_buffer() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let scene = tiny_scene(); // diamond -- isotropic, so GpuBackend accepts it.

    let server = crate::blocks::thread_start::spawn_named("test-roundtrip-gpu-server", move || {
        let (stream, _) = listener.accept().unwrap();
        let gpu = Arc::new(GpuBackend::acquire());
        handle_connection_with_gpu(
            stream,
            2,
            &gpu,
            &test_db(),
            ComputeMode::default(),
            &pleochroma_net::messages::LOOPBACK_SERVER_PREFERENCE,
        )
        .unwrap();
    })
    .expect("the server thread starts");

    let mut client = connect_client(addr);
    pleochroma_net::messages::write_message(&mut client, &handshake::local_hello()).unwrap();
    let welcome: Welcome = pleochroma_net::messages::read_message(&mut client).unwrap();
    let adapter = match welcome.render.as_ref().map(|r| &r.backend) {
        Some(Backend::Gpu { adapter }) => Some(adapter.clone()),
        _ => None,
    };
    if !require_gpu(
        adapter.is_some(),
        "serve_round_trip_over_gpu_reports_backend_gpu",
    ) {
        drop(client);
        server.join().unwrap();
        return;
    }
    let adapter = adapter.expect("require_gpu returned true only with an adapter");

    let request = RenderRequest {
        intent: pleochroma_net::messages::RequestIntent::Batch,
        request_id: 7,
        scene: scene.clone(),
        first_sample: 0,
        samples: 4,
        stream: final_only(0),
    };
    pleochroma_net::messages::write_message(
        &mut client,
        &ClientMessage::RenderRequest(Box::new(request)),
    )
    .unwrap();
    let events = read_stream_until_done(&mut client);
    let (header, payload) = events
        .iter()
        .find_map(|(e, p)| match e {
            StreamEvent::Frame(h) => Some((h, p.as_ref().unwrap())),
            _ => None,
        })
        .unwrap();
    assert_eq!(header.samples, 4);
    assert_eq!(
        payload.len(),
        scene.width as usize * scene.height as usize * pleochroma_net::radiance::BYTES_PER_PIXEL
    );

    drop(client);
    server.join().unwrap();

    assert!(!adapter.is_empty(), "adapter label must be non-empty");
}

/// The samples of the hybrid requests below: above `render_core::hybrid::HYBRID_MIN_SPP`, so a
/// `Hybrid` connection takes the split path.
const SPLIT_SAMPLES: u32 = 32;

/// What one watched request answered.
struct Served {
    image: Vec<Vec3>,
    /// Which engine traced each of the request's samples.
    owners: Vec<Engine>,
    /// The backend the `WELCOME` advertised: `gpu` or `cpu`.
    welcome: &'static str,
}

#[cfg(feature = "gpu")]
impl Served {
    /// The observation of an evidence ledger's `engines` kind for this request.
    fn engines_line(&self) -> String {
        let count = |engine: Engine| self.owners.iter().filter(|owner| **owner == engine).count();
        format!(
            "request=8 welcome={} gpu={} cpu={}",
            self.welcome,
            count(Engine::Gpu),
            count(Engine::Cpu)
        )
    }
}

/// The engine of every sample of `0..SPLIT_SAMPLES` according to the folded `shares`, refusing
/// an empty share, a sample outside the request, a sample with two owners and a sample with none.
fn owners(shares: &[EngineRange]) -> Result<Vec<Engine>, String> {
    let mut owners = [None; SPLIT_SAMPLES as usize];
    for share in shares {
        if share.count == 0 {
            return Err(format!("empty share {share:?}"));
        }
        for sample in share.first..share.first + share.count {
            let slot = owners
                .get_mut(sample as usize)
                .ok_or_else(|| format!("sample {sample} is outside the request"))?;
            if slot.replace(share.engine).is_some() {
                return Err(format!("sample {sample} was folded twice"));
            }
        }
    }
    owners
        .into_iter()
        .enumerate()
        .map(|(sample, owner)| owner.ok_or_else(|| format!("sample {sample} is missing")))
        .collect()
}

/// Serves samples `0..SPLIT_SAMPLES` of `scene` on a connection of `mode` with `threads` CPU
/// threads, watched by `probe`, and checks the reply: one full frame of the request, then one
/// successful `DONE`, a finite image of the scene's size and an owner for every sample.
fn serve_watched(
    scene: &SceneState,
    gpu: &Arc<GpuBackend>,
    (threads, mode): (usize, ComputeMode),
    probe: &Arc<RequestProbe>,
) -> Served {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let (server_gpu, server_probe) = (Arc::clone(gpu), Arc::clone(probe));
    let server =
        crate::blocks::thread_start::spawn_named("test-roundtrip-watched-server", move || {
            let (stream, _) = listener.accept().unwrap();
            observed::install_probe(server_probe);
            handle_connection_with_gpu(
                stream,
                threads,
                &server_gpu,
                &test_db(),
                mode,
                &pleochroma_net::messages::LOOPBACK_SERVER_PREFERENCE,
            )
            .unwrap();
        })
        .expect("the server thread starts");

    let mut client = connect_client(addr);
    pleochroma_net::messages::write_message(&mut client, &handshake::local_hello()).unwrap();
    let welcome: Welcome = pleochroma_net::messages::read_message(&mut client).unwrap();
    let welcome = match welcome.render.map(|render| render.backend) {
        Some(Backend::Gpu { .. }) => "gpu",
        _ => "cpu",
    };
    let request = RenderRequest {
        intent: pleochroma_net::messages::RequestIntent::Batch,
        request_id: 8,
        scene: scene.clone(),
        first_sample: 0,
        samples: SPLIT_SAMPLES,
        stream: final_only(0),
    };
    pleochroma_net::messages::write_message(
        &mut client,
        &ClientMessage::RenderRequest(Box::new(request)),
    )
    .unwrap();
    let events = read_stream_until_done(&mut client);
    drop(client);
    server.join().unwrap();

    let frames: Vec<_> = events
        .iter()
        .filter_map(|(e, p)| match e {
            StreamEvent::Frame(h) => Some((h, p.as_ref().unwrap())),
            _ => None,
        })
        .collect();
    assert_eq!(
        frames.len(),
        1,
        "{:?}",
        events.iter().map(|(event, _)| event).collect::<Vec<_>>()
    );
    let (header, payload) = frames[0];
    assert_eq!(
        (header.request_id, header.first_sample, header.samples),
        (8, 0, SPLIT_SAMPLES)
    );
    let Some((StreamEvent::Done(done), _)) = events.last() else {
        panic!("the reply does not end with DONE");
    };
    assert_eq!((done.request_id, done.cancelled), (8, false));
    let pixels = scene.width as usize * scene.height as usize;
    assert_eq!(
        payload.len(),
        pixels * pleochroma_net::radiance::BYTES_PER_PIXEL
    );
    let image = pleochroma_net::radiance::decode(payload, scene.width, scene.height).unwrap();
    assert_eq!(image.len(), pixels);
    assert!(image.iter().all(|pixel| pixel.is_finite()));
    Served {
        image,
        owners: owners(&probe.folded()).expect("every sample is folded exactly once"),
        welcome,
    }
}

/// The image of the request traced on the CPU alone, and the served image against it.
fn assert_matches_the_cpu_trace(scene: &SceneState, served: &[Vec3]) {
    let direct = render_core::trace_samples(scene, 0, SPLIT_SAMPLES, 2);
    assert_eq!(direct.len(), scene.width as usize * scene.height as usize);
    // The tolerance of `serve_round_trip_result_matches_tracing_the_same_range_directly`.
    assert_radiance_close(served, &direct, 1e-3, "split vs direct trace");
}

/// Serves the split request with its split held at one half and clears the seeded decision.
fn serve_held_split(
    scene: &SceneState,
    gpu: &Arc<GpuBackend>,
    threads: usize,
    probe: &Arc<RequestProbe>,
) -> Served {
    let key = job_key(gpu, scene, threads, ComputeMode::Hybrid);
    seed_split_for_test(key, 0.5);
    let served = serve_watched(scene, gpu, (threads, ComputeMode::Hybrid), probe);
    finalize_split_cache(key, None);
    served
}

/// A served `Hybrid` request is traced by both engines, every sample by exactly one,
/// and the image is that of the CPU trace. The GPU is the CPU twin, so this runs without an
/// adapter. Fails if the request goes to one engine, a share is lost, folded twice or
/// misplaced, or a pixel is dropped.
#[test]
fn a_hybrid_request_is_traced_by_both_engines_and_matches_the_cpu_image() {
    let scene = tiny_scene_without_dispersion();
    let probe = Arc::new(RequestProbe::with_host_double());
    // One thread: a request for every core queues behind every other test's tracing. The
    // thread count is part of the split's job key, so the two held-split tests differ in it.
    let served = serve_held_split(&scene, &Arc::new(GpuBackend::disabled()), 1, &probe);
    assert!(served.owners.contains(&Engine::Gpu), "{:?}", served.owners);
    assert!(served.owners.contains(&Engine::Cpu), "{:?}", served.owners);
    assert_matches_the_cpu_trace(&scene, &served.image);
}

/// The control: the same request on an `OnlyCpu` connection is traced by the CPU alone,
/// although a GPU twin is offered.
#[test]
fn an_only_cpu_request_is_traced_by_the_cpu_alone() {
    let scene = tiny_scene_without_dispersion();
    let probe = Arc::new(RequestProbe::with_host_double());
    let served = serve_watched(
        &scene,
        &Arc::new(GpuBackend::disabled()),
        // One thread: the thread count does not decide who traces, and a request for every
        // core queues behind every other test's tracing.
        (1, ComputeMode::OnlyCpu),
        &probe,
    );
    assert_eq!(served.owners, [Engine::Cpu; SPLIT_SAMPLES as usize]);
    // The twin is no graphics card: the `WELCOME` must not say it is one.
    assert_eq!(served.welcome, "cpu");
    assert_matches_the_cpu_trace(&scene, &served.image);
}

/// The ownership check refuses empty, outside, doubled and missing samples.
#[test]
fn the_ownership_check_refuses_every_wrong_cover() {
    let share = |first, count| EngineRange::new(Engine::Cpu, first, count);
    assert!(owners(&[share(0, 32)]).is_ok());
    for wrong in [
        vec![share(0, 32), share(4, 0)],
        vec![share(0, 33)],
        vec![share(0, 32), share(31, 1)],
        vec![share(0, 16), share(17, 15)],
    ] {
        assert!(owners(&wrong).is_err(), "{wrong:?}");
    }
}

/// [`a_hybrid_request_is_traced_by_both_engines_and_matches_the_cpu_image`] on a real adapter:
/// both engines trace their part of the served request and the sum is that of the CPU trace.
/// With no usable adapter it skips (or fails under `PLEOCHROMA_REQUIRE_GPU=1`), same as the GPU
/// test above.
///
/// # Why this test's scene has no dispersion
///
/// The strict per-pixel tolerance only holds when CPU and GPU produce the same per-sample
/// radiance up to float-addition reordering. On a dispersive material they can disagree:
/// the chromatic-termination test compares two refracted directions with `directions_match`
/// (1.414 mrad), so a pair within rounding of that threshold can flip between the engines.
/// Both outcomes are valid, unbiased estimators, but a flipped sample renormalises over a
/// different MIS family and moves pixel sums by up to several percent. That is a property of
/// the tolerance, not of the split-and-glue logic this test proves. Hence
/// [`super::fixtures::tiny_scene_without_dispersion`], where no decision can sit on the
/// threshold. Dispersive parity is covered statistically by the GPU equivalence harness's
/// Tier 3 image comparisons (`crates/pleochroma/examples/gpu_equivalence_harness/`).
#[cfg(feature = "gpu")]
#[test]
fn hybrid_gpu_and_cpu_split_sums_to_the_same_result_as_tracing_the_range_directly() {
    let gpu = Arc::new(GpuBackend::acquire());
    let adapter = gpu.adapter_label();
    if !require_gpu(
        adapter.is_some(),
        "hybrid_gpu_and_cpu_split_sums_to_the_same_result",
    ) {
        return;
    }
    // Diamond's index without its dispersion -- isotropic, so GpuBackend accepts it,
    // and knife-edge-free, see this test's own doc comment.
    let scene = tiny_scene_without_dispersion();
    let probe = Arc::new(RequestProbe::default());
    let served = serve_held_split(&scene, &gpu, 2, &probe);
    assert!(served.owners.contains(&Engine::Gpu), "{:?}", served.owners);
    assert!(served.owners.contains(&Engine::Cpu), "{:?}", served.owners);
    assert_matches_the_cpu_trace(&scene, &served.image);
    // The evidence of a GPU round, printed only after the assertions above held.
    println!("{}", served.engines_line());
    crate::test_support::evidence::record_gpu_run(
        crate::test_support::evidence::HYBRID_SPLIT_TEST,
        &adapter.expect("require_gpu returned true only with an adapter"),
    );
}
