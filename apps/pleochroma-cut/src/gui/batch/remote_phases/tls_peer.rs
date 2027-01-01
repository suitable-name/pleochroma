//! A one-connection render server on a loopback port, over real mutual TLS, that records what
//! the client puts on the wire.

use crate::settings::WorkerSettings;
use pleochroma_net::{
    framing::{MAX_CONTROL_FRAME_LEN, read_frame_bounded},
    messages::{
        ClientMessage, PayloadEncoding, TiltCurvesRequest, TiltCurvesResponse, Welcome,
        hello_from_bytes, read_control_message, write_single_reply, write_welcome_message,
    },
    tls::test_pki::loopback_mtls,
};
use std::{
    io::Write as _,
    net::{TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
};

/// The server and the settings that reach it.
pub struct TlsPeer {
    worker: WorkerSettings,
    server: Option<thread::JoinHandle<Vec<&'static str>>>,
    request_seen: Arc<AtomicBool>,
    stop: Arc<AtomicBool>,
    _certificates: tempfile::TempDir,
}

type TiltReply = Box<dyn FnOnce(TiltCurvesRequest) -> Option<TiltCurvesResponse> + Send>;

impl TlsPeer {
    /// Starts a server whose `WELCOME` offers zoning or not. It offers tilt curves (render
    /// capacity), reads until the first request or the client's hang-up, and closes without
    /// an answer.
    pub fn start(offers_zoning: bool) -> Self {
        Self::serve(offers_zoning, false, true, None)
    }

    /// As [`Self::start`]; `can_render` says whether the `WELCOME` offers render capacity.
    pub fn start_as(offers_zoning: bool, can_render: bool) -> Self {
        Self::serve(offers_zoning, false, can_render, None)
    }

    /// As [`Self::start`], but after the first request the server says nothing and reads on until
    /// the client hangs up.
    pub fn start_silent(offers_zoning: bool) -> Self {
        Self::serve(offers_zoning, true, true, None)
    }

    /// A one-request peer that can answer a real decoded tilt request.
    pub fn start_tilt(
        reply: impl FnOnce(TiltCurvesRequest) -> Option<TiltCurvesResponse> + Send + 'static,
    ) -> Self {
        Self::serve(true, false, true, Some(Box::new(reply)))
    }

    fn serve(offers_zoning: bool, silent: bool, can_render: bool, mut tilt_reply: Option<TiltReply>) -> Self {
        let certificates = tempfile::tempdir().expect("a temporary folder");
        let config = loopback_mtls(certificates.path());
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let address = listener.local_addr().expect("its address").to_string();
        let request_seen = Arc::new(AtomicBool::new(false));
        let seen = Arc::clone(&request_seen);
        let stop = Arc::new(AtomicBool::new(false));
        let stopping = Arc::clone(&stop);
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().expect("the client connects");
            if stopping.load(Ordering::Acquire) {
                return Vec::new();
            }
            let connection = rustls::ServerConnection::new(config).expect("a TLS session");
            let mut stream = rustls::StreamOwned::new(connection, socket);
            let hello = read_frame_bounded(&mut stream, MAX_CONTROL_FRAME_LEN).expect("a HELLO");
            let hello = hello_from_bytes(&hello).expect("the HELLO decodes");
            assert!(hello.zoning, "this build announces zoning");
            let mut welcome = Welcome::new(
                [0; 8],
                [0; 8],
                None,
                false,
                can_render,
                None,
                PayloadEncoding::Raw,
            );
            welcome.zoning = offers_zoning;
            write_welcome_message(&mut stream, &welcome).expect("the WELCOME is written");
            stream.flush().expect("the WELCOME is sent");
            let mut received = Vec::new();
            while let Ok(message) = read_control_message::<_, ClientMessage>(&mut stream) {
                let (kind, is_request) = match message {
                    ClientMessage::ZoningPayload(_) => ("zones", false),
                    ClientMessage::TiltCurvesRequest(request) => {
                        if let Some(reply) = tilt_reply.take()
                            && let Some(answer) = reply(*request)
                        {
                            write_single_reply(&mut stream, &answer).expect("the tilt reply is written");
                            stream.flush().expect("the tilt reply is sent");
                        }
                        ("tilt curves", true)
                    }
                    ClientMessage::RiRangeRequest(_) => ("ri range", true),
                    ClientMessage::PatternScore(_) => ("pattern score", true),
                    _ => ("another message", true),
                };
                received.push(kind);
                if is_request {
                    seen.store(true, Ordering::SeqCst);
                    if !silent {
                        break;
                    }
                }
            }
            received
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
            server: Some(server),
            request_seen,
            stop,
            _certificates: certificates,
        }
    }

    /// The settings that reach this server.
    pub const fn worker(&self) -> &WorkerSettings {
        &self.worker
    }

    /// Raised when the first request has arrived at the server.
    pub fn request_seen(&self) -> Arc<AtomicBool> {
        Arc::clone(&self.request_seen)
    }

    /// The kinds of the messages that arrived after the handshake, in order.
    pub fn received(mut self) -> Vec<&'static str> {
        self.server.take().expect("server").join().expect("the server thread finished")
    }
}

impl Drop for TlsPeer {
    fn drop(&mut self) {
        if let Some(server) = self.server.take() {
            self.stop.store(true, Ordering::Release);
            // Wake the listener if the route failed before it ever opened a connection.
            let _ = TcpStream::connect(&self.worker.address);
            let _ = server.join();
        }
    }
}
