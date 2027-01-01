//! Pleochroma's configuration of the crate's click-everything engine.
//!
//! The engine (enumerate, press, pump, record `panic` / `error-toast` / `main-closed` /
//! `window-invalid`, restore on change) is `uiprobe::smoke`; the types and [`run`] are
//! re-exported here. What stays Pleochroma's: the deny lists [`COMMON_DENY`] and
//! [`WHOLE_WINDOW_DENY`] (the crate default is only the generic words), the one function that
//! builds every [`Smoke`] ([`pleochroma_smoke`]) and the hosts that own the real app
//! (`MainHost`, `SecondaryHost` and the overlay and window hosts of the coverage scenarios).
//!
//! The engine records its presses for the coverage gate of `uiprobe`, judges them by panic,
//! error message, unexpected dialog and closed window, and does not write to the ledger of
//! [`effects`](super::effects); [`finish_pass`] prints its own counts.

use super::Ctx;
use crate::harness_effects::{
    denied::Denied,
    ends::{covered_note, pass_problem},
};
use crate::harness_support::captures::{CaptureGuard, CaptureKind, CaptureScope};
use uiprobe::{
    AccessibleRole, checks::SweepOptions, report::Report, smoke::Smoke,
    view::{Control, WindowView},
};

pub use crate::harness_effects::denied::{COMMON_DENY, WHOLE_WINDOW_DENY};

pub use uiprobe::smoke::{DenyField, DenyMatch, DenyRule, SmokeHost, SmokeStats};

/// Visits one sweep's controls. Its receipts are kept for the scenario's report, even when a
/// worker is still completing as the next pass starts.
pub fn run(host: &mut dyn SmokeHost, smoke: &Smoke) -> SmokeStats {
    let captures = CaptureScope::enter(format!("smoke {}", smoke.state), CaptureKind::Smoke);
    uiprobe::smoke::run(&mut ScopedSmoke { host, captures: &captures }, smoke)
}

/// Restoring a smoke state runs the harness's setup and action checks in their original scope.
struct ScopedSmoke<'a> {
    host: &'a mut dyn SmokeHost,
    captures: &'a CaptureGuard,
}

impl SmokeHost for ScopedSmoke<'_> {
    fn restore(&mut self) -> Result<Vec<WindowView>, String> {
        self.captures.with_outer(|| self.host.restore())
    }

    fn views(&self) -> Vec<WindowView> {
        self.host.views()
    }

    fn notice(&mut self) -> Option<(String, String)> {
        self.host.notice()
    }

    fn clear_notice(&mut self) {
        self.host.clear_notice();
    }

    fn main_alive(&self) -> bool {
        self.host.main_alive()
    }

    fn report(&mut self) -> &mut Report {
        self.host.report()
    }

    fn sweep_options(&self) -> SweepOptions {
        self.host.sweep_options()
    }

    fn admits(&self, control: &Control) -> bool {
        self.host.admits(control)
    }
}

/// Whether the click-everything engine may press `control`.
///
/// A combo box has no default action, so a press would do nothing and still count it: the field
/// visit of the hosts takes combo boxes instead.
#[must_use]
pub const fn engine_presses(control: &Control) -> bool {
    !matches!(control.role, AccessibleRole::Combobox)
}

/// The rules of the engine for `list`, one per entry.
#[must_use]
pub fn deny_rules(list: &[Denied]) -> Vec<DenyRule> {
    list.iter()
        .map(|entry| {
            let mode = if entry.exact {
                DenyMatch::Exact
            } else {
                DenyMatch::Contains
            };
            DenyRule::label(mode, entry.label, entry.why)
        })
        .collect()
}

/// The one place every Pleochroma [`Smoke`] is built.
///
/// It uses [`COMMON_DENY`] and [`WHOLE_WINDOW_DENY`], a 60 ms settle and no scope-may-close
/// (the overlay and window passes switch it on). Controls under an open dialog are left out, as
/// a user cannot press them; the notes of the report name them.
#[must_use]
pub fn pleochroma_smoke(state: impl Into<String>) -> Smoke {
    let mut smoke = Smoke::new(state).settle_ms(60);
    smoke.deny = deny_rules(COMMON_DENY);
    smoke.deny.extend(deny_rules(WHOLE_WINDOW_DENY));
    smoke
}

/// Reports the counts of a smoke pass and makes an unexplained empty pass a finding.
pub fn finish_pass(ctx: &mut Ctx<'_>, state: &str, counts: &SmokeStats, before: usize) {
    println!(
        "uiprobe:   smoke {state}: {} control(s), {} activated, {} denied, {} covered, {} gone, {} closed, {} restore(s)",
        counts.enumerated,
        counts.activated,
        counts.denied,
        counts.blocked,
        counts.gone,
        counts.closed,
        counts.restores
    );
    if ctx.report.len() == before
        && let Some(problem) = pass_problem(state, counts.enumerated, counts.activated)
    {
        let note = covered_note(counts.blocked);
        ctx.report.add_simple("-", "empty-pass", format!("{problem}{note}"));
    }
}

#[cfg(test)]
mod tests;
