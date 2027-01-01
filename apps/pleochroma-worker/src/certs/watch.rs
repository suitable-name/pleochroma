//! The address watch: a new server certificate when the LAN addresses change.
//!
//! [`AddressWatch`] reads the machine's LAN IPv4 addresses
//! ([`pleochroma_net::netinfo::lan_ipv4`]) once before [`AddressWatch::start`] returns, so a
//! certificate that needs a reissue is complete (certificate and key) by then, and again every
//! [`WATCH_INTERVAL`] (10 seconds) on the watch thread. When the served certificate lacks
//! an address the machine has now (Wi-Fi to Ethernet, a new network, a VPN that becomes the
//! only adapter), or ends within [`RENEW_BEFORE`] while a later end is possible (a certificate
//! never ends after its CA), it mints a new server certificate with
//! the same CA and swaps it into the [`SwappableCert`]. An address that only leaves, or
//! returns to one the certificate lists, reissues nothing. Listeners keep running and
//! established connections are not touched.
//!
//! The decision logic lives in [`CertificateRefresh::check`], which takes the address list
//! as an argument, so tests drive it without real interfaces. A machine with no usable LAN
//! address at all keeps its current certificate.

use super::{
    ServerFiles, SwappableCert, certificate_lan_addresses, certificate_lists_addresses,
    issue_server_certificate, load_certified_key,
};
use crate::{
    blocks::thread_start::{SystemThreads, ThreadStarter},
    control::shutdown::Latch,
};
use pleochroma_net::netinfo::{self, LanAddress};
use std::{
    net::Ipv4Addr,
    sync::{
        Arc, Mutex,
        mpsc::{self, RecvTimeoutError, Sender},
    },
    thread::JoinHandle,
    time::{Duration, Instant},
};

/// How often the watch reads the LAN addresses.
pub const WATCH_INTERVAL: Duration = Duration::from_secs(10);

/// What a certificate swap reports to the hook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CertificateSwap {
    /// The LAN addresses the computer has now (never includes `127.0.0.1`); the served
    /// certificate lists all of them.
    pub addresses: Vec<Ipv4Addr>,
    /// Whether a new certificate was swapped in; false when only the address set changed and
    /// the served certificate already listed everything.
    pub certificate_replaced: bool,
}

/// The hook called after every swap. Runs on the watch thread, except for the first check,
/// which runs on the thread that calls [`AddressWatch::start`]; it must not block.
pub type SwapHook = Arc<dyn Fn(&CertificateSwap) + Send + Sync>;

/// A hook that runs `base`, then announces the new addresses again through `announcer`.
///
/// The watch itself works without an announcer: pass the plain hook when discovery is
/// off, and only wrap it when [`pleochroma_net::discovery::announce`] was called. A failed
/// re-announcement is logged and never stops the swap.
#[must_use]
pub fn announcing_hook(
    base: SwapHook,
    announcer: Arc<pleochroma_net::discovery::Announcer>,
) -> SwapHook {
    Arc::new(move |swap| {
        base(swap);
        if let Err(e) = announcer.update_addresses(&swap.addresses) {
            tracing::warn!("pleochroma-worker: could not announce the new addresses: {e}");
        }
    })
}

/// A running network announcement, as the Announce switch and the certificate swap hook see it.
///
/// The real one is the mDNS [`pleochroma_net::discovery::Announcer`] (its goodbye goes out when
/// it drops); a test puts its own here, so no multicast packet is sent.
pub trait Announcement: Send {
    /// Announces the LAN addresses again.
    ///
    /// # Errors
    ///
    /// A message when the announcement could not be updated.
    fn update_addresses(&self, addresses: &[Ipv4Addr]) -> Result<(), String>;
}

impl Announcement for pleochroma_net::discovery::Announcer {
    fn update_addresses(&self, addresses: &[Ipv4Addr]) -> Result<(), String> {
        Self::update_addresses(self, addresses)
    }
}

/// The network announcement of a running coordinator, which the "Announce" switch starts and
/// stops: `None` while nothing is announced. Dropping the announcement stops it.
pub type AnnouncerSlot = Arc<Mutex<Option<Box<dyn Announcement>>>>;

/// Starts an announcement for the CA file (its fingerprint goes in the record) and the viewer
/// port; `None` when it could not start. The default is the real mDNS one.
pub type AnnouncerFactory =
    Arc<dyn Fn(Option<&std::path::Path>, u16) -> Option<Box<dyn Announcement>> + Send + Sync>;

/// [`announcing_hook`] over a slot whose announcer can come and go: after `base`, the
/// announcement that runs at that moment (if any) announces the new addresses.
#[must_use]
pub fn announcing_slot_hook(base: SwapHook, slot: AnnouncerSlot) -> SwapHook {
    Arc::new(move |swap| {
        base(swap);
        let current = crate::blocks::lock::lock(&slot);
        if let Some(announcer) = current.as_ref()
            && let Err(e) = announcer.update_addresses(&swap.addresses)
        {
            tracing::warn!("pleochroma-worker: could not announce the new addresses: {e}");
        }
    })
}

/// How long before its end the watch renews the server certificate (same CA, no pairing again).
pub const RENEW_BEFORE: time::Duration = time::Duration::days(90);

/// How many watch ticks (of [`WATCH_INTERVAL`]) a failed reissue waits before its first retry.
const FIRST_RETRY_TICKS: u32 = 1;

/// The longest wait between retries of a failed reissue: 32 ticks, about five minutes.
const MAX_RETRY_TICKS: u32 = 32;

/// The wait after a retry that waited `previous` ticks and failed again: twice as long, capped
/// at [`MAX_RETRY_TICKS`].
#[must_use]
pub const fn next_retry_ticks(previous: u32) -> u32 {
    let doubled = previous.saturating_mul(2);
    if doubled > MAX_RETRY_TICKS {
        MAX_RETRY_TICKS
    } else {
        doubled
    }
}

/// An address set whose reissue failed and was reported; the retries that follow are quiet.
struct FailedReissue {
    wanted: Vec<Ipv4Addr>,
    /// Ticks left before the next attempt.
    wait: u32,
    /// The wait after the next failed attempt.
    next_wait: u32,
}

/// Reissues and swaps the server certificate when the one that is served lacks a LAN address,
/// lists a name the settings no longer hold (or lacks one they hold), or is close to its end.
pub struct CertificateRefresh {
    files: ServerFiles,
    extra_names: Vec<String>,
    resolver: Arc<SwappableCert>,
    on_swapped: SwapHook,
    /// The address set last reported to the hook (or seen by the first check); `None` until the
    /// first check.
    reported: Option<Vec<Ipv4Addr>>,
    /// The address set whose reissue failed; it is warned about once and retried with a growing
    /// wait.
    failed: Option<FailedReissue>,
    /// The current time; a test sets its own.
    now: Box<dyn Fn() -> time::OffsetDateTime + Send>,
}

impl CertificateRefresh {
    /// A refresh over the certificate in `files` (the `--cert` and `--key` files of `serve`), whose
    /// live copy is `resolver`.
    ///
    /// `extra_names` are the VPN or DNS names every new certificate lists too, and the only ones:
    /// nothing is carried over from the certificate being replaced.
    #[must_use]
    pub fn new(
        files: ServerFiles,
        extra_names: Vec<String>,
        resolver: Arc<SwappableCert>,
        on_swapped: SwapHook,
    ) -> Self {
        Self {
            files,
            extra_names,
            resolver,
            on_swapped,
            reported: None,
            failed: None,
            now: Box::new(time::OffsetDateTime::now_utc),
        }
    }

    /// This refresh, reading the current time from `now` (tests move it by hand).
    #[must_use]
    pub fn with_now(mut self, now: impl Fn() -> time::OffsetDateTime + Send + 'static) -> Self {
        self.now = Box::new(now);
        self
    }

    /// One watch step for the current address list `lan`. Returns `Ok(true)` when it
    /// issued and swapped a new certificate.
    ///
    /// A new certificate is issued only when the certificate the resolver serves lacks a wanted
    /// address, does not list exactly the extra names it is given (a name removed in the settings
    /// leaves with the next certificate, so also at the first check after a restart), or ends
    /// within [`RENEW_BEFORE`] while a new certificate would end later (one that already ends with
    /// the CA is left alone). A certificate and key on disk that do not load together (a
    /// mismatched or empty pair) are reissued too, whatever the listeners serve. An address set that changes while the served
    /// certificate still lists everything (an adapter that left or came back, whose address the
    /// certificate carries) issues nothing but is still reported to the hook, with
    /// [`CertificateSwap::certificate_replaced`] false. The first call only records the set (the
    /// machine may have changed networks while the coordinator was off). No usable address
    /// keeps the current certificate.
    ///
    /// # Errors
    ///
    /// A human-readable message if issuing or loading the new certificate fails; the
    /// old certificate stays in use. The message is returned once per address set: the retries
    /// that follow (after 1, 2, 4 ... up to 32 ticks) are quiet until one succeeds, which is
    /// logged once, and a changed set reports a failure again.
    pub fn check(&mut self, lan: &[LanAddress]) -> Result<bool, String> {
        let mut wanted = certificate_lan_addresses(lan);
        wanted.sort_unstable();
        if wanted.is_empty() {
            return Ok(false);
        }

        if self.served_certificate_is_current(&wanted) && self.files_on_disk_load() {
            self.failed = None;
            self.report_addresses(wanted, false);
            return Ok(false);
        }
        if self.waiting_to_retry(&wanted) {
            return Ok(false);
        }

        let issued = issue_server_certificate(&self.files, &self.extra_names, lan)
            .map_err(|e| format!("could not reissue the server certificate: {e}"))
            .and_then(|()| load_certified_key(&self.files.cert, &self.files.key));
        match issued {
            Ok(key) => {
                if self.failed.take().is_some_and(|f| f.wanted == wanted) {
                    tracing::info!(
                        "pleochroma-worker: the server certificate could be reissued after all"
                    );
                }
                self.resolver.swap(key);
                tracing::info!(
                    "pleochroma-worker: the server certificate was reissued and now lists {} (same CA, no restart)",
                    wanted
                        .iter()
                        .map(Ipv4Addr::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
                self.reported = Some(wanted.clone());
                (self.on_swapped)(&CertificateSwap {
                    addresses: wanted,
                    certificate_replaced: true,
                });
                Ok(true)
            }
            Err(error) => self.note_failure(wanted, error).map_or(Ok(false), Err),
        }
    }

    /// Records a failed reissue of `wanted`. The first failure of a set returns its message; a
    /// repeated one returns `None` (quiet) and lengthens the wait before the next try.
    fn note_failure(&mut self, wanted: Vec<Ipv4Addr>, error: String) -> Option<String> {
        if let Some(failed) = self.failed.as_mut()
            && failed.wanted == wanted
        {
            failed.wait = failed.next_wait;
            failed.next_wait = next_retry_ticks(failed.next_wait);
            return None;
        }
        self.failed = Some(FailedReissue {
            wanted,
            wait: FIRST_RETRY_TICKS,
            next_wait: next_retry_ticks(FIRST_RETRY_TICKS),
        });
        Some(error)
    }

    /// Whether a failed reissue of exactly this set is still waiting for its next try (one tick
    /// is used up). Never while the files on disk do not load together: then a new pair is due
    /// at once.
    fn waiting_to_retry(&mut self, wanted: &[Ipv4Addr]) -> bool {
        let files_load = self.files_on_disk_load();
        match self.failed.as_mut() {
            Some(failed) if failed.wanted == wanted && files_load && failed.wait > 0 => {
                failed.wait -= 1;
                true
            }
            _ => false,
        }
    }

    /// Tells the hook about a changed address set (not the first one seen, not an unchanged one).
    fn report_addresses(&mut self, wanted: Vec<Ipv4Addr>, certificate_replaced: bool) {
        let previous = self.reported.replace(wanted.clone());
        if previous.is_some_and(|previous| previous != wanted) {
            (self.on_swapped)(&CertificateSwap {
                addresses: wanted,
                certificate_replaced,
            });
        }
    }

    /// Whether the certificate the resolver serves lists every address of `wanted` and does not
    /// need a renewal (see [`Self::renewal_would_extend`]). The file on disk is not asked: after a reissue that stopped
    /// half way it can differ from what the listeners present.
    fn served_certificate_is_current(&self, wanted: &[Ipv4Addr]) -> bool {
        let served = self.resolver.current();
        let Some(leaf) = served.cert.first() else {
            return false;
        };
        // A certificate whose end cannot be read is not renewed on that ground.
        let renewal_due = crate::pki::role::certificate_not_after(leaf.as_ref())
            .is_ok_and(|end| self.renewal_would_extend(end));
        !renewal_due
            && certificate_lists_addresses(leaf.as_ref(), wanted)
            && super::names::lists_the_extra_names(leaf.as_ref(), &self.extra_names)
    }

    /// Whether a certificate ending at `end` is within [`RENEW_BEFORE`] of its end and a new one
    /// would end later. A new certificate never ends after the CA, so one that already ends
    /// with the CA gains nothing from a renewal (the status warns about the CA instead). A CA
    /// whose end cannot be read cannot sign a new certificate either.
    fn renewal_would_extend(&self, end: time::OffsetDateTime) -> bool {
        end - (self.now)() <= RENEW_BEFORE
            && crate::pki::ca_not_after(&self.files.ca_dir).is_some_and(|ca_end| end < ca_end)
    }

    /// Whether the certificate and key files load together.
    fn files_on_disk_load(&self) -> bool {
        load_certified_key(&self.files.cert, &self.files.key).is_ok()
    }
}

/// The running watch thread. Dropping it, or calling [`AddressWatch::stop`], ends the
/// thread.
pub struct AddressWatch {
    stop: Option<Sender<()>>,
    thread: Option<JoinHandle<()>>,
    /// Raised when the watch thread has ended (at once when it never started).
    ended: Latch,
}

impl AddressWatch {
    /// Starts the watch: one check before it returns, then one every [`WATCH_INTERVAL`] on the
    /// watch thread.
    ///
    /// A start that has to reissue the certificate has finished writing both files before
    /// anything else reads them.
    #[must_use]
    pub fn start(refresh: CertificateRefresh) -> Self {
        Self::start_with_interval(refresh, netinfo::lan_ipv4, WATCH_INTERVAL, &SystemThreads)
    }

    /// [`AddressWatch::start`] with the address source, the interval and the thread starter as
    /// parameters. A watch thread the system refuses is logged and leaves the watch ended: the
    /// certificate it serves stays as it is.
    pub(super) fn start_with_interval(
        mut refresh: CertificateRefresh,
        lan: impl Fn() -> Vec<LanAddress> + Send + 'static,
        interval: Duration,
        starter: &impl ThreadStarter,
    ) -> Self {
        if let Err(e) = refresh.check(&lan()) {
            tracing::warn!("pleochroma-worker: {e}");
        }
        let (stop_tx, stop_rx) = mpsc::channel::<()>();
        let ended = Latch::new();
        let exit = ended.exit_guard();
        let thread = starter.start("certificate-watch", move || {
            let _exit = exit;
            // A message or a dropped sender ends the watch; only a timeout continues.
            while matches!(
                stop_rx.recv_timeout(interval),
                Err(RecvTimeoutError::Timeout)
            ) {
                if let Err(e) = refresh.check(&lan()) {
                    tracing::warn!("pleochroma-worker: {e}");
                }
            }
        });
        let thread = match thread {
            Ok(thread) => Some(thread),
            Err(e) => {
                tracing::warn!(
                    "pleochroma-worker: the certificate watch did not start, so the server certificate is no longer renewed or reissued when the addresses change: {e}"
                );
                // The thread never started: nothing will raise the latch.
                ended.set();
                None
            }
        };
        Self {
            stop: Some(stop_tx),
            thread,
            ended,
        }
    }

    /// Tells the watch thread to end, without waiting for it. A check that is running (it may
    /// reissue the certificate) finishes first; no further check starts.
    pub fn signal_stop(&mut self) {
        // Dropping the sender wakes the thread's `recv_timeout` with `Disconnected`.
        self.stop.take();
    }

    /// Waits until `end` for the watch thread after [`Self::signal_stop`]; `true` when it
    /// ended. A thread still busy at `end` is left to finish on its own (it is detached, so
    /// dropping the watch afterwards does not wait for it).
    pub fn wait_ended(&mut self, end: Instant) -> bool {
        if self.ended.wait_until(end) {
            if let Some(thread) = self.thread.take() {
                let _ = thread.join();
            }
            true
        } else {
            drop(self.thread.take());
            false
        }
    }

    /// Stops the watch and waits for its thread to end, however long a running check takes.
    pub fn stop(&mut self) {
        self.signal_stop();
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for AddressWatch {
    fn drop(&mut self) {
        self.stop();
    }
}
