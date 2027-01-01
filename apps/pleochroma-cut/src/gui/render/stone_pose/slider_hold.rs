//! The pose sliders hold the Stone Shadow update until release or inactivity.

use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use slint::{ComponentHandle, Timer, TimerMode};

use super::super::drag_holds;
use crate::{MainWindow, bridge::render_thread::RenderContext};

/// How long a slider may stand still before its hold is let go. A slider reports its release, by
/// mouse and by key; the time limit is for a release that is lost, for example when the window
/// loses the pointer.
const SLIDER_HOLD_TIMEOUT: Duration = Duration::from_millis(400);

/// The hold of a slider on the shadow: set with each live step, released with the slider's
/// release or when the steps stop ([`SLIDER_HOLD_TIMEOUT`]).
#[derive(Default)]
pub(super) struct SliderHold {
    timer: Timer,
}

impl SliderHold {
    pub(super) fn engage(&self, ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
        drag_holds::change(ui, render_ctx, |holds| holds.pose.slider_held = true);
        let ui_weak = ui.as_weak();
        let render_ctx = Arc::clone(render_ctx);
        self.timer
            .start(TimerMode::SingleShot, SLIDER_HOLD_TIMEOUT, move || {
                if let Some(ui) = ui_weak.upgrade() {
                    drag_holds::change(&ui, &render_ctx, |holds| holds.pose.slider_held = false);
                }
            });
    }

    pub(super) fn release(&self, ui: &MainWindow, render_ctx: &Arc<Mutex<RenderContext>>) {
        if self.timer.running() {
            self.timer.stop();
            drag_holds::change(ui, render_ctx, |holds| holds.pose.slider_held = false);
        }
    }
}
