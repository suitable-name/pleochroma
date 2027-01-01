//! Collects what a step of a click pass left behind, for the hosts of the click engine.

use super::{app::HarnessApp, said};
use crate::{
    harness_effects::judges::leftovers::{Left, Told},
    harness_support::{self, captures::{CaptureKind, CaptureScope}},
};
use uiprobe::report::Report;

/// Reports unconsumed captures after shutdown, without including their contents.
pub(super) fn report_captures(scope: &CaptureScope, report: &mut Report) {
    let mut unclaimed = Vec::new();
    scope.unclaimed(&mut unclaimed);
    for effect in unclaimed {
        let detail = format!(
            "{}: {} unclaimed clipboard write(s), {} unclaimed opener receipt(s), {} worker action(s) pending",
            effect.name, effect.copies, effect.opens, effect.pending
        );
        match effect.kind {
            CaptureKind::Scenario | CaptureKind::Smoke => report.note(detail),
            CaptureKind::Checked => report.add_simple("-", "coverage-reach", detail),
            CaptureKind::Direct(_) => {
                for problem in &effect.direct_problems {
                    report.add_simple(
                        "MainWindow", "coverage-capture", format!("{}: {problem}", effect.name),
                    );
                }
                if effect.pending > 0 {
                    report.add_simple("MainWindow", "coverage-capture", detail);
                }
                if !effect.direct_problems.is_empty() || effect.pending > 0 {
                    super::effects::failure(&effect.name);
                }
            }
        }
    }
}

/// What a step of a click pass left behind, before the engine clears it.
pub struct Leftovers {
    told: Told,
    words: Vec<String>,
    mark: usize,
}

impl Leftovers {
    /// The collector of the pass over `state`; `expects` are the starts of the messages the state
    /// shows on purpose and `words` the private words of the run.
    #[must_use]
    pub fn new(
        state: impl Into<String>,
        expects: &'static [&'static str],
        words: &[String],
    ) -> Self {
        Self {
            told: Told::new(state, expects),
            words: words.to_vec(),
            mark: harness_support::message_mark(),
        }
    }

    /// The messages before this moment belong to the presses, which the engine has judged.
    pub fn begin(&mut self) {
        self.mark = harness_support::message_mark();
    }

    /// Takes what came since, adds it as findings of `step` and hides the message.
    pub fn report(&mut self, app: &HarnessApp, report: &mut Report, step: &str) {
        let left = Left {
            panics: said::panics(&mut harness_support::take_expected_injected_panic)
                .iter()
                .map(|panic| panic.safe(&self.words))
                .collect(),
            dialogs: said::picker_failures()
                .iter()
                .map(|failure| failure.safe(&self.words))
                .collect(),
            messages: said::messages(self.mark)
                .into_iter()
                .map(|message| {
                    let text = message.said.safe(&self.words);
                    (message.kind, text)
                })
                .collect(),
        };
        for (check, text) in self.told.findings(step, left) {
            report.add_simple("MainWindow", check, text);
        }
        self.mark = harness_support::message_mark();
        // Every card goes, not only the newest one: a card left up would be read as the answer
        // to the next press.
        harness_support::clear_messages();
        app.clear_notice();
    }
}

#[cfg(test)]
mod capture_tests {
    use super::{CaptureKind, CaptureScope, Report, harness_support, report_captures};
    use crate::harness_support::{
        capture_clipboard_write, capture_opened,
        captures::require_claims,
    };

    #[test]
    fn a_smoke_receipt_is_observed_but_a_reach_receipt_fails_its_own_scope() {
        let scenario = CaptureScope::enter("reach case", CaptureKind::Scenario);
        let smoke = CaptureScope::enter("smoke case", CaptureKind::Smoke);
        assert!(capture_clipboard_write("private copied value"));
        smoke.with_outer(|| {
            require_claims();
            assert_eq!(harness_support::take_clipboard_writes(), Vec::<String>::new());
            assert!(capture_opened("private opened target"));
        });
        drop(smoke);
        let mut report = Report::new(std::path::PathBuf::new());
        report_captures(&scenario.scope(), &mut report);
        assert!(matches!(
            report.findings(),
            [finding] if finding.check == "coverage-reach"
                && finding.detail == "reach case: 0 unclaimed clipboard write(s), \
                    1 unclaimed opener receipt(s), 0 worker action(s) pending"
        ));
        assert_eq!(scenario.scope().take().opens, Vec::<String>::new());
    }
}
