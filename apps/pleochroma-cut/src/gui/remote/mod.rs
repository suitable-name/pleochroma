//! Remote rendering wiring: the "Remote coordinator" form (one remote endpoint),
//! "Test connection", token-based enrollment, the global denoise toggle, and the
//! preview-then-handoff orchestrator that drives `bridge::remote::handoff::HandoffMachine`
//! from real camera-pose polling and dispatches to `bridge::remote::remote_render`.
//!
//! Split into [`worker_settings`] (`WorkerItem`<->`RemoteEndpoint` conversions),
//! [`worker_callbacks`] (save/remove, "Test connection", token redemption, the
//! denoise toggle, live compute target and live transfer), [`pairing`] ("Paste pairing
//! link" and finding a moved coordinator again), and [`orchestrator`] (the
//! preview-then-handoff state machine, including the async guide/denoise generation
//! it drives).
//!
//! `orchestrator::poll_tick` is also the one place that decides "is the camera currently
//! moving" for `bridge::render_thread::local_preview` -- it writes
//! `RenderContext::holds.camera_moving` from this same `HandoffMachine` instance's state every
//! tick, so both features share one definition of "settled" rather than each running
//! its own debounce timer.
//!
//! The logic this module calls (`bridge::remote::handoff::HandoffMachine`,
//! `pleochroma_net::client`, `bridge::remote::enroll`, `settings::WorkerSettings`) is
//! unit-tested without a GUI or socket. This module only wires those pieces to Slint
//! callbacks, a `slint::Timer` and a socket.

mod advanced_in_use;
mod orchestrator;
mod pairing;
mod transfer_words;
mod use_remote;
mod worker_callbacks;
mod worker_settings;

#[cfg(feature = "ui-harness")]
pub use orchestrator::probe_live_dispatch;
pub use orchestrator::{RemoteOrchestratorHandle, setup_remote_rendering};
pub use worker_callbacks::setup_worker_callbacks;
pub use worker_settings::refresh_remote_ui;
pub(in crate::gui) use worker_settings::{current_availability, publish_availability};

use crate::{bridge::remote::remote_render::Down, settings::LiveComputeTarget};

/// Maps the Render tab's "Live Compute" pill index (0/1/2) to a [`LiveComputeTarget`].
///
/// It follows the same index convention as the export dialog's Compute pill
/// (`gui::render_export::compute_target_from_index`), duplicated because the two pickers use
/// different enum types.
#[must_use]
pub const fn live_compute_target_from_index(index: i32) -> LiveComputeTarget {
    match index {
        0 => LiveComputeTarget::LocalOnly,
        1 => LiveComputeTarget::RemoteOnly,
        _ => LiveComputeTarget::Both,
    }
}

/// Inverse of [`live_compute_target_from_index`], used at startup to seed the pill from
/// a persisted `AppSettings::live_compute_target`.
#[must_use]
pub const fn live_compute_target_index(target: LiveComputeTarget) -> i32 {
    match target {
        LiveComputeTarget::LocalOnly => 0,
        LiveComputeTarget::RemoteOnly => 1,
        LiveComputeTarget::Both => 2,
    }
}

/// What actually traces the live view now: the configured target, except that without a
/// configured remote everything is local, a final-picture handoff (`display_only`) turns
/// Local + Remote into Remote only (see `RenderContext::effective_live_target`), and otherwise
/// a coordinator that is of no use (`down`) leaves everything to this computer.
#[must_use]
pub const fn effective_live_compute(
    configured: LiveComputeTarget,
    display_only: bool,
    worker_configured: bool,
    down: Option<Down>,
) -> LiveComputeTarget {
    if !worker_configured || (!display_only && down.is_some()) {
        return LiveComputeTarget::LocalOnly;
    }
    crate::bridge::render_thread::effective_live_target(configured, display_only)
}

/// The note the Render tab shows beside the configured Live Compute choice when what serves
/// the live view differs from it; empty while they agree.
#[must_use]
pub fn live_compute_effective_note(
    configured: LiveComputeTarget,
    effective: LiveComputeTarget,
    down: Option<Down>,
) -> String {
    if configured == effective {
        return String::new();
    }
    let name = |target: LiveComputeTarget| match target {
        LiveComputeTarget::LocalOnly => "this computer only",
        LiveComputeTarget::RemoteOnly => "the coordinator only",
        LiveComputeTarget::Both => "this computer and the coordinator",
    };
    let reason = if effective == LiveComputeTarget::LocalOnly {
        match down {
            Some(Down::NoAnswer) => "the coordinator cannot be reached",
            Some(Down::NoCapacity) => "the coordinator has no computer that can render",
            Some(Down::Request) => "the coordinator could not render the picture",
            None => "no coordinator is set up",
        }
    } else {
        "the finished picture comes from the coordinator"
    };
    format!(
        "Set to {}; now traced by {} because {reason}.",
        name(configured),
        name(effective)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The effective target is local without a remote, remote only
    /// for Local + Remote during a final-picture handoff, and the configured one otherwise;
    /// the note is empty exactly when they agree and names both when they differ.
    #[test]
    fn the_effective_live_compute_and_its_note_follow_the_state_not_the_preference() {
        use LiveComputeTarget::{Both, LocalOnly, RemoteOnly};
        assert_eq!(effective_live_compute(Both, false, true, None), Both);
        assert_eq!(effective_live_compute(Both, true, true, None), RemoteOnly);
        assert_eq!(
            effective_live_compute(RemoteOnly, true, true, None),
            RemoteOnly
        );
        assert_eq!(
            effective_live_compute(LocalOnly, true, true, None),
            LocalOnly
        );
        assert_eq!(effective_live_compute(Both, false, false, None), LocalOnly);
        assert_eq!(
            effective_live_compute(RemoteOnly, false, false, None),
            LocalOnly
        );
        assert_eq!(live_compute_effective_note(Both, Both, None), "");
        assert_eq!(
            live_compute_effective_note(Both, RemoteOnly, None),
            "Set to this computer and the coordinator; now traced by the coordinator only \
             because the finished picture comes from the coordinator."
        );
        assert_eq!(
            live_compute_effective_note(Both, LocalOnly, None),
            "Set to this computer and the coordinator; now traced by this computer only \
             because no coordinator is set up."
        );
        assert_eq!(
            live_compute_effective_note(RemoteOnly, LocalOnly, Some(Down::NoAnswer)),
            "Set to the coordinator only; now traced by this computer only because the \
             coordinator cannot be reached."
        );
    }

    /// A coordinator that is of no use is not shown as taking part, and the note says why.
    #[test]
    fn the_compute_note_says_why_this_computer_renders() {
        use Down::{NoAnswer, NoCapacity, Request};
        use LiveComputeTarget::{Both, LocalOnly, RemoteOnly};
        let rows = [
            (Both, false, true, None, Both, ""),
            (
                Both,
                false,
                true,
                Some(NoAnswer),
                LocalOnly,
                "because the coordinator cannot be reached.",
            ),
            (
                RemoteOnly,
                false,
                true,
                Some(NoCapacity),
                LocalOnly,
                "because the coordinator has no computer that can render.",
            ),
            (
                Both,
                false,
                true,
                Some(Request),
                LocalOnly,
                "because the coordinator could not render the picture.",
            ),
            (
                Both,
                true,
                true,
                Some(NoAnswer),
                RemoteOnly,
                "because the finished picture comes from the coordinator.",
            ),
            (LocalOnly, false, true, Some(NoAnswer), LocalOnly, ""),
            (Both, false, false, None, LocalOnly, "is set up."),
        ];
        for (configured, display_only, worker, down, effective, end) in rows {
            let served = effective_live_compute(configured, display_only, worker, down);
            assert_eq!(served, effective, "{configured:?} {down:?}");
            let note = live_compute_effective_note(configured, served, down);
            if end.is_empty() {
                assert_eq!(note, "", "{configured:?} {down:?}");
            } else {
                assert!(note.ends_with(end), "{note}");
            }
        }
    }

    // ---- Live rendering compute-target picker --------------------------

    #[test]
    fn live_compute_target_index_and_from_index_round_trip() {
        for target in [
            LiveComputeTarget::LocalOnly,
            LiveComputeTarget::RemoteOnly,
            LiveComputeTarget::Both,
        ] {
            let idx = live_compute_target_index(target);
            assert_eq!(live_compute_target_from_index(idx), target);
        }
    }

    #[test]
    fn live_compute_target_from_index_matches_expected_pills() {
        assert_eq!(
            live_compute_target_from_index(0),
            LiveComputeTarget::LocalOnly
        );
        assert_eq!(
            live_compute_target_from_index(1),
            LiveComputeTarget::RemoteOnly
        );
        assert_eq!(live_compute_target_from_index(2), LiveComputeTarget::Both);
    }

    #[test]
    fn live_compute_target_from_index_falls_back_to_both_for_unknown_values() {
        // Falls back to `Both`, matching `LiveComputeTarget::default()` and this
        // control's `2` initial pill state.
        assert_eq!(live_compute_target_from_index(-1), LiveComputeTarget::Both);
        assert_eq!(live_compute_target_from_index(99), LiveComputeTarget::Both);
    }
}
