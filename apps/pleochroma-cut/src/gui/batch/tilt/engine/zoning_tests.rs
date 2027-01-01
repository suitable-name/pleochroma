//! A zoned material is swept as its zones, through the remote lane as through the local one
//! (a zoned material).
//!
//! A zoned material serialises without its zones, so the request sends them ahead of itself. The
//! fake server below does what the worker does: it installs the zones it was sent on the
//! request's scene and sweeps that scene with the same function the local lane uses.
//!
//! The tests compare the zoning of the material the server swept with the client's, not the
//! curves: brilliance, extinction and windowing are geometric, so a zoned stone and its base give
//! the same curves and the curves cannot tell whether the zones arrived.

use super::{
    outcome::FetchEnd,
    sweep::{
        compute_tilt_curves_locally, exchange_tilt_curves, fetch_tilt_curves_remote,
        tilt_curves_request,
    },
};
use crate::gui::batch::{
    remote_peer::Shortfall,
    remote_phases::tls_peer::TlsPeer,
    test_zoning::{unzoned_base, zoned_diamond},
};
use pleochroma::{
    color::metrics::FinishedStone,
    geometry::{cuts::StandardGemCuts, facet_finishes_with_frosted, tool::StoneGeometry},
    optics::{materials::GemMaterial, zoning::ZonedAbsorption},
};
use pleochroma_net::messages::{
    AxisTiltCurves, ClientMessage, TiltCurvesResponse, TiltCurvesResult, read_control_message,
    write_single_reply,
};
use pleochroma_vault::model::tilt_curves::TiltPerformanceCurves;
use std::{
    net::{TcpListener, TcpStream},
    sync::atomic::AtomicBool,
    thread,
};

/// A fake render server on a loopback socket: reads the zones (when sent) and the request,
/// sweeps the request's scene with its zones installed, answers, and returns the zoning of the
/// material it swept.
fn spawn_fake_server(listener: TcpListener) -> thread::JoinHandle<Option<ZonedAbsorption>> {
    thread::Builder::new()
        .name("fake-tilt-server".to_string())
        .spawn(move || {
            let (mut connection, _) = listener.accept().expect("the client connects");
            let mut zones = None;
            let mut request = loop {
                let message: ClientMessage =
                    read_control_message(&mut connection).expect("a client message");
                match message {
                    ClientMessage::ZoningPayload(payload) => zones = Some(*payload),
                    ClientMessage::TiltCurvesRequest(request) => break *request,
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
            let curves = compute_tilt_curves_locally(
                FinishedStone::new(
                    StoneGeometry {
                        planes: &scene.planes,
                        tools: &scene.tools,
                    },
                    &finishes,
                ),
                &scene.material,
                &AtomicBool::new(false),
            )
            .expect("the stone has planes");
            let axes = curves.axes.map(|axis| {
                AxisTiltCurves::from_arrays(
                    axis.brilliance_pct,
                    axis.extinction_pct,
                    axis.windowing_pct,
                )
            });
            let reply = TiltCurvesResponse::Curves(Box::new(TiltCurvesResult {
                request_id: request.request_id,
                axes,
            }));
            write_single_reply(&mut connection, &reply).expect("the reply is written");
            request.scene.material.zoning
        })
        .expect("the fake server thread starts")
}

/// The curves the remote lane gets from the fake server for `material`, and the zoning of the
/// material the server swept.
pub(super) fn remote_curves(
    material: &GemMaterial,
) -> (
    Result<TiltPerformanceCurves, Shortfall>,
    Option<ZonedAbsorption>,
) {
    let planes = StandardGemCuts::standard_round_brilliant();
    let request = tilt_curves_request(StoneGeometry::planes_only(&planes), &[], material);
    let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
    let address = listener.local_addr().expect("its address");
    let server = spawn_fake_server(listener);
    let mut client = TcpStream::connect(address).expect("the fake server accepts");
    let curves = exchange_tilt_curves(&mut client, &request, true);
    (curves, server.join().expect("the fake server finished"))
}

/// The local lane's curves of the same stone in `material`.
fn local_curves(material: &GemMaterial) -> TiltPerformanceCurves {
    let planes = StandardGemCuts::standard_round_brilliant();
    compute_tilt_curves_locally(
        FinishedStone::polished(StoneGeometry::planes_only(&planes)),
        material,
        &AtomicBool::new(false),
    )
    .expect("the stone has planes")
}

/// The worker sweeps a zoned material with its zones (not the base material the request
/// alone carries), and the remote curves are the local lane's curves of the zoned stone.
#[test]
fn a_zoned_material_is_swept_remotely_with_its_zones_and_as_it_is_locally() {
    let zoned = zoned_diamond();
    let (remote, swept_zoning) = remote_curves(&zoned);
    assert!(zoned.zoning.is_some(), "premise: the fixture is zoned");
    assert_eq!(
        swept_zoning, zoned.zoning,
        "the worker swept the material with the zones the client holds"
    );
    let remote = remote.expect("the fake server answered");
    assert_eq!(remote, local_curves(&zoned), "remote and local agree");
}

/// The connect step hands the server's `WELCOME` zoning to the exchange: a zoned material goes
/// with its zones to a server that offers them and is not sent at all to one that does not.
/// Fails when a constant takes the place of `welcome.zoning`.
#[test]
fn the_servers_zoning_offer_decides_what_a_tilt_request_puts_on_the_wire() {
    let planes = StandardGemCuts::standard_round_brilliant();
    for (offers, expected) in [(true, vec!["zones", "tilt curves"]), (false, Vec::new())] {
        let peer = TlsPeer::start(offers);
        let fetched = fetch_tilt_curves_remote(
            peer.worker(),
            StoneGeometry::planes_only(&planes),
            &[],
            &zoned_diamond(),
            &AtomicBool::new(false),
        );
        if offers {
            assert!(
                matches!(
                    &fetched,
                    Err(FetchEnd::Short(Shortfall::Lost(why)))
                        if why.starts_with("no usable reply: ")
                ),
                "{fetched:?}"
            );
        } else {
            assert_eq!(
                fetched,
                Err(FetchEnd::Short(Shortfall::Refused(
                    "the coordinator cannot take a material with color zones".into()
                )))
            );
        }
        assert_eq!(peer.received(), expected, "server offers zoning: {offers}");
    }
}

/// A `WELCOME` without render capacity ends the fetch before the request.
#[test]
fn a_coordinator_without_render_capacity_is_sent_nothing() {
    let planes = StandardGemCuts::standard_round_brilliant();
    let peer = TlsPeer::start_as(true, false);
    let fetched = fetch_tilt_curves_remote(
        peer.worker(),
        StoneGeometry::planes_only(&planes),
        &[],
        &GemMaterial::diamond(),
        &AtomicBool::new(false),
    );
    assert_eq!(fetched, Err(FetchEnd::Short(Shortfall::no_capacity())));
    assert_eq!(peer.received(), Vec::<&str>::new());
}

/// An unzoned material sends no zones at all.
#[test]
fn an_unzoned_material_sends_no_zones_for_its_curves() {
    let (remote, swept_zoning) = remote_curves(&unzoned_base());
    assert_eq!(swept_zoning, None);
    assert_eq!(
        remote.expect("the fake server answered"),
        local_curves(&unzoned_base())
    );
}
