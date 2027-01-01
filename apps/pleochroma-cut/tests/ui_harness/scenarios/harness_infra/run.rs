//! Checks of the scenario runner and fixture library.

mod planner_states;

pub(super) use planner_states::{
    a_plan_request_does_not_count_an_older_run, a_state_that_is_not_reached_names_the_missing_step,
    the_planner_states_run_on_template_designs, the_seeded_plan_works_on_template_designs,
};

use crate::{
    scenarios::{
        dialogs::request_main_close,
        editor::{Card, show_edit_tab, solved_template_within, template_design},
        presses::press_and_see,
    },
    support::{
        Ctx, Finding, Report, ScenarioEnd, SecondaryWindow, Skip,
        app::pump,
        effects::{self, Credit},
        library_designs, part,
        query::is_clickable_role,
        reach, relaunch_on_designs,
        run::{ScenarioSetup, run_scenario},
        smoke::{engine_presses, pleochroma_smoke},
        WindowView,
    },
};
use pleochroma_cut::{
    CuttingModeModel, EditorModel, HelpModel, LibraryModel, harness_routes::control::Control,
    harness_support,
};
use slint::{ComponentHandle, Model};
use std::{cell::Cell, time::Duration};

/// How long a read of the marks or a page of Cutting Mode may take.
const SOON: Duration = Duration::from_secs(30);

/// A missing control and an effect that does not come are findings, and neither claims coverage.
pub(super) fn a_missing_button_is_a_finding(ctx: &mut Ctx<'_>) {
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }

    let done = Cell::new(false);
    let (pressed, report) = ctx.with_scratch_report(|inner| {
        press_and_see(
            inner,
            Control::named("No Such Button"),
            "x",
            |_| done.set(true),
            || done.get(),
        )
    });
    ctx.expect(
        !pressed
            && done.get()
            && matches!(
                report.findings(),
                [finding] if finding.check == "control-missing"
                    && finding.detail.contains("No Such Button")
            ),
        "harness-infra",
        format!("a missing control: {pressed}, {:?}", report.findings()),
    );

    let driven = Cell::new(false);
    let (pressed, report) = ctx.with_scratch_report(|inner| {
        press_and_see(
            inner,
            Control::named("File"),
            "x",
            |_| driven.set(true),
            || false,
        )
    });
    ctx.expect(
        !pressed
            && !driven.get()
            && matches!(
                report.findings(),
                [finding] if finding.check == "x"
                    && finding.detail.contains("the effect of \"File\": not reached within 30000 ms")
            ),
        "harness-infra",
        format!("an effect that does not come: {pressed}, {:?}", report.findings()),
    );
    // The failed credit of that press stands in the ledger; it is this check's own.
    let ledger = effects::take_findings();
    ctx.expect(
        matches!(ledger.as_slice(), [only] if only.contains("File")),
        "harness-infra",
        format!("the ledger holds {ledger:?}"),
    );

    let (pressed, report) = ctx.with_scratch_report(|inner| {
        press_and_see(inner, Control::named("File"), "x", |_| {}, || true)
    });
    ctx.expect(
        pressed && report.is_empty(),
        "harness-infra",
        format!("a press with its effect: {pressed}, {:?}", report.findings()),
    );
}

/// Waiting for an expected message dismisses that one only: an error nobody expected stays for
/// the next health check.
pub(super) fn an_expected_message_is_dismissed_and_an_unexpected_one_is_not(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("before the message checks", |_| Ok(())) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();

    let (alone, report) = ctx.with_scratch_report(|inner| {
        let mark = harness_support::message_mark();
        harness_support::raise_message(&ui, "error", "expected here");
        let seen = inner.expect_message(mark, "error", "expected");
        inner.check_health("one") && seen
    });
    ctx.expect(
        alone && report.is_empty(),
        "harness-infra",
        format!("the expected message alone: {alone}, {:?}", report.findings()),
    );

    let (seen, report) = ctx.with_scratch_report(|inner| {
        let mark = harness_support::message_mark();
        harness_support::raise_message(&ui, "error", "not expected");
        harness_support::raise_message(&ui, "error", "expected here");
        let seen = inner.expect_message(mark, "error", "expected");
        inner.check_health("two");
        seen
    });
    ctx.expect(
        seen && matches!(
            report.findings(),
            [only] if only.check == "error-toast" && only.detail.contains("not expected")
        ),
        "harness-infra",
        format!("a second error beside the expected one: {seen}, {:?}", report.findings()),
    );
    ctx.expect(
        harness_support::dismiss_message("not expected"),
        "harness-infra",
        "the unexpected message was no longer on screen",
    );
}

/// The controls of `view` that a pass could press, covered or not.
fn pressable(view: &WindowView) -> usize {
    view.controls()
        .into_iter()
        .filter(|control| {
            is_clickable_role(control.role)
                && control.enabled
                && control.width > 0.0
                && control.height > 0.0
                && engine_presses(control)
                && part::admits(control)
        })
        .count()
}

/// A pass presses nothing behind a dialog and says how many controls the dialog covers.
pub(super) fn a_pass_presses_nothing_behind_a_dialog(ctx: &mut Ctx<'_>) {
    let (stats, _) = ctx.with_scratch_report(|inner| {
        let smoke = pleochroma_smoke("covered").max_controls(0);
        inner.smoke_main_with(&smoke, &mut |app| {
            app.ui().global::<EditorModel>().set_new_dialog_open(true);
            pump(300);
            Ok(())
        })
    });
    let view = ctx.app.main_view();
    let Some(root) = view
        .root
        .query_descendants()
        .match_inherits("NewDesignDialog")
        .find_first()
    else {
        ctx.expect(false, "harness-infra", "the New Design dialog is not on screen");
        return;
    };
    let dialog = WindowView::subtree("NewDesignDialog", root, view.size);
    let (in_window, in_dialog) = (pressable(&view), pressable(&dialog));
    ctx.expect(
        stats.blocked > 0
            && stats.enumerated == in_dialog
            && stats.enumerated + stats.blocked == in_window
            && stats.activated == 0,
        "harness-infra",
        format!(
            "behind a dialog: {} listed, {} covered, {} pressed; the window holds {in_window} and \
             the dialog {in_dialog}",
            stats.enumerated, stats.blocked, stats.activated
        ),
    );
}

/// A template whose first solve does not end in time is a finding and is not handed out.
pub(super) fn a_template_whose_solve_does_not_end_is_not_handed_out(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("before the unfinished first solve", |_| Ok(())) {
        return;
    }
    let hold = harness_support::AUTO_SOLVE_WORKERS.block();
    let (early, report) = ctx.with_scratch_report(|inner| {
        solved_template_within(inner, Duration::from_millis(500)).is_some()
    });
    ctx.expect(
        !early
            && matches!(
                report.findings(),
                [only] if only.check == "timeout"
                    && only.detail.contains("the new design's first solve ends")
            ),
        "harness-infra",
        format!("a solve in flight: handed out {early}, {:?}", report.findings()),
    );
    hold.release();
    // The handle of the window goes before the app is closed.
    let ended = {
        let ui = ctx.app.ui().clone_strong();
        let editor = ui.global::<EditorModel>();
        ctx.wait_for("the released first solve ends", SOON, || {
            !editor.get_solve_running()
        })
    };
    if !ended {
        return;
    }

    // A new design is unsaved, so the next one is made in a fresh app without a question.
    if !ctx.relaunch_seeded("before the finished first solve", |_| Ok(())) {
        return;
    }
    let (handed_out, report) = ctx.with_scratch_report(|inner| {
        solved_template_within(inner, Duration::from_secs(30)).is_some()
    });
    ctx.expect(
        handed_out && report.is_empty(),
        "harness-infra",
        format!("a solve that ends: handed out {handed_out}, {:?}", report.findings()),
    );
}

/// The kit does not tell a scenario that an empty library is listed.
pub(super) fn a_relaunch_without_a_design_is_refused(ctx: &mut Ctx<'_>) {
    let (listed, made) = ctx.with_scratch_report(|ctx| ctx.relaunch_with_library(&[]));
    ctx.expect(
        !listed && matches!(made.findings(), [only] if only.check == "library-not-listed"),
        "harness-infra",
        format!("an empty library: listed {listed}, {:?}", made.findings()),
    );
    ctx.relaunch_seeded("after the empty library", |_| Ok(()));
}

pub(super) fn a_missing_library_gives_templates_or_a_named_skip(ctx: &mut Ctx<'_>) {
    let empty = relaunch_on_designs(ctx.app, ctx.profile, &ctx.seed, &[]);
    ctx.expect(
        empty.as_ref().err().map(String::as_str) == Some("no design to put in the library"),
        "harness-infra",
        format!("empty fixture library returned {empty:?}"),
    );
    let loaded = relaunch_on_designs(ctx.app, ctx.profile, &ctx.seed, &library_designs());
    if !ctx.expect(loaded.is_ok(), "harness-infra", format!("fixture library did not load: {loaded:?}")) {
        return;
    }
    {
        let library = ctx.app.ui().global::<LibraryModel>();
        let status = library.get_status_message();
        let rows = library.get_diagram_list().row_count();
        ctx.expect(
            status.starts_with("Library loaded:") && rows >= 2,
            "harness-infra",
            format!("the fixture library showed {rows} rows with status {status:?}"),
        );
    }
    a_relaunch_keeps_what_the_shutdown_before_it_found(ctx);
}

fn a_relaunch_keeps_what_the_shutdown_before_it_found(ctx: &mut Ctx<'_>) {
    let fault = harness_support::fail_next_shutdown();
    let end = relaunch_on_designs(ctx.app, ctx.profile, &ctx.seed, &library_designs());
    let problems = ctx.app.take_shutdown_problems();
    let reached = fault.reached();
    let remaining = ctx.app.take_shutdown_problems();
    ctx.expect(
        end.is_ok()
            && problems == ["close_all_windows left the injected window open"]
            && reached
            && remaining == [] as [String; 0],
        "harness-infra",
        format!(
            "relaunch after a failed shutdown: {end:?}, kept {problems:?}, reached {reached}, \
             second read {remaining:?}"
        ),
    );
}

/// A window that is still open when the app shuts down is named, from the real windows.
pub(super) fn a_window_left_open_at_shutdown_is_named(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("before the window left open", |_| Ok(())) {
        return;
    }
    // The handle of the window goes before the app is closed.
    {
        let ui = ctx.app.ui().clone_strong();
        request_main_close(&ui);
        let open: Vec<_> = SecondaryWindow::ALL
            .into_iter()
            .filter(|&which| harness_support::is_window_open(which))
            .collect();
        let shown = ui.window().is_visible();
        ctx.expect(
            !shown && open.is_empty(),
            "harness-infra",
            format!("after the close: main shown {shown}, still open {open:?}"),
        );
        ui.global::<HelpModel>().invoke_open_context_help();
    }
    ctx.app.shutdown();
    let problems = ctx.app.take_shutdown_problems();
    let named: Vec<&str> = problems
        .iter()
        .filter(|problem| problem.starts_with("close_all_windows"))
        .map(String::as_str)
        .collect();
    ctx.expect(
        named == ["close_all_windows left the Help window open"],
        "harness-infra",
        format!("a Help window left open: {problems:?}"),
    );
    ctx.relaunch_seeded("after the window left open", |_| Ok(()));
}

struct Case {
    name: &'static str,
    body: fn(&mut Ctx<'_>) -> Result<(), Finding>,
    end: ScenarioEnd,
    finding: Option<(&'static str, &'static str)>,
    failed_while_open: bool,
}

fn cases() -> [Case; 9] {
    use ScenarioEnd::{Failed, Passed, Skipped};
    let clean = |_: &mut Ctx<'_>| Ok(());
    let skip = |ctx: &mut Ctx<'_>| {
        ctx.skip(Skip::NotOnThisMachine("x".into()));
        ctx.skip(Skip::FeatureOff("y"));
        Ok(())
    };
    [
        Case { name: "clean", body: clean, end: Passed, finding: None, failed_while_open: false },
        Case { name: "skip", body: skip, end: Skipped(Skip::NotOnThisMachine("x".into())), finding: None, failed_while_open: false },
        Case {
            name: "skip-and-finding",
            body: |ctx| {
                ctx.skip(Skip::FeatureOff("y"));
                ctx.expect(false, "c", "d");
                Ok(())
            },
            end: Failed, finding: Some(("c", "d")), failed_while_open: false,
        },
        Case {
            name: "panic", body: |_| panic!("wanted"), end: Failed,
            finding: Some(("scenario-panic", "wanted")), failed_while_open: true,
        },
        Case {
            name: "returned-error", body: |_| Err(Finding::simple("own", "d")), end: Failed,
            finding: Some(("own", "d")), failed_while_open: true,
        },
        Case {
            name: "unreached-fault",
            body: |_| {
                drop(harness_support::refuse_next_thread("t7-never-started"));
                Ok(())
            },
            end: Failed, finding: Some(("fault-not-reached", "nobody reached the refused start of the thread \"t7-never-started\"")),
            failed_while_open: false,
        },
        Case {
            name: "shutdown-failure", body: clean, end: Failed,
            finding: Some(("shutdown", "closing the app: close_all_windows left the injected window open")),
            failed_while_open: false,
        },
        Case {
            name: "unchecked-credit",
            body: |_| {
                drop(Credit::callback("Harness.t7"));
                Ok(())
            },
            end: Failed, finding: Some(("coverage", "Harness.t7")), failed_while_open: false,
        },
        Case {
            name: "closed-skip",
            body: |ctx| {
                ctx.app.shutdown();
                ctx.skip(Skip::NotOnThisMachine("x".into()));
                ctx.skip(Skip::FeatureOff("y"));
                Ok(())
            },
            end: Skipped(Skip::NotOnThisMachine("x".into())), finding: None, failed_while_open: false,
        },
    ]
}

pub(super) fn a_scenario_ends_with_its_own_findings(ctx: &mut Ctx<'_>) {
    for case in cases() {
        if ctx.relaunch_seeded("before runner check", |_| Ok(())) {
            check_case(ctx, &case);
        }
    }
    a_panicking_scenario_leaves_no_hold_behind(ctx);
    a_held_library_read_is_let_go_by_a_panic(ctx);
    a_panic_on_a_scratch_report_keeps_the_findings_before_it(ctx);
    ctx.relaunch_seeded("after runner checks", |_| Ok(()));
}

/// A panic inside `with_scratch_report` loses the scratch findings only.
fn a_panic_on_a_scratch_report_keeps_the_findings_before_it(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("before the panic on a scratch report", |_| Ok(())) {
        return;
    }
    let mut report = Report::new(ctx.scratch_file("panicking-scratch-report"));
    let setup = ScenarioSetup {
        name: "harness-infra:panicking-scratch-report",
        seed: ctx.seed.clone(),
        part: None,
        private_words: &[],
    };
    let end = run_scenario(
        &mut report,
        ctx.profile,
        ctx.app,
        &setup,
        &mut |inner| {
            inner.report.add_simple("-", "before", "kept");
            inner.with_scratch_report::<()>(|_| panic!("injected"));
            Ok(())
        },
        &mut |_, _| {},
    );
    ctx.expect(
        end == ScenarioEnd::Failed
            && matches!(
                report.findings(),
                [before, panicked]
                    if before.check == "before" && panicked.check == "scenario-panic"
            ),
        "harness-infra",
        format!("a panic on a scratch report: {end:?}, {:?}", report.findings()),
    );
}

/// The real panic hook records the thread, source location and payload.
fn is_held_read_panic(detail: &str, name: &str, line: u32) -> bool {
    let prefix = format!("{name} aborted: [thread main] panicked at {}:{line}:", file!());
    detail
        .strip_prefix(&prefix)
        .and_then(|rest| rest.split_once(":\n"))
        .is_some_and(|(column, payload)| {
            column.parse::<u32>().is_ok_and(|column| column > 0) && payload == "held"
        })
}

/// A library worker that is held when its scenario panics does not keep the library.
fn a_held_library_read_is_let_go_by_a_panic(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("before the held library read", |_| Ok(())) {
        return;
    }
    let mut report = Report::new(ctx.scratch_file("held-library-read"));
    let setup = ScenarioSetup {
        name: "harness-infra:held-library-read",
        seed: ctx.seed.clone(),
        part: None,
        private_words: &[],
    };
    let panic_line = Cell::new(0);
    let end = run_scenario(
        &mut report,
        ctx.profile,
        ctx.app,
        &setup,
        &mut |inner| {
            show_edit_tab(inner.app);
            assert!(template_design(inner, Card::First));
            let hold = harness_support::CUTTING_LOADS.block();
            inner
                .app
                .ui()
                .global::<CuttingModeModel>()
                .invoke_open_cutting_mode();
            let parked = reach("the read of the marks waits", SOON, || hold.waiting() == 1);
            assert_eq!(parked, Ok(()));
            panic_line.set(line!() + 1);
            panic!("held")
        },
        &mut |_, _| {},
    );
    ctx.expect(
        end == ScenarioEnd::Failed
            && matches!(
                report.findings(),
                [only] if only.check == "scenario-panic"
                    && is_held_read_panic(&only.detail, setup.name, panic_line.get())
            )
            && ctx.app.is_shut_down(),
        "harness-infra",
        format!("a panic under a held read: {end:?}, {:?}", report.findings()),
    );

    if !ctx.relaunch_seeded("after the held library read", |_| Ok(())) {
        return;
    }
    show_edit_tab(ctx.app);
    if !template_design(ctx, Card::First) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<CuttingModeModel>();
    model.invoke_open_cutting_mode();
    ctx.wait_for("Cutting Mode shows its steps after a held read", SOON, || {
        model.get_step_count() > 0
    });
}

/// A hold bound in a body that panics is let go before the next scenario starts.
fn a_panicking_scenario_leaves_no_hold_behind(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("before the panicking hold", |_| Ok(())) {
        return;
    }
    let mut report = Report::new(ctx.scratch_file("panicking-hold"));
    let setup = ScenarioSetup {
        name: "harness-infra:panicking-hold",
        seed: ctx.seed.clone(),
        part: None,
        private_words: &[],
    };
    let end = run_scenario(
        &mut report,
        ctx.profile,
        ctx.app,
        &setup,
        &mut |_| {
            let _hold = harness_support::hold_physics_section();
            assert!(harness_support::physics_section_held());
            panic!("wanted")
        },
        &mut |_, _| {},
    );
    let held_after = harness_support::physics_section_held();
    ctx.expect(
        end == ScenarioEnd::Failed
            && !held_after
            && matches!(report.findings(), [only] if only.check == "scenario-panic"),
        "harness-infra",
        format!("a panic under a hold: {end:?}, held {held_after}, {:?}", report.findings()),
    );

    if !ctx.relaunch_seeded("after the panicking hold", |_| Ok(())) {
        return;
    }
    let mut next_report = Report::new(ctx.scratch_file("after-panicking-hold"));
    let next = ScenarioSetup {
        name: "harness-infra:after-panicking-hold",
        seed: ctx.seed.clone(),
        part: None,
        private_words: &[],
    };
    let held_inside = Cell::new(true);
    let end = run_scenario(
        &mut next_report,
        ctx.profile,
        ctx.app,
        &next,
        &mut |_| {
            held_inside.set(harness_support::physics_section_held());
            Ok(())
        },
        &mut |_, _| {},
    );
    ctx.expect(
        end == ScenarioEnd::Passed && !held_inside.get(),
        "harness-infra",
        format!(
            "the scenario after it: {end:?}, held {}, {:?}",
            held_inside.get(),
            next_report.findings()
        ),
    );
}

fn check_case(ctx: &mut Ctx<'_>, case: &Case) {
    let name = format!("harness-infra:{}", case.name);
    let mut report = Report::new(ctx.scratch_file(case.name));
    let before_part = part::current();
    let before_name = effects::entered_scenario();
    let setup = ScenarioSetup {
        name: &name,
        seed: ctx.seed.clone(),
        part: Some((1, 2)),
        private_words: &[],
    };
    let fault = (case.name == "shutdown-failure").then(harness_support::fail_next_shutdown);
    let mut seen_on_failure = None;
    let end = run_scenario(
        &mut report,
        ctx.profile,
        ctx.app,
        &setup,
        &mut |inner| {
            assert_eq!(part::current(), setup.part);
            assert_eq!(effects::entered_scenario(), name);
            (case.body)(inner)
        },
        &mut |inner, detail| seen_on_failure = Some((inner.app.is_open(), detail.to_owned())),
    );
    let findings = report.findings();
    let expected_findings = match (case.finding, findings) {
        (None, []) => true,
        (Some((check, contains)), [finding]) => {
            finding.check == check && finding.detail.contains(contains) && finding.state == name
                && (check != "scenario-panic" || finding.detail.starts_with(&format!("{name} aborted: ")))
        }
        _ => false,
    };
    let correct_failure_hook = match (case.failed_while_open, seen_on_failure) {
        (false, None) => true,
        (true, Some((true, reason))) => findings.first().is_some_and(|finding| finding.detail == reason),
        _ => false,
    };
    let note = report.render_markdown().contains(&format!("skipped: {name}: x"));
    ctx.expect(
        end == case.end && expected_findings && correct_failure_hook
            && note == matches!(case.end, ScenarioEnd::Skipped(_)),
        "harness-infra",
        format!("{name}: ended {end:?}, findings {findings:?}, failure hook correct {correct_failure_hook}"),
    );
    ctx.expect(
        ctx.app.is_shut_down() && part::current() == before_part && effects::entered_scenario() == before_name,
        "harness-infra",
        format!("{name}: scenario must close its app and restore its part and ledger name"),
    );
    if let Some(fault) = fault {
        ctx.expect(fault.reached(), "harness-infra", "the scenario must reach the shutdown fault");
    }
}

