//! The window comparison follows the open design and the Baseline.
//!
//! The pane of the main window follows its own form. The window is built again from the
//! entry it was opened with whenever the design or the Baseline moves, on the camera it has,
//! or closed with the reason when it cannot be.

use super::{
    entries::{self, Entry, Opening},
    host::{self, Surface},
    origins::VariantSide,
    wiring,
};
use crate::{
    MainWindow,
    gui::{
        editor::callbacks,
        messages::{self, MessageKind},
    },
};
use pleochroma_editor::{HistoryDesignId, ResultBasis};

/// Said when a pair of the design that is gone is closed.
const PAIR_CLOSED_TEXT: &str =
    "The comparison was closed: it belonged to the design that is no longer open.";

/// What a window comparison was built from, to tell when it has to be built again.
#[derive(Clone)]
pub(super) struct Follow {
    /// What the comparison was opened on.
    pub(super) entry: Entry,
    /// The design it was built from.
    pub(super) basis: ResultBasis,
    /// The epoch of the Baseline it was built beside.
    pub(super) baseline: u64,
}

/// What a move of the design or a new Baseline means for a window comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Step {
    /// It still shows what it says.
    Keep,
    /// It is built again from its entry.
    Rebuild,
    /// It belongs to a document that is gone.
    Close,
}

/// What `follow` needs once the design is `now` and the Baseline epoch is `baseline`.
pub(super) fn step(follow: &Follow, now: &HistoryDesignId, baseline: u64) -> Step {
    match &follow.entry {
        Entry::Baseline if follow.baseline != baseline || !follow.basis.describes(now) => {
            Step::Rebuild
        }
        Entry::Pair(_) if !follow.basis.same_document(now) => Step::Close,
        Entry::Pair(sides)
            if sides.iter().any(VariantSide::is_open) && !follow.basis.describes(now) =>
        {
            Step::Rebuild
        }
        _ => Step::Keep,
    }
}

/// The design or the Baseline changed: the window comparison is built again, closed or kept.
pub(in crate::gui::editor) fn follow_design(ui: &MainWindow, design: &HistoryDesignId) {
    let Some(deps) = wiring::entry_deps() else {
        return;
    };
    let baseline = callbacks::baseline_marker().0;
    let planned = host::with_live_on(Surface::Window, |live| {
        live.follow()
            .map(|follow| (step(follow, design, baseline), follow.entry.clone()))
    });
    let Some((_, Some((next, entry)))) = planned else {
        return;
    };
    match next {
        Step::Keep => {}
        Step::Rebuild => {
            if let Err(refusal) = entries::try_open(&deps, entry, Opening::Follows) {
                host::close_window(true);
                if let Some(reason) = refusal.reason() {
                    messages::tell_in(
                        ui,
                        &format!("The comparison was closed. {reason}"),
                        MessageKind::Warning,
                    );
                }
            }
        }
        Step::Close => {
            host::close_window(true);
            messages::tell_in(ui, PAIR_CLOSED_TEXT, MessageKind::Info);
        }
    }
}

/// The Baseline was replaced while the design stayed.
pub(in crate::gui::editor) fn baseline_changed(ui: &MainWindow) {
    if let Some(deps) = wiring::entry_deps() {
        follow_design(ui, &deps.watch.now());
    }
}

#[cfg(test)]
mod tests;
