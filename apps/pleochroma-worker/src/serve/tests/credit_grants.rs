//! The batch credits a viewer connection is granted at its handshake are held for the
//! connection's life: the router counts the connection among the holders of a share from the
//! `WELCOME` until the connection ends.

use crate::test_support::{
    FAST_LIVENESS, ServerFixture, WAIT,
    server::{tls_client, wait_for},
};
use pleochroma_net::{
    handshake,
    messages::{PeerRole, Welcome, read_message, write_message},
};
use std::{net::SocketAddr, path::Path};

/// A viewer that has said `HELLO` and holds its connection open; the `WELCOME` it was given.
fn viewer_welcomed(
    addr: SocketAddr,
    bundle: &Path,
) -> (
    rustls::StreamOwned<rustls::ClientConnection, std::net::TcpStream>,
    Welcome,
) {
    let mut client = tls_client(addr, bundle);
    write_message(&mut client, &handshake::local_hello()).expect("the HELLO is sent");
    let welcome: Welcome = read_message(&mut client).expect("the viewer is welcomed");
    (client, welcome)
}

/// A viewer connection that stays open counts as a holder of a share: the next viewer is granted
/// fewer credits. When it ends its share is given back: a viewer after that is granted the
/// first value again. Fails when the connection lets go of its grant right after the `WELCOME`
/// (the second viewer would get the whole share) or never lets go of it (the last probe would
/// stay divided).
#[test]
fn a_viewer_connection_holds_its_credit_grant_from_the_welcome_until_it_ends() {
    let fixture = ServerFixture::coordinator("credit-grants", FAST_LIVENESS);
    let bundle = fixture.bundle("holder", PeerRole::Viewer);
    let router = fixture
        .coordinator
        .as_ref()
        .and_then(|coordinator| coordinator.batches())
        .expect("a coordinator with a worker port has a batch router");

    let (first, welcome) = viewer_welcomed(fixture.viewer_addr, &bundle);
    let whole = welcome.batch_credits;
    assert!(whole > 0, "the first viewer is granted credits");

    let (second, welcome) = viewer_welcomed(fixture.viewer_addr, &bundle);
    assert!(
        welcome.batch_credits < whole,
        "the share of the viewer that is still connected was not counted: {} of {whole}",
        welcome.batch_credits
    );

    drop(second);
    drop(first);
    // A probe is a grant of its own, dropped at once; it reads the share a new connection gets.
    let share_is_back = || router.grant_credits().credits() == whole;
    assert!(
        wait_for(WAIT, share_is_back),
        "the grants of the ended connections were not given back"
    );
}
