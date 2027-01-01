//! The audit of administrator actions: one helper every mutating entry goes through.
//!
//! The coordinator window, a remote administration session and the live switches all change the
//! coordinator. Each of them calls [`audit`] with who acted, what kind of action it was and on
//! what, and whether it worked. A line goes to the log and an
//! [`AdminAction`](CoordinatorEvent::AdminAction) event to every subscriber. An action that was
//! refused is audited too (the event says `refused: <action>`; the reason goes to the log only).
//!
//! The event carries the action as text, made here on this side (the wire type is a plain
//! string). A worked action is worded in the past ("removed access"); a refusal is
//! `refused: ` and the words of the request ("refused: remove access"), the same words the
//! permission table's denial uses, so one request is named one way in a refusal.

use super::events::EventHub;
use pleochroma_net::admin::status::CoordinatorEvent;

/// Who an action is audited under when it comes from this computer's own window.
pub const LOCAL_ADMIN: &str = "This computer";

/// What an administrator did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AdminActionKind {
    /// Made a pairing code.
    MakeCode,
    /// Cancelled a pairing code.
    CancelCode,
    /// Removed a device's access.
    RemoveAccess,
    /// Renamed a device.
    RenameDevice,
    /// Cancelled a job.
    CancelJob,
    /// Deleted a job.
    DeleteJob,
    /// Disconnected a render computer.
    DisconnectComputer,
    /// Applied settings.
    ApplySettings,
    /// Restarted the coordinator.
    Restart,
    /// Switched an access switch on.
    SwitchedOn,
    /// Switched an access switch off.
    SwitchedOff,
}

impl AdminActionKind {
    /// The words of an action that worked, in the past: the audit line and the event carry them.
    #[must_use]
    pub const fn text(self) -> &'static str {
        match self {
            Self::MakeCode => "made pairing code",
            Self::CancelCode => "cancelled pairing code",
            Self::RemoveAccess => "removed access",
            Self::RenameDevice => "renamed device",
            Self::CancelJob => "cancelled job",
            Self::DeleteJob => "deleted job",
            Self::DisconnectComputer => "disconnected render computer",
            Self::ApplySettings => "applied settings",
            Self::Restart => "restarted coordinator",
            Self::SwitchedOn => "switched on",
            Self::SwitchedOff => "switched off",
        }
    }

    /// The words of the request this action answers, as a refusal names it.
    #[must_use]
    pub const fn request_words(self) -> &'static str {
        match self {
            Self::MakeCode => "make pairing code",
            Self::CancelCode => "cancel pairing code",
            Self::RemoveAccess => "remove access",
            Self::RenameDevice => "rename device",
            Self::CancelJob => "cancel job",
            Self::DeleteJob => "delete job",
            Self::DisconnectComputer => "disconnect render computer",
            Self::ApplySettings => "apply settings",
            Self::Restart => "restart",
            Self::SwitchedOn => "switch on",
            Self::SwitchedOff => "switch off",
        }
    }
}

/// Records one administrator action: a log line and the event for every subscriber.
///
/// `outcome` is what the action returned. A refusal is audited as `refused: <action>`, with
/// the reason in the log line only, so no path or detail of a refusal reaches a monitor.
pub fn audit<T>(
    hub: &EventHub,
    who: &str,
    kind: AdminActionKind,
    target: &str,
    outcome: &Result<T, String>,
) {
    let action = match outcome {
        Ok(_) => {
            tracing::info!("admin action: {who} {} {target}", kind.text());
            kind.text().to_owned()
        }
        Err(reason) => {
            tracing::warn!(
                "admin action refused: {who} {} {target}: {reason}",
                kind.text()
            );
            refused_text(kind.request_words())
        }
    };
    hub.publish(&CoordinatorEvent::AdminAction {
        who: who.to_owned(),
        action,
        target: target.to_owned(),
    });
}

/// The event text of a refusal of the request `words` (`refused: <words>`).
fn refused_text(words: &str) -> String {
    format!("refused: {words}")
}

/// Records a request the permission table refused: a log line and the event, naming who asked
/// and what for (`words` is the request's `action()` text).
pub fn audit_denied(hub: &EventHub, who: &str, words: &str) {
    tracing::warn!("admin request refused: {who} may not {words}");
    hub.publish(&CoordinatorEvent::AdminAction {
        who: who.to_owned(),
        action: refused_text(words),
        target: String::new(),
    });
}

/// `text` without control characters, for the audit line.
#[must_use]
pub fn clean(text: &str) -> String {
    text.chars().filter(|c| !c.is_control()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn drain(events: &crate::control::events::EventReceiver) -> Vec<(String, String, String)> {
        let mut seen = Vec::new();
        while let Ok(CoordinatorEvent::AdminAction {
            who,
            action,
            target,
        }) = events.try_recv()
        {
            seen.push((who, action, target));
        }
        seen
    }

    /// A worked action and a refused one are both audited, the refused one under its
    /// own words and without the reason.
    #[test]
    fn a_refused_action_is_audited_too_without_its_reason() {
        let hub = EventHub::new();
        let events = hub.subscribe();
        audit(
            &hub,
            "ops",
            AdminActionKind::RemoveAccess,
            "laptop",
            &Ok::<(), String>(()),
        );
        audit(
            &hub,
            "ops",
            AdminActionKind::RemoveAccess,
            "laptop",
            &Err::<(), _>("C:\\secret\\folder".to_owned()),
        );
        assert_eq!(
            drain(&events),
            [
                (
                    "ops".to_owned(),
                    "removed access".to_owned(),
                    "laptop".to_owned()
                ),
                (
                    "ops".to_owned(),
                    "refused: remove access".to_owned(),
                    "laptop".to_owned()
                ),
            ]
        );
    }

    /// Every worked action is worded in the past, one vocabulary; the words of a refusal are
    /// the request's own words.
    #[test]
    fn every_action_is_worded_in_the_past_and_a_refusal_in_the_requests_words() {
        let texts = [
            (
                AdminActionKind::MakeCode,
                "made pairing code",
                "make pairing code",
            ),
            (
                AdminActionKind::CancelCode,
                "cancelled pairing code",
                "cancel pairing code",
            ),
            (
                AdminActionKind::RemoveAccess,
                "removed access",
                "remove access",
            ),
            (
                AdminActionKind::RenameDevice,
                "renamed device",
                "rename device",
            ),
            (AdminActionKind::CancelJob, "cancelled job", "cancel job"),
            (AdminActionKind::DeleteJob, "deleted job", "delete job"),
            (
                AdminActionKind::DisconnectComputer,
                "disconnected render computer",
                "disconnect render computer",
            ),
            (
                AdminActionKind::ApplySettings,
                "applied settings",
                "apply settings",
            ),
            (AdminActionKind::Restart, "restarted coordinator", "restart"),
            (AdminActionKind::SwitchedOn, "switched on", "switch on"),
            (AdminActionKind::SwitchedOff, "switched off", "switch off"),
        ];
        let hub = EventHub::new();
        let events = hub.subscribe();
        for (kind, done, asked) in texts {
            assert_eq!(kind.text(), done);
            assert_eq!(kind.request_words(), asked);
            audit(&hub, "ops", kind, "target", &Ok::<(), String>(()));
            audit(
                &hub,
                "ops",
                kind,
                "target",
                &Err::<(), _>("denied".to_owned()),
            );
            let actions: Vec<_> = drain(&events)
                .into_iter()
                .map(|(_, action, _)| action)
                .collect();
            assert_eq!(
                actions,
                [done.to_owned(), format!("refused: {asked}")],
                "{kind:?}"
            );
        }
    }

    /// Captured log text.
    #[derive(Clone, Default)]
    struct LogSink(std::sync::Arc<std::sync::Mutex<Vec<u8>>>);

    impl std::io::Write for LogSink {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            crate::blocks::lock::lock(&self.0).extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A request the permission table refused is logged with who and what for, and audited with
    /// who and `refused: <action>`.
    #[test]
    fn a_denied_request_is_logged_and_published_with_who_and_the_requests_words() {
        let hub = EventHub::new();
        let events = hub.subscribe();
        let sink = LogSink::default();
        let writer = sink.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_writer(move || writer.clone())
            .with_ansi(false)
            .finish();
        tracing::subscriber::with_default(subscriber, || {
            audit_denied(&hub, "Wall (ab12cd34)", "fetch picture");
        });
        let log =
            String::from_utf8(crate::blocks::lock::lock(&sink.0).clone()).expect("the log is text");
        assert!(
            log.contains("admin request refused: Wall (ab12cd34) may not fetch picture"),
            "{log}"
        );
        assert_eq!(
            drain(&events),
            [(
                "Wall (ab12cd34)".to_owned(),
                "refused: fetch picture".to_owned(),
                String::new()
            )]
        );
    }
}
