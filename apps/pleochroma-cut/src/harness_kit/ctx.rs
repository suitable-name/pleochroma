//! What a scenario receives: the running app, the profile and the report, plus the common
//! operations (sweep, click-everything, health check).
//!
//! The scenario runner builds the context from the current app, report and profile.

use super::{
    Control, Skip, SweepOptions,
    app::{DEFAULT_SIZE, HarnessApp, MINIMUM_SIZE, pump},
    fixtures::{self, FixtureDesign},
    leftovers::Leftovers,
    profile::{Profile, SettingsSeed},
    query::WindowView,
    rough_color_seed, said,
    smoke::{self, SmokeHost, SmokeStats, pleochroma_smoke},
    sweep, sweep_options,
};
use crate::{harness_privacy::safe_text, harness_support};
use std::{path::PathBuf, time::Duration};
use uiprobe::{report::Report, smoke::Smoke};

/// The window sizes every state is swept at: a common laptop and the declared minimum.
pub const SWEEP_SIZES: [(u32, u32); 2] = [DEFAULT_SIZE, MINIMUM_SIZE];

use crate::harness_effects::{ends::reach_state, relaunch::relaunch_findings};
pub use crate::harness_effects::relaunch::shutdown_details;

/// Records whether this message card has a new key: launch id, card id and text.
///
/// Card ids restart with the app, so the launch id distinguishes cards across launches.
pub fn is_new_toast(
    reported: &mut Option<(usize, i32, String)>,
    shown: (usize, i32, String),
) -> bool {
    if reported.as_ref() == Some(&shown) {
        return false;
    }
    *reported = Some(shown);
    true
}

/// Everything a scenario may touch.
pub struct Ctx<'a> {
    /// The running app.
    pub app: &'a mut HarnessApp,
    /// The throw-away profile (scratch directory, settings seeding).
    pub profile: &'a Profile,
    /// Where findings go.
    pub report: &'a mut Report,
    /// The settings the scenario started with; used when the click-everything engine relaunches.
    pub seed: SettingsSeed,
    /// The problem `check_health` reported last, by launch id, card id and text.
    pub reported_toast: Option<(usize, i32, String)>,
    /// The words no finding may repeat.
    pub private_words: Vec<String>,
    pub(super) skipped: Option<Skip>,
}

impl<'a> Ctx<'a> {
    /// Builds the context for an existing profile and app.
    pub const fn new(
        app: &'a mut HarnessApp,
        profile: &'a Profile,
        report: &'a mut Report,
        seed: SettingsSeed,
    ) -> Self {
        Self {
            app,
            profile,
            report,
            seed,
            reported_toast: None,
            private_words: Vec::new(),
            skipped: None,
        }
    }

    /// Records the first skip reason.
    pub fn skip(&mut self, why: Skip) {
        self.skipped.get_or_insert(why);
    }

    /// Runs a check using a scratch report that may contain deliberately induced findings.
    pub fn with_scratch_report<R>(&mut self, run: impl FnOnce(&mut Ctx<'_>) -> R) -> (R, Report) {
        let mut report = Report::new(self.scratch_file("scratch-report"));
        let mut inner = Ctx::new(self.app, self.profile, &mut report, self.seed.clone());
        inner.private_words.clone_from(&self.private_words);
        let result = run(&mut inner);
        (result, report)
    }

    /// Turns what the app's shutdowns found wrong (a window that stayed open, a database handle
    /// that was not let go) into `shutdown` findings, tagged with `label`.
    pub fn report_shutdown_problems(&mut self, label: &str) {
        let problems = self.app.take_shutdown_problems();
        for detail in shutdown_details(label, &problems) {
            self.report.add_simple("-", "shutdown", detail);
        }
    }

    /// Sweeps one window view and records the findings, tagged with `label` (the UI state).
    pub fn sweep_view(&mut self, view: &WindowView, label: &str) {
        let findings = sweep(view, &sweep_options());
        let size = format!(
            "{} {:.0}x{:.0} {label}",
            view.name, view.size.0, view.size.1
        );
        self.report.add_all(findings, &size);
    }

    /// Sweeps the main window in its current state at every size in [`SWEEP_SIZES`], then
    /// restores the default size.
    pub fn sweep_main_at_sizes(&mut self, label: &str) {
        for (width, height) in SWEEP_SIZES {
            self.app.set_size(width, height);
            pump(50);
            let view = self.app.main_view();
            self.sweep_view(&view, label);
        }
        self.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    }

    /// Records pending panics, unexpected picker requests and shutdown problems.
    pub fn check_process(&mut self, label: &str) -> bool {
        let mut healthy = true;
        for panic in said::panics(&mut harness_support::take_expected_injected_panic) {
            healthy = false;
            let text = panic.safe(&self.private_words);
            self.report.add_simple("-", "panic", format!("{label}: {text}"));
        }
        for failure in said::picker_failures() {
            healthy = false;
            let text = failure.safe(&self.private_words);
            self.report.add_simple("-", "unexpected-file-dialog", format!("{label}: {text}"));
        }
        let problems = self.app.take_shutdown_problems();
        healthy &= problems.is_empty();
        for detail in shutdown_details(label, &problems) {
            self.report.add_simple("-", "shutdown", detail);
        }
        healthy
    }

    /// Checks process health and records the newest warning or error from the running app.
    pub fn check_health(&mut self, label: &str) -> bool {
        let mut healthy = self.check_process(label);
        if self.app.is_shut_down() {
            // A failed launch or reseed leaves no window; say so instead of panicking on
            // the missing app and hiding the original error.
            self.report.add_simple(
                "MainWindow",
                "app-not-running",
                format!("{label}: there is no running app to check"),
            );
            return false;
        }
        if let Some(problem) = harness_support::shown_problem() {
            healthy = false;
            let shown = (self.app.launch_id(), problem.card, problem.text.clone());
            if is_new_toast(&mut self.reported_toast, shown) {
                let message = safe_text(&self.private_words, &problem.text, "a toast");
                self.report.add_simple(
                    problem.window,
                    "error-toast",
                    format!("{label}: {}: {message}", problem.kind),
                );
            }
        }
        healthy
    }

    /// Records a finding `check`/`detail` when `condition` is false; returns `condition`.
    pub fn expect(&mut self, condition: bool, check: &str, detail: impl Into<String>) -> bool {
        if !condition {
            self.report.add_simple("-", check, detail);
        }
        condition
    }

    /// Pumps until `condition` holds or `timeout` (real time) passes; a timeout is a finding named
    /// `label`.
    pub fn wait_for(
        &mut self,
        label: &str,
        timeout: Duration,
        condition: impl FnMut() -> bool,
    ) -> bool {
        match super::reach(label, timeout, condition) {
            Ok(()) => true,
            Err(why) => self.expect(false, "timeout", why),
        }
    }

    /// Waits for a matching message after the mark and dismisses it if it is still visible.
    pub fn expect_message(&mut self, mark: usize, kind: &str, sentence: &str) -> bool {
        self.expect_message_within(mark, kind, sentence, super::waits::WORKER)
    }

    /// The bounded form used by checks of the harness itself.
    #[doc(hidden)]
    pub fn expect_message_within(
        &mut self,
        mark: usize,
        kind: &str,
        sentence: &str,
        timeout: Duration,
    ) -> bool {
        let mut matched = None;
        let result = super::reach("the expected message", timeout, || {
            matched = harness_support::message_after(mark, kind, sentence);
            matched.is_some()
        });
        if result.is_ok() && let Some(message) = matched {
            harness_support::message_seams::dismiss_logged(&message);
            return true;
        }

        let arrived: Vec<_> = said::messages(mark)
            .into_iter()
            .map(|message| {
                let text = message.said.safe(&self.private_words);
                format!("{} {}: {text}", message.window, message.kind)
            })
            .collect();
        let actual = if arrived.is_empty() {
            "no messages arrived after the mark".to_owned()
        } else {
            format!("received {}", arrived.join(" | "))
        };
        let sentence = safe_text(&self.private_words, sentence, "the expected message");
        self.expect(false, "expected-message", format!("wanted a {kind} message starting with {sentence:?}. {actual}"))
    }

    /// A path inside the profile's scratch directory for a file the scenario writes.
    #[must_use]
    pub fn scratch_file(&self, name: &str) -> PathBuf {
        self.profile.scratch_dir().join(name)
    }

    /// Installs fixtures into the fresh profile between shutting down and starting the app.
    pub fn relaunch_seeded(
        &mut self,
        label: &str,
        install: impl FnOnce(&Profile) -> Result<(), String>,
    ) -> bool {
        let end = self.app.relaunch_with(self.profile, &self.seed, install);
        self.report_relaunch(label, &end)
    }

    /// Restarts without wiping persisted data. Runs `between` with the app closed.
    pub fn restart(&mut self, label: &str, between: impl FnOnce() -> Result<(), String>) -> bool {
        let end = self.app.restart(between);
        self.report_relaunch(label, &end)
    }

    fn report_relaunch(&mut self, label: &str, end: &Result<(), String>) -> bool {
        let problems = self.app.take_shutdown_problems();
        for (check, detail) in relaunch_findings(label, &problems, end) {
            self.report.add_simple("-", check, detail);
        }
        end.is_ok()
    }

    /// Seeds the library with `designs`, relaunches the app with the scenario's settings seed,
    /// and waits (real time, up to 20 s) until the library list shows them; a timeout is a
    /// finding. The start-up offer for preview images is declined. Returns whether the app is up
    /// with the designs listed. An empty `designs` is the finding `library-not-listed`, and the
    /// answer is `false`.
    pub fn relaunch_with_library(&mut self, designs: &[FixtureDesign]) -> bool {
        self.relaunch_with_library_seeded(designs, false)
    }

    /// [`Self::relaunch_with_library`] for a scenario about the start-up offer for preview images:
    /// the offer stays on screen.
    pub fn relaunch_with_library_offered(&mut self, designs: &[FixtureDesign]) -> bool {
        self.relaunch_with_library_inner(designs, false)
    }

    /// [`Self::relaunch_with_library`]; with `rough_color_plan` the saved plan with a stored rough
    /// color ([`super::rough_color_seed`]) is written into the library after the designs and
    /// before the app starts. A seed that fails is a finding and the launch does not happen. An
    /// empty `designs` is the finding `library-not-listed`, and the answer is `false`.
    pub fn relaunch_with_library_seeded(
        &mut self,
        designs: &[FixtureDesign],
        rough_color_plan: bool,
    ) -> bool {
        if !self.relaunch_with_library_inner(designs, rough_color_plan) {
            return false;
        }
        match fixtures::decline_the_startup_offer(self.app) {
            Ok(()) => true,
            Err(why) => self.expect(false, "preview-offer", why),
        }
    }

    fn relaunch_with_library_inner(
        &mut self,
        designs: &[FixtureDesign],
        rough_color_plan: bool,
    ) -> bool {
        if let Err(why) = fixtures::require_designs(designs) {
            return self.expect(false, "library-not-listed", why);
        }
        if !self.relaunch_seeded("relaunch with a library", |profile| {
            fixtures::seed_library(profile, designs)
                .map_err(|error| format!("cannot seed the library: {error}"))?;
            if rough_color_plan {
                rough_color_seed::seed(profile)
                    .map_err(|error| format!("cannot seed the saved plan with a rough color: {error}"))?;
            }
            Ok(())
        }) {
            return false;
        }
        match fixtures::wait_for_library(self.app, designs.len()) {
            Ok(()) => true,
            Err(why) => self.expect(false, "library-not-listed", why),
        }
    }

    /// Runs the click-everything pass over the state `prepare` reaches. `prepare` runs after every
    /// relaunch (the app is fresh, with this scenario's settings seed) and must navigate to the
    /// state; for the startup state it does nothing.
    pub fn smoke_main(
        &mut self,
        label: &str,
        prepare: &mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
    ) -> SmokeStats {
        let smoke = pleochroma_smoke(label);
        self.smoke_main_with(&smoke, prepare)
    }

    /// Like [`Ctx::smoke_main`] with explicit settings (extra deny rules, allowed toasts ...).
    pub fn smoke_main_with(
        &mut self,
        smoke: &Smoke,
        prepare: &mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
    ) -> SmokeStats {
        self.smoke_main_inner(smoke, true, prepare)
    }

    /// [`Self::smoke_main_with`] for a `prepare` that shuts the app down and launches it again
    /// itself: restore skips its own relaunch, which would launch the app twice per restore.
    pub fn smoke_main_launching(
        &mut self,
        smoke: &Smoke,
        prepare: &mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
    ) -> SmokeStats {
        self.smoke_main_inner(smoke, false, prepare)
    }

    fn smoke_main_inner(
        &mut self,
        smoke: &Smoke,
        relaunch: bool,
        prepare: &mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
    ) -> SmokeStats {
        let before = self.report.len();
        let mut host = MainHost {
            label: &smoke.state,
            leftovers: Leftovers::new(smoke.state.as_str(), &[], &self.private_words),
            app: &mut *self.app,
            profile: self.profile,
            seed: &self.seed,
            report: &mut *self.report,
            relaunch,
            prepare,
        };
        let stats = smoke::run(&mut host, smoke);
        smoke::finish_pass(self, &smoke.state, &stats, before);
        stats
    }
}

/// [`SmokeHost`] for the main window: restore = relaunch + `prepare`.
struct MainHost<'a> {
    label: &'a str,
    leftovers: Leftovers,
    app: &'a mut HarnessApp,
    profile: &'a Profile,
    seed: &'a SettingsSeed,
    report: &'a mut Report,
    /// Whether restore launches the app; `false` when `prepare` does.
    relaunch: bool,
    prepare: &'a mut dyn FnMut(&mut HarnessApp) -> Result<(), String>,
}

impl SmokeHost for MainHost<'_> {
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
        Ok(self.views())
    }

    fn views(&self) -> Vec<WindowView> {
        vec![self.app.main_view()]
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
        super::smoke::engine_presses(control) && super::part::admits(control)
    }
}
