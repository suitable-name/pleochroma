//! The log of connections refused or dropped before they authenticated.
//!
//! Anyone who can reach a port can make the coordinator refuse them as often as they like, and a
//! warning per refusal would let that fill the log. So every such refusal is logged at `debug`
//! with its full detail, and the log carries at most one `warn` line per minute: the first
//! refusal of a minute in full, and when the next minute begins, one line that counts what was
//! refused meanwhile and names the busiest sources. The counts are per source, the same keys the
//! per-source cap uses ([`super::pre_auth`]: an IPv4 address, an IPv6 /64 prefix).
//!
//! [`RefusalLog::record`] is the pure part (it takes the time as an argument, so a test moves it
//! by hand); [`RefusalLog::note`] adds the logging and the clock.

use super::pre_auth::count_key;
use std::{
    collections::HashMap,
    fmt::Write as _,
    net::{IpAddr, SocketAddr},
    sync::{Mutex, OnceLock},
    time::{Duration, Instant},
};

/// The length of one counting window: at most one `warn` line per window.
pub const WINDOW: Duration = Duration::from_secs(60);

/// How many sources the summary line names.
const TOP_SOURCES: usize = 3;

/// What [`RefusalLog::record`] decided for one refusal.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Recorded {
    /// The refusal is the first of its window: log it in full at `warn`.
    pub loud: bool,
    /// The summary of the window that just ended, when it counted refusals beyond its first.
    pub summary: Option<String>,
}

#[derive(Default)]
struct Window {
    started: Option<Instant>,
    /// Refusals after the first of the window, by source.
    counts: HashMap<IpAddr, usize>,
}

/// Counts refusals per source and window and decides which are logged loudly.
#[derive(Default)]
pub struct RefusalLog {
    window: Mutex<Window>,
}

impl RefusalLog {
    /// An empty log.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Records one refusal of `peer` at `now`.
    ///
    /// A refusal that finds the window over (or none yet) starts a new window, is loud, and
    /// carries the summary of the window before it; every other refusal is counted quietly.
    pub fn record(&self, now: Instant, peer: Option<SocketAddr>) -> Recorded {
        let mut window = crate::blocks::lock::lock(&self.window);
        let over = window
            .started
            .is_none_or(|started| now.saturating_duration_since(started) >= WINDOW);
        if !over {
            *window.counts.entry(count_key(peer)).or_insert(0) += 1;
            drop(window);
            return Recorded {
                loud: false,
                summary: None,
            };
        }
        let counts = std::mem::take(&mut window.counts);
        window.started = Some(now);
        drop(window);
        Recorded {
            loud: true,
            summary: summarise(&counts),
        }
    }

    /// Logs one refusal of `peer`: `what` and `detail` at `debug` always, at `warn` when it is
    /// the first of its minute, with the summary of the minute before it when there is one.
    pub fn note(&self, peer: Option<SocketAddr>, what: &str, detail: &str) {
        let recorded = self.record(Instant::now(), peer);
        if let Some(summary) = &recorded.summary {
            tracing::warn!("{summary}");
        }
        if recorded.loud {
            tracing::warn!("connection {peer:?}: {what} -- {detail}");
        } else {
            tracing::debug!("connection {peer:?}: {what} -- {detail}");
        }
    }
}

/// The summary line of a finished window; `None` when nothing was counted beyond its first
/// refusal.
fn summarise(counts: &HashMap<IpAddr, usize>) -> Option<String> {
    let total: usize = counts.values().sum();
    if total == 0 {
        return None;
    }
    let mut sources: Vec<(&IpAddr, &usize)> = counts.iter().collect();
    sources.sort_by(|a, b| b.1.cmp(a.1).then_with(|| a.0.cmp(b.0)));
    let mut line = format!(
        "{total} more connection(s) refused or dropped before authentication in the last \
         minute; busiest sources:"
    );
    for (address, count) in sources.into_iter().take(TOP_SOURCES) {
        let _ = write!(line, " {address} ({count})");
    }
    Some(line)
}

/// The process-wide log of the coordinator's ports: the viewer and worker ports and both
/// enrollment listeners share it, so the minute's one `warn` line covers them all.
pub fn pre_auth_refusals() -> &'static RefusalLog {
    static LOG: OnceLock<RefusalLog> = OnceLock::new();
    LOG.get_or_init(RefusalLog::new)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(last: u8) -> SocketAddr {
        SocketAddr::from(([203, 0, 113, last], 4000))
    }

    /// A flood is one loud line per window, and the next window starts with one summary
    /// that counts the rest per source.
    #[test]
    fn a_flood_is_one_loud_line_per_minute_and_one_summary_after_it() {
        let log = RefusalLog::new();
        let start = Instant::now();
        let first = log.record(start, Some(peer(1)));
        assert_eq!(
            first,
            Recorded {
                loud: true,
                summary: None
            }
        );
        for second in 1..50 {
            let at = start + Duration::from_millis(second * 100);
            let quiet = log.record(at, Some(peer(if second % 5 == 0 { 2 } else { 1 })));
            assert!(
                !quiet.loud && quiet.summary.is_none(),
                "refusal {second} is quiet"
            );
        }
        let next = log.record(start + WINDOW, Some(peer(3)));
        assert!(next.loud, "a new minute starts loud again");
        let summary = next.summary.expect("the finished minute is summarised");
        assert!(summary.starts_with("49 more"), "{summary}");
        assert!(summary.contains("203.0.113.1 (40)"), "{summary}");
        assert!(summary.contains("203.0.113.2 (9)"), "{summary}");
    }

    /// A refusal is traceable to a device: the loud line and the quiet ones after it both
    /// name the peer, and only the first of the minute is a warning. Fails when `note` drops the
    /// peer from either line or warns for every refusal.
    #[test]
    fn every_refusal_line_names_the_peer_and_only_the_first_is_a_warning() {
        let log = RefusalLog::new();
        let ((), text) = crate::test_support::log_capture::captured(|| {
            log.note(Some(peer(9)), "refusing", "a role refusal");
            log.note(Some(peer(9)), "refusing", "a version refusal");
        });

        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(lines.len(), 2, "{text}");
        assert!(
            lines.iter().all(|line| line.contains("203.0.113.9:4000")),
            "{text}"
        );
        assert!(lines[0].contains("WARN"), "{text}");
        assert!(lines[1].contains("DEBUG"), "{text}");
    }

    /// The sites an unauthenticated peer can reach log through the rate-limited log and
    /// not with a warning of their own. (The needles are built from parts so this test does not
    /// match its own text.)
    #[test]
    fn the_pre_authentication_sites_log_through_the_rate_limited_log() {
        let sites = [
            ("serve/accept.rs", include_str!("accept.rs")),
            ("serve/tls.rs", include_str!("tls.rs")),
            ("enroll/mod.rs", include_str!("../enroll/mod.rs")),
            (
                "enroll/connection.rs",
                include_str!("../enroll/connection.rs"),
            ),
            (
                "coordinator/listener.rs",
                include_str!("../coordinator/listener.rs"),
            ),
        ];
        let subjects = [
            "refusing",
            "TLS handshake failed",
            "refused Issue",
            "refused an Issue",
        ];
        let prefixes = ["connection", "enrollment connection", "worker connection"];
        for (file, text) in sites {
            assert!(
                text.contains("pre_auth_refusals()"),
                "{file} does not use the log"
            );
            for prefix in prefixes {
                for subject in subjects {
                    let own_warning =
                        ["tracing::warn!(\"", prefix, " {peer:?}: ", subject].concat();
                    assert!(
                        !text.contains(&own_warning),
                        "{file} warns about '{subject}' on its own ({prefix})"
                    );
                }
            }
        }
    }

    /// A window with a single refusal needs no summary, and sources are counted by the
    /// per-source key (an IPv6 peer by its /64).
    #[test]
    fn a_single_refusal_needs_no_summary_and_ipv6_sources_count_by_their_prefix() {
        let log = RefusalLog::new();
        let start = Instant::now();
        assert!(log.record(start, Some(peer(1))).loud);
        let after = log.record(start + WINDOW, Some(peer(1)));
        assert!(after.loud && after.summary.is_none());

        let v6 = |tail: u16| Some(SocketAddr::from(([0x2001, 0xdb8, 1, 2, 0, 0, 0, tail], 1)));
        let log = RefusalLog::new();
        assert!(log.record(start, v6(1)).loud);
        for tail in 2..6 {
            assert!(!log.record(start, v6(tail)).loud);
        }
        let summary = log
            .record(start + WINDOW, None)
            .summary
            .expect("four were counted");
        assert!(summary.contains("2001:db8:1:2:: (4)"), "{summary}");
    }
}
