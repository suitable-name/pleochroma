//! Harness operations on the secondary windows (compare, planner, locate, rig, rough color, help,
//! color pattern) and on key chords sent to the main window.
//!
//! These are more `impl Ctx` blocks, kept apart from `ctx.rs` for size.

use super::{
    Control, SweepOptions,
    app::{HarnessApp, pump},
    ctx::Ctx,
    leftovers::Leftovers,
    profile::{Profile, SettingsSeed},
    query::WindowView,
    smoke::{self, DenyMatch, DenyRule, SmokeHost, SmokeStats, pleochroma_smoke},
    sweep_options,
};
use crate::{
    harness_effects::ends::reach_state,
    harness_support::{self, SecondaryWindow},
};
use slint::ComponentHandle;
use uiprobe::report::Report;

/// The window's declared `preferred-width/height` (what a user sees first), in logical pixels.
const fn default_size(which: SecondaryWindow) -> (u32, u32) {
    match which {
        SecondaryWindow::Compare => (1100, 780),
        SecondaryWindow::RoughPlanner => (1280, 820),
        SecondaryWindow::Locate => (1260, 820),
        SecondaryWindow::Rig => (1200, 780),
        SecondaryWindow::RoughColor => (1320, 860),
        SecondaryWindow::Help => (1000, 680),
        SecondaryWindow::ColorPattern => (1120, 780),
        SecondaryWindow::MaterialReference => (1180, 780),
        SecondaryWindow::Paths => (1100, 760),
    }
}

/// The window's declared `min-width/min-height`.
const fn minimum_size(which: SecondaryWindow) -> (u32, u32) {
    match which {
        SecondaryWindow::Compare | SecondaryWindow::MaterialReference => (640, 480),
        SecondaryWindow::RoughPlanner => (1040, 560),
        SecondaryWindow::Locate => (960, 560),
        SecondaryWindow::Rig => (900, 540),
        SecondaryWindow::RoughColor => (1000, 600),
        SecondaryWindow::Help => (640, 420),
        SecondaryWindow::ColorPattern => (960, 640),
        SecondaryWindow::Paths => (378, 480),
    }
}

/// The view of `which` when it is open.
fn open_view(which: SecondaryWindow) -> Option<WindowView> {
    which.shown_window().map(|shown| shown.view)
}

/// Resizes `which` (logical pixels) and lets its layout settle; `false` when it is not open.
fn resize(which: SecondaryWindow, (width, height): (u32, u32)) -> bool {
    let size = slint::LogicalSize::new(width as f32, height as f32);
    let done = which.shown_window().is_some_and(|shown| {
        shown.window().set_size(size);
        true
    });
    pump(50);
    done
}

impl Ctx<'_> {
    /// Sends a key chord to the main window, e.g. "Ctrl+S", "F5", "Escape", "?", "Ctrl+Shift+P",
    /// "Ctrl+Alt+2" (Slint `KeyPressed`/`KeyReleased` events, modifiers pressed first and released
    /// last), then pumps 50 ms. An unparsable chord is a `bad-chord` finding and sends nothing.
    ///
    /// A chord is no press of a control: it records nothing in the ledger and gives no credit.
    pub fn press(&mut self, chord: &str) {
        let window = self.app.ui().window();
        if let Err(finding) = uiprobe::view::press(window, chord) {
            self.report.add(finding);
        }
    }

    /// The view of an open secondary window, or `None` (no finding) when it is not open.
    #[must_use]
    pub fn secondary_view(which: SecondaryWindow) -> Option<WindowView> {
        open_view(which)
    }

    /// Sweeps an open secondary window at its default size and its minimum size; a closed window
    /// is a finding. `label` names the UI state.
    pub fn sweep_secondary(&mut self, which: SecondaryWindow, label: &str) {
        if !harness_support::is_window_open(which) {
            self.report.add_simple(
                which.type_name(),
                "window-not-open",
                format!("{label}: the window is not open, so it cannot be swept"),
            );
            return;
        }
        for size in [default_size(which), minimum_size(which)] {
            resize(which, size);
            if let Some(view) = open_view(which) {
                self.sweep_view(&view, label);
            }
        }
        resize(which, default_size(which));
    }

    /// Click-everything over a secondary window: `prepare` runs after every relaunch and must
    /// open the window (and reach the state); restore = relaunch + `prepare`, as `smoke_main`
    /// does.
    pub fn smoke_secondary(
        &mut self,
        which: SecondaryWindow,
        label: &str,
        prepare: &mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
    ) -> SmokeStats {
        self.smoke_secondary_inner(which, label, true, prepare)
    }

    /// [`Self::smoke_secondary`] for a `prepare` that shuts the app down and launches it again
    /// itself: restore skips its own relaunch, which would launch the app twice per restore.
    pub fn smoke_secondary_launching(
        &mut self,
        which: SecondaryWindow,
        label: &str,
        prepare: &mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
    ) -> SmokeStats {
        self.smoke_secondary_inner(which, label, false, prepare)
    }

    fn smoke_secondary_inner(
        &mut self,
        which: SecondaryWindow,
        label: &str,
        relaunch: bool,
        prepare: &mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
    ) -> SmokeStats {
        let mut config = pleochroma_smoke(format!("{} {label}", which.type_name()));
        config.extra_deny = SECONDARY_DENY.to_vec();
        let before = self.report.len();
        let mut host = SecondaryHost {
            label: &config.state,
            leftovers: Leftovers::new(config.state.as_str(), &[], &self.private_words),
            which,
            relaunch,
            app: &mut *self.app,
            profile: self.profile,
            seed: &self.seed,
            report: &mut *self.report,
            prepare,
        };
        let stats = smoke::run(&mut host, &config);
        smoke::finish_pass(self, &config.state, &stats, before);
        stats
    }
}

/// Extra deny rules of the secondary-window smoke: the window is closed by its own scenarios,
/// so a click on its close button would only make the engine see a vanished window.
const SECONDARY_DENY: &[DenyRule] = &[DenyRule::label(
    DenyMatch::Exact,
    "Close",
    "closes the window under test",
)];

/// [`SmokeHost`] for one secondary window: restore = relaunch + `prepare`; the window must be
/// open afterwards.
struct SecondaryHost<'a> {
    label: &'a str,
    leftovers: Leftovers,
    which: SecondaryWindow,
    relaunch: bool,
    app: &'a mut HarnessApp,
    profile: &'a Profile,
    seed: &'a SettingsSeed,
    report: &'a mut Report,
    prepare: &'a mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
}

impl SmokeHost for SecondaryHost<'_> {
    fn restore(&mut self) -> Result<Vec<WindowView>, String> {
        let (profile, seed) = (self.profile, self.seed);
        self.leftovers.begin();
        let launched = reach_state(
            self.app,
            self.label,
            self.relaunch,
            |app| app.relaunch(profile, seed),
            |_| Ok(()),
        );
        self.leftovers
            .report(self.app, self.report, "before the state was opened");
        launched?;
        let opened = reach_state(
            self.app,
            self.label,
            false,
            |_| Ok(()),
            &mut *self.prepare,
        );
        self.leftovers.report(self.app, self.report, "opening");
        opened?;
        pump(50);
        match open_view(self.which) {
            Some(view) => Ok(vec![view]),
            None => Err(format!(
                "{} is not open after the scenario's prepare step",
                self.which.type_name()
            )),
        }
    }

    fn views(&self) -> Vec<WindowView> {
        open_view(self.which).into_iter().collect()
    }

    fn notice(&mut self) -> Option<(String, String)> {
        self.app.error_notice(&[])
    }

    fn clear_notice(&mut self) {
        self.app.clear_notice();
    }

    fn main_alive(&self) -> bool {
        self.app.is_open()
    }

    fn report(&mut self) -> &mut Report {
        &mut *self.report
    }

    fn sweep_options(&self) -> SweepOptions {
        sweep_options()
    }

    fn admits(&self, control: &Control) -> bool {
        smoke::engine_presses(control) && super::part::admits(control)
    }
}
