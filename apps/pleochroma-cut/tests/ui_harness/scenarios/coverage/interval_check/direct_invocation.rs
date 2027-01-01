//! Ownership and capture checks for rows driven through the direct-invocation host.

use super::super::{
    GroupHost,
    table::{Invoke, Row, Setup},
};
use crate::support::{Ctx, app::wait_until, effects};
use pleochroma_cut::{
    MainWindow, ShortcutsModel,
    harness_effects::{
        intervals::{Owner, run_intervals},
        judges::captures::Captures,
    },
    harness_support,
};
use slint::ComponentHandle;
use std::{cell::Cell, time::Duration};
use uiprobe::report::Finding;

/// The text of the injected panic and dialog; no report may hold it.
const MARKER: &str = "interval-check-secret";
/// The key of the first row.
const ROW_A: &str = "IntervalCheck.row_a";

/// A row whose dialog is answered by a queued cancel: expected, so nothing is recorded.
fn answered_dialog(_: &MainWindow) {
    let _ = uiprobe_hooks::picker::next("interval check: a cancelled dialog");
}

const fn nothing(_: &MainWindow) {}

static ROWS: [Row; 2] = [
    Row {
        model: "IntervalCheck",
        callback: "row_a",
        setup: Setup::Startup,
        fresh: false,
        invoke: Invoke::Main(answered_dialog),
        captures: Captures::Nothing,
    },
    Row {
        model: "IntervalCheck",
        callback: "row_b",
        setup: Setup::Startup,
        fresh: false,
        invoke: Invoke::Main(nothing),
        captures: Captures::Nothing,
    },
];

thread_local! {
    /// The position of the message log before the last copy of a made-up row.
    static COPY_MARK: Cell<usize> = const { Cell::new(0) };
    /// The window of the artificial row, retained weakly to press Copy after its normal judgement.
    static LATE_COPY_WINDOW: Cell<Option<slint::Weak<MainWindow>>> = const { Cell::new(None) };
}

/// Copies the shortcut table; its message comes when the copy is made.
fn copy_shortcuts(ui: &MainWindow) {
    COPY_MARK.set(harness_support::message_mark());
    ui.global::<ShortcutsModel>().invoke_copy_markdown();
}

/// A first row of the capture cases.
const fn row_a(captures: Captures, call: fn(&MainWindow)) -> Row {
    Row {
        model: "IntervalCheck",
        callback: "row_a",
        setup: Setup::Startup,
        fresh: false,
        invoke: Invoke::Main(call),
        captures,
    }
}

static UNDECLARED_COPY: Row = row_a(Captures::Nothing, |ui| {
    LATE_COPY_WINDOW.set(Some(ui.as_weak()));
});
static MISSING_COPY: Row = row_a(Captures::Copies, nothing);
static DECLARED_COPY: Row = row_a(Captures::Copies, copy_shortcuts);

/// Starts the real clipboard action after row A is judged and before row B can run.
fn after_the_copy(owner: &Owner) {
    if matches!(owner, Owner::Row(key) if key == ROW_A)
        && let Some(ui) = LATE_COPY_WINDOW.take().and_then(|window| window.upgrade())
    {
        copy_shortcuts(&ui);
        let _arrived = wait_until(Duration::from_secs(5), || {
            harness_support::messages_since(COPY_MARK.get())
                .iter()
                .any(|message| message.text.contains("copied to clipboard"))
        });
    }
}

/// One caught panic and one dialog nobody answers.
fn inject() {
    let _ = std::panic::catch_unwind(|| panic!("{MARKER}"));
    harness_support::clear_picker_answers();
    let _ = uiprobe_hooks::picker::next(MARKER);
}

fn during_setup(owner: &Owner) {
    if matches!(owner, Owner::Setup(_)) {
        inject();
    }
}

fn after_row_a(owner: &Owner) {
    if matches!(owner, Owner::Row(key) if key == ROW_A) {
        inject();
    }
}

const fn no_injection(_: &Owner) {}

/// Drives `rows` with `probe`, into a scratch report: rows invoked, the owners of the failed
/// outcomes and the findings.
fn drive(
    ctx: &mut Ctx<'_>,
    rows: &[&'static Row],
    probe: fn(&Owner),
) -> (usize, Vec<Owner>, Vec<Finding>) {
    let ((invoked, failed), report) = ctx.with_scratch_report(|inner| {
        let mut host = GroupHost::new(inner, Setup::Startup);
        host.probe = probe;
        host.ledger = false;
        let invoked = run_intervals(&mut host, rows);
        host.charge_late_captures();
        (invoked, host.failed)
    });
    (invoked, failed, report.findings().to_vec())
}

/// One case: its name, the probe that injects, the rows it must invoke and the failed owners.
type Case = (&'static str, fn(&Owner), usize, Vec<Owner>);

/// Fails when a setup's or a late row's panic or dialog is discarded,
/// charged to the next row, reported twice or with its text.
pub(super) fn intervals(ctx: &mut Ctx<'_>) {
    let setup = Owner::Setup(Setup::Startup.name().to_owned());
    let row_a = Owner::Row(ROW_A.to_owned());
    let cases: [Case; 3] = [
        ("setup", during_setup, 0, vec![setup.clone(), setup]),
        ("after row A", after_row_a, 2, vec![row_a.clone(), row_a]),
        ("clean control", no_injection, 2, Vec::new()),
    ];
    let before = effects::counts();
    for (name, probe, rows, owners) in cases {
        let (invoked, failed, findings) = drive(ctx, &[&ROWS[0], &ROWS[1]], probe);
        let sanitized = findings
            .iter()
            .all(|finding| !finding.detail.contains(MARKER));
        let ok = invoked == rows && failed == owners && findings.len() == owners.len();
        ctx.expect(
            ok && sanitized,
            "interval-check",
            format!(
                "{name}: {invoked} row(s) invoked, failed outcomes {failed:?}, {} finding(s), \
                 sanitized {sanitized}",
                findings.len()
            ),
        );
    }
    let after = effects::counts();
    ctx.expect(
        before == after,
        "interval-check",
        format!("the made-up rows changed the counts from {before:?} to {after:?}"),
    );
    captures_of_rows(ctx);
}

/// One case: its name, row A, the probe and how the one finding of row A starts, if any.
type CaptureCase = (&'static str, &'static Row, fn(&Owner), Option<&'static str>);

/// Fails when a capture nobody declared is thrown away or charged to the next row, or a
/// declared one that does not come passes.
fn captures_of_rows(ctx: &mut Ctx<'_>) {
    let cases: [CaptureCase; 3] = [
        (
            "undeclared copy",
            &UNDECLARED_COPY,
            after_the_copy,
            Some("IntervalCheck.row_a: it copied "),
        ),
        (
            "missing copy",
            &MISSING_COPY,
            no_injection,
            Some("IntervalCheck.row_a: a copy callback put nothing on the (captured) clipboard"),
        ),
        ("declared copy", &DECLARED_COPY, no_injection, None),
    ];
    for (name, first, probe, start) in cases {
        let (invoked, failed, findings) = drive(ctx, &[first, &ROWS[1]], probe);
        let ok = invoked == 2
            && start.map_or(failed.is_empty() && findings.is_empty(), |start| {
                failed == [Owner::Row(ROW_A.to_owned())]
                    && matches!(
                        findings.as_slice(),
                        [finding] if finding.check == "coverage-capture"
                            && finding.detail.starts_with(start)
                            && (first.captures != Captures::Copies || finding.detail.contains(
                                "Timed out after 3s waiting for Copies: 0 clipboard writes, 0 opener targets"
                            ))
                    )
            });
        ctx.expect(
            ok,
            "interval-check",
            format!(
                "{name}: {invoked} row(s) invoked, failed outcomes {failed:?}, {} finding(s)",
                findings.len()
            ),
        );
    }
}
