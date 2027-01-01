//! `BatchClient` against a socket: the refusal of an over-size batch writes nothing, and a
//! picture that arrives in pieces is read between polls.

use super::{super::handshake::connect_and_handshake, *};
use crate::{
    bridge::remote::scripted_peer::{ScriptedPeer, welcome_as},
    settings::WorkerSettings,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_net::{
    client::ClientError,
    framing::FramingError,
    messages::{
        BatchItemDoneHeader, LostLight, MAX_BATCH_REQUEST_BYTES, read_control_message,
        write_control_message, write_message,
    },
};
use std::{
    io::Write as _,
    sync::{Mutex, mpsc},
};

/// A small batch item (id 1) of a round brilliant in `material`.
pub(super) fn batch_item(material: pleochroma::optics::materials::GemMaterial) -> BatchItem {
    use pleochroma::{
        geometry::cuts::StandardGemCuts,
        optics::{fluorescence::Fluorescence, raytracer::LightingPreset},
    };
    BatchItem {
        item_id: 1,
        scene: pleochroma_net::SceneState {
            engine: pleochroma::renderer::engine::EngineSpec::default(),
            width: 8,
            height: 8,
            yaw: 0.4,
            camera_roll: 0.0,
            camera_pan: [0.0, 0.0],
            stone_pose: [0.0, 0.0, 0.0],
            stone_shadow: false,
            tray_reflection: 0.0,
            hdr_orientation: pleochroma::renderer::env_map::HdrOrientation::default(),
            estimator: pleochroma::optics::raytracer::Estimator::Branching,
            pitch: 0.3,
            distance: 3.0,
            light_yaw: 0.85,
            light_pitch: 0.95,
            exposure: 1.0,
            max_bounces: 4,
            lighting_preset: LightingPreset::Daylight,
            material,
            planes: StandardGemCuts::standard_round_brilliant(),
            girdle_frosted: false,
            backdrop: 0.0,
            environment: pleochroma_net::scene::SceneEnvironment::Studio,
            surface_glare: 1.0,
            tools: Vec::new(),
            fluorescence: Fluorescence::default(),
            head_shadow_deg: 16.0,
            frosted_planes: Vec::new(),
            effects: pleochroma_net::scene::effects::SceneEffects::default(),
        },
        first_sample: 0,
        samples: 4,
        width: 8,
        height: 8,
    }
}

/// A `BatchClient` whose TLS stream sits on a loopback socket and has not handshaken: no byte
/// has been exchanged, so any byte the far end receives was written by the client after this
/// returned. Returns the far end of the socket too.
fn client_on_a_loopback_socket() -> (BatchClient, std::net::TcpStream) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let tcp = std::net::TcpStream::connect(listener.local_addr().expect("its address"))
        .expect("the listener accepts");
    let (far_end, _) = listener.accept().expect("the connection is accepted");
    let config =
        rustls::ClientConfig::builder_with_provider(pleochroma_net::tls::crypto_provider())
            .with_safe_default_protocol_versions()
            .expect("the protocol versions")
            .with_root_certificates(rustls::RootCertStore::empty())
            .with_no_client_auth();
    let name = rustls::pki_types::ServerName::try_from("localhost").expect("a server name");
    let conn = rustls::ClientConnection::new(std::sync::Arc::new(config), name)
        .expect("a client connection");
    let client = BatchClient {
        link: Link::new(RemoteStream::new(rustls::StreamOwned::new(conn, tcp))),
        allowed: 0,
        backend: Backend::Gpu {
            adapter: "test".to_owned(),
        },
        next_batch_id: 1,
        outstanding: 0,
        last_event: Instant::now(),
        seen_event: false,
        zoning: false,
        credits: 8,
    };
    (client, far_end)
}

/// A batch over the request limit is refused by `send` with the numbers, before any byte
/// is written: the far end of the socket receives nothing, and the client's batch counters did
/// not move.
#[test]
fn send_refuses_an_over_size_batch_with_the_numbers_and_writes_nothing() {
    use std::io::Read as _;
    let (mut client, mut far_end) = client_on_a_loopback_socket();
    // 32 items of 4096 planes (the plane cap) outgrow the limit.
    let mut template = batch_item(pleochroma::optics::materials::GemMaterial::diamond());
    let first = template.scene.planes[0];
    template.scene.planes = vec![first; 4096];
    let items: Vec<BatchItem> = (1..=32_u32)
        .map(|item_id| BatchItem {
            item_id,
            ..template.clone()
        })
        .collect();
    let request = BatchRenderRequest {
        request_id: 1,
        reply: BatchReply::FinalPng,
        items: items.clone(),
    };
    let encoded = postcard::to_allocvec(&ClientMessage::BatchRenderRequest(Box::new(request)))
        .expect("the request encodes")
        .len();
    assert!(
        encoded > MAX_BATCH_REQUEST_BYTES,
        "the sample must outgrow the limit, got {encoded}"
    );

    let error = client.send(items).expect_err("an over-size batch");
    assert!(error.connection_is_intact(), "{error:?}");
    let RemoteError::RequestRefused(text) = error else {
        panic!("the batch is refused here: {error:?}");
    };
    assert!(text.contains(&encoded.to_string()), "{text}");
    assert!(
        text.contains(&MAX_BATCH_REQUEST_BYTES.to_string()),
        "{text}"
    );
    assert!(text.contains("32"), "{text}");
    assert_eq!(client.outstanding(), 0);
    assert_eq!(client.next_batch_id, 1);

    // Nothing reached the socket: the read times out (the client is still connected, so an end
    // of stream would mean it hung up, and bytes would mean it wrote).
    far_end
        .set_read_timeout(Some(Duration::from_millis(200)))
        .expect("a read timeout");
    let mut received = [0_u8; 64];
    let read = far_end.read(&mut received);
    assert!(
        matches!(
            &read,
            Err(e) if matches!(
                e.kind(),
                std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut
            )
        ),
        "the far end got {read:?}"
    );
}

/// A client that has dialled `worker`.
fn connected(worker: &WorkerSettings) -> BatchClient {
    let (stream, welcome) = connect_and_handshake(worker).expect("the handshake");
    BatchClient::over(stream, welcome).expect("connects")
}

/// `count` small items with the ids from 1.
fn small_items(count: usize) -> Vec<BatchItem> {
    (1_u32..)
        .take(count)
        .map(|item_id| BatchItem {
            item_id,
            ..batch_item(GemMaterial::diamond())
        })
        .collect()
}

#[test]
fn a_batch_is_written_as_the_bytes_that_were_measured() {
    let request = BatchRenderRequest {
        request_id: 1,
        reply: BatchReply::FinalPng,
        items: vec![batch_item(GemMaterial::diamond())],
    };
    let bytes = encode_batch(request.clone()).expect("the request encodes");
    let mut wire = Vec::new();
    write_control_frame(&mut wire, &bytes).expect("written");
    let message = ClientMessage::BatchRenderRequest(Box::new(request));
    let mut other = Vec::new();
    write_message(&mut other, &message).expect("written");
    assert_eq!(wire, other);
    let read: ClientMessage = read_control_message(&mut wire.as_slice()).expect("read back");
    assert_eq!(read, message);
}

#[test]
fn an_empty_and_a_too_long_batch_leave_the_connection_intact() {
    let (mut client, _far_end) = client_on_a_loopback_socket();
    for count in [0, MAX_BATCH_ITEMS + 1] {
        let error = client.send(small_items(count)).expect_err("refused");
        assert!(error.connection_is_intact(), "{error:?}");
        let expected = format!("a batch needs 1 to 32 items (got {count})");
        assert!(
            matches!(&error, RemoteError::RequestRefused(text) if *text == expected),
            "{error:?}"
        );
        assert_eq!(client.outstanding(), 0);
        assert_eq!(client.next_batch_id, 1);
    }

    let (read_tx, read_rx) = mpsc::channel();
    let peer = ScriptedPeer::start(
        |hello| {
            let backend = Backend::Gpu {
                adapter: "test".to_owned(),
            };
            let mut welcome = welcome_as(hello, backend, false);
            welcome.batch_credits = 32;
            welcome
        },
        move |_, stream| {
            let Ok(ClientMessage::BatchRenderRequest(request)) =
                read_control_message::<_, ClientMessage>(stream)
            else {
                panic!("a batch request");
            };
            read_tx.send(request.items.len()).expect("the test listens");
        },
    );
    let mut client = connected(peer.worker());
    assert_eq!(client.send(small_items(32)).expect("sends"), 1);
    assert_eq!(read_rx.recv_timeout(Duration::from_secs(20)), Ok(32));
}

#[test]
fn a_poll_without_a_wait_is_quiet_and_no_error() {
    let (mut client, _far_end) = client_on_a_loopback_socket();
    assert_eq!(client.poll(Duration::ZERO).expect("no error"), None);
}

/// The first connection's picture arrives in two halves; the second connection declares one
/// byte more than the bound of the batch.
#[test]
fn a_batch_picture_in_pieces_is_a_sign_of_life_and_arrives_whole() {
    const POLL: Duration = Duration::from_millis(100);
    let (more_tx, more_rx) = mpsc::channel::<()>();
    let more_rx = Mutex::new(more_rx);
    let peer = ScriptedPeer::start(
        |hello| {
            let backend = Backend::Gpu {
                adapter: "test".to_owned(),
            };
            let mut welcome = welcome_as(hello, backend, false);
            welcome.batch_credits = 8;
            welcome
        },
        move |number, stream| {
            let Ok(ClientMessage::BatchRenderRequest(request)) =
                read_control_message::<_, ClientMessage>(stream)
            else {
                panic!("a batch request");
            };
            let header = StreamEvent::BatchItemDone(BatchItemDoneHeader {
                request_id: request.request_id,
                item_id: 1,
                samples_done: 4,
                payload_len: if number == 0 { 100 } else { 66_305 },
                lost: LostLight::NONE,
            });
            write_control_message(stream, &header).expect("the header is written");
            if number == 0 {
                stream
                    .write_all(&100_u32.to_le_bytes())
                    .expect("the prefix is written");
                stream.write_all(&[7; 50]).expect("half is written");
                stream.flush().expect("half is sent");
                more_rx
                    .lock()
                    .expect("one script reads")
                    .recv()
                    .expect("the test signals");
                stream.write_all(&[7; 50]).expect("the rest is written");
            }
            stream.flush().expect("the reply is sent");
        },
    );

    let mut client = connected(peer.worker());
    client
        .send(vec![batch_item(GemMaterial::diamond())])
        .expect("sends");
    assert_eq!(client.allowed, 66_304);
    while !client.link.mid_payload() {
        assert_eq!(client.poll(POLL).expect("no poll fails"), None);
    }
    more_tx.send(()).expect("the script waits");
    let event = loop {
        if let Some(event) = client.poll(POLL).expect("no poll fails") {
            break event;
        }
    };
    assert_eq!(
        event,
        BatchEvent::ItemDone {
            batch_id: 1,
            item_id: 1,
            samples_done: 4,
            png: vec![7; 100],
            lost_light: false,
        }
    );

    let mut second = connected(peer.worker());
    second
        .send(vec![batch_item(GemMaterial::diamond())])
        .expect("sends");
    let error = loop {
        match second.poll(POLL) {
            Ok(None) => {}
            Ok(Some(event)) => panic!("the oversize picture was taken: {event:?}"),
            Err(error) => break error,
        }
    };
    assert!(
        matches!(
            error,
            RemoteError::Client(ClientError::Net(NetError::Framing(
                FramingError::FrameTooLarge {
                    len: 66_305,
                    max: 66_304
                }
            )))
        ),
        "{error:?}"
    );
    assert_eq!(peer.connections(), 2);
}
