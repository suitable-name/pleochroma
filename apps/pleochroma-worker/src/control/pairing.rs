//! Pairing codes of the control API: making one ([`ControlState::issue`]), cancelling it, and
//! the event thread's work on them (claims and expiry).
//!
//! # Events
//!
//! A small background thread (see [`super::state`]) forwards the registries' [`ClaimEvent`]s as
//! [`CoordinatorEvent::TokenClaimed`] (with the id of the code that was used, when this API
//! issued it) and reports pairing codes that ran out unused as
//! [`CoordinatorEvent::TokenExpired`].
//!
//! # Secrets
//!
//! A code and a pairing link exist only in the returned [`IssuedToken`] (whose `Debug` hides
//! them). Nothing here logs or puts one into an error message or an event.

use super::{
    devices::clean_device_name,
    state::{ControlState, Inner},
    status::{configured_display_name, unix_seconds},
};
use crate::{
    enroll::{ClaimEvent, TokenId as EnrollTokenId, clean_enrollment_name},
    pki,
};
use pleochroma_net::{
    admin::status::{CoordinatorEvent, IssuedToken, TokenId, UnixSeconds},
    messages::PeerRole,
    netinfo::{LanAddress, lan_ipv4},
    pairing::{MAX_ADDRS, MAX_NAME_BYTES, PairingLink},
    tls::fingerprint_to_hex,
};
use std::{
    net::{IpAddr, SocketAddr},
    sync::atomic::Ordering,
    time::{Duration, Instant, SystemTime},
};

/// Name used for a new device when the caller gives none.
const DEFAULT_DEVICE_NAME: &str = "New device";

/// The enrollment side (viewer or worker listener) whose registry a code for `role` is made
/// by: monitor and admin codes belong to the viewer registry.
const fn registry_side(role: PeerRole) -> PeerRole {
    match role {
        PeerRole::Monitor | PeerRole::Admin => PeerRole::Viewer,
        PeerRole::Viewer | PeerRole::Worker => role,
    }
}

/// One issued, not yet claimed pairing code, as the control layer tracks it.
pub(super) struct TokenRecord {
    pub(super) id: TokenId,
    /// The role the code is for: it decides which enrollment registry holds the code.
    pub(super) role: PeerRole,
    pub(super) enroll_id: EnrollTokenId,
    pub(super) expires: Instant,
    /// The name the new device will get (shown in the pending list; never the secret).
    pub(super) name: String,
    /// When the code stops working, in unix seconds.
    pub(super) expires_unix: UnixSeconds,
}

impl Inner {
    /// Forwards `claims` (each with the side of the registry that sent it) and reports codes
    /// that ran out before `now`. Run by the event thread; separate so tests can drive it.
    ///
    /// A code that ran out is also removed from its enrollment registry, so the key and the
    /// certificate minted for it are wiped now and not at the next pairing.
    pub(super) fn pump_once(&self, claims: Vec<(PeerRole, ClaimEvent)>, now: Instant) {
        for (side, claim) in claims {
            // The retained record names the code; a claim of a code that was not issued
            // through this API has none.
            let claimed_id = {
                let mut tokens = self.lock_tokens();
                let found = tokens
                    .iter()
                    .position(|record| {
                        registry_side(record.role) == side && record.enroll_id == claim.id
                    })
                    .map(|index| tokens.remove(index).id);
                drop(tokens);
                found
            };
            self.hub.publish(&CoordinatorEvent::TokenClaimed {
                id: claimed_id,
                role: claim.role,
                fingerprint: fingerprint_to_hex(&claim.fingerprint),
                peer: claim.peer,
            });
        }
        let expired: Vec<TokenRecord> = {
            let mut tokens = self.lock_tokens();
            let (gone, kept): (Vec<TokenRecord>, Vec<TokenRecord>) = std::mem::take(&mut *tokens)
                .into_iter()
                .partition(|record| record.expires <= now);
            *tokens = kept;
            gone
        };
        for record in expired {
            if let Some(registry) = self.registry_slot(record.role) {
                registry.remove(record.enroll_id);
            }
            self.hub
                .publish(&CoordinatorEvent::TokenExpired { id: record.id });
        }
    }
}

/// The addresses a pairing code of one role points a new device to: the role's connection
/// port and its enrollment port. A role without both cannot pair, so the two are never
/// passed apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PairingEndpoint {
    /// The bound address of the role's connection port.
    pub serve: SocketAddr,
    /// The bound address of the role's enrollment port.
    pub enroll: SocketAddr,
}

impl ControlState {
    /// Makes a pairing code for a `role` device and the link that carries it.
    ///
    /// `endpoint` holds the bound addresses of the role's connection port and enrollment
    /// port; it is `None` when the role has none here (for example render computers while
    /// the coordinator takes none).
    ///
    /// The device's name is made unique: a name that a listed device or a pending code
    /// already uses gets the lowest unused number appended ("Garage 2"), because the
    /// certificate fingerprint, not the name, identifies a device.
    ///
    /// # Errors
    ///
    /// A plain sentence naming the real cause when the role cannot pair here (no TLS, pairing
    /// turned off, no pairing port for the role, a monitor or admin code while remote
    /// administration is off), when there is no address to put in the link, or when the
    /// certificate could not be made.
    ///
    /// Monitor and admin codes are made here only for the coordinator's own computer: the
    /// remote session's permission table refuses them (`crate::admin`).
    pub fn issue(
        &self,
        role: PeerRole,
        default_name: &str,
        endpoint: Option<PairingEndpoint>,
    ) -> Result<IssuedToken, String> {
        let inner = &self.inner;
        if matches!(role, PeerRole::Monitor | PeerRole::Admin) && !inner.parts.remote_admin {
            return Err(
                "Remote administration is switched off. Switch it on in Settings first, then make the code."
                    .to_string(),
            );
        }
        let Some(pki_dir) = inner.parts.pki_dir.as_deref() else {
            return Err(
                "Pairing is not available: this coordinator runs without encryption (no certificate folder)."
                    .to_string(),
            );
        };
        let Some(registry) = inner.registry_slot(role) else {
            return Err(no_port_sentence(role));
        };
        if registry.is_closed() {
            return Err(
                "Pairing is turned off. Switch it on in Settings first, then make the code."
                    .to_string(),
            );
        }
        let Some(PairingEndpoint { serve, enroll }) = endpoint else {
            return Err(no_port_sentence(role));
        };
        let addrs = link_addresses(serve, &lan_ipv4());
        if addrs.is_empty() {
            return Err(
                "This computer has no network address to put in a pairing link.".to_string(),
            );
        }
        let wanted =
            clean_device_name(default_name).unwrap_or_else(|| DEFAULT_DEVICE_NAME.to_string());
        let name = unused_name(&wanted, &self.names_in_use());
        let issued = registry
            .issue_for_role(pki_dir, &name, role)
            .map_err(|error| error.to_string())?;
        // Read now, so a rename in the settings shows on the next code without a restart.
        let coordinator_name = configured_display_name();
        let built = PairingLink::new(
            role,
            fit_link_name(&coordinator_name),
            addrs,
            enroll.port(),
            issued.token.clone(),
        )
        .build();
        let link = match built {
            Ok(link) => link,
            Err(error) => {
                registry.remove(issued.id);
                return Err(error.to_string());
            }
        };

        let expires_at = SystemTime::now() + Duration::from_secs(issued.expires_in_secs);
        let expires_unix = unix_seconds(expires_at);
        let id = TokenId(inner.next_token.fetch_add(1, Ordering::Relaxed));
        inner.lock_tokens().push(TokenRecord {
            id,
            role,
            enroll_id: issued.id,
            expires: Instant::now() + Duration::from_secs(issued.expires_in_secs),
            name: name.clone(),
            expires_unix,
        });
        inner.wake_pump();
        inner.hub.publish(&CoordinatorEvent::TokenIssued {
            id,
            role,
            name: name.clone(),
            expires: expires_unix,
        });
        // The remaining lifetime is counted from the code just issued: the reply is written
        // right after, so no coordinator clock leaves the process.
        Ok(IssuedToken {
            id,
            token: issued.token,
            link,
            name,
            expires_in_secs: issued.expires_in_secs,
        })
    }

    /// Cancels a pairing code that has not been used. Does nothing for a code that was
    /// claimed, expired or already cancelled.
    pub fn cancel(&self, id: TokenId) {
        let inner = &self.inner;
        let record = {
            let mut tokens = inner.lock_tokens();
            tokens
                .iter()
                .position(|record| record.id == id)
                .map(|index| tokens.remove(index))
        };
        let Some(record) = record else {
            return;
        };
        inner.wake_pump();
        let removed = inner
            .registry_for(record.role)
            .is_some_and(|registry| registry.remove(record.enroll_id));
        if removed {
            inner.hub.publish(&CoordinatorEvent::TokenCancelled { id });
        }
    }

    /// The names a new device must not take: the listed devices and the pending codes.
    fn names_in_use(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .listed_devices()
            .into_iter()
            .map(|device| device.name)
            .collect();
        names.extend(
            self.inner
                .lock_tokens()
                .iter()
                .map(|record| record.name.clone()),
        );
        names
    }
}

/// The refusal for a role that has no enrollment listener or no port here.
fn no_port_sentence(role: PeerRole) -> String {
    if role == PeerRole::Worker {
        "This coordinator takes no render computers, so there is nothing to pair. Switch \"Accept render computers\" on first."
            .to_string()
    } else {
        format!(
            "This coordinator has no pairing port for a {}.",
            pki::role::role_name(role)
        )
    }
}

/// `name`, or `name N` with the lowest `N` from 2 up that no name of `taken` uses (letter case
/// is ignored). A name that already ends in a number ("Render computer 2") is numbered on, never
/// extended ("Render computer 3", not "Render computer 2 2"). The result stays within
/// [`MAX_NAME_BYTES`].
fn unused_name(name: &str, taken: &[String]) -> String {
    let used = |candidate: &str| taken.iter().any(|t| t.eq_ignore_ascii_case(candidate));
    if !used(name) {
        return name.to_owned();
    }
    let stem = name
        .rsplit_once(' ')
        .filter(|(stem, number)| {
            !stem.is_empty() && !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit())
        })
        .map_or(name, |(stem, _)| stem);
    // Room for " 4294967295", so the number never gets cut off.
    let base = truncate_bytes(stem, MAX_NAME_BYTES.saturating_sub(11));
    (2_u32..=u32::MAX)
        .map(|number| format!("{base} {number}"))
        .find(|candidate| !used(candidate))
        .unwrap_or_else(|| name.to_owned())
}

/// The addresses a pairing link offers for the connection port `serve`.
///
/// A port bound to one IPv4 address offers just that address. A port bound to every address
/// offers this computer's physical LAN addresses, default route first (at most
/// [`MAX_ADDRS`]), or the virtual ones when there is no physical one. A specific IPv6 bind
/// offers nothing (links are IPv4 only).
#[must_use]
pub fn link_addresses(serve: SocketAddr, lan: &[LanAddress]) -> Vec<SocketAddr> {
    match serve.ip() {
        IpAddr::V4(ip) if !ip.is_unspecified() => {
            vec![SocketAddr::new(IpAddr::V4(ip), serve.port())]
        }
        IpAddr::V6(ip) if !ip.is_unspecified() => Vec::new(),
        _ => {
            let physical: Vec<&LanAddress> = lan.iter().filter(|a| !a.virtual_adapter).collect();
            let chosen: Vec<&LanAddress> = if physical.is_empty() {
                lan.iter().collect()
            } else {
                physical
            };
            chosen
                .into_iter()
                .take(MAX_ADDRS)
                .map(|a| SocketAddr::new(IpAddr::V4(a.addr), serve.port()))
                .collect()
        }
    }
}

/// The coordinator name as a link accepts it: the one enrollment name rule
/// ([`clean_enrollment_name`]: no control characters, `#` and line breaks made harmless, at most
/// [`MAX_NAME_BYTES`] bytes), never empty.
fn fit_link_name(name: &str) -> String {
    let cleaned = clean_enrollment_name(name);
    if cleaned.is_empty() {
        "Pleochroma".to_string()
    } else {
        cleaned
    }
}

/// `text` cut to at most `max` bytes on a character boundary.
pub(super) fn truncate_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].trim_end()
}

#[cfg(test)]
mod tests {
    use super::{MAX_NAME_BYTES, PairingEndpoint, fit_link_name, link_addresses, unused_name};
    use crate::{
        control::state::{ControlParts, ControlState},
        enroll::EnrollRegistry,
        pki,
        test_support::TempDir,
    };
    use pleochroma_net::{
        admin::status::{CoordinatorEvent, PendingToken, TokenId},
        messages::PeerRole,
        netinfo::LanAddress,
        pairing::PairingLink,
        tls::append_to_allowlist,
    };
    use std::{
        net::{Ipv4Addr, SocketAddr},
        path::PathBuf,
        sync::Arc,
    };

    fn state(dir: Option<PathBuf>, allowlists: Vec<PathBuf>, with_workers: bool) -> ControlState {
        ControlState::new(ControlParts {
            pki_dir: dir,
            viewer_registry: Some(Arc::new(EnrollRegistry::new())),
            worker_registry: with_workers
                .then(|| Arc::new(EnrollRegistry::for_role(PeerRole::Worker))),
            allowlists,
            remote_admin: false,
        })
    }

    /// A state with remote administration on: the viewer registry has the monitor and admin
    /// allowlists of `dir` registered (what `serve` does under `--allow-remote-admin`).
    fn admin_state(dir: &std::path::Path) -> (ControlState, Arc<EnrollRegistry>) {
        let registry = Arc::new(EnrollRegistry::new());
        registry.register_allowlist(PeerRole::Monitor, pki::monitor_allowlist_in(dir));
        registry.register_allowlist(PeerRole::Admin, pki::admin_allowlist_in(dir));
        let control = ControlState::new(ControlParts {
            pki_dir: Some(dir.to_path_buf()),
            viewer_registry: Some(Arc::clone(&registry)),
            worker_registry: None,
            allowlists: Vec::new(),
            remote_admin: true,
        });
        (control, registry)
    }

    fn lan(addr: [u8; 4], default_route: bool, virtual_adapter: bool) -> LanAddress {
        LanAddress {
            addr: Ipv4Addr::from(addr),
            interface: "x".to_string(),
            default_route,
            virtual_adapter,
        }
    }

    /// The endpoint a role at `serve_port` points to: the enrollment port is the next one.
    fn addresses(serve_port: u16) -> PairingEndpoint {
        PairingEndpoint {
            serve: SocketAddr::from(([127, 0, 0, 1], serve_port)),
            enroll: SocketAddr::from(([127, 0, 0, 1], serve_port + 1)),
        }
    }

    #[test]
    fn two_coordinators_do_not_issue_the_same_first_token_id() {
        let dir = TempDir::new("first-ids");
        pki::init(dir.path()).unwrap();
        let first = state(Some(dir.path().to_path_buf()), Vec::new(), false);
        let second = state(Some(dir.path().to_path_buf()), Vec::new(), false);
        let endpoint = addresses(7878);
        let a = first.issue(PeerRole::Viewer, "A", Some(endpoint)).unwrap();
        let b = second.issue(PeerRole::Viewer, "B", Some(endpoint)).unwrap();
        assert_ne!(a.id, b.id, "a bare id would name both coordinators' codes");
    }

    #[test]
    fn issue_then_cancel_reports_both_and_a_second_cancel_is_silent() {
        let dir = TempDir::new("issue");
        pki::init(dir.path()).unwrap();
        let control = state(Some(dir.path().to_path_buf()), Vec::new(), false);
        let events = control.events();
        let endpoint = addresses(7878);
        let serve = endpoint.serve;

        let issued = control
            .issue(PeerRole::Viewer, "Attic", Some(endpoint))
            .unwrap();
        assert_eq!(
            issued.expires_in_secs,
            crate::enroll::TOKEN_TTL_SECS,
            "the reply carries the remaining lifetime, not a point in time"
        );
        assert_eq!(issued.name, "Attic", "the reply carries the stored name");
        let debug = format!("{issued:?}");
        assert!(!debug.contains(&issued.token), "{debug}");
        assert!(!debug.contains(&issued.link), "{debug}");

        let link = PairingLink::parse(&issued.link).unwrap();
        assert_eq!(link.role, PeerRole::Viewer);
        assert_eq!(link.addrs, vec![serve]);
        assert_eq!(link.enroll_port, 7879);
        assert_eq!(link.token(), issued.token);
        assert_eq!(
            link.name,
            super::fit_link_name(&super::configured_display_name()),
            "the link carries the configured name, read when the code is made"
        );

        assert!(matches!(
            events.try_recv().unwrap(),
            CoordinatorEvent::TokenIssued { id, role: PeerRole::Viewer, name, .. }
                if id == issued.id && name == "Attic"
        ));
        control.cancel(issued.id);
        assert_eq!(
            events.try_recv().unwrap(),
            CoordinatorEvent::TokenCancelled { id: issued.id }
        );
        control.cancel(issued.id);
        assert!(events.try_recv().is_err(), "a second cancel does nothing");
    }

    #[test]
    fn issue_refuses_what_cannot_pair() {
        let dir = TempDir::new("refuse");
        pki::init(dir.path()).unwrap();
        let control = state(Some(dir.path().to_path_buf()), Vec::new(), false);
        let endpoint = Some(addresses(7880));
        // No worker registry, and the monitor and admin roles need remote administration.
        for role in [PeerRole::Worker, PeerRole::Monitor, PeerRole::Admin] {
            assert!(control.issue(role, "x", endpoint).is_err(), "{role:?}");
        }
        let off = control.issue(PeerRole::Admin, "x", endpoint).unwrap_err();
        assert!(off.contains("switched off"), "{off}");
        // No pairing port.
        assert!(control.issue(PeerRole::Viewer, "x", None).is_err());
        // No certificate folder.
        let bare = state(None, Vec::new(), false);
        assert!(bare.issue(PeerRole::Viewer, "x", endpoint).is_err());
    }

    /// The refusal names the real cause, and a render-computer code with no worker
    /// side does not claim that encryption or pairing is off.
    #[test]
    fn a_refusal_names_the_real_cause() {
        let dir = TempDir::new("causes");
        pki::init(dir.path()).unwrap();
        let endpoint = Some(addresses(7880));

        // TLS on, pairing on, no worker side (--no-workers).
        let control = state(Some(dir.path().to_path_buf()), Vec::new(), false);
        let no_workers = control
            .issue(PeerRole::Worker, "Rig", endpoint)
            .unwrap_err();
        assert!(
            no_workers.contains("takes no render computers"),
            "{no_workers}"
        );
        assert!(!no_workers.contains("without encryption"), "{no_workers}");
        assert!(!no_workers.contains("turned off"), "{no_workers}");

        // A viewer code with no endpoint says there is no pairing port.
        let no_port = control.issue(PeerRole::Viewer, "Tab", None).unwrap_err();
        assert!(no_port.contains("no pairing port for a"), "{no_port}");

        // No certificate folder: no encryption.
        let bare = state(None, Vec::new(), false);
        let plain = bare.issue(PeerRole::Viewer, "Tab", endpoint).unwrap_err();
        assert!(plain.contains("without encryption"), "{plain}");

        // Pairing switched off on a registry that exists.
        let registry = Arc::new(EnrollRegistry::new());
        let off = ControlState::new(ControlParts {
            pki_dir: Some(dir.path().to_path_buf()),
            viewer_registry: Some(Arc::clone(&registry)),
            worker_registry: None,
            allowlists: Vec::new(),
            remote_admin: false,
        });
        registry.close();
        let closed = off.issue(PeerRole::Viewer, "Tab", endpoint).unwrap_err();
        assert!(closed.contains("Pairing is turned off"), "{closed}");
    }

    #[test]
    fn a_worker_code_uses_the_worker_ports() {
        let dir = TempDir::new("worker");
        pki::init(dir.path()).unwrap();
        let control = state(Some(dir.path().to_path_buf()), Vec::new(), true);
        let endpoint = addresses(7880);
        let issued = control
            .issue(PeerRole::Worker, "Garage", Some(endpoint))
            .unwrap();
        let link = PairingLink::parse(&issued.link).unwrap();
        assert_eq!(link.role, PeerRole::Worker);
        assert_eq!(link.addrs, vec![endpoint.serve]);
        assert_eq!(link.enroll_port, 7881);
    }

    #[test]
    fn monitor_and_admin_codes_use_the_viewer_ports_while_remote_administration_is_on() {
        let dir = TempDir::new("admin-codes");
        pki::init(dir.path()).unwrap();
        let (control, _registry) = admin_state(dir.path());
        let events = control.events();
        let endpoint = addresses(7878);

        for role in [PeerRole::Monitor, PeerRole::Admin] {
            let issued = control.issue(role, "Wall", Some(endpoint)).unwrap();
            let link = PairingLink::parse(&issued.link).unwrap();
            assert_eq!(link.role, role);
            assert_eq!(link.addrs, vec![endpoint.serve]);
            assert_eq!(link.enroll_port, 7879);
            let debug = format!("{issued:?}");
            assert!(!debug.contains(&issued.token), "{debug}");

            let pending = control.pending_tokens();
            assert_eq!(pending.len(), 1);
            assert_eq!((pending[0].role, pending[0].name.as_str()), (role, "Wall"));
            assert!(matches!(
                events.try_recv().unwrap(),
                CoordinatorEvent::TokenIssued { id, role: issued_role, .. }
                    if id == issued.id && issued_role == role
            ));

            control.cancel(issued.id);
            assert_eq!(
                events.try_recv().unwrap(),
                CoordinatorEvent::TokenCancelled { id: issued.id }
            );
            assert_eq!(control.pending_tokens(), [] as [PendingToken; 0]);
        }
    }

    /// Two computers can carry one name: a pairing whose name is in use, on a list or
    /// in a pending code, gets the lowest unused number appended.
    #[test]
    fn a_name_in_use_gets_the_lowest_unused_number_appended() {
        let dir = TempDir::new("unique-names");
        pki::init(dir.path()).unwrap();
        let list = dir.join("allowlist-viewers.txt");
        append_to_allowlist(&list, &[3; 32], "Attic").unwrap();
        append_to_allowlist(&list, &[4; 32], "attic 2").unwrap();
        let control = state(Some(dir.path().to_path_buf()), vec![list], false);
        let endpoint = addresses(7890);

        let issue = |name: &str| {
            let issued = control
                .issue(PeerRole::Viewer, name, Some(endpoint))
                .unwrap();
            issued.name.clone()
        };
        assert_eq!(issue("Garage"), "Garage", "a free name stays as it is");
        assert_eq!(
            issue("Attic"),
            "Attic 3",
            "Attic and attic 2 are listed: the lowest unused number is 3"
        );
        assert_eq!(issue("Garage"), "Garage 2", "a pending code holds its name");
        assert_eq!(issue("Garage"), "Garage 3");
    }

    #[test]
    fn unused_names_keep_within_the_name_limit() {
        let long = "n".repeat(pleochroma_net::pairing::MAX_NAME_BYTES);
        let next = unused_name(&long, std::slice::from_ref(&long));
        assert!(
            next.len() <= pleochroma_net::pairing::MAX_NAME_BYTES,
            "{next}"
        );
        assert!(next.ends_with(" 2"), "{next}");
        assert_eq!(unused_name("Rig", &[]), "Rig");
    }

    /// A default name that carries a number is numbered on, never extended with a second one.
    #[test]
    fn a_numbered_name_in_use_is_numbered_on_not_extended() {
        let taken = |names: &[&str]| names.iter().map(|n| (*n).to_owned()).collect::<Vec<_>>();
        assert_eq!(
            unused_name("Render computer 2", &taken(&["Render computer 2"])),
            "Render computer 3"
        );
        assert_eq!(
            unused_name(
                "Render computer",
                &taken(&["Render computer", "Render computer 2"])
            ),
            "Render computer 3"
        );
        assert_eq!(
            unused_name(
                "Render computer 2",
                &taken(&["Render computer 2", "render computer 3"])
            ),
            "Render computer 4"
        );
        assert_eq!(
            unused_name("2", &taken(&["2"])),
            "2 2",
            "a bare number is the name"
        );
    }

    #[test]
    fn pending_tokens_list_unused_codes_without_their_secrets() {
        let dir = TempDir::new("pending");
        pki::init(dir.path()).unwrap();
        let control = state(Some(dir.path().to_path_buf()), Vec::new(), false);
        let endpoint = addresses(7890);
        assert_eq!(control.pending_tokens(), [] as [PendingToken; 0]);

        let issued = control
            .issue(PeerRole::Viewer, "Attic", Some(endpoint))
            .unwrap();
        let pending = control.pending_tokens();
        assert_eq!(pending.len(), 1);
        assert_eq!(pending[0].id, issued.id);
        assert_eq!(pending[0].role, PeerRole::Viewer);
        assert_eq!(pending[0].name, "Attic");
        assert!(pending[0].expires > crate::control::status::unix_now());
        let text = format!("{pending:?}");
        assert!(!text.contains(&issued.token), "{text}");

        control.cancel(issued.id);
        assert_eq!(control.pending_tokens(), [] as [PendingToken; 0]);
    }

    #[test]
    fn link_addresses_follow_the_bind_address() {
        let list = [
            lan([192, 168, 178, 20], true, false),
            lan([172, 17, 0, 1], false, true),
            lan([10, 0, 0, 5], false, false),
        ];
        let any: SocketAddr = "0.0.0.0:7878".parse().unwrap();
        assert_eq!(
            link_addresses(any, &list),
            vec![
                "192.168.178.20:7878".parse::<SocketAddr>().unwrap(),
                "10.0.0.5:7878".parse().unwrap()
            ],
            "physical only, default route first"
        );
        let only_virtual = [lan([172, 17, 0, 1], false, true)];
        assert_eq!(link_addresses(any, &only_virtual).len(), 1);
        assert_eq!(link_addresses(any, &[]), [] as [SocketAddr; 0]);

        let many: Vec<LanAddress> = (1..=5).map(|n| lan([10, 0, 0, n], false, false)).collect();
        assert_eq!(link_addresses(any, &many).len(), 3);

        let specific: SocketAddr = "192.168.1.9:7878".parse().unwrap();
        assert_eq!(link_addresses(specific, &list), vec![specific]);
        let v6: SocketAddr = "[::1]:7878".parse().unwrap();
        assert_eq!(link_addresses(v6, &list), [] as [SocketAddr; 0]);
        let v6_any: SocketAddr = "[::]:7878".parse().unwrap();
        assert_eq!(link_addresses(v6_any, &list).len(), 2);
    }

    #[test]
    fn link_names_are_fitted() {
        assert_eq!(fit_link_name("   "), "Pleochroma");
        assert_eq!(fit_link_name("Studio\u{7}"), "Studio");
        assert_eq!(fit_link_name(&"é".repeat(100)).len(), MAX_NAME_BYTES);
    }

    /// A link's coordinator name follows the one enrollment name rule, as a device name and an
    /// enrollment name do: `\r`, `\n` and `#` become `_`, other control characters go, and the
    /// result is cut on a character boundary. Fails if the link keeps a rule of its own.
    #[test]
    fn a_link_name_follows_the_enrollment_name_rule() {
        for raw in [
            "  Attic\r\n# x  ",
            "At\u{7}tic",
            "Studio\n",
            "tab\tname",
            "# comment",
            &"é".repeat(100),
        ] {
            assert_eq!(
                fit_link_name(raw),
                crate::enroll::clean_enrollment_name(raw),
                "{raw:?}"
            );
        }
        assert_eq!(
            fit_link_name(" \t "),
            "Pleochroma",
            "an empty name has a fallback"
        );
    }

    #[test]
    fn every_events_call_gets_its_own_receiver() {
        let control = state(None, Vec::new(), false);
        let first = control.events();
        let second = control.events();
        control
            .hub()
            .publish(&CoordinatorEvent::TokenExpired { id: TokenId(3) });
        assert!(first.try_recv().is_ok());
        assert!(second.try_recv().is_ok());
        drop(first);
        control
            .hub()
            .publish(&CoordinatorEvent::TokenExpired { id: TokenId(4) });
        assert!(second.try_recv().is_ok());
        assert_eq!(control.hub().subscriber_count(), 1);
        assert_eq!(
            second.take_lagged(),
            None,
            "a reader that keeps up is not told of a gap"
        );
    }
}
