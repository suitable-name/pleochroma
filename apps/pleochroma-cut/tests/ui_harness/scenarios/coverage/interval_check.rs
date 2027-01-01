//! Checks of the coverage pass's own evidence, on the real app.
//!
//! * `coverage_intervals`: two rows through the direct-invoke host with a caught panic and an
//!   unexpected dialog injected in the setup, or after row A settled. Each must be one finding
//!   of its own interval, in a scratch report, without its text. A capture a row did not
//!   declare, or one it declared and did not make, must be a finding of that row.
//! * `coverage_state_evidence`: states, presses and launches that go wrong on purpose; each
//!   must be a finding, in a scratch report.
//! * `coverage_receipts`: a planned and saved block, a refused request over its rows and a
//!   same-count replacement of a different block, read back from the library, with a refused and
//!   a cancelled save between them.

use super::{
    super::{Piece, existing_install},
    overlay_states::{
        Base, NONE, Scope, State, edit_tab, open_popup, press_within, show_panel, startup_states,
        to_mark,
    },
    overlays, reach_presses,
    windows_reach::run_window,
};
use crate::support::{
    Ctx, HarnessApp, SecondaryWindow, driving, effects, reach,
    smoke::{DenyMatch, DenyRule},
    waits::WORKER,
};
use pleochroma_cut::{
    LibraryModel, ParametersModel, RoughPlanModel, ShortcutsModel,
    harness_routes::control::Control,
    harness_support::{
        self,
        captures::{CaptureKind, CaptureScope},
    },
};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::report::Finding;

mod direct_invocation;
mod plan_receipts;

/// Fails when the launch of a library state loses what the shutdown before it found wrong, or
/// leaves no design selected.
fn a_library_state_reports_the_shutdown_before_it(ctx: &mut Ctx<'_>) {
    let fault = harness_support::fail_next_shutdown();
    let launched = overlays::launch_library(ctx.app, ctx.profile, &ctx.seed);
    let first = ctx.app.take_shutdown_problems();
    let second = ctx.app.take_shutdown_problems();
    let library = ctx.app.ui().global::<LibraryModel>();
    let selected = library
        .get_diagram_list()
        .row_data(0)
        .is_some_and(|row| library.get_selected_entry_id() == row.id);
    let ok = launched.is_ok()
        && first == ["close_all_windows left the injected window open"]
        && second.is_empty()
        && fault.reached()
        && selected;
    ctx.expect(
        ok,
        "state-evidence",
        format!(
            "library launch: {launched:?}, problems {first:?} then {second:?}, first design \
             selected {selected}"
        ),
    );
}

/// A state on the start screen with nothing denied.
const fn made_up_state(
    name: &'static str,
    scope: Scope,
    open: fn(&crate::support::HarnessApp) -> Result<(), String>,
) -> State {
    State {
        name,
        base: Base::Startup,
        scope,
        deny: NONE,
        expects: &[],
        open,
    }
}

/// Fails when a state whose press or component is missing passes without a finding.
fn a_state_that_did_not_open_is_a_finding(ctx: &mut Ctx<'_>) {
    let popup = made_up_state(
        "evidence: missing opener",
        Scope::Popup("ImportDialog"),
        |a| open_popup(a, Control::named("No Such Button")),
    );
    let component = made_up_state(
        "evidence: missing component",
        Scope::Component("ShortcutOverlay"),
        |_| Ok(()),
    );
    let control: Vec<State> = startup_states().into_iter().take(1).collect();
    let cases: [(&str, Vec<State>, &[&str]); 3] = [
        (
            "popup",
            vec![popup],
            &[
                "was not reached",
                "no visible, enabled control \"No Such Button\"",
            ],
        ),
        (
            "component",
            vec![component],
            &["does not show ShortcutOverlay"],
        ),
        ("clean control", control, &[]),
    ];
    for (name, states, parts) in cases {
        let capture = CaptureScope::enter(format!("state opening: {name}"), CaptureKind::Checked);
        let (_, report) = ctx.with_scratch_report(|inner| overlays::run_states(inner, &states));
        if name == "clean control" {
            reach_presses::check_shortcuts_copy(
                ctx,
                "the clean Shortcuts control",
                &capture.scope(),
            );
        }
        let findings = report.findings();
        let ok = if parts.is_empty() {
            findings.is_empty()
        } else {
            matches!(
                findings,
                [finding] if finding.check == "launch"
                    && parts.iter().all(|part| finding.detail.contains(part))
            )
        };
        ctx.expect(
            ok,
            "state-evidence",
            format!("{name}: {} finding(s)", findings.len()),
        );
    }
}

/// Fails when a state whose mark is missing or already there, or whose press brings nothing,
/// passes without a finding.
fn a_state_without_its_mark_is_a_finding(ctx: &mut Ctx<'_>) {
    let missing = made_up_state("evidence: missing mark", Scope::Window, |a| {
        to_mark(a, Control::named("No Such Control"), |_| Ok(()))
    });
    let early = made_up_state("evidence: early mark", Scope::Window, |a| {
        to_mark(a, Control::named("Browse All Tutorials"), |_| Ok(()))
    });
    let idle = made_up_state("evidence: idle press", Scope::Window, |a| {
        press_within(
            a,
            Control::named("Browse All Tutorials"),
            "the harness fact",
            Duration::from_millis(200),
            || false,
        )
    });
    let cases: [(State, &[&str]); 3] = [
        (missing, &["evidence: missing mark", "\"No Such Control\""]),
        (early, &["shows before the state is opened"]),
        (idle, &["the harness fact: not reached within 200 ms"]),
    ];
    for (state, parts) in cases {
        let name = state.name;
        let states = [state];
        let (_, report) = ctx.with_scratch_report(|inner| overlays::run_states(inner, &states));
        let expected = (name == "evidence: idle press").then_some("Browse All Tutorials");
        let ledger = controlled_press_failures(ctx, expected);
        let findings = report.findings();
        let ok = ledger == usize::from(expected.is_some())
            && matches!(
                findings,
                [finding] if finding.check == "launch"
                    && parts.iter().all(|part| finding.detail.contains(part))
            );
        ctx.expect(
            ok,
            "state-evidence",
            format!("{name}: {} finding(s)", findings.len()),
        );
    }
}

/// One opening that leaves something behind: how the state opens, the messages it expects and
/// the finding that must come, as its check and a part of its text.
struct OpeningCase {
    name: &'static str,
    open: fn(&crate::support::HarnessApp) -> Result<(), String>,
    expects: &'static [&'static str],
    finding: Option<(&'static str, &'static str)>,
}

/// Fails when a message or a panic of an opening is dropped, told once per restore, or told
/// although the state expects it.
fn a_message_of_the_opening_is_a_finding_of_the_state(ctx: &mut Ctx<'_>) {
    let open_with_a_message = |app: &crate::support::HarnessApp| {
        app.ui().global::<ShortcutsModel>().set_open(true);
        harness_support::raise_message(app.ui(), "error", "injected by the opening");
        Ok(())
    };
    let cases = [
        OpeningCase {
            name: "message",
            open: open_with_a_message,
            expects: &[],
            finding: Some((
                "error-toast",
                "Shortcuts: opening: error: injected by the opening",
            )),
        },
        OpeningCase {
            name: "panic",
            open: |app| {
                app.ui().global::<ShortcutsModel>().set_open(true);
                let _caught = std::panic::catch_unwind(|| panic!("injected"));
                Ok(())
            },
            expects: &[],
            finding: Some(("panic", "Shortcuts: opening: ")),
        },
        OpeningCase {
            name: "expected message",
            open: open_with_a_message,
            expects: &["injected by"],
            finding: None,
        },
    ];
    for OpeningCase {
        name,
        open,
        expects,
        finding,
    } in cases
    {
        let states = [State {
            expects,
            ..made_up_state("Shortcuts", Scope::Component("ShortcutOverlay"), open)
        }];
        let capture =
            CaptureScope::enter(format!("Shortcuts opening: {name}"), CaptureKind::Checked);
        let (_, report) = ctx.with_scratch_report(|inner| overlays::run_states(inner, &states));
        reach_presses::check_shortcuts_copy(ctx, name, &capture.scope());
        let findings = report.findings();
        let ok = finding.map_or(findings.is_empty(), |(check, part)| {
            matches!(
                findings,
                [only] if only.check == check && only.detail.contains(part)
            )
        });
        ctx.expect(
            ok,
            "state-evidence",
            format!("{name}: {} finding(s)", findings.len()),
        );
    }
}

/// Denies every press, so that a pass restores its state only once.
const NOTHING_PRESSED: &[DenyRule] = &[DenyRule::label(
    DenyMatch::Contains,
    "",
    "nothing is pressed here",
)];

/// Fails when a pass whose preparation starts the app is started twice per restore, or an empty
/// pass is told more than once.
fn a_library_pass_launches_the_app_once_per_restore(ctx: &mut Ctx<'_>) {
    let profile = ctx.profile;
    let first = ctx.app.launch_id();
    let ((), report) = ctx.with_scratch_report(|inner| {
        let mut prepare = |app: &mut HarnessApp| overlays::passes::prepare_planner(app, profile);
        run_window(
            inner,
            SecondaryWindow::RoughPlanner,
            "launch count",
            false,
            NOTHING_PRESSED,
            &mut prepare,
        );
    });
    let last = ctx.app.launch_id();
    let findings = report.findings();
    let ok = last == first + 1
        && matches!(
            findings,
            [only] if only.check == "empty-pass" && only.detail.contains("and pressed 0")
        );
    ctx.expect(
        ok,
        "state-evidence",
        format!(
            "launch count: {first} then {last}, {} finding(s)",
            findings.len()
        ),
    );
}

/// Fails when the end of a reach step takes a dialog nobody answered away from the health check.
fn an_unanswered_dialog_after_a_reach_press_is_a_finding(ctx: &mut Ctx<'_>) {
    for answered in [false, true] {
        if !ctx.relaunch_seeded("dialog check", |_| Ok(())) {
            return;
        }
        let ((), report) = ctx.with_scratch_report(|inner| {
            harness_support::clear_picker_answers();
            if answered {
                harness_support::queue_picker_cancel();
            }
            let _ = uiprobe_hooks::picker::next("reach check: a dialog nobody answered");
            reach_presses::end_step(inner, "reach check");
        });
        let findings = report.findings();
        let ok = if answered {
            findings.is_empty()
        } else {
            matches!(
                findings,
                [only] if only.check == "unexpected-file-dialog"
                    && only.detail.starts_with("reach check: ")
            )
        };
        ctx.expect(
            ok,
            "state-evidence",
            format!(
                "dialog check, answered {answered}: {} finding(s)",
                findings.len()
            ),
        );
    }
}

/// Fails when a press that asks for no file passes, or leaves an answer behind.
fn a_press_that_asks_for_no_file_is_a_finding(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("file check", |_| Ok(())) {
        return;
    }
    // Each label, a part of its finding and whether its press is made.
    let cases = [
        (
            "Filters",
            "file check: Filters: a file is asked for: not reached within 300 ms",
            true,
        ),
        (
            "No Such Button",
            "no visible, enabled control \"No Such Button\"",
            false,
        ),
    ];
    for (label, part, made) in cases {
        let (asked, report) = ctx.with_scratch_report(|inner| {
            reach_presses::asks_for_file_within(
                inner,
                "file check",
                Control::named(label),
                Duration::from_millis(300),
            )
        });
        let left = harness_support::pending_picker_answers();
        let ledger = controlled_press_failures(ctx, made.then_some(label));
        let findings = report.findings();
        let ok = !asked
            && left == 0
            && ledger == usize::from(made)
            && matches!(
                findings,
                [only] if only.check == "coverage-reach" && only.detail.contains(part)
            );
        ctx.expect(
            ok,
            "state-evidence",
            format!(
                "file check {label:?}: asked {asked}, {left} answer(s) left, {} finding(s), \
                 the ledger has {ledger} failures of this press",
                findings.len()
            ),
        );
    }
}

/// The wait of a case that must not be reached.
const SHORT: Duration = Duration::from_millis(300);

/// Takes only the activated control failures named by this negative control.
fn controlled_press_failures(ctx: &mut Ctx<'_>, label: Option<&str>) -> usize {
    let marker = label.map(|label| {
        format!(
            "{label} after an activation of the control in scenario {:?} (attempt ",
            effects::entered_scenario()
        )
    });
    let mut matched = 0;
    for finding in effects::take_findings() {
        let own = marker
            .as_ref()
            .and_then(|prefix| finding.strip_prefix(prefix))
            .and_then(|suffix| suffix.strip_suffix(')'))
            .is_some_and(|attempt| attempt.parse::<u32>().is_ok());
        if own {
            matched += 1;
        } else {
            ctx.report.add_simple("-", "coverage", finding);
        }
    }
    matched
}

/// Runs a checked press with the side panel unfolded and an isolated report.
fn in_case<R>(
    ctx: &mut Ctx<'_>,
    failure: bool,
    case: impl FnOnce(&mut Ctx<'_>) -> R,
) -> (R, Vec<Finding>) {
    show_panel(ctx.app, 0);
    let (answer, report) = ctx.with_scratch_report(case);
    let ledger = controlled_press_failures(ctx, failure.then_some(reach_presses::FOLD_PANEL));
    ctx.expect(
        ledger == usize::from(failure),
        "state-evidence",
        format!("the folded panel check has {ledger} failed press receipt(s)"),
    );
    (answer, report.findings().to_vec())
}

/// Whether `findings` is one finding of check `check` whose text holds `part`.
fn only(findings: &[Finding], check: &str, part: &str) -> bool {
    matches!(findings, [only] if only.check == check && only.detail.contains(part))
}

/// Fails when a press that did nothing of what was asked passes.
fn a_press_without_its_effect_is_a_finding(ctx: &mut Ctx<'_>) {
    if let Err(why) = overlays::launch_base(&mut *ctx.app, ctx.profile, &ctx.seed, Base::Design) {
        ctx.expect(
            false,
            "state-evidence",
            format!("press check: cannot start: {why}"),
        );
        return;
    }
    ctx.app.set_size(overlays::TALL.0, overlays::TALL.1);
    edit_tab(ctx.app);
    let fold = Control::named(reach_presses::FOLD_PANEL);

    let (seen, findings) = in_case(ctx, true, |inner| {
        let credit = driving::press(inner.app, fold);
        reach_presses::judged(inner, "check", credit, "never true", SHORT, |_| false)
    });
    ctx.expect(
        !seen
            && only(
                &findings,
                "coverage-reach",
                "check: never true: not reached within 300 ms",
            ),
        "state-evidence",
        format!("no effect: {seen}, {} finding(s)", findings.len()),
    );

    let (copy, findings) = in_case(ctx, true, |inner| {
        reach_presses::copies_within(inner, "check", fold, "x", SHORT)
    });
    ctx.expect(
        copy.is_none() && only(&findings, "coverage-reach", "check: "),
        "state-evidence",
        format!("no copy: {} finding(s)", findings.len()),
    );

    let (opened, findings) = in_case(ctx, true, |inner| {
        reach_presses::opens_within(inner, "check", fold, "x", SHORT)
    });
    ctx.expect(
        !opened && only(&findings, "coverage-reach", "check: "),
        "state-evidence",
        format!("no opened target: {opened}, {} finding(s)", findings.len()),
    );

    let (told, findings) = in_case(ctx, true, |inner| {
        reach_presses::press_refused(inner, "check", fold, "info", "No such sentence")
    });
    ctx.expect(
        !told && only(&findings, "expected-message", "No such sentence"),
        "state-evidence",
        format!("no refusal: {told}, {} finding(s)", findings.len()),
    );

    let (seen, findings) = in_case(ctx, false, |inner| {
        reach_presses::press_for(inner, "check", fold, "the panel is folded", |app| {
            !app.ui().global::<ParametersModel>().get_open()
        })
    });
    ctx.expect(
        seen && findings.is_empty(),
        "state-evidence",
        format!("effect: {seen}, {} finding(s)", findings.len()),
    );
}

/// Fails when the end of a step drops a copy nobody asked for, or repeats its text.
fn an_unasked_copy_is_a_finding_of_the_step(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("copy check", |_| Ok(())) {
        return;
    }
    let mark = harness_support::message_mark();
    ctx.app
        .ui()
        .global::<ShortcutsModel>()
        .invoke_copy_markdown();
    // Reading the capture itself would take it, so the message of the copy is waited for.
    if let Err(why) = reach("the copy is told", WORKER, || {
        !harness_support::messages_since(mark).is_empty()
    }) {
        ctx.expect(false, "state-evidence", why);
        return;
    }
    let ((), report) =
        ctx.with_scratch_report(|inner| reach_presses::end_step(inner, "copy check"));
    let findings = report.findings();
    let told = matches!(
        findings,
        [only] if only.check == "coverage-reach"
            && only.detail.starts_with("copy check: a press copied ")
            && !only.detail.contains('|')
            && !only.detail.contains('\n')
    );
    ctx.expect(
        told,
        "state-evidence",
        format!("unasked copy: {} finding(s)", findings.len()),
    );
    let ((), report) =
        ctx.with_scratch_report(|inner| reach_presses::end_step(inner, "copy check"));
    ctx.expect(
        report.findings().is_empty(),
        "state-evidence",
        format!("after the step: {} finding(s)", report.findings().len()),
    );
}

fn state_evidence(ctx: &mut Ctx<'_>) {
    a_library_state_reports_the_shutdown_before_it(ctx);
    a_state_that_did_not_open_is_a_finding(ctx);
    a_state_without_its_mark_is_a_finding(ctx);
    a_message_of_the_opening_is_a_finding_of_the_state(ctx);
    a_library_pass_launches_the_app_once_per_restore(ctx);
    an_unanswered_dialog_after_a_reach_press_is_a_finding(ctx);
    a_press_that_asks_for_no_file_is_a_finding(ctx);
    a_press_without_its_effect_is_a_finding(ctx);
    an_unasked_copy_is_a_finding_of_the_step(ctx);
    a_refused_inclusion_is_told_in_the_planner_words(ctx);
}

/// Fails when a refused inclusion passes, or is not told with the planner's own sentence.
fn a_refused_inclusion_is_told_in_the_planner_words(ctx: &mut Ctx<'_>) {
    if let Err(why) = overlays::passes::prepare_planner(ctx.app, ctx.profile) {
        ctx.expect(false, "state-evidence", format!("inclusion check: {why}"));
        return;
    }
    let Some(window) = harness_support::rough_planner_window() else {
        ctx.expect(
            false,
            "state-evidence",
            "inclusion check: the planner is not there",
        );
        return;
    };
    let model = window.global::<RoughPlanModel>();
    let before = model.get_inclusion_rows().row_count();
    let answer = overlays::passes::add_shape(&model, 1, "");
    let after = model.get_inclusion_rows().row_count();
    let told = matches!(
        &answer,
        Err(why) if why.starts_with("the inclusion was not added: ")
            && why.contains("Inclusion not added:")
    );
    ctx.expect(
        told && after == before,
        "state-evidence",
        format!("refused inclusion: {answer:?}, {before} row(s) then {after}"),
    );
}

pub(super) fn pieces() -> Vec<Piece> {
    vec![
        Piece::new(
            "coverage_intervals",
            existing_install,
            direct_invocation::intervals,
        ),
        Piece::new(
            "coverage_receipts",
            existing_install,
            plan_receipts::receipts,
        ),
        Piece::new("coverage_state_evidence", existing_install, state_evidence),
    ]
}
