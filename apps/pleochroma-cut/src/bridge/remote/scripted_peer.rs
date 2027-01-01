//! A scripted coordinator on a loopback port, over real mutual TLS, for the tests of the
//! connection loops.

use crate::{
    bridge::{
        export_thread::{SceneSnapshot, scene_state_for_job},
        remote::remote_render::RemoteRenderRequest,
        render_thread::RenderContext,
    },
    settings::WorkerSettings,
};
use glam::Vec3;
use pleochroma_net::{
    framing::{MAX_CONTROL_FRAME_LEN, read_frame_bounded},
    messages::{
        Backend, Done, FrameHeader, Hello, PayloadEncoding, RenderCapability, RenderRequest,
        RequestIntent, Stats, StreamEvent, Welcome, hello_from_bytes, write_welcome_message,
    },
    radiance,
    tls::test_pki::loopback_mtls,
};
use std::{
    io::{Read, Write},
    net::{TcpListener, TcpStream},
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

/// The server side of one connection.
pub type PeerStream = rustls::StreamOwned<rustls::ServerConnection, TcpStream>;

/// The greeting of a server of this build that renders on `backend`.
pub fn welcome_as(hello: &Hello, backend: Backend, hdr: bool) -> Welcome {
    // The client's own hashes: the build check passes whatever this build is.
    Welcome::new(
        hello.build_hash,
        hello.source_hash,
        Some(RenderCapability {
            backend,
            max_pixels: 1 << 20,
            min_cadence_ms: 100,
            hdr,
        }),
        false,
        false,
        None,
        PayloadEncoding::Raw,
    )
}

/// A request for samples 0 to 4 of the default scene at `size x size` pixels.
pub fn render_request(worker: &WorkerSettings, id: u32, size: u32) -> RemoteRenderRequest {
    let snapshot = SceneSnapshot::capture(&Mutex::new(RenderContext::default()))
        .expect("the material resolves");
    RemoteRenderRequest {
        worker: worker.clone(),
        request_id: id,
        scene: Arc::new(scene_state_for_job(&snapshot, size, size)),
        first_sample: 0,
        samples: 4,
        width: size,
        height: size,
        intent: RequestIntent::Interactive,
        display_only: false,
    }
}

/// The one frame that covers the whole range of `request`, every value one.
pub fn frame(request: &RenderRequest) -> (StreamEvent, Vec<u8>) {
    let size = (request.scene.width, request.scene.height);
    let sum = vec![Vec3::ONE; size.0 as usize * size.1 as usize];
    let bytes = radiance::as_bytes(&sum).to_vec();
    let header = FrameHeader::for_payload_sized(
        request.request_id,
        request.first_sample,
        request.samples,
        size,
        &bytes,
    );
    (StreamEvent::Frame(header), bytes)
}

/// The `DONE` of `request_id`.
pub const fn done(request_id: u32, samples: u32, cancelled: bool) -> StreamEvent {
    StreamEvent::Done(Done {
        request_id,
        cancelled,
        stats: Stats {
            samples_done: samples,
            requested_cadence_ms: 0,
            effective_cadence_ms: 0,
            reclaimed_samples: 0,
        },
    })
}

/// The server and the settings that reach it. It serves every connection until the test
/// process ends.
pub struct ScriptedPeer {
    worker: WorkerSettings,
    accepted: Arc<AtomicUsize>,
    _certificates: tempfile::TempDir,
}

impl ScriptedPeer {
    /// Starts a server that greets each connection with `welcome` and then runs `script`
    /// with the number of the connection (from 0).
    pub fn start(
        welcome: impl Fn(&Hello) -> Welcome + Send + Sync + 'static,
        script: impl Fn(usize, &mut PeerStream) + Send + Sync + 'static,
    ) -> Self {
        let certificates = tempfile::tempdir().expect("a temporary folder");
        let config = loopback_mtls(certificates.path());
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let address = listener.local_addr().expect("its address").to_string();
        let accepted = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&accepted);
        let welcome = Arc::new(welcome);
        let script = Arc::new(script);
        thread::spawn(move || {
            for socket in listener.incoming().map_while(Result::ok) {
                let number = counter.fetch_add(1, Ordering::SeqCst);
                let config = Arc::clone(&config);
                let welcome = Arc::clone(&welcome);
                let script = Arc::clone(&script);
                thread::spawn(move || {
                    let Some(mut stream) = greet(socket, config, &*welcome) else {
                        return;
                    };
                    script(number, &mut stream);
                    // Read until the client hangs up, so that a reset loses nothing.
                    let mut scratch = [0_u8; 1024];
                    while matches!(stream.read(&mut scratch), Ok(read) if read > 0) {}
                });
            }
        });
        let worker = WorkerSettings {
            address,
            cert_dir: certificates
                .path()
                .to_str()
                .expect("a UTF-8 path")
                .to_string(),
            ..WorkerSettings::default()
        };
        Self {
            worker,
            accepted,
            _certificates: certificates,
        }
    }

    /// The settings that reach this server.
    pub const fn worker(&self) -> &WorkerSettings {
        &self.worker
    }

    /// The connections accepted so far.
    pub fn connections(&self) -> usize {
        self.accepted.load(Ordering::SeqCst)
    }
}

/// The handshake of one connection; `None` when it breaks off.
fn greet(
    socket: TcpStream,
    config: Arc<rustls::ServerConfig>,
    welcome: &dyn Fn(&Hello) -> Welcome,
) -> Option<PeerStream> {
    let connection = rustls::ServerConnection::new(config).expect("a TLS session");
    let mut stream = rustls::StreamOwned::new(connection, socket);
    let hello = read_frame_bounded(&mut stream, MAX_CONTROL_FRAME_LEN).ok()?;
    let hello = hello_from_bytes(&hello).ok()?;
    write_welcome_message(&mut stream, &welcome(&hello)).ok()?;
    stream.flush().ok()?;
    Some(stream)
}
