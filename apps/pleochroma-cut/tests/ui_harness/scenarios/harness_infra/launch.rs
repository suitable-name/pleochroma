//! Two panicking launches, a failed reseed and a clean recovery through the
//! runner's own start sequence (`support::launch::run_isolated`).

use crate::support::{
    Ctx, FixtureDesign, HarnessApp, Profile, SettingsSeed,
    fixtures::seed_library,
    app::{pump, wait_until},
    launch::{ScenarioSteps, run_isolated},
    library_source::{copy_database, relaunch_with_database},
};
use pleochroma_cut::{
    CompareModel, EditorModel, HelpModel, RawTextModel, RoughPlanModel, harness_support,
};
use slint::ComponentHandle;
use std::{
    fs,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::Duration,
};
use uiprobe::report::Finding;

/// A one-tier-set design of this test (no published design).
fn fixture(title: &str, file_name: &'static str) -> FixtureDesign {
    FixtureDesign {
        title: "harness launch fixture",
        file_name,
        asc: format!(
            "GemCad 5.0\ng 96 0.0\ny 8 y\nI 1.54\nH {title}\n\
             a -43.0 0.7 96 12 24 36 48 60 72 84\n\
             a 35.0 0.6 96 12 24 36 48 60 72 84\n\
             a 0.0 0.3 16\n"
        ),
    }
}

/// What one attempt does.
#[derive(Clone, Copy)]
enum Script {
    /// Reseeds the library with this design and starts normally.
    Clean(&'static str),
    /// The launch panics with this message.
    Panic(&'static str),
    /// The fixture installer refuses an empty design.
    BrokenReseed,
}

/// The steps of the attempts: the real wipe, reseed and launch, except where the script fails.
struct Scripted<'a> {
    app: &'a mut HarnessApp,
    profile: &'a Profile,
    seed: SettingsSeed,
    script: Script,
    launches: usize,
    abandoned: usize,
    retired_panics: usize,
    closed: usize,
    /// The library's design addresses, read each time the scenario runs.
    seen: Vec<Vec<String>>,
}

impl ScenarioSteps for Scripted<'_> {
    fn wipe(&mut self) -> Result<(), String> {
        // Problems of earlier shutdowns are not expected here; the last check reads them.
        let previous = self.app.is_open().then(|| self.app.ui().as_weak());
        let problems = self.app.wipe_for_relaunch(self.profile)?;
        if problems.is_empty() {
            self.closed += usize::from(previous.is_some_and(|window| window.upgrade().is_none()));
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }

    fn reseed(&mut self) -> Result<(), String> {
        HarnessApp::reseed(self.profile, &self.seed);
        match self.script {
            Script::Clean(file_name) => {
                seed_library(self.profile, &[fixture(file_name, file_name)])
            }
            Script::Panic(_) => seed_library(self.profile, &[fixture("stale", "stale.asc")]),
            Script::BrokenReseed => seed_library(
                self.profile,
                &[FixtureDesign {
                    title: "broken",
                    file_name: "broken.asc",
                    asc: String::new(),
                }],
            ),
        }
    }

    fn launch(&mut self) -> Result<(), String> {
        self.launches += 1;
        self.app.start_wiped(Vec::new(), |_| {
            if let Script::Panic(message) = self.script {
                panic!("{message}");
            }
        })
    }

    fn abandon(&mut self) {
        self.abandoned += 1;
        if matches!(self.script, Script::Panic(_))
            && self.app.is_shut_down()
            && self.app.view_workers_drained()
            && harness_support::database_released()
        {
            self.retired_panics += 1;
        }
        self.app.shutdown();
        harness_support::release_window_state();
    }

    fn scenario(&mut self) {
        self.seen.push(library_addresses());
    }
}

/// The local design addresses in the profile's library, read through a connection of its own.
fn library_addresses() -> Vec<String> {
    let read = || -> rusqlite::Result<Vec<String>> {
        let db = rusqlite::Connection::open(harness_support::database_path())?;
        db.prepare("SELECT url FROM diagram_entries WHERE url LIKE 'local://%' ORDER BY url")?
            .query_map([], |row| row.get(0))?
            .collect()
    };
    read().unwrap_or_else(|e| vec![format!("unreadable: {e}")])
}

/// Each failure has its own finding and no scenario; the clean start after them sees only its
/// own fixture. Dropping the second panic, or going on with the previous profile, fails here.
pub(super) fn launch_and_reseed_failures_are_isolated(ctx: &mut Ctx<'_>) {
    let root = ctx.profile.root().to_path_buf();
    let mut steps = Scripted {
        app: &mut *ctx.app,
        profile: ctx.profile,
        seed: ctx.seed.clone(),
        script: Script::Clean("before.asc"),
        launches: 0,
        abandoned: 0,
        retired_panics: 0,
        closed: 0,
        seen: Vec::new(),
    };
    let findings: Vec<Option<Finding>> = [
        Script::Clean("before.asc"),
        Script::Panic("injected start-up panic one"),
        Script::Panic("injected start-up panic two"),
        Script::BrokenReseed,
        Script::Clean("fresh.asc"),
    ]
    .into_iter()
    .map(|script| {
        steps.script = script;
        run_isolated("scripted", &root, &mut steps).err()
    })
    .collect();
    let (launches, abandoned, closed) = (steps.launches, steps.abandoned, steps.closed);
    let retired_panics = steps.retired_panics;
    let seen = std::mem::take(&mut steps.seen);

    check_findings(ctx, &findings, &root.display().to_string());
    ctx.expect(
        launches == 4 && abandoned == 3,
        "harness-infra",
        format!("expected 4 launches and 3 abandoned starts, got {launches} and {abandoned}"),
    );
    ctx.expect(
        retired_panics == 2,
        "harness-infra",
        format!("both visible launches must retire during unwind before abandon, observed {retired_panics}"),
    );
    ctx.expect(
        closed == 2,
        "harness-infra",
        format!("the scripted wipes must close two shown main windows, observed {closed}"),
    );
    let expected = [
        vec!["local://before.asc".to_owned()],
        vec!["local://fresh.asc".to_owned()],
    ];
    ctx.expect(
        seen == expected,
        "harness-infra",
        format!("only the two clean starts run, each on its own library: {seen:?}"),
    );
    finish_on_a_fresh_app(ctx);
}

/// One finding per failed attempt, each naming only its own failure and not the profile.
fn check_findings(ctx: &mut Ctx<'_>, findings: &[Option<Finding>], profile_text: &str) {
    let check = |at: usize| findings[at].as_ref().map_or("", |f| f.check.as_str());
    let detail = |at: usize| findings[at].as_ref().map_or("", |f| f.detail.as_str());
    ctx.expect(
        findings[0].is_none() && findings[4].is_none(),
        "harness-infra",
        format!(
            "the clean starts must succeed: {:?} / {:?}",
            detail(0),
            detail(4)
        ),
    );
    ctx.expect(
        check(1) == "launch-panic"
            && detail(1).starts_with("scripted: ")
            && detail(1).contains("panic one")
            && !detail(1).contains("panic two"),
        "harness-infra",
        format!(
            "the first panic must be its own finding, got {:?}",
            detail(1)
        ),
    );
    ctx.expect(
        check(2) == "launch-panic"
            && detail(2).contains("panic two")
            && !detail(2).contains("panic one"),
        "harness-infra",
        format!(
            "the second panic must be its own finding, got {:?}",
            detail(2)
        ),
    );
    ctx.expect(
        check(3) == "reseed" && detail(3).contains("broken.asc"),
        "harness-infra",
        format!(
            "a failed reseed must be its own finding, got {:?}",
            detail(3)
        ),
    );
    ctx.expect(
        (1..4).all(|at| !detail(at).contains(profile_text)),
        "harness-infra",
        "a start finding must not name the profile folder",
    );
}

/// One clean shutdown, then the scenario's own app again for the checks after this one.
fn finish_on_a_fresh_app(ctx: &mut Ctx<'_>) {
    let last = ctx.app.is_open().then(|| ctx.app.ui().as_weak());
    ctx.app.shutdown();
    let problems = ctx.app.take_shutdown_problems();
    ctx.expect(
        problems.is_empty(),
        "harness-infra",
        format!("the final shutdown must be clean: {problems:?}"),
    );
    ctx.expect(
        last.is_some_and(|window| window.upgrade().is_none()) && ctx.app.is_shut_down(),
        "harness-infra",
        "the last shown main window must be released before probing the event loop",
    );
    a_marker_runs_after_the_last_window_closes(ctx);
    let relaunched = ctx.app.relaunch(ctx.profile, &ctx.seed);
    ctx.expect(
        relaunched.is_ok(),
        "harness-infra",
        format!("the relaunch after the scripted starts failed: {relaunched:?}"),
    );
}

/// Checks one event-loop turn with no window alive and no advance of the mock clock.
fn a_marker_runs_after_the_last_window_closes(ctx: &mut Ctx<'_>) {
    let ran = Arc::new(AtomicBool::new(false));
    let marker = Arc::clone(&ran);
    let ui_thread = thread::current().id();
    let queued = slint::invoke_from_event_loop(move || {
        marker.store(thread::current().id() == ui_thread, Ordering::SeqCst);
    });
    ctx.expect(
        queued.is_ok() && !ran.load(Ordering::SeqCst),
        "harness-infra",
        format!("the marker must be queued for a later event-loop turn: {queued:?}"),
    );
    pump(0);
    ctx.expect(
        ran.load(Ordering::SeqCst),
        "harness-infra",
        "the first pump after closing the last main window must run the marker on the UI thread",
    );
}

fn check_relaunch(
    ctx: &mut Ctx<'_>,
    label: &str,
    expected: Result<(), &str>,
    relaunch: impl FnOnce(&mut Ctx<'_>) -> Result<(), String>,
) {
    let fault = harness_support::fail_next_shutdown();
    let result = relaunch(ctx);
    let problems = ctx.app.take_shutdown_problems();
    let again = ctx.app.take_shutdown_problems();
    ctx.expect(
        result.as_ref().copied().map_err(String::as_str) == expected
            && fault.reached()
            && problems == ["close_all_windows left the injected window open"]
            && again.is_empty()
            && ctx.app.is_shut_down() == expected.is_err(),
        "harness-infra",
        format!("{label}: result {result:?}, shutdown problems {problems:?}, then {again:?}"),
    );
}

pub(super) fn a_relaunch_keeps_what_the_shutdown_before_it_found(ctx: &mut Ctx<'_>) {
    check_relaunch(ctx, "fresh settings", Ok(()), |ctx| {
        ctx.app.relaunch_with(ctx.profile, &ctx.seed, |_| Ok(()))
    });

    let marker = harness_support::settings_path().with_extension("restart-marker");
    let wrote = fs::write(&marker, "kept between starts");
    ctx.expect(wrote.is_ok(), "harness-infra", format!("cannot write the restart marker: {wrote:?}"));
    harness_support::queue_picker_path(ctx.scratch_file("stale-picker-answer"));
    ctx.expect(
        harness_support::pending_picker_answers() == 1,
        "harness-infra",
        "one picker answer must be queued before restarting",
    );
    check_relaunch(ctx, "kept settings", Ok(()), |ctx| ctx.app.restart(|| Ok(())));
    ctx.expect(
        marker.is_file() && harness_support::pending_picker_answers() == 0,
        "harness-infra",
        "restarting must keep the profile data and clear stale picker answers",
    );

    let original = ctx.scratch_file("relaunch-library.sqlite");
    let copied = copy_database(&harness_support::database_path(), &original);
    if ctx.expect(copied.is_ok(), "harness-infra", format!("cannot copy the profile library: {copied:?}")) {
        check_relaunch(ctx, "database copy", Ok(()), |ctx| {
            relaunch_with_database(ctx, &original).map(|_| ())
        });
        ctx.expect(
            !marker.exists(),
            "harness-infra",
            "the successful database relaunch must wipe the restart marker",
        );
    }

    check_relaunch(ctx, "refused installation", Err("no install"), |ctx| {
        ctx.app.relaunch_with(ctx.profile, &ctx.seed, |_| Err("no install".into()))
    });
    ctx.expect(!marker.exists(), "harness-infra", "a fresh relaunch must wipe the restart marker");
    if ctx.relaunch_seeded("before refused restart", |_| Ok(())) {
        check_relaunch(ctx, "refused restart", Err("no"), |ctx| {
            ctx.app.restart(|| Err("no".into()))
        });
    }
    ctx.relaunch_seeded("after relaunch checks", |_| Ok(()));
}

pub(super) fn a_closed_window_leaves_no_holder(ctx: &mut Ctx<'_>) {
    use crate::scenarios::editor::{Card, show_edit_tab, template_design};

    if !ctx.expect(ctx.app.is_open(), "harness-infra", "the holder check needs a running app") {
        return;
    }
    show_edit_tab(ctx.app);
    if template_design(ctx, Card::First) {
        open_holder_windows(ctx);
        let holders = harness_support::live_holders();
        for suffix in [
            "baseline::state HUB",
            "ri_range::worker DB",
            "compare::host COMPARE",
            "rough_plan::host PLANNER",
            "help::viewer HELP",
            "verdict SERVICES",
            "raw_text LIVE_DEPS",
            "auto_solve::runtime RUNTIME",
        ] {
            ctx.expect(
                holders.iter().any(|holder| holder.ends_with(suffix)),
                "harness-infra",
                format!("expected a live holder ending in {suffix:?}, found {holders:?}"),
            );
        }
    }

    ctx.expect(
        !harness_support::editor_state_released(),
        "harness-infra",
        "the running window has an editor state",
    );
    ctx.app.shutdown();
    ctx.wait_for(
        "the editor state was released",
        Duration::from_secs(10),
        harness_support::editor_state_released,
    );
    let holders = harness_support::live_holders();
    ctx.expect(holders.is_empty(), "harness-infra", format!("window holders survived: {holders:?}"));
    ctx.wait_for("the design library was released", Duration::from_secs(10), harness_support::database_released);
    ctx.relaunch_seeded("after holder check", |_| Ok(()));
}

fn open_holder_windows(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui();
    let editor = ui.global::<EditorModel>();
    editor.invoke_solve();
    editor.invoke_snapshot_design();
    let baseline = wait_until(Duration::from_secs(30), || editor.get_has_snapshot());
    ui.global::<CompareModel>().invoke_open_snapshot();
    ui.global::<RoughPlanModel>().invoke_open();
    ui.global::<HelpModel>().invoke_open_context_help();
    let raw = ui.global::<RawTextModel>();
    raw.invoke_open();
    raw.invoke_text_edited(format!("{}a", raw.get_text()).into());
    let shown = wait_until(Duration::from_secs(10), || {
        harness_support::compare_window().is_some()
            && harness_support::rough_planner_window().is_some()
            && harness_support::help_window().is_some()
    });
    ctx.expect(baseline && shown, "harness-infra", "Compare, the Rough Planner and Help must open");
}
