//! The direct-invoke pass of the coverage gate (`support/coverage.rs`).
//!
//! Proves: every global callback that has a Rust handler and was not already driven by an
//! earlier scenario (recorded with `coverage::record_callback`) is invoked through the compiled
//! API from a state where it applies, and invoking it neither panics nor ends the run. The
//! rows come from the generated table in `coverage/rows_*.rs`; the groups are the shared states
//! of `coverage/setups.rs`, relaunched once per group (and before every `fresh` row).
//!
//! Callbacks on the allow list (`coverage_allow.rs`) have no row. The gate itself runs at the
//! end of the whole run (configured in `main.rs`).
//!
//! Deviation from `Ctx::check_health`: an error toast after a row is only a note here. Rows
//! call handlers with empty arguments ("select a design first" toasts are the correct
//! answer); a panic, an unexpected file dialog and a closed main window are findings.
//!
//! A panic or dialog belongs to the setup or row that produced it, also when it arrives after
//! that one settled (`harness_effects::intervals`); `interval_check.rs` drives this file's
//! host with injected ones. A capture on the clipboard or opener belongs to the row that made it
//! too, and each row says what it promises (`harness_effects::judges::captures`).
//!
//! A callback whose row failed does not count as covered.

use super::{Piece, existing_install};
use crate::support::{
    Ctx,
    app::{pump, settle, wait_until},
    coverage, effects,
};
use pleochroma_cut::{
    harness_effects::{
        intervals::{Diagnostics, Incident, IntervalHost, Owner, run_intervals},
        judges::captures::Captures,
    },
    harness_support::{
        self,
        captures::{CaptureKind, CaptureScope},
    },
};
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    time::Duration,
};
use uiprobe::{take_panics, timing};

#[macro_use]
mod table;
pub(super) mod common;
mod helper_check;
mod interval_check;
pub(super) mod overlay_states;
pub(super) mod overlays;
pub(super) mod planner_axis;
mod reach_presses;
mod rows_axis;
mod rows_cancel;
mod rows_checked;
mod rows_checked_state;
pub(super) mod rows_color;
mod rows_compare_click;
mod rows_editor;
mod rows_editor_actions;
mod rows_gaps_editor;
mod rows_gaps_planner;
mod rows_library;
mod rows_physics;
mod rows_preform_drawing;
mod rows_radv;
mod rows_settings_recovery;
mod rows_shader_cache;
mod rows_startup;
mod rows_ui_round1;
mod rows_window_safety;
mod rows_windows;
pub(super) mod setups;
mod states_axis;
mod states_color;
mod states_dialogs;
mod states_editor;
mod states_gaps_editor;
mod states_gaps_planner;
mod states_gaps_sweep;
mod states_more;
mod states_paths;
mod states_perf;
mod states_physics;
mod states_popups;
mod states_radv;
mod states_reach;
mod states_simple_trims;
mod windows_materials;
mod windows_more;
pub(in crate::scenarios) mod windows_reach;

use table::{Invoke, Row, Setup};

/// The pieces of this module.
///
/// They are the click-through passes of the overlays and secondary states
/// (`overlays.rs`, one piece per state or window state), the targeted presses of
/// `reach_presses.rs`, then the direct-invoke chunks
/// (`coverage_invoke:<group>:<n>`), which are `last` pieces.
pub fn pieces() -> Vec<Piece> {
    let mut all = Vec::new();
    all.extend(overlays::pieces());
    all.extend(windows_more::pieces());
    all.extend(states_editor::pieces());
    all.extend(states_dialogs::pieces());
    all.extend(states_reach::pieces());
    all.extend(states_perf::pieces());
    all.extend(states_axis::pieces());
    all.extend(states_color::pieces());
    all.extend(states_physics::pieces());
    all.extend(states_popups::pieces());
    all.extend(states_radv::pieces());
    all.extend(rows_settings_recovery::pieces());
    all.extend(rows_window_safety::pieces());
    all.extend(rows_compare_click::pieces());
    all.extend(states_gaps_editor::pieces());
    all.extend(windows_reach::pieces());
    all.extend(windows_materials::pieces());
    all.extend(states_gaps_planner::pieces());
    all.extend(states_gaps_sweep::pieces());
    all.extend(states_paths::pieces());
    all.extend(reach_presses::pieces());
    all.extend(rows_editor_actions::pieces());
    all.extend(rows_preform_drawing::pieces());
    all.extend(helper_check::pieces());
    all.extend(interval_check::pieces());
    all.extend(overlay_states::pieces());
    all.push(Piece::new(
        "coverage_rejects_expired_waits",
        existing_install,
        expired_waits_fail,
    ));
    all.extend(invoke_pieces());
    all
}

/// A group name and the function listing its states, as the `states_*` files table them for
/// [`state_pieces`].
type StateGroup = (&'static str, fn() -> Vec<overlay_states::State>);

/// A pass name and the scenario body that runs it (`overlays.rs`'s secondary-window passes).
type Pass = (&'static str, fn(&mut Ctx<'_>));

/// One piece per state of `states`, named `overlay:<group>:<state name>`: the state's click pass
/// runs in a piece (and so in a worker) of its own. `states` is called again inside the piece (a
/// `State` is plain data and `fn` pointers, not `Clone`) and the piece runs the entry at its
/// index.
fn state_pieces(
    group: &'static str,
    seed: fn() -> crate::support::SettingsSeed,
    states: fn() -> Vec<overlay_states::State>,
) -> Vec<Piece> {
    states()
        .iter()
        .enumerate()
        .map(|(index, state)| {
            Piece::new(
                format!("overlay:{group}:{}", state.name),
                seed,
                move |ctx| {
                    let all = states();
                    if let Some(state) = all.get(index) {
                        let shortcuts_capture = (state.name == "Shortcuts").then(|| {
                            CaptureScope::enter("the Shortcuts overlay", CaptureKind::Checked)
                        });
                        overlays::run_states(ctx, std::slice::from_ref(state));
                        if let Some(capture) = shortcuts_capture {
                            reach_presses::check_shortcuts_copy(
                                ctx,
                                "the Shortcuts overlay",
                                &capture.scope(),
                            );
                        }
                    }
                },
            )
        })
        .collect()
}

/// Reads persisted evidence on its own thread while the scenario keeps pumping the window.
fn read_back<T: Send + 'static>(
    name: &str,
    read: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    let worker = std::thread::Builder::new()
        .name(name.to_owned())
        .spawn(read)
        .map_err(|why| format!("could not start {name}: {why}"))?;
    if !wait_until(Duration::from_secs(10), || worker.is_finished()) {
        return Err(format!("{name} did not finish within 10 seconds"));
    }
    worker.join().map_err(|_| format!("{name} panicked"))?
}

/// Rows per direct-invoke chunk: a group with more rows is cut into chunks of this size, so no
/// chunk runs much longer than a minute.
const CHUNK: usize = 40;

/// Default cancels for a row that does not supply picker paths of its own.
const DEFAULT_PICKER_CANCELS: usize = 3;

/// The rows of `setup`, in the order the group runs them (shared-state rows first, then the
/// `fresh` ones; the sort is stable). Chunk `n` is rows `n * CHUNK ..` of this list, computed
/// BEFORE the already-driven callbacks are filtered out, so every process cuts the same chunks.
fn group_rows(rows: &[&'static Row], setup: Setup) -> Vec<&'static Row> {
    let mut group: Vec<&'static Row> = rows
        .iter()
        .copied()
        .filter(|row| row.setup == setup)
        .collect();
    group.sort_by_key(|row| row.fresh);
    group
}

/// The rows of chunk `chunk` of `setup` that no other piece has driven yet.
fn chunk_todo(setup: Setup, chunk: usize) -> Vec<&'static Row> {
    let already = coverage::recorded_callbacks();
    group_rows(&all_rows(), setup)
        .chunks(CHUNK)
        .nth(chunk)
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|row| must_run(row, |key| already.contains(key)))
        .collect()
}

/// Prints the coverage totals and records any pending findings.
fn reconcile_counts(ctx: &mut Ctx<'_>) {
    println!("ui-harness:   coverage counts: {}", effects::summary());
    for detail in effects::take_findings() {
        ctx.report.add_simple("-", "coverage", detail);
    }
}

/// Whether `row` runs in this chunk. A checked row asserts an effect, so
/// an earlier hit on its key (another piece, a pre-marked key) never skips it; a generated row
/// only fills coverage, so it runs when nothing reached its key yet. The rule itself is the
/// ungated [`effects::must_run`], unit-tested in `src/harness_effects/tests.rs`.
fn must_run(row: &Row, reached: impl Fn(&str) -> bool) -> bool {
    effects::must_run(
        matches!(row.invoke, Invoke::Checked(_)),
        &row.key(),
        reached,
    )
}

/// The direct-invoke chunks: `coverage_invoke:<group>:<n>`, registered as `last` pieces. In a
/// parallel run they see the coverage of every worker and invoke only what is left; a chunk with
/// nothing left skips the relaunch. Each chunk arms the coverage gate in the reporting process.
fn invoke_pieces() -> Vec<Piece> {
    let rows = all_rows();
    let mut pieces = Vec::new();
    for setup in Setup::ORDER {
        let total = group_rows(&rows, setup).len();
        for chunk in 0..total.div_ceil(CHUNK) {
            pieces.push(
                Piece::new(
                    format!("coverage_invoke:{}:{chunk}", setup.name()),
                    existing_install,
                    move |ctx| invoke_chunk(ctx, setup, chunk),
                )
                .needed_if(move || {
                    coverage::arm_gate();
                    !chunk_todo(setup, chunk).is_empty()
                })
                .last(),
            );
        }
    }
    pieces.push(Piece::new("coverage_reconcile", existing_install, reconcile_counts).last());
    pieces
}

/// Every row, in file order (the order inside a group follows from it). A key has generated rows
/// or checked rows, never both; the rule test `no_generated_row_has_a_checked_twin` holds that.
fn all_rows() -> Vec<&'static Row> {
    let mut rows = rows_startup::rows();
    rows.extend(rows_library::rows());
    rows.extend(rows_editor::rows());
    rows.extend(rows_windows::rows());
    rows.extend(rows_radv::rows());
    rows.extend(rows_settings_recovery::rows());
    rows.extend(rows_shader_cache::rows());
    rows.extend(rows_axis::rows());
    rows.extend(rows_physics::rows());
    rows.extend(rows_gaps_editor::rows());
    rows.extend(rows_gaps_planner::rows());
    rows.extend(rows_ui_round1::rows());
    rows.extend(rows_checked::rows());
    rows.extend(rows_cancel::rows());
    rows.extend(rows_color::rows());
    rows
}

/// Invokes the callbacks of one chunk of one group that no other piece reached.
fn invoke_chunk(ctx: &mut Ctx<'_>, setup: Setup, chunk: usize) {
    coverage::arm_gate();
    let todo = chunk_todo(setup, chunk);
    if todo.is_empty() {
        return;
    }
    println!(
        "ui-harness:   coverage group {} chunk {chunk}: {} row(s) left",
        setup.name(),
        todo.len()
    );
    let invoked = run_group(ctx, setup, &todo);
    println!(
        "ui-harness:   coverage group {} chunk {chunk}: {invoked} callback(s) invoked directly",
        setup.name()
    );
    reconcile_counts(ctx);
}

/// Runs the rows of one group; returns how many were invoked.
fn run_group(ctx: &mut Ctx<'_>, setup: Setup, rows: &[&'static Row]) -> usize {
    // Shared-state rows first, then the `fresh` ones (the table is written in that order, the
    // sort is stable).
    let mut ordered = rows.to_vec();
    ordered.sort_by_key(|row| row.fresh);
    let mut host = GroupHost::new(ctx, setup);
    let invoked = run_intervals(&mut host, &ordered);
    host.charge_late_captures();
    invoked
}

/// The app behind one direct-invoke group.
struct GroupHost<'h, 'c> {
    ctx: &'h mut Ctx<'c>,
    setup: Setup,
    /// Called inside a setup's interval and after a row settled; `interval_check.rs` injects
    /// failures there.
    probe: fn(&Owner),
    /// Whether the rows are part of the run. The check of the intervals sets it to false: then
    /// no credit is made, and neither the counts nor the coverage record know its rows.
    ledger: bool,
    /// The owner of every failed outcome so far.
    failed: Vec<Owner>,
    /// The credit of the row between `run` and `close`.
    credit: Option<effects::Credit>,
    /// The key of the row that ran last, for the probe.
    last: Option<String>,
    /// Rows still eligible to receive a late clipboard or opener receipt.
    judged: Vec<(String, Captures, CaptureScope)>,
}

impl<'h, 'c> GroupHost<'h, 'c> {
    fn new(ctx: &'h mut Ctx<'c>, setup: Setup) -> Self {
        Self {
            ctx,
            setup,
            probe: |_| {},
            ledger: true,
            failed: Vec::new(),
            credit: None,
            last: None,
            judged: Vec::new(),
        }
    }

    /// Charges late effects to their dispatching rows, including workers that outlast a row.
    fn charge_late_captures(&mut self) {
        for (key, captures, scope) in std::mem::take(&mut self.judged) {
            let remaining = scope.take();
            for problem in captures.late_problems(&remaining.copies, &remaining.opens) {
                self.fail_row(&key, "coverage-capture", &problem);
            }
            if remaining.pending > 0 {
                self.judged.push((key, captures, scope));
            }
        }
    }

    /// One finding and one failed outcome of the row `key`.
    fn fail_row(&mut self, key: &str, check: &'static str, message: &str) {
        self.fail(Incident {
            owner: Owner::Row(key.to_owned()),
            check,
            detail: format!("{key}: {message}"),
        });
    }

    /// What the row left in the window: a closed main window, or a toast (only a note).
    fn check_window(&mut self, key: &str) -> bool {
        if !self.ctx.app.is_open() {
            self.fail_row(
                key,
                "main-closed",
                "the main window is no longer shown after the direct invoke",
            );
            return false;
        }
        let ui = self.ctx.app.ui();
        if ui.get_toast_visible() {
            let kind = ui.get_toast_type().to_string();
            if kind == "error" || kind == "warning" {
                self.ctx.report.note(format!(
                    "coverage pass: {key} raised a {kind} toast with default arguments: {}",
                    ui.get_toast_message()
                ));
            }
            ui.set_toast_visible(false);
        }
        true
    }
}

impl IntervalHost for GroupHost<'_, '_> {
    type Row = &'static Row;

    fn setup_name(&self) -> String {
        self.setup.name().to_owned()
    }

    fn key(&self, row: &Self::Row) -> String {
        row.key()
    }

    fn fresh(&self, row: &Self::Row) -> bool {
        row.fresh
    }

    fn prepare(&mut self) -> Result<(), String> {
        self.charge_late_captures();
        let setup = self.setup;
        let capture = CaptureScope::enter(format!("setup:{}", setup.name()), CaptureKind::Checked);
        let ctx = &mut *self.ctx;
        let result = timing::time(format!("setup:{}", setup.name()), || {
            setups::prepare(ctx, setup)
        });
        harness_support::clear_picker_answers();
        let left = self.ctx.app.take_shutdown_problems();
        (self.probe)(&Owner::Setup(setup.name().to_owned()));
        let receipts = capture.scope().take();
        result?;
        if !receipts.copies.is_empty() || !receipts.opens.is_empty() {
            return Err(format!(
                "setup copied {} time(s) and opened {} target(s)",
                receipts.copies.len(),
                receipts.opens.len()
            ));
        }
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!(
                "the app did not shut down cleanly: {}",
                left.join("; ")
            ))
        }
    }

    fn drain(&mut self) -> Diagnostics {
        Diagnostics {
            panics: take_panics().len(),
            pickers: harness_support::take_picker_failures().len(),
        }
    }

    /// Invokes one row and checks what it left behind.
    fn run(&mut self, row: &Self::Row) -> bool {
        let key = row.key();
        self.last = Some(key.clone());
        self.charge_late_captures();
        if !window_open(row) {
            // Nothing ran, so nothing is recorded.
            self.fail_row(&key, "coverage", WINDOW_GONE);
            self.check_window(&key);
            return false;
        }
        let capture = CaptureScope::enter(key.clone(), CaptureKind::Direct(row.captures));
        // Most rows use fallback cancels, including handlers that can open a chain of dialogs.
        if !owns_picker_answers(row) {
            for _ in 0..DEFAULT_PICKER_CANCELS {
                harness_support::queue_picker_cancel();
            }
        }
        self.credit = self.ledger.then(|| effects::Credit::callback(&key));
        let ui = self.ctx.app.ui();
        let outcome = catch_unwind(AssertUnwindSafe(|| call(row, ui)));
        // 60 ms of mock time lets the debounce timers run, then 20 ms of real time for a
        // worker thread the handler may have started. Nothing is observable per row in general
        // (the copy and opener rows wait in `check_captures`). Later worker receipts keep this
        // row's capture scope even when a new row has started.
        pump(60);
        settle(20);
        let mut held = true;
        for problem in check_captures(row.captures, Duration::from_secs(3)) {
            self.fail_row(&key, "coverage-capture", &problem);
            held = false;
        }
        self.judged
            .push((key.clone(), row.captures, capture.scope()));
        match &outcome {
            Ok(Ok(())) => {}
            Err(_) => held = false,
            Ok(Err(message)) => {
                self.fail_row(&key, "coverage-effect", message);
                held = false;
            }
        }
        harness_support::clear_picker_answers();
        self.check_window(&key) && held
    }

    fn close(&mut self, row: &Self::Row, passed: bool) {
        if let Some(credit) = self.credit.take() {
            match effects::row_end(matches!(row.invoke, Invoke::Checked(_)), passed) {
                effects::RowEnd::Verified => credit.verified(),
                effects::RowEnd::Reached => credit.reached(),
                effects::RowEnd::Failed => credit.failed(),
            }
        }
    }

    fn usable(&mut self) -> bool {
        let usable = setups::still_usable(self.ctx, self.setup);
        if let Some(key) = self.last.take() {
            let capture = self
                .judged
                .last()
                .filter(|(row, _, _)| row == &key)
                .map(|(_, _, capture)| capture);
            let owner = Owner::Row(key);
            if let Some(capture) = capture {
                capture.within(|| (self.probe)(&owner));
            } else {
                (self.probe)(&owner);
            }
        }
        usable
    }

    fn fail(&mut self, incident: Incident) {
        let label = incident.owner.label();
        let window = match &incident.owner {
            Owner::Row(_) => "MainWindow",
            Owner::Setup(_) => "-",
        };
        self.ctx
            .report
            .add_simple(window, incident.check, incident.detail);
        if self.ledger && self.credit.is_none() {
            effects::failure(&label);
        }
        self.failed.push(incident.owner);
    }
}

/// These checked rows open a particular native fixture and supply their own picker answers.
fn owns_picker_answers(row: &Row) -> bool {
    rows_color::owns_picker_answers(row)
        || (row.setup == Setup::Editor
            && row.fresh
            && matches!(row.invoke, Invoke::Checked(_))
            && row.model == "EditorModel"
            && row.callback == "invoke_solve")
}

/// Waits for the clipboard or opener receipt the row promised, then judges what arrived.
fn check_captures(captures: Captures, timeout: Duration) -> Vec<String> {
    let mut copies: Vec<String> = Vec::new();
    let mut opened: Vec<String> = Vec::new();
    let settled = wait_until(timeout, || {
        copies.extend(harness_support::take_clipboard_writes());
        opened.extend(harness_support::take_opened());
        captures.settled(copies.len(), opened.len())
    });
    let mut problems = captures.problems(&copies, &opened);
    if !settled {
        let detail = format!(
            "Timed out after {timeout:?} waiting for {captures:?}: {} clipboard writes, {} opener targets. Check that the callback delivered its receipt.",
            copies.len(),
            opened.len(),
        );
        // Judge the missing receipt on its own so an unrelated capture keeps its own finding.
        let missing = captures.problems(&[], &[]);
        if let [missing] = missing.as_slice()
            && let Some(problem) = problems
                .iter_mut()
                .find(|problem| problem.as_str() == missing.as_str())
        {
            problem.push_str(". ");
            problem.push_str(&detail);
        } else {
            problems.push(detail);
        }
    }
    problems
}

fn expired_waits_fail(ctx: &mut Ctx<'_>) {
    let _capture = CaptureScope::enter("missing opener receipt", CaptureKind::Checked);
    let problems = check_captures(Captures::Opens, Duration::from_millis(10));
    ctx.expect(
        matches!(
            problems.as_slice(),
            [problem] if problem.starts_with("an opener callback handed no target to the (captured) opener")
                && problem.contains("Timed out after 10ms waiting for Opens: 0 clipboard writes, 0 opener targets")
        ),
        "capture-timeout",
        format!("the missing opener receipt gave {problems:?}"),
    );
    rows_checked::check_missing_third_tier(ctx);
    rows_library::check_uncommitted_attachment_selection(ctx);
}

/// What a row says when the secondary window it needs was closed.
const WINDOW_GONE: &str = "the window its group needs was not open when the row ran";

/// Whether the window the row calls into is there (an earlier row may have closed it).
fn window_open(row: &Row) -> bool {
    match row.invoke {
        Invoke::Planner(_) => harness_support::rough_planner_window().is_some(),
        Invoke::Compare(_) => harness_support::compare_window().is_some(),
        Invoke::Help(_) => harness_support::help_window().is_some(),
        Invoke::Main(_) | Invoke::Checked(_) => true,
    }
}

/// The call itself. `Err` is the failed effect check of a [`Invoke::Checked`] row (the callback
/// did run), or a window that is gone.
fn call(row: &Row, ui: &pleochroma_cut::MainWindow) -> Result<(), String> {
    let gone = || WINDOW_GONE.to_owned();
    match row.invoke {
        Invoke::Main(f) => {
            f(ui);
            Ok(())
        }
        Invoke::Checked(f) => f(ui),
        Invoke::Planner(f) => harness_support::rough_planner_window()
            .map(|w| f(&w))
            .ok_or_else(gone),
        Invoke::Compare(f) => harness_support::compare_window()
            .map(|w| f(&w))
            .ok_or_else(gone),
        Invoke::Help(f) => harness_support::help_window()
            .map(|w| f(&w))
            .ok_or_else(gone),
    }
}
