//! Revoking a connected administrator, and the codes for monitors and administrators.

use super::{Fixture, admit, ask, fingerprint_of, status_of};
use crate::pki;
use pleochroma_net::{
    admin::{
        protocol::{AdminReply, AdminRequest},
        status::TokenId,
    },
    messages::PeerRole,
    tls::fingerprint,
};
use std::time::Duration;

#[test]
fn removing_an_administrator_closes_its_open_session() {
    let fx = Fixture::start(true, false);
    let first = fx.device("first", PeerRole::Admin);
    let second = fx.device("second", PeerRole::Admin);
    let mut gone = admit(fx.addr(), &first, PeerRole::Admin).expect("the first is admitted");
    let mut remover = admit(fx.addr(), &second, PeerRole::Admin).expect("the second is admitted");
    let mut seen = Vec::new();
    let mut other = Vec::new();
    status_of(&mut gone, &mut other);

    let revoke_reply = ask(
        &mut remover,
        &AdminRequest::Revoke {
            req_id: 1,
            fingerprint: fingerprint_of(&first),
        },
        &mut seen,
    );
    assert_eq!(revoke_reply, Ok(AdminReply::Done));

    // The first administrator's connection ends (it leaves the coordinator's table of live
    // connections); a new one is refused.
    let first_fp = pleochroma_net::tls::fingerprint_from_hex(&fingerprint_of(&first)).unwrap();
    assert!(
        crate::test_support::wait_for(Duration::from_secs(10), || fx
            .handle
            .control
            .table()
            .for_fingerprint(&first_fp)
            .is_empty()),
        "the removed administrator's connection must close"
    );
    assert!(admit(fx.addr(), &first, PeerRole::Admin).is_err());
    drop(gone);
}

#[test]
fn monitor_and_admin_codes_are_made_locally_only_while_remote_administration_is_on() {
    let off = Fixture::start(false, true);
    for role in [PeerRole::Monitor, PeerRole::Admin] {
        let error = off.handle.issue_token(role, "Wall").unwrap_err();
        assert!(error.contains("switched off"), "{error}");
    }
    // Everything else still works as it did.
    assert!(off.handle.issue_token(PeerRole::Viewer, "Phone").is_ok());
    // What this coordinator itself reports says that remote administration is off (the
    // status of the fixture, not of a fresh `minimal` status whose default proves nothing).
    assert!(!crate::control::status::status(&off.handle).remote_admin_enabled);

    let on = Fixture::start(true, true);
    for role in [PeerRole::Monitor, PeerRole::Admin] {
        let issued = on.handle.issue_token(role, "Wall").expect("a code is made");
        let link = pleochroma_net::pairing::PairingLink::parse(&issued.link).unwrap();
        assert_eq!(link.role, role);
        assert_eq!(
            link.enroll_port,
            on.handle.viewer_enroll_addr.unwrap().port()
        );
        assert_eq!(link.addrs, vec![on.addr()]);
        assert!(!format!("{issued:?}").contains(&issued.token));
        on.handle.cancel_token(issued.id);
    }
    assert!(crate::control::status::status(&on.handle).remote_admin_enabled);
}

#[test]
fn a_claimed_admin_code_opens_a_session_and_a_claimed_monitor_code_only_reads() {
    let fx = Fixture::start(true, true);
    let enroll_addr = fx
        .handle
        .viewer_enroll_addr
        .expect("the enrollment listener runs");

    for role in [PeerRole::Admin, PeerRole::Monitor] {
        let issued = fx
            .handle
            .issue_token(role, "Remote")
            .expect("a code is made");
        let outcome = pleochroma_net::enroll::claim_any(&issued.token, &[enroll_addr])
            .expect("the code claims");
        let bundle = fx
            .root
            .join(format!("claimed-{}", pki::role::role_name(role)));
        crate::enroll_client::write_bundle(&bundle, &outcome.bundle).unwrap();

        // The Common Name carries the role prefix and the certificate is on the role's list.
        let certs = pleochroma_net::tls::load_certs(&bundle.join(pki::CLIENT_CERT_FILE)).unwrap();
        assert_eq!(pki::role_of_certificate(&certs[0]).unwrap(), role);
        let list = pleochroma_net::tls::Allowlist::load(&pki::allowlist_in(&fx.pki, role)).unwrap();
        assert!(list.contains(&fingerprint(&certs[0])));

        let mut client = admit(fx.addr(), &bundle, role).expect("the claimed device is admitted");
        let mut seen = Vec::new();
        let status = status_of(&mut client, &mut seen);
        assert!(status.devices.iter().any(|d| d.role == role && d.online));

        let command = ask(
            &mut client,
            &AdminRequest::CancelToken {
                req_id: 2,
                id: TokenId(1),
            },
            &mut seen,
        );
        match role {
            PeerRole::Monitor => assert!(command.unwrap_err().is_denied()),
            _ => assert_eq!(command, Ok(AdminReply::Done)),
        }
    }
}
