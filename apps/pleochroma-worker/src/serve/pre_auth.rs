//! Admission of connections that have not finished authenticating: the one gate every accept
//! loop of the coordinator (viewer port, worker port and both enrollment ports) asks before it
//! starts a thread.
//!
//! A [`PreAuthGate`] holds two counts, checked in this order so one host can never take more than
//! its share of the wider one:
//!
//! 1. the per-source cap ([`PreAuthAddresses`], `--max-preauth-per-ip`): an IPv4 host counts by
//!    its address, an IPv6 host by its /64 prefix (a host owns a whole /64 and would otherwise
//!    connect from a fresh address every time);
//! 2. the global cap on bare connections in flight, which never exceeds what the process can
//!    hold in file descriptors ([`pending_cap`]).
//!
//! Both counts are released together when the [`PreAuthSlots`] go (the peer authenticated, or
//! the connection ended).

use super::limiter::{ConnectionLimiter, ConnectionSlot, PRE_AUTH_HANDSHAKE_MULTIPLIER};
use std::{
    collections::{HashMap, hash_map::Entry},
    fmt,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::{Arc, Mutex, OnceLock},
};

/// The part of the soft descriptor limit that connections which have not authenticated may
/// hold, per listener: one sixteenth. A pending connection holds two descriptors (its socket and
/// the clone the connection set keeps), four listeners share the limit, and authenticated
/// connections and the rest of the process need room too.
const PENDING_SHARE_DIVISOR: u64 = 16;

/// The key one peer is counted under: an IPv4 (or IPv4-mapped) address as it is, an IPv6
/// address by its /64 prefix, an unknown peer as the unspecified address.
pub(super) fn count_key(peer: Option<SocketAddr>) -> IpAddr {
    match peer.map_or(IpAddr::V4(Ipv4Addr::UNSPECIFIED), |p| p.ip().to_canonical()) {
        IpAddr::V6(address) => {
            let mut octets = address.octets();
            octets[8..].fill(0);
            IpAddr::V6(Ipv6Addr::from(octets))
        }
        v4 @ IpAddr::V4(_) => v4,
    }
}

/// Caps how many connections one source may have in flight that have not finished
/// authenticating (`--max-preauth-per-ip`).
///
/// Counts per source only, never pins a thread or a socket itself: the accept loop asks
/// [`Self::try_admit`] before spawning anything, and the returned [`AddressSlot`] is dropped
/// the moment the connection authenticates (or ends). A source is an IPv4 address (an
/// IPv4-mapped IPv6 peer counts as its IPv4 address) or an IPv6 /64 prefix; a peer whose address
/// is unknown shares the unspecified address's count.
#[derive(Debug, Clone)]
pub struct PreAuthAddresses {
    held: Arc<Mutex<HashMap<IpAddr, usize>>>,
    max: usize,
}

/// RAII handle for one [`PreAuthAddresses`] admission; releases it when dropped.
#[derive(Debug)]
pub struct AddressSlot {
    held: Arc<Mutex<HashMap<IpAddr, usize>>>,
    address: IpAddr,
}

impl PreAuthAddresses {
    /// A counter admitting at most `max` unauthenticated connections per source.
    #[must_use]
    pub fn new(max: usize) -> Self {
        Self {
            held: Arc::new(Mutex::new(HashMap::new())),
            max,
        }
    }

    /// Admits one more unauthenticated connection from `peer`.
    ///
    /// # Errors
    ///
    /// `Err(held)` with the number of unauthenticated connections `peer`'s source already has
    /// when that is the cap; nothing is counted then.
    pub fn try_admit(&self, peer: Option<SocketAddr>) -> Result<AddressSlot, usize> {
        let address = count_key(peer);
        let mut held = crate::blocks::lock::lock(&self.held);
        let count = held.get(&address).copied().unwrap_or(0);
        if count >= self.max {
            return Err(count);
        }
        held.insert(address, count + 1);
        drop(held);
        Ok(AddressSlot {
            held: Arc::clone(&self.held),
            address,
        })
    }
}

impl Drop for AddressSlot {
    fn drop(&mut self) {
        let mut held = crate::blocks::lock::lock(&self.held);
        if let Entry::Occupied(mut entry) = held.entry(self.address) {
            if *entry.get() <= 1 {
                entry.remove();
            } else {
                *entry.get_mut() -= 1;
            }
        }
    }
}

/// The soft limit on open file descriptors from the text of `/proc/self/limits`; `None` for
/// "unlimited" or text without the line.
fn soft_open_files(limits: &str) -> Option<u64> {
    let line = limits
        .lines()
        .find_map(|line| line.strip_prefix("Max open files"))?;
    let soft = line.split_whitespace().next()?;
    soft.parse().ok()
}

/// The soft descriptor limit of this process, read once. `None` where it cannot be read (only
/// Linux is asked) or when there is none.
fn descriptor_limit() -> Option<u64> {
    static LIMIT: OnceLock<Option<u64>> = OnceLock::new();
    *LIMIT.get_or_init(|| {
        std::fs::read_to_string("/proc/self/limits")
            .ok()
            .and_then(|text| soft_open_files(&text))
    })
}

/// `wanted` pending connections, but no more than this listener's share of `limit` descriptors
/// ([`PENDING_SHARE_DIVISOR`]); `wanted` itself without a limit.
#[must_use]
pub fn capped_pending(wanted: usize, limit: Option<u64>) -> usize {
    let Some(limit) = limit else {
        return wanted;
    };
    let share = usize::try_from(limit / PENDING_SHARE_DIVISOR).unwrap_or(usize::MAX);
    wanted.min(share.max(1))
}

/// [`capped_pending`] against this process's descriptor limit.
#[must_use]
pub fn pending_cap(wanted: usize) -> usize {
    capped_pending(wanted, descriptor_limit())
}

/// Why the gate refused a connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreAuthRefusal {
    /// The source already holds its share (the count it holds).
    Address(usize),
    /// Too many bare connections are in flight altogether.
    Global,
}

impl fmt::Display for PreAuthRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Address(held) => write!(
                f,
                "this address already has {held} connection(s) that have not finished \
                 authenticating (--max-preauth-per-ip)"
            ),
            Self::Global => f.write_str(
                "too many not-yet-authenticated connections in flight (see --max-connections)",
            ),
        }
    }
}

/// What a connection holds until it has authenticated: its source's share of the per-source
/// cap and one slot of the global pre-authentication cap. Dropping it releases both.
#[derive(Debug)]
pub struct PreAuthSlots {
    _address: AddressSlot,
    _global: ConnectionSlot,
}

/// The pre-authentication admission of one listener; see the module documentation.
///
/// Cloneable: the clones share the counts.
#[derive(Debug, Clone)]
pub struct PreAuthGate {
    addresses: PreAuthAddresses,
    global: ConnectionLimiter,
}

impl PreAuthGate {
    /// A gate admitting at most `per_source` connections per source and `in_flight` altogether.
    #[must_use]
    pub fn new(per_source: usize, in_flight: usize) -> Self {
        Self {
            addresses: PreAuthAddresses::new(per_source),
            global: ConnectionLimiter::new(in_flight),
        }
    }

    /// The gate of a listener whose authenticated connections are capped at `max_connections`:
    /// [`PRE_AUTH_HANDSHAKE_MULTIPLIER`] times that many may be in flight bare, but never more
    /// than the process has descriptors for ([`pending_cap`]).
    #[must_use]
    pub fn for_connections(per_source: usize, max_connections: usize) -> Self {
        Self::new(
            per_source,
            pending_cap(max_connections.saturating_mul(PRE_AUTH_HANDSHAKE_MULTIPLIER)),
        )
    }

    /// The gate of the viewer port and the worker port: `--max-preauth-per-ip` per source and
    /// `--max-connections` as the base of the in-flight cap. The enrollment listeners take the
    /// same per-source value ([`crate::enroll::EnrollConfig::with_pre_auth_per_ip`]).
    #[must_use]
    pub fn from_args(args: &crate::cli::ServeArgs) -> Self {
        Self::for_connections(args.max_preauth_per_ip, args.max_connections)
    }

    /// How many connections one source may have in flight that have not authenticated.
    #[must_use]
    pub const fn per_source(&self) -> usize {
        self.addresses.max
    }

    /// Admits one more connection from `peer`: its source first, so one source can never take
    /// more than its share of the global slots.
    ///
    /// # Errors
    ///
    /// Which of the two caps refused. Nothing is counted then.
    pub fn admit(&self, peer: Option<SocketAddr>) -> Result<PreAuthSlots, PreAuthRefusal> {
        let address = self
            .addresses
            .try_admit(peer)
            .map_err(PreAuthRefusal::Address)?;
        let global = self
            .global
            .try_acquire()
            .map_err(|_| PreAuthRefusal::Global)?;
        Ok(PreAuthSlots {
            _address: address,
            _global: global,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{
        PreAuthAddresses, PreAuthGate, PreAuthRefusal, capped_pending, pending_cap, soft_open_files,
    };
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

    fn peer(last: u8) -> SocketAddr {
        SocketAddr::new(IpAddr::V4(Ipv4Addr::new(10, 0, 0, last)), 40_000)
    }

    fn v6(address: &str) -> SocketAddr {
        let ip: Ipv6Addr = address.parse().expect("a literal IPv6 address");
        SocketAddr::new(IpAddr::V6(ip), 40_000)
    }

    #[test]
    fn admits_up_to_the_cap_refuses_the_next_and_a_release_frees_one() {
        let counter = PreAuthAddresses::new(2);
        let first = counter
            .try_admit(Some(peer(1)))
            .expect("1st is under the cap");
        let _second = counter
            .try_admit(Some(peer(1)))
            .expect("2nd is exactly at the cap");
        assert_eq!(
            counter
                .try_admit(Some(peer(1)))
                .expect_err("3rd is over the cap"),
            2,
            "the refusal reports how many the address already holds"
        );

        drop(first);
        let _third = counter
            .try_admit(Some(peer(1)))
            .expect("a slot freed by drop can be taken again");
        counter
            .try_admit(Some(peer(1)))
            .expect_err("back at the cap after the re-admission");
    }

    #[test]
    fn addresses_are_counted_independently_and_the_map_empties_again() {
        let counter = PreAuthAddresses::new(1);
        let a = counter.try_admit(Some(peer(1))).unwrap();
        let b = counter
            .try_admit(Some(peer(2)))
            .expect("another address has its own count");
        counter.try_admit(Some(peer(1))).unwrap_err();
        drop((a, b));
        assert!(counter.held.lock().unwrap().is_empty());
    }

    #[test]
    fn an_ipv4_mapped_ipv6_peer_counts_as_its_ipv4_address() {
        let counter = PreAuthAddresses::new(1);
        let _v4 = counter.try_admit(Some(peer(7))).unwrap();
        let mapped = Ipv4Addr::new(10, 0, 0, 7).to_ipv6_mapped();
        let via_v6 = Some(SocketAddr::new(IpAddr::V6(mapped), 40_001));
        counter
            .try_admit(via_v6)
            .expect_err("the mapped form is the same address");
        let other = Some(SocketAddr::new(IpAddr::V6(Ipv6Addr::LOCALHOST), 40_002));
        counter
            .try_admit(other)
            .expect("a different address is admitted");
    }

    /// Peers without a known address share one allowance (carried over from the enrollment
    /// listener's former `PeerSlots` tests).
    #[test]
    fn peers_without_an_address_share_one_allowance() {
        let counter = PreAuthAddresses::new(1);
        let _unknown = counter.try_admit(None).expect("the first unknown peer");
        counter
            .try_admit(None)
            .expect_err("the second unknown peer shares the allowance");
    }

    #[test]
    fn a_refused_attempt_counts_for_nothing() {
        let counter = PreAuthAddresses::new(1);
        let held = counter.try_admit(Some(peer(3))).unwrap();
        for _ in 0..5 {
            counter.try_admit(Some(peer(3))).unwrap_err();
        }
        drop(held);
        counter
            .try_admit(Some(peer(3)))
            .expect("refusals never leaked a count");
    }

    /// A host that owns a /64 and connects from a fresh address each time is one source,
    /// so the per-source cap holds against it; another /64 is another source.
    #[test]
    fn an_ipv6_host_is_counted_by_its_64_prefix() {
        let counter = PreAuthAddresses::new(2);
        let _first = counter.try_admit(Some(v6("2001:db8:1:2::1"))).unwrap();
        let _second = counter
            .try_admit(Some(v6("2001:db8:1:2:aaaa:bbbb:cccc:dddd")))
            .unwrap();
        assert_eq!(
            counter
                .try_admit(Some(v6("2001:db8:1:2:1234::99")))
                .expect_err("a third address of the same /64 is over the cap"),
            2
        );
        counter
            .try_admit(Some(v6("2001:db8:1:3::1")))
            .expect("the next /64 is another source");
    }

    /// An IPv4 host still counts by its own address, not by a prefix.
    #[test]
    fn neighbouring_ipv4_addresses_are_separate_sources() {
        let counter = PreAuthAddresses::new(1);
        let _a = counter.try_admit(Some(peer(1))).unwrap();
        counter
            .try_admit(Some(peer(2)))
            .expect("10.0.0.2 is not 10.0.0.1");
    }

    /// The one gate asks the source first and the global cap second; a refusal by
    /// either counts for nothing.
    #[test]
    fn the_gate_checks_the_source_then_the_global_cap_and_releases_both_together() {
        let gate = PreAuthGate::new(2, 3);
        let a = gate.admit(Some(peer(1))).expect("1st");
        let _b = gate.admit(Some(peer(1))).expect("2nd of the same source");
        assert_eq!(
            gate.admit(Some(peer(1))).expect_err("source cap"),
            PreAuthRefusal::Address(2)
        );
        let _c = gate.admit(Some(peer(2))).expect("3rd, another source");
        assert_eq!(
            gate.admit(Some(peer(3))).expect_err("global cap"),
            PreAuthRefusal::Global
        );
        // The refusal by the global cap did not leave a count on the source.
        drop(a);
        let _d = gate
            .admit(Some(peer(3)))
            .expect("a freed slot is taken, and peer 3 holds nothing from its refusal");
    }

    /// The global cap never exceeds the listener's share of the descriptor limit.
    #[test]
    fn the_pending_cap_follows_the_descriptor_limit() {
        assert_eq!(capped_pending(256, None), 256, "no limit, no cap");
        assert_eq!(capped_pending(256, Some(1024)), 64, "1024 / 16");
        assert_eq!(
            capped_pending(256, Some(1_048_576)),
            256,
            "a high limit keeps the wish"
        );
        assert_eq!(capped_pending(256, Some(3)), 1, "never zero");
        assert!(pending_cap(256) <= 256);
    }

    /// The gate a listener is built with takes its in-flight cap through the descriptor limit,
    /// not from the connection count alone.
    #[test]
    fn the_gate_of_a_listener_caps_its_in_flight_connections_by_the_descriptor_limit() {
        let gate = PreAuthGate::for_connections(2, usize::MAX);
        assert_eq!(gate.global.max(), pending_cap(usize::MAX));
        assert!(
            cfg!(not(target_os = "linux")) || gate.global.max() < usize::MAX,
            "a Linux process has a descriptor limit"
        );
    }

    /// `--max-preauth-per-ip 1` on the worker port of a running coordinator: the first silent
    /// connection is held as not yet authenticated, the second from the same address is closed
    /// by the server at once. Fails when the worker port's accept loop skips the gate or its
    /// gate ignores the setting.
    #[cfg(feature = "worker")]
    #[test]
    fn the_worker_port_closes_a_silent_connection_over_the_per_source_cap() {
        use crate::test_support::{FAST_LIVENESS, ServerFixture, server::connect_client};
        use std::io::{ErrorKind, Read};

        let fixture = ServerFixture::coordinator_with("worker-port-cap", FAST_LIVENESS, |args| {
            args.max_preauth_per_ip = 1;
        });
        let addr = fixture
            .current_worker_addr()
            .expect("the worker port is open");
        let held = connect_client(addr);
        let mut over = connect_client(addr);
        let mut byte = [0_u8; 1];
        match over.read(&mut byte) {
            Ok(0) => {}
            Err(error)
                if matches!(
                    error.kind(),
                    ErrorKind::ConnectionReset | ErrorKind::ConnectionAborted
                ) => {}
            other => panic!("the excess connection was not closed: {other:?}"),
        }
        held.set_nonblocking(true).expect("a non-blocking peek");
        assert!(
            matches!(held.peek(&mut byte), Err(e) if e.kind() == ErrorKind::WouldBlock),
            "the first connection is still held"
        );
    }

    /// The limit is read from the line of `/proc/self/limits`.
    #[test]
    fn the_soft_open_files_limit_is_read_from_the_limits_text() {
        let text = "Limit                     Soft Limit           Hard Limit           Units\n\
                    Max open files            1024                 524288               files\n";
        assert_eq!(soft_open_files(text), Some(1024));
        assert_eq!(
            soft_open_files(
                "Max open files            unlimited            unlimited            files\n"
            ),
            None
        );
        assert_eq!(
            soft_open_files("Max cpu time  unlimited unlimited seconds\n"),
            None
        );
    }
}
