//! Log lines and the events of the activity feed.

use super::{
    ids::{JobId, TokenId, UnixSeconds, WorkerId, fingerprint_short},
    snapshot::{CoordinatorState, JobState},
};
use crate::messages::PeerRole;
use serde::{Deserialize, Serialize};
use std::net::SocketAddr;

/// A log severity, most severe first. Mirrors `tracing::Level` and is serde-friendly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum LogLevel {
    /// Something failed.
    Error,
    /// Something is wrong but work continues.
    Warn,
    /// Normal operation worth recording.
    Info,
    /// Detail for diagnosing.
    Debug,
    /// Finest detail.
    Trace,
}

impl LogLevel {
    /// True if a line of this level passes a filter that shows lines up to `min` in detail
    /// (`Info` shows Error, Warn and Info).
    #[must_use]
    pub fn passes(self, min: Self) -> bool {
        self <= min
    }

    /// The upper-case name ("WARN").
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Error => "ERROR",
            Self::Warn => "WARN",
            Self::Info => "INFO",
            Self::Debug => "DEBUG",
            Self::Trace => "TRACE",
        }
    }
}

impl From<tracing::Level> for LogLevel {
    fn from(level: tracing::Level) -> Self {
        if level == tracing::Level::ERROR {
            Self::Error
        } else if level == tracing::Level::WARN {
            Self::Warn
        } else if level == tracing::Level::INFO {
            Self::Info
        } else if level == tracing::Level::DEBUG {
            Self::Debug
        } else {
            Self::Trace
        }
    }
}

impl From<LogLevel> for tracing::Level {
    fn from(level: LogLevel) -> Self {
        match level {
            LogLevel::Error => Self::ERROR,
            LogLevel::Warn => Self::WARN,
            LogLevel::Info => Self::INFO,
            LogLevel::Debug => Self::DEBUG,
            LogLevel::Trace => Self::TRACE,
        }
    }
}

/// One line of the coordinator's log. It never contains a secret (the log layer guarantees
/// that; see the worker's `settings::log`). Log lines travel as `AdminPush::Log`, not as
/// events.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogLine {
    /// Names this run of the coordinator process; a line with another run id than the lines a
    /// reader holds means the coordinator restarted and its sequence numbers began again.
    pub run: u64,
    /// The line's place in its run: grows by one for each line the coordinator logs, never
    /// repeats and never goes back while `run` stays the same.
    pub seq: u64,
    /// When it was logged.
    pub time: UnixSeconds,
    /// Its severity.
    pub level: LogLevel,
    /// The module path that logged it.
    pub target: String,
    /// The message text.
    pub message: String,
}

impl LogLine {
    /// The place of this line in the log: what a reader sends as "after" to get only newer lines.
    #[must_use]
    pub const fn cursor(&self) -> LogCursor {
        LogCursor {
            run: self.run,
            seq: self.seq,
        }
    }
}

/// A place in the coordinator's log: the last line a reader already holds.
///
/// A subscription that carries one gets only the lines after it, as long as the coordinator
/// process is the same (`run` equal). When `run` differs the coordinator has restarted, the
/// sequence numbers began again, and the subscription starts over with the whole backlog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LogCursor {
    /// The run id of the line ([`LogLine::run`]).
    pub run: u64,
    /// The sequence number of the line ([`LogLine::seq`]).
    pub seq: u64,
}

/// How an event reads in the activity feed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    /// Routine progress (a device connected).
    Info,
    /// Something finished well (a job is done).
    Good,
    /// Something to notice (the address changed, a code expired).
    Notice,
    /// Something failed.
    Problem,
}

/// Something that happened in the coordinator. Sent as it happens; carries no time stamp
/// and never a secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum CoordinatorEvent {
    /// The coordinator's state changed.
    StateChanged(CoordinatorState),
    /// A device opened a connection.
    DeviceConnected {
        /// Device name.
        name: String,
        /// Fingerprint, hex.
        fingerprint: String,
        /// Its role.
        role: PeerRole,
        /// Peer address.
        peer: Option<SocketAddr>,
    },
    /// A device's connection closed.
    DeviceDisconnected {
        /// Device name.
        name: String,
        /// Fingerprint, hex.
        fingerprint: String,
        /// Its role.
        role: PeerRole,
    },
    /// A pairing code was made.
    TokenIssued {
        /// The code's id.
        id: TokenId,
        /// The role it is for.
        role: PeerRole,
        /// The default name for the new device.
        name: String,
        /// When it stops working.
        expires: UnixSeconds,
    },
    /// A pairing code was used: a new device is now on the allowlist.
    TokenClaimed {
        /// The id of the code that was used, or `None` for a claim of a code that was not
        /// issued through the control API (so the coordinator has no id for it).
        id: Option<TokenId>,
        /// The role the new device got.
        role: PeerRole,
        /// Its fingerprint, hex.
        fingerprint: String,
        /// Where the claim came from.
        peer: SocketAddr,
    },
    /// A pairing code ran out unused.
    TokenExpired {
        /// The code's id.
        id: TokenId,
    },
    /// A pairing code was cancelled before use.
    TokenCancelled {
        /// The code's id.
        id: TokenId,
    },
    /// A device's access was removed.
    DeviceRevoked {
        /// Fingerprint, hex.
        fingerprint: String,
        /// Its name at the time.
        name: String,
    },
    /// A device was renamed.
    DeviceRenamed {
        /// Fingerprint, hex.
        fingerprint: String,
        /// The new name.
        name: String,
    },
    /// A render computer joined.
    WorkerJoined {
        /// Its registry id.
        id: WorkerId,
        /// Its name.
        name: String,
    },
    /// A render computer left (or was disconnected).
    WorkerLeft {
        /// Its registry id.
        id: WorkerId,
        /// Its name.
        name: String,
    },
    /// A job was stored.
    JobSubmitted {
        /// The job.
        id: JobId,
        /// The owner's name.
        owner: String,
        /// The job's label.
        label: String,
    },
    /// A job changed state (started, finished, failed, cancelled).
    JobStateChanged {
        /// The job.
        id: JobId,
        /// The new state.
        state: JobState,
        /// The owner's name.
        owner: String,
        /// The job's label.
        label: String,
    },
    /// A job was deleted.
    JobDeleted {
        /// The job.
        id: JobId,
    },
    /// Audit: an administrator did something. `who` is the administrator's name (and short
    /// fingerprint for a remote one, or "this computer" for the local GUI).
    AdminAction {
        /// Who did it.
        who: String,
        /// What they did ("revoke", "cancel job", "apply settings", ...).
        action: String,
        /// What it was done to (a device or job name); empty when it has no target.
        target: String,
    },
    /// The coordinator's server certificate was replaced (the network address changed).
    CertificateSwapped {
        /// The addresses the new certificate names, display text.
        addresses: Vec<String>,
    },
    /// The LAN addresses changed.
    AddressesChanged {
        /// The new LAN addresses, display text.
        addresses: Vec<String>,
    },
    /// Settings were applied.
    SettingsChanged {
        /// A short description ("performance, storage").
        summary: String,
    },
    /// A warning for the Overview.
    Warning {
        /// Plain words.
        text: String,
    },
}

impl CoordinatorEvent {
    /// How the activity feed should color this event.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::StateChanged(CoordinatorState::Error(_)) => EventKind::Problem,
            Self::StateChanged(_)
            | Self::DeviceDisconnected { .. }
            | Self::TokenIssued { .. }
            | Self::TokenCancelled { .. }
            | Self::JobSubmitted { .. }
            | Self::JobDeleted { .. }
            | Self::AdminAction { .. }
            | Self::SettingsChanged { .. } => EventKind::Info,
            Self::DeviceConnected { .. }
            | Self::TokenClaimed { .. }
            | Self::WorkerJoined { .. }
            | Self::DeviceRenamed { .. } => EventKind::Good,
            Self::JobStateChanged { state, .. } => match state {
                JobState::Done => EventKind::Good,
                JobState::Failed => EventKind::Problem,
                JobState::Queued | JobState::Running | JobState::Cancelled => EventKind::Info,
            },
            Self::TokenExpired { .. }
            | Self::DeviceRevoked { .. }
            | Self::WorkerLeft { .. }
            | Self::CertificateSwapped { .. }
            | Self::AddressesChanged { .. }
            | Self::Warning { .. } => EventKind::Notice,
        }
    }

    /// One line of plain words for the Recent activity feed ("garage-rig joined").
    #[must_use]
    pub fn summary(&self) -> String {
        match self {
            Self::StateChanged(state) => match state {
                CoordinatorState::Starting => "Coordinator is starting".to_string(),
                CoordinatorState::Running => "Coordinator is running".to_string(),
                CoordinatorState::Stopping => "Coordinator is stopping".to_string(),
                CoordinatorState::Stopped => "Coordinator stopped".to_string(),
                CoordinatorState::Error(text) => format!("Coordinator problem: {text}"),
            },
            Self::DeviceConnected { name, .. } => format!("{name} connected"),
            Self::DeviceDisconnected { name, .. } => format!("{name} disconnected"),
            Self::TokenIssued { role, .. } => {
                format!("A pairing code for a {} was made", role_word(*role))
            }
            Self::TokenClaimed {
                role, fingerprint, ..
            } => format!(
                "A new {} paired ({})",
                role_word(*role),
                fingerprint_short(fingerprint)
            ),
            Self::TokenExpired { .. } => "A pairing code expired unused".to_string(),
            Self::TokenCancelled { .. } => "A pairing code was cancelled".to_string(),
            Self::DeviceRevoked { name, .. } => format!("Access removed for {name}"),
            Self::DeviceRenamed { name, .. } => format!("A device was renamed to {name}"),
            Self::WorkerJoined { name, .. } => format!("{name} joined"),
            Self::WorkerLeft { name, .. } => format!("{name} left"),
            Self::JobSubmitted { owner, label, .. } => format!("{owner} started {label}"),
            Self::JobStateChanged {
                state,
                owner,
                label,
                ..
            } => match state {
                JobState::Queued => format!("{label} from {owner} is waiting"),
                JobState::Running => format!("{label} from {owner} is rendering"),
                JobState::Done => format!("{label} from {owner} is done"),
                JobState::Failed => format!("{label} from {owner} failed"),
                JobState::Cancelled => format!("{label} from {owner} was cancelled"),
            },
            Self::JobDeleted { .. } => "A job was deleted".to_string(),
            Self::AdminAction {
                who,
                action,
                target,
            } => {
                if target.is_empty() {
                    format!("{who}: {action}")
                } else {
                    format!("{who}: {action} {target}")
                }
            }
            Self::CertificateSwapped { .. } => {
                "Network address changed, certificate updated".to_string()
            }
            Self::AddressesChanged { .. } => "Network address changed".to_string(),
            Self::SettingsChanged { summary } => format!("Settings changed: {summary}"),
            Self::Warning { text } => text.clone(),
        }
    }
}

/// The plain word for a role in activity text.
const fn role_word(role: PeerRole) -> &'static str {
    match role {
        PeerRole::Viewer => "device",
        PeerRole::Worker => "render computer",
        PeerRole::Monitor => "monitor",
        PeerRole::Admin => "administrator",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_event_round_trips() {
        let events = vec![
            CoordinatorEvent::StateChanged(CoordinatorState::Stopped),
            CoordinatorEvent::DeviceConnected {
                name: "S23".to_string(),
                fingerprint: "ab".repeat(32),
                role: PeerRole::Viewer,
                peer: Some("192.168.178.42:5000".parse().unwrap()),
            },
            CoordinatorEvent::DeviceDisconnected {
                name: "S23".to_string(),
                fingerprint: "ab".repeat(32),
                role: PeerRole::Viewer,
            },
            CoordinatorEvent::TokenIssued {
                id: TokenId(1),
                role: PeerRole::Worker,
                name: "Attic".to_string(),
                expires: 10,
            },
            CoordinatorEvent::TokenClaimed {
                id: Some(TokenId(1)),
                role: PeerRole::Monitor,
                fingerprint: "cd".repeat(32),
                peer: "10.0.0.2:4000".parse().unwrap(),
            },
            CoordinatorEvent::TokenClaimed {
                id: None,
                role: PeerRole::Viewer,
                fingerprint: "ef".repeat(32),
                peer: "10.0.0.3:4001".parse().unwrap(),
            },
            CoordinatorEvent::TokenExpired { id: TokenId(1) },
            CoordinatorEvent::TokenCancelled { id: TokenId(2) },
            CoordinatorEvent::DeviceRevoked {
                fingerprint: "ab".repeat(32),
                name: "S23".to_string(),
            },
            CoordinatorEvent::DeviceRenamed {
                fingerprint: "ab".repeat(32),
                name: "Phone".to_string(),
            },
            CoordinatorEvent::WorkerJoined {
                id: WorkerId(4),
                name: "garage-rig".to_string(),
            },
            CoordinatorEvent::WorkerLeft {
                id: WorkerId(4),
                name: "garage-rig".to_string(),
            },
            CoordinatorEvent::JobSubmitted {
                id: JobId([1; 16]),
                owner: "S23".to_string(),
                label: "Final".to_string(),
            },
            CoordinatorEvent::JobStateChanged {
                id: JobId([1; 16]),
                state: JobState::Done,
                owner: "S23".to_string(),
                label: "Final".to_string(),
            },
            CoordinatorEvent::JobDeleted { id: JobId([1; 16]) },
            CoordinatorEvent::AdminAction {
                who: "Laptop (ab12cd34)".to_string(),
                action: "revoke".to_string(),
                target: "S23".to_string(),
            },
            CoordinatorEvent::CertificateSwapped {
                addresses: vec!["192.168.178.20".to_string()],
            },
            CoordinatorEvent::AddressesChanged {
                addresses: vec!["192.168.178.21".to_string()],
            },
            CoordinatorEvent::SettingsChanged {
                summary: "storage".to_string(),
            },
            CoordinatorEvent::Warning {
                text: "careful".to_string(),
            },
        ];
        for event in events {
            let text = serde_json::to_string(&event).unwrap();
            let back: CoordinatorEvent = serde_json::from_str(&text).unwrap();
            assert_eq!(back, event);
            assert_ne!(event.summary(), "");
            let bytes = postcard::to_allocvec(&event).unwrap();
            assert_eq!(
                postcard::from_bytes::<CoordinatorEvent>(&bytes).unwrap(),
                event
            );
        }
    }

    /// Log lines travel as `AdminPush::Log`; the feed has no event for them, so the last
    /// event is the warning.
    #[test]
    fn the_last_event_variant_is_the_warning() {
        let bytes = postcard::to_allocvec(&CoordinatorEvent::Warning {
            text: "x".to_string(),
        })
        .unwrap();
        assert_eq!(bytes[0], 18, "the variant index of `Warning`");
    }

    #[test]
    fn event_kinds_and_summaries() {
        let done = CoordinatorEvent::JobStateChanged {
            id: JobId([0; 16]),
            state: JobState::Failed,
            owner: "S23".to_string(),
            label: "Final".to_string(),
        };
        assert_eq!(done.kind(), EventKind::Problem);
        assert_eq!(done.summary(), "Final from S23 failed");
        let joined = CoordinatorEvent::WorkerJoined {
            id: WorkerId(1),
            name: "garage-rig".to_string(),
        };
        assert_eq!(joined.summary(), "garage-rig joined");
        assert_eq!(joined.kind(), EventKind::Good);
    }

    #[test]
    fn log_level_ordering_and_tracing_mapping() {
        assert!(LogLevel::Error.passes(LogLevel::Info));
        assert!(LogLevel::Info.passes(LogLevel::Info));
        assert!(!LogLevel::Debug.passes(LogLevel::Info));
        for level in [
            LogLevel::Error,
            LogLevel::Warn,
            LogLevel::Info,
            LogLevel::Debug,
            LogLevel::Trace,
        ] {
            let t: tracing::Level = level.into();
            assert_eq!(LogLevel::from(t), level);
        }
        assert_eq!(LogLevel::Warn.label(), "WARN");
    }

    #[test]
    fn a_log_line_round_trips_through_postcard() {
        let line = LogLine {
            run: 0x1234_5678_9abc,
            seq: 41,
            time: 5,
            level: LogLevel::Warn,
            target: "serve".to_string(),
            message: "hello".to_string(),
        };
        let bytes = postcard::to_allocvec(&line).unwrap();
        assert_eq!(postcard::from_bytes::<LogLine>(&bytes).unwrap(), line);
        let text = serde_json::to_string(&line).unwrap();
        assert_eq!(serde_json::from_str::<LogLine>(&text).unwrap(), line);
    }

    /// The cursor of a line is its run and its sequence number, and it round-trips.
    #[test]
    fn a_log_cursor_names_the_run_and_the_sequence_of_its_line() {
        let line = LogLine {
            run: 7,
            seq: 99,
            time: 1,
            level: LogLevel::Info,
            target: "t".to_string(),
            message: "m".to_string(),
        };
        let cursor = line.cursor();
        assert_eq!((cursor.run, cursor.seq), (7, 99));
        let bytes = postcard::to_allocvec(&cursor).unwrap();
        assert_eq!(postcard::from_bytes::<LogCursor>(&bytes).unwrap(), cursor);
    }
}
