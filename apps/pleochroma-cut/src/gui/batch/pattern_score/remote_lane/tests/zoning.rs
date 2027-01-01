//! A zoned material is scored as its zones through the remote lane.
//!
//! A zoned material serialises without its zones, so the request sends them ahead of itself. The
//! fake server below does what the worker does: it installs the zones it was sent on the
//! request's scene and measures that scene with the function the local scoring uses.
//!
//! The tests compare the zoning of the material the server measured with the client's, not the
//! figures: none of the scored figures reads the zones today (the geometric ones cannot, and the
//! region lightness tones the paths with the base tensor), so a zoned stone and its base score
//! alike and the figures cannot tell whether the zones arrived.

use super::*;
use crate::gui::batch::{
    remote_phases::tls_peer::TlsPeer,
    test_zoning::{unzoned_base, zoned_diamond},
};
use pleochroma::optics::zoning::ZonedAbsorption;
use pleochroma_net::messages::{ClientMessage, write_single_reply};
use std::{
    net::{TcpListener, TcpStream},
    thread::{self, JoinHandle},
};

/// A fake render server on a loopback socket: reads the zones (when sent) and the request,
/// measures the request's scene with the zones installed, answers, and returns the zoning of the
/// material it measured.
fn spawn_fake_server(listener: TcpListener) -> JoinHandle<Option<ZonedAbsorption>> {
    thread::Builder::new()
        .name("fake-pattern-server".to_string())
        .spawn(move || {
            let (mut connection, _) = listener.accept().expect("the client connects");
            let mut zones = None;
            let mut request = loop {
                let message: ClientMessage =
                    pleochroma_net::messages::read_control_message(&mut connection)
                        .expect("a client message");
                match message {
                    ClientMessage::ZoningPayload(payload) => zones = Some(*payload),
                    ClientMessage::PatternScore(request) => break *request,
                    other => panic!("unexpected message {other:?}"),
                }
            };
            if let Some(zones) = zones {
                assert_eq!(zones.request_id, request.request_id);
                zones
                    .attach_to_scene(&mut request.scene)
                    .expect("the zones fit the scene");
            }
            let scene = &request.scene;
            let finishes = facet_finishes_with_frosted(
                &scene.planes,
                scene.girdle_frosted,
                &scene.frosted_planes,
            );
            let stone = FinishedStone::new(
                StoneGeometry {
                    planes: &scene.planes,
                    tools: &scene.tools,
                },
                &finishes,
            );
            let measured = measure_stone(
                stone,
                &scene.material,
                request.tilt_rating_range_deg,
                Some(2),
                &never,
            )
            .expect("nothing cancelled the measurement");
            let table_up = table_up_of(stone, &scene.material);
            let reply = PatternScoreResponse::Scored(Box::new(result_of(
                request.request_id,
                &measured,
                table_up,
            )));
            write_single_reply(&mut connection, &reply).expect("the reply is written");
            request.scene.material.zoning
        })
        .expect("the fake server thread starts")
}

/// What the lane's exchange gets from the fake server for `material`, and the zoning of the
/// material the server measured.
fn remote_figures(material: &GemMaterial) -> (MeasuredFigures, Option<ZonedAbsorption>) {
    let (stone, _) = gated_brilliant();
    let request =
        pattern_score_request(9, &stone, material, TEST_RANGE_DEG).expect("aligned masts");
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = listener.local_addr().expect("its address");
    let server = spawn_fake_server(listener);
    let mut client = TcpStream::connect(address).expect("the fake server accepts");
    let far = std::time::Instant::now() + std::time::Duration::from_secs(3600);
    let attempt = watched(&never, far, |phases| {
        phases.adopt(&client);
        exchange(&mut client, true, &request, phases)
    })
    .expect("the watcher starts");
    let measured_zoning = server.join().expect("the fake server finished");
    let Attempt::Scored(result) = attempt else {
        panic!("the fake server's figures were not taken: {attempt:?}");
    };
    let figures = measured_from_result(&result).expect("a well formed tilt window");
    (figures, measured_zoning)
}

/// The figures the local scoring measures for the same stone in `material`.
fn local_figures(material: &GemMaterial) -> MeasuredFigures {
    let (stone, _) = gated_brilliant();
    let flat = stone.design.planes_from_solved(&stone.solved);
    let sensed = SensedStone::of(&stone.design, &stone.solved, &flat);
    measure_stone(sensed.finished(), material, TEST_RANGE_DEG, Some(2), &never)
        .expect("nothing cancelled the measurement")
}

/// The worker measures a zoned material with its zones (not the base material the
/// request alone carries), and the remote score is the local score of the zoned stone.
#[test]
fn a_zoned_material_is_measured_remotely_with_its_zones_and_as_it_is_locally() {
    let zoned = zoned_diamond();
    let (remote, measured_zoning) = remote_figures(&zoned);
    assert!(zoned.zoning.is_some(), "premise: the fixture is zoned");
    assert_eq!(
        measured_zoning, zoned.zoning,
        "the worker measured the material with the zones the client holds"
    );
    assert_eq!(remote, local_figures(&zoned), "remote and local agree");
}

/// The connect step hands the server's `WELCOME` zoning to the exchange: a zoned material goes
/// with its zones to a server that offers them and is not sent at all to one that does not.
/// Fails when a constant takes the place of `welcome.zoning`.
#[test]
fn the_servers_zoning_offer_decides_what_a_score_request_puts_on_the_wire() {
    let (stone, _) = gated_brilliant();
    let request =
        pattern_score_request(9, &stone, &zoned_diamond(), TEST_RANGE_DEG).expect("aligned masts");
    for (offers, expected) in [(true, vec!["zones", "pattern score"]), (false, Vec::new())] {
        let peer = TlsPeer::start(offers);
        let far = std::time::Instant::now() + std::time::Duration::from_secs(3600);
        let attempt = fetch_once(peer.worker(), &request, far, &never);
        assert!(matches!(attempt, Attempt::Failed { .. }), "{attempt:?}");
        assert_eq!(peer.received(), expected, "server offers zoning: {offers}");
    }
}

/// An unzoned material sends no zones at all.
#[test]
fn an_unzoned_material_sends_no_zones() {
    let (remote, measured_zoning) = remote_figures(&unzoned_base());
    assert_eq!(measured_zoning, None);
    assert_eq!(remote, local_figures(&unzoned_base()));
}
