//! Desktop UI harness for `pleochroma-cut` (custom `main`, `harness = false`), on the published
//! `uiprobe` crate.
//!
//! Drives the real `MainWindow` with all its Rust wiring on Slint's testing backend, inside a
//! throw-away profile, and collects every problem into `target/ui-harness/report.md`. The
//! process exits non-zero when anything was found.
//! Single components are tested in `tests/ui_units`.
//!
//! Run: `cargo ui-harness` (see `.cargo/config.toml`), or
//! `cargo test -p pleochroma-cut --features ui-harness --test ui_harness` with the environment
//! variable `SLINT_EMIT_DEBUG_INFO=1` set (the element query API needs Slint debug info).
//! Extra arguments that do not start with `-` filter scenarios by name substring. With
//! `UI_HARNESS_PRINT_REPORT` set, the whole report goes to the output as JSON too.
//!
//! Run order (the crate runner): profile (env redirect, working directory, guarded paths) ->
//! testing backend -> scenarios -> coverage gate -> teardown -> report. Each scenario starts
//! the app with its own settings seed, runs, and closes it; what the closing finds wrong is a
//! finding of that scenario. A first launch that fails is the first scenario's `launch` finding
//! (`<scenario>: cannot start: ...`).

mod coverage_allow;
mod scenarios;
use pleochroma_cut::harness_effects::coverage_copy;
use pleochroma_cut::harness_kit as support;

use std::{
    cell::{Cell, OnceCell, RefCell},
    fs,
    path::Path,
    process::ExitCode,
    rc::Rc,
};
use support::{
    HarnessApp, SettingsSeed,
    app::{DEFAULT_SIZE, MINIMUM_SIZE},
    finish::finish_run,
    launch::{ScenarioSteps, run_isolated},
    privacy::{owner_homes, scrub_report},
    profile::print_shutdown_summary,
    sweep_options,
};
use uiprobe::{
    Harness,
    backend::require_debug_info,
    coverage::{Coverage, GateRule},
    profile::{Profile as HarnessProfile, request_abort},
    report::{Finding, Format},
};

/// The app, shared by the scenario closures and the teardown (one UI thread).
type SharedApp = Rc<RefCell<HarnessApp>>;

/// Startup state shared by the scenario closures of this harness process.
#[derive(Default)]
struct Startup {
    event_loop: OnceCell<Result<(), String>>,
    checked_debug_info: Cell<bool>,
}

/// Drains the startup signal and leaves last-window close independent of the event loop.
fn start_explicit_quit_loop() -> Result<(), String> {
    // A pump queues its own Quit. Last-window closes would add more, leaving callbacks behind
    // old Quit signals across relaunches. Set the mode once, before the first window can open.
    slint::quit_event_loop().map_err(|error| format!("cannot queue the startup quit: {error}"))?;
    slint::run_event_loop_until_quit()
        .map_err(|error| format!("cannot start the explicit-quit event loop: {error}"))
}

/// A scenario body as the crate runs it, spelled out so a closure is inferred for every lifetime
/// of the crate context.
type ScenarioBody = dyn FnMut(&mut uiprobe::Ctx<'_>) -> Result<(), Finding>;

fn main() -> ExitCode {
    let homes = owner_homes();
    let report_dir = uiprobe::target_dir!().join("ui-harness");
    // The app's stone estimator, so the harness renders what the app renders (every process,
    // the parent and each worker, runs this `main`).
    pleochroma::optics::raytracer::set_default_estimator(
        pleochroma::optics::raytracer::Estimator::APP_DEFAULT,
    );
    // Every process (the parent and each worker runs this `main`): the design viewport traces
    // nothing, see `disable_viewport_rendering`.
    pleochroma_cut::harness_support::disable_viewport_rendering();
    let scan_root = match coverage_scan_root() {
        Ok(root) => root,
        Err(message) => {
            eprintln!("ui-harness: cannot prepare the coverage scan folder: {message}");
            return ExitCode::FAILURE;
        }
    };
    // `scan_root` holds the folder's use lock and must live until `main` returns: the coverage
    // gate reads the folder at the end of the run.
    let harness = Harness::new()
        .profile(
            HarnessProfile::isolated()
                .name_prefix("pleochroma-ui-harness")
                .guard_paths(|| {
                    vec![
                        pleochroma_cut::harness_support::settings_path(),
                        pleochroma_cut::harness_support::database_path(),
                    ]
                }),
        )
        .sizes([DEFAULT_SIZE, MINIMUM_SIZE])
        .sweep_options(sweep_options())
        .coverage(
            Coverage::scan(scan_root.path())
                .allow(&allow_list())
                .gate_when(GateRule::Armed)
                .label_props(&["reader_label", "slider_label"])
                // The properties that carry a site's accessible name, in the order the gate
                // tries them (the first literal a site sets wins over its `text`). The kit's
                // menu rows, bar buttons and place segments announce `label`, the toolbar
                // toggles and lighting menu rows `name`, `MachineSlider` `accessible`, and
                // `SizeRow` / `DegreeField` name their field with `field_label`. The two that
                // name the FIELD come first: a site that also sets `label` or `name` uses it as
                // its visible caption. `label` comes before `reader_label` for `PrintedChip`,
                // whose chip announces "Printed " + `label` (its `reader_label` is the field's).
                .reader_props(&[
                    "accessible",
                    "field_label",
                    "label",
                    "reader_label",
                    "slider_label",
                    "name",
                ])
                .callback_hint(
                    "add a table row in scenarios/coverage/ or an allow-list entry with a reason",
                ),
        )
        .report_dir(report_dir.clone())
        .formats([Format::Markdown]);

    let app: SharedApp = Rc::new(RefCell::new(HarnessApp::empty()));
    let startup = Rc::new(Startup::default());
    let mut harness = harness;
    for piece in scenarios::all() {
        harness = register(harness, &app, &startup, piece);
    }
    let teardown_app = Rc::clone(&app);
    let report = harness
        .teardown(move || {
            // Every scenario closes the app itself (`run_scenario`), where the report is open.
            // Only a run that was aborted can still hold an open app here, which no scenario
            // could close: it is shut down and what that finds wrong is printed. Then comes
            // the shutdown summary: shutdowns that left handles alive, and the move to a fresh
            // working directory when the database was still locked.
            let mut app = teardown_app.borrow_mut();
            app.shutdown();
            for problem in app.take_shutdown_problems() {
                eprintln!("ui-harness: shutdown problem: {problem}");
            }
            print_shutdown_summary();
        })
        .run_to_report();
    // The crate prints the first findings only. A run whose report folder is out of reach (a
    // remote machine) gets all of them in its output.
    if std::env::var_os("UI_HARNESS_PRINT_REPORT").is_some() {
        println!("ui-harness: report\n{}\nui-harness: end of report", report.render_json());
    }
    let status = finish_run(report, &allow_list());
    if let Err(why) = scrub_report(&report_dir, &homes) {
        eprintln!("ui-harness: could not clean the report: {why}");
        return ExitCode::FAILURE;
    }
    status
}

/// The folder the coverage scan reads: the app's and the kit's `.slint` files, prepared once
/// and published atomically in the report directory ([`coverage_copy`]). A copy error ends the
/// run with its message; it never falls back to a stale or partial folder.
fn coverage_scan_root() -> Result<coverage_copy::ScanRoot, String> {
    let parent = uiprobe::target_dir!().join("ui-harness");
    fs::create_dir_all(&parent).map_err(|e| format!("cannot create {}: {e}", parent.display()))?;
    coverage_copy::scan_root(Path::new(env!("CARGO_MANIFEST_DIR")), &parent)
}

/// The coverage allow list: `coverage_allow::ALLOW`.
fn allow_list() -> Vec<(&'static str, &'static str)> {
    coverage_allow::ALLOW.to_vec()
}

/// Registers one piece: relaunch the app with the piece's settings seed, run it, check the
/// health and shut down the app at its end. See `pleochroma_cut::harness_kit` for the
/// scenario contract. A `last` piece is registered with `Harness::scenario_last` (it runs after every
/// ordinary one and, in a parallel run, sees the coverage of all workers).
fn register(
    harness: Harness,
    app: &SharedApp,
    startup: &Rc<Startup>,
    piece: scenarios::Piece,
) -> Harness {
    let scenarios::Piece {
        name,
        seed: seed_of,
        run,
        last,
        part,
        needed,
    } = piece;
    let registered = name.clone();
    let app = Rc::clone(app);
    let startup = Rc::clone(startup);
    // Boxed with the scenario signature spelled out, so the closure is inferred for every lifetime
    // of the crate context (it is registered through one of two methods below).
    let body: Box<ScenarioBody> = Box::new(move |cx| {
        // The runner installs the testing backend before invoking any selected closure.
        startup
            .event_loop
            .get_or_init(start_explicit_quit_loop)
            .as_ref()
            .map_err(|error| Finding::simple("launch", format!("{name}: {error}")))?;
        // A piece that has nothing to do (a coverage chunk whose callbacks were all driven by
        // other pieces) costs no relaunch.
        if needed.as_ref().is_some_and(|needed| !needed()) {
            return Ok(());
        }
        let seed = seed_of();
        let private_root = cx.profile().root().to_path_buf();
        let mut guard = app.borrow_mut();
        let mut start = Start {
            cx,
            app: &app,
            guard: &mut guard,
            name: &name,
            seed,
            part,
            run: &run,
            checked_debug_info: &startup.checked_debug_info,
            problems: Vec::new(),
        };
        // A panic or failure of the shutdown, reseed or start-up of this launch is a
        // finding, and the scenario does not run.
        run_isolated(&name, &private_root, &mut start)
    });
    if last {
        harness.scenario_last(registered, body)
    } else {
        harness.scenario(registered, body)
    }
}

/// The runner's steps for one piece.
struct Start<'s, 'c> {
    cx: &'s mut uiprobe::Ctx<'c>,
    app: &'s SharedApp,
    guard: &'s mut HarnessApp,
    name: &'s str,
    seed: SettingsSeed,
    part: Option<(usize, usize)>,
    run: &'s scenarios::RunFn,
    checked_debug_info: &'s Cell<bool>,
    /// What the shutdown of the wipe step found wrong.
    problems: Vec<String>,
}

impl ScenarioSteps for Start<'_, '_> {
    fn wipe(&mut self) -> Result<(), String> {
        let profile = self.cx.profile();
        self.problems = self.guard.wipe_for_relaunch(profile)?;
        // Scratch files are one scenario's. The scenarios of a process share the profile, and a
        // file an earlier one left makes Save As ask before replacing it, and ends every wait
        // for "the file is there" at once.
        let scratch = profile.scratch_dir();
        if profile.wipe_dir(&scratch) {
            Ok(())
        } else {
            Err("the scratch folder of the scenario before could not be removed".to_owned())
        }
    }

    fn reseed(&mut self) -> Result<(), String> {
        HarnessApp::reseed(self.cx.profile(), &self.seed);
        Ok(())
    }

    fn launch(&mut self) -> Result<(), String> {
        let problems = std::mem::take(&mut self.problems);
        self.guard.start_wiped(problems, |_| ())?;
        if !self.checked_debug_info.replace(true) {
            // The element API needs Slint debug info; without it every query would silently
            // return nothing. Ends the run after this scenario, profile deleted.
            if let Err(message) = require_debug_info(&self.guard.main_view().root) {
                request_abort(message);
            }
        }
        Ok(())
    }

    fn abandon(&mut self) {
        self.guard.shutdown();
        // A start that panicked half-way leaves thread-locals holding the database.
        pleochroma_cut::harness_support::release_window_state();
    }

    fn scenario(&mut self) {
        let Self {
            cx,
            app,
            guard,
            name,
            seed,
            part,
            run,
            ..
        } = self;
        // The toast readers serve the crate's own end-of-scenario `check_health`; they see
        // nothing while a scenario holds the app (try_borrow), so the in-scenario checks stay
        // `Ctx::check_health`'s.
        let reader = Rc::clone(app);
        cx.on_error_notice("MainWindow", move || {
            // The report is cleaned as a whole.
            reader.try_borrow().ok().and_then(|a| a.error_notice(&[]))
        });
        let clearer = Rc::clone(app);
        cx.clear_notice_with(move || {
            if let Ok(a) = clearer.try_borrow() {
                a.clear_notice();
            }
        });
        let (report, profile) = cx.parts();
        let setup = support::run::ScenarioSetup {
            name,
            seed: seed.clone(),
            part: *part,
            private_words: &[],
        };
        support::run::run_scenario(
            report,
            profile,
            guard,
            &setup,
            &mut |ctx| {
                run(ctx);
                Ok(())
            },
            &mut |_, _| (),
        );
        guard.clear_notice();
    }
}
