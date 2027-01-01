//! What the status says about the network: the listening addresses, this computer's LAN
//! addresses, and the warnings (unsafe configuration, the operating system's firewall and
//! network profile).
//!
//! The operating-system probes can take up to three seconds, so they run on a thread of their
//! own and the snapshot uses their last answer ([`ProbeCache`]).

use super::ServeInfo;
use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    control::devices::ListedDevice,
    serve::ServeCore,
};
use pleochroma_net::{
    admin::status::ListenAddresses,
    netinfo::{LanAddress, lan_ipv4},
};
use std::{
    sync::Mutex,
    time::{Duration, Instant},
};

/// The warning the Devices page's red banner reads while any client certificate is accepted.
pub const ANY_CERTIFICATE_WARNING: &str = "Any client certificate is accepted";

/// The warning while connections are not encrypted (`--insecure-no-tls`, headless only).
pub const NO_ENCRYPTION_WARNING: &str = "Encryption is off: connections are plain text";

/// How long the operating-system probe answer is reused.
const PROBE_TTL: Duration = Duration::from_secs(30);

/// The last answer of a slow probe, refreshed on a thread of its own.
struct ProbeState {
    warnings: Vec<String>,
    taken: Option<Instant>,
    ports: Vec<u16>,
    running: bool,
}

/// A probe whose answer is cached and recomputed in the background.
struct ProbeCache {
    state: Mutex<ProbeState>,
}

impl ProbeCache {
    const fn new() -> Self {
        Self {
            state: Mutex::new(ProbeState {
                warnings: Vec::new(),
                taken: None,
                ports: Vec::new(),
                running: false,
            }),
        }
    }

    /// The warnings of the last finished probe (empty before the first one ends). When the
    /// answer is older than [`PROBE_TTL`], or was taken for other ports, a new probe starts on
    /// a background thread; this call never waits for it.
    fn get(&'static self, ports: &[u16], probe: fn(&[u16]) -> Vec<String>) -> Vec<String> {
        self.get_with(ports, probe, &SystemThreads)
    }

    /// [`Self::get`] with the step that starts the probe's thread as a parameter.
    fn get_with<S: ThreadStarter>(
        &'static self,
        ports: &[u16],
        probe: fn(&[u16]) -> Vec<String>,
        starter: &S,
    ) -> Vec<String> {
        let (answer, start) = {
            let mut state = crate::blocks::lock::lock(&self.state);
            let outdated =
                state.taken.is_none_or(|taken| taken.elapsed() > PROBE_TTL) || state.ports != ports;
            let start = outdated && !state.running;
            if start {
                state.running = true;
            }
            // An answer taken for other ports says nothing about these ports.
            let answer = if state.ports == ports {
                state.warnings.clone()
            } else {
                Vec::new()
            };
            (answer, start)
        };
        if start {
            let ports = ports.to_vec();
            let spawned = starter.start("network-probe", move || {
                // Clears `running` also when the probe panics, so the cache never freezes.
                let _running = RunningGuard(self);
                let warnings = probe(&ports);
                let mut state = crate::blocks::lock::lock(&self.state);
                state.warnings = warnings;
                state.taken = Some(Instant::now());
                state.ports = ports;
            });
            if spawned.is_err() {
                crate::blocks::lock::lock(&self.state).running = false;
            }
        }
        answer
    }
}

/// Clears [`ProbeState::running`] when the probe thread ends, by return or by panic.
struct RunningGuard(&'static ProbeCache);

impl Drop for RunningGuard {
    fn drop(&mut self) {
        crate::blocks::lock::lock(&self.0.state).running = false;
    }
}

/// The firewall and network-profile warnings of the operating system for `ports`. Blocks for
/// up to three seconds: only [`ProbeCache`] calls it, on its own thread.
fn probe_network(ports: &[u16]) -> Vec<String> {
    #[cfg(any(windows, target_os = "macos", target_os = "linux"))]
    {
        crate::platform::network_warnings(
            crate::platform::firewall_state(ports),
            crate::platform::network_profile(),
            ports,
        )
    }
    #[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
    {
        let _ = ports;
        Vec::new()
    }
}

/// The cached network probe.
static NETWORK: ProbeCache = ProbeCache::new();

/// The LAN addresses as display text, default route first: the physical adapters' addresses,
/// or every address when there is no physical one.
#[must_use]
pub fn lan_strings(lan: &[LanAddress]) -> Vec<String> {
    let physical: Vec<&LanAddress> = lan.iter().filter(|a| !a.virtual_adapter).collect();
    let chosen: Vec<&LanAddress> = if physical.is_empty() {
        lan.iter().collect()
    } else {
        physical
    };
    chosen.into_iter().map(|a| a.addr.to_string()).collect()
}

/// The LAN addresses of this computer, as [`lan_strings`] shows them. Scanned on every call:
/// the status refresher builds a snapshot once a second and every reader shares it.
fn lan_display() -> Vec<String> {
    lan_strings(&lan_ipv4())
}

/// The warnings for the Overview: what is unsafe about the configuration, then the operating
/// system's `network` warnings.
#[must_use]
pub fn warnings(info: &ServeInfo, network: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    if info.access.trust_any_certificate {
        out.push(ANY_CERTIFICATE_WARNING.to_owned());
    }
    if !info.access.encrypted {
        out.push(NO_ENCRYPTION_WARNING.to_owned());
    }
    out.extend(network);
    out
}

/// Warns, in plain words, about paired devices whose certificate ends soon or has ended.
///
/// Soon means within [`crate::certs::watch::RENEW_BEFORE`] of `now`. The end is the one recorded
/// on the allowlist line when the certificate was issued ([`ListedDevice::not_after`]); a line
/// without one (written before ends were recorded, or by hand) gives no warning, because its end
/// is not known.
#[must_use]
pub fn client_certificate_warnings(
    devices: &[ListedDevice],
    now: time::OffsetDateTime,
) -> Vec<String> {
    let mut ended: Vec<&str> = Vec::new();
    let mut soon: Vec<(time::OffsetDateTime, &str)> = Vec::new();
    for device in devices {
        let Some(end) = device
            .not_after
            .and_then(|seconds| time::OffsetDateTime::from_unix_timestamp(seconds).ok())
        else {
            continue;
        };
        if end <= now {
            ended.push(&device.name);
        } else if end - now <= crate::certs::watch::RENEW_BEFORE {
            soon.push((end, &device.name));
        }
    }
    soon.sort();
    let mut warnings = Vec::new();
    if !ended.is_empty() {
        let (subject, verb) = if ended.len() == 1 {
            ("certificate", "it can no longer connect")
        } else {
            ("certificates", "they can no longer connect")
        };
        warnings.push(format!(
            "The {subject} of {} ended: {verb}. Pair the device again.",
            name_list(&ended)
        ));
    }
    if let Some((first, _)) = soon.first() {
        let names: Vec<&str> = soon.iter().map(|(_, name)| *name).collect();
        let date = first.date();
        warnings.push(if names.len() == 1 {
            format!(
                "The certificate of {} ends on {date}. After that the device can no longer \
                 connect; pair it again before then.",
                name_list(&names)
            )
        } else {
            format!(
                "The certificates of {} end from {date} on. After that those devices can no \
                 longer connect; pair them again before then.",
                name_list(&names)
            )
        });
    }
    warnings
}

/// "A", "A and B", "A, B and C" or "A, B, C and 2 more".
fn name_list(names: &[&str]) -> String {
    let shown = &names[..names.len().min(3)];
    let rest = names.len() - shown.len();
    match (shown.split_last(), rest) {
        (None, _) => String::new(),
        (Some((only, [])), _) => (*only).to_owned(),
        (Some((last, head)), 0) => format!("{} and {last}", head.join(", ")),
        (Some(_), rest) => format!("{} and {rest} more", shown.join(", ")),
    }
}

/// Warns, in plain words, when the certificate authority in `ca` ends soon.
///
/// Soon means within [`crate::certs::watch::RENEW_BEFORE`] of `now` (or has ended): every paired
/// device stops working then, and only a new authority and new pairing helps. A file that cannot
/// be read gives no warning here (the start-up checks name that).
///
/// Only the authority is checked here: a paired device's certificate is checked by
/// [`client_certificate_warnings`], and the coordinator's own certificate is renewed by the
/// address watch.
#[must_use]
pub fn certificate_warnings(
    ca: Option<&std::path::Path>,
    now: time::OffsetDateTime,
) -> Vec<String> {
    let Some(ca) = ca else {
        return Vec::new();
    };
    let Some(end) = pleochroma_net::tls::load_certs(ca)
        .ok()
        .and_then(|chain| chain.first().map(|der| der.as_ref().to_vec()))
        .and_then(|der| crate::pki::role::certificate_not_after(&der).ok())
    else {
        return Vec::new();
    };
    if end - now > crate::certs::watch::RENEW_BEFORE {
        return Vec::new();
    }
    let date = end.date();
    if end <= now {
        vec![format!(
            "The coordinator's certificate authority ended on {date}. Paired devices can no longer \
             connect; make a new authority and pair the devices again."
        )]
    } else {
        vec![format!(
            "The coordinator's certificate authority ends on {date}. After that no paired device can \
             connect; make a new authority and pair the devices again before then."
        )]
    }
}

/// The listening addresses of a started coordinator.
#[must_use]
pub fn listen_addresses(handle: &ServeCore) -> ListenAddresses {
    ListenAddresses {
        viewer: Some(handle.viewer_addr),
        viewer_enroll: handle.current_viewer_enroll_addr(),
        worker: handle.current_worker_addr(),
        worker_enroll: handle.current_worker_enroll_addr(),
        lan: lan_display(),
    }
}

/// The TCP ports this coordinator listens on (for the firewall hint).
fn listen_ports(addresses: &ListenAddresses) -> Vec<u16> {
    [
        addresses.viewer,
        addresses.viewer_enroll,
        addresses.worker,
        addresses.worker_enroll,
    ]
    .into_iter()
    .flatten()
    .map(|addr| addr.port())
    .collect()
}

/// The network warnings, only for a coordinator that other computers can reach.
pub(super) fn network_warnings_for(addresses: &ListenAddresses) -> Vec<String> {
    let reachable = addresses
        .viewer
        .is_some_and(|addr| !addr.ip().is_loopback());
    if reachable {
        NETWORK.get(&listen_ports(addresses), probe_network)
    } else {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        ListenAddresses, ProbeCache, SystemThreads, ThreadStarter, lan_strings, listen_ports,
        network_warnings_for,
    };
    use crate::blocks::thread_start::{InlineThreads, RefusingThreads};
    use pleochroma_net::netinfo::LanAddress;
    use std::sync::{Condvar, Mutex, mpsc};

    #[test]
    fn lan_addresses_list_physical_adapters_first_and_virtual_only_as_a_fallback() {
        let lan = |a: [u8; 4], virtual_adapter: bool| LanAddress {
            addr: std::net::Ipv4Addr::from(a),
            interface: "x".to_owned(),
            default_route: false,
            virtual_adapter,
        };
        let mixed = [lan([192, 168, 178, 20], false), lan([172, 17, 0, 1], true)];
        assert_eq!(lan_strings(&mixed), vec!["192.168.178.20".to_owned()]);
        let only_virtual = [lan([172, 17, 0, 1], true)];
        assert_eq!(lan_strings(&only_virtual), vec!["172.17.0.1".to_owned()]);
        assert_eq!(lan_strings(&[]), [] as [String; 0]);
    }

    /// Real threads, and a wait for each one's end that polls nothing: the end is sent over a
    /// channel after the thread's body has returned.
    #[derive(Default)]
    struct WatchedThreads {
        ends: Mutex<Vec<mpsc::Receiver<()>>>,
    }

    impl WatchedThreads {
        fn wait_all(&self) {
            let ends: Vec<_> = self.ends.lock().unwrap().drain(..).collect();
            for end in ends {
                end.recv().expect("the probe thread ends");
            }
        }
    }

    impl ThreadStarter for WatchedThreads {
        fn start<T, F>(&self, name: &str, body: F) -> std::io::Result<std::thread::JoinHandle<T>>
        where
            F: FnOnce() -> T + Send + 'static,
            T: Send + 'static,
        {
            let (ended, end) = mpsc::channel();
            self.ends.lock().unwrap().push(end);
            SystemThreads.start(name, move || {
                let result = body();
                let _ = ended.send(());
                result
            })
        }
    }

    /// The probe is held at a gate until the test opens it. The first call returns while the
    /// probe is still held, so it did not wait for it; no clock is read and nothing is polled.
    #[test]
    fn the_probe_runs_in_the_background_and_its_answer_is_cached() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        static GATE: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());
        static CACHE: ProbeCache = ProbeCache::new();
        fn gated_probe(ports: &[u16]) -> Vec<String> {
            CALLS.fetch_add(1, Ordering::SeqCst);
            let (lock, opened) = &GATE;
            let mut open = lock.lock().unwrap();
            while !*open {
                open = opened.wait(open).unwrap();
            }
            drop(open);
            vec![format!("ports {ports:?}")]
        }

        let threads = WatchedThreads::default();
        let first = CACHE.get_with(&[7878, 7880], gated_probe, &threads);
        assert!(
            first.is_empty(),
            "the first call returns while the probe is still held at the gate"
        );
        {
            let (lock, opened) = &GATE;
            *lock.lock().unwrap() = true;
            opened.notify_all();
        }
        threads.wait_all();

        let answer = CACHE.get_with(&[7878, 7880], gated_probe, &threads);
        assert_eq!(answer, vec!["ports [7878, 7880]".to_owned()]);
        assert_eq!(CACHE.get_with(&[7878, 7880], gated_probe, &threads), answer);
        assert_eq!(CALLS.load(Ordering::SeqCst), 1, "a fresh answer is reused");
    }

    fn ports_probe(ports: &[u16]) -> Vec<String> {
        vec![format!("ports {ports:?}")]
    }

    /// The answer taken for other ports is not shown for new ports (it would name the
    /// wrong port numbers). The probe starts inline, so the order is fixed.
    #[test]
    fn an_answer_for_other_ports_is_not_shown_for_new_ports() {
        static CACHE: ProbeCache = ProbeCache::new();
        let now = InlineThreads;
        assert!(
            CACHE.get_with(&[1], ports_probe, &now).is_empty(),
            "the first call"
        );
        assert_eq!(
            CACHE.get_with(&[1], ports_probe, &now),
            vec!["ports [1]".to_owned()]
        );
        assert!(
            CACHE.get_with(&[2], ports_probe, &now).is_empty(),
            "the old ports' warning must not be shown for the new ports"
        );
        assert_eq!(
            CACHE.get_with(&[2], ports_probe, &now),
            vec!["ports [2]".to_owned()]
        );
    }

    /// A probe that panics does not leave the cache "running" for good.
    #[test]
    fn a_panicking_probe_does_not_freeze_the_cache() {
        static CACHE: ProbeCache = ProbeCache::new();
        fn panicking_probe(_: &[u16]) -> Vec<String> {
            panic!("the probe failed on purpose");
        }
        let now = InlineThreads;
        let crashed = std::panic::catch_unwind(|| CACHE.get_with(&[5], panicking_probe, &now));
        assert!(crashed.is_err(), "the probe panicked inside its thread");
        assert!(
            CACHE.get_with(&[5], ports_probe, &now).is_empty(),
            "a new probe starts: the cache was not left running"
        );
        assert_eq!(
            CACHE.get_with(&[5], ports_probe, &now),
            vec!["ports [5]".to_owned()]
        );
    }

    /// A probe whose thread the system refuses does not leave the cache "running" either.
    #[test]
    fn a_refused_probe_thread_does_not_freeze_the_cache() {
        static CACHE: ProbeCache = ProbeCache::new();
        let refusing = RefusingThreads::first(1);
        assert_eq!(
            CACHE.get_with(&[6], ports_probe, &refusing),
            [] as [String; 0]
        );
        let now = InlineThreads;
        assert_eq!(CACHE.get_with(&[6], ports_probe, &now), [] as [String; 0]);
        assert_eq!(
            CACHE.get_with(&[6], ports_probe, &now),
            vec!["ports [6]".to_owned()]
        );
    }

    #[test]
    fn listen_ports_skip_closed_listeners() {
        let addresses = ListenAddresses {
            viewer: Some("0.0.0.0:7878".parse().unwrap()),
            viewer_enroll: Some("0.0.0.0:7879".parse().unwrap()),
            worker: None,
            worker_enroll: None,
            lan: Vec::new(),
        };
        assert_eq!(listen_ports(&addresses), vec![7878, 7879]);
        let loopback = ListenAddresses {
            viewer: Some("127.0.0.1:7878".parse().unwrap()),
            ..ListenAddresses::default()
        };
        assert!(
            network_warnings_for(&loopback).is_empty(),
            "loopback needs no firewall hint"
        );
    }
}
