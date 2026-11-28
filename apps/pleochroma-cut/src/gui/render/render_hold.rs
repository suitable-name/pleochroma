//! The render hold: while Optimize, Deep Solve or an Angle Sweep runs, the live render of the main
//! picture is paused so the search has the machine to itself.
//!
//! A run calls [`begin`] when it starts and [`end`] on every way it finishes (result, error,
//! cancel, abandoned). The hold is a set of reasons, so a second run that starts while the first
//! is winding down never loses its hold when the first one ends. While the set is not empty,
//! [`is_held`] is `true`, `render_visibility` treats the main picture as not visible, and
//! `ViewportModel.render_hold_reason` carries the sentence of the first reason. The hold touches
//! neither the Optimize comparison's own pictures nor an export.
//!
//! Everything runs on the UI thread; the state is thread-local.

use crate::{
    MainWindow, ViewportModel, bridge::render_thread::RenderContext,
    gui::render::render_visibility::recompute_tab_visible,
};
use slint::ComponentHandle;
use std::{
    cell::RefCell,
    sync::{Arc, Mutex},
};

/// What holds the render.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::gui) enum HoldReason {
    /// An Optimize run.
    Optimize,
    /// A Deep Solve.
    DeepSolve,
    /// An Angle Sweep, One Tier or Two Tiers.
    AngleSweep,
}

impl HoldReason {
    /// The sentence the picture shows while this reason holds the render.
    const fn text(self) -> &'static str {
        match self {
            Self::Optimize => "Paused while Optimize runs",
            Self::DeepSolve => "Paused while Deep Solve runs",
            Self::AngleSweep => "Paused while the Angle Sweep runs",
        }
    }
}

/// The reasons that hold the render now, in the order they began.
#[derive(Debug, Default)]
struct HoldSet {
    reasons: Vec<HoldReason>,
}

impl HoldSet {
    /// Adds `reason`; `true` when the set changed.
    fn begin(&mut self, reason: HoldReason) -> bool {
        if self.reasons.contains(&reason) {
            return false;
        }
        self.reasons.push(reason);
        true
    }

    /// Removes `reason`; `true` when the set changed.
    fn end(&mut self, reason: HoldReason) -> bool {
        let before = self.reasons.len();
        self.reasons.retain(|held| *held != reason);
        self.reasons.len() != before
    }

    /// Whether any reason holds the render.
    const fn is_held(&self) -> bool {
        !self.reasons.is_empty()
    }

    /// The sentence of the first reason, or `""` when nothing holds the render.
    fn text(&self) -> &'static str {
        self.reasons.first().map_or("", |reason| reason.text())
    }
}

thread_local! {
    /// The reasons that hold the render now.
    static HOLD: RefCell<HoldSet> = const { RefCell::new(HoldSet { reasons: Vec::new() }) };

    /// The render context of the last [`install`] or [`begin`], for the sites that have no
    /// context of their own ([`begin_installed`], [`end_installed`]).
    static CONTEXT: RefCell<Option<Arc<Mutex<RenderContext>>>> = const { RefCell::new(None) };
}

/// Whether a run holds the render of the main picture. UI thread only.
#[must_use]
pub(in crate::gui) fn is_held() -> bool {
    HOLD.with(|hold| hold.borrow().is_held())
}

/// Remembers `render_ctx` for [`begin_installed`] and [`end_installed`].
pub(in crate::gui) fn install(render_ctx: &Arc<Mutex<RenderContext>>) {
    CONTEXT.with(|slot| *slot.borrow_mut() = Some(Arc::clone(render_ctx)));
}

/// The context [`install`] or [`begin`] remembered.
fn installed() -> Option<Arc<Mutex<RenderContext>>> {
    CONTEXT.with(|slot| slot.borrow().clone())
}

/// Pushes the hold's sentence to the picture and recomputes whether the render is visible.
fn publish(ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
    let text = HOLD.with(|hold| hold.borrow().text());
    ui.global::<ViewportModel>()
        .set_render_hold_reason(text.into());
    recompute_tab_visible(ui, render_ctx);
}

/// Holds the render for `reason`. Beginning a reason that is held already changes nothing.
pub(in crate::gui) fn begin(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    reason: HoldReason,
) {
    install(render_ctx);
    if HOLD.with(|hold| hold.borrow_mut().begin(reason)) {
        publish(ui, render_ctx);
    }
}

/// Lets go of `reason`. Ending a reason that is not held changes nothing, so every way a run
/// finishes may call it.
pub(in crate::gui) fn end(
    ui: &MainWindow,
    render_ctx: &Arc<Mutex<RenderContext>>,
    reason: HoldReason,
) {
    if HOLD.with(|hold| hold.borrow_mut().end(reason)) {
        publish(ui, render_ctx);
    }
}

/// [`begin`] with the context [`install`] remembered.
pub(in crate::gui) fn begin_installed(ui: &MainWindow, reason: HoldReason) {
    match installed() {
        Some(render_ctx) => begin(ui, &render_ctx, reason),
        None => {
            tracing::warn!("render hold {reason:?} began before a render context was installed");
        }
    }
}

/// [`end`] with the context [`install`] or [`begin`] remembered. With none remembered nothing
/// began, so nothing is held.
pub(in crate::gui) fn end_installed(ui: &MainWindow, reason: HoldReason) {
    if let Some(render_ctx) = installed() {
        end(ui, &render_ctx, reason);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_empty_set_holds_nothing_and_says_nothing() {
        let set = HoldSet::default();
        assert!(!set.is_held());
        assert_eq!(set.text(), "");
    }

    #[test]
    fn a_reason_holds_until_it_ends() {
        let mut set = HoldSet::default();
        assert!(set.begin(HoldReason::Optimize));
        assert!(set.is_held());
        assert!(set.end(HoldReason::Optimize));
        assert!(!set.is_held());
    }

    #[test]
    fn beginning_or_ending_twice_changes_nothing() {
        let mut set = HoldSet::default();
        assert!(set.begin(HoldReason::DeepSolve));
        assert!(!set.begin(HoldReason::DeepSolve), "already held");
        assert!(set.end(HoldReason::DeepSolve));
        assert!(!set.end(HoldReason::DeepSolve), "already let go");
        assert!(!set.end(HoldReason::AngleSweep), "never held");
    }

    #[test]
    fn the_first_reason_to_begin_names_the_hold() {
        let mut set = HoldSet::default();
        set.begin(HoldReason::AngleSweep);
        set.begin(HoldReason::Optimize);
        assert_eq!(set.text(), "Paused while the Angle Sweep runs");
        set.end(HoldReason::AngleSweep);
        assert_eq!(set.text(), "Paused while Optimize runs");
        assert!(set.is_held());
    }

    #[test]
    fn each_reason_has_its_sentence() {
        assert_eq!(HoldReason::Optimize.text(), "Paused while Optimize runs");
        assert_eq!(HoldReason::DeepSolve.text(), "Paused while Deep Solve runs");
        assert_eq!(
            HoldReason::AngleSweep.text(),
            "Paused while the Angle Sweep runs"
        );
    }

    #[test]
    fn the_thread_local_hold_starts_empty() {
        assert!(!is_held());
    }
}
