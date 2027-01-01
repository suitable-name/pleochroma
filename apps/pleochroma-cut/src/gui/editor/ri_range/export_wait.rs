//! The cutting-sheet export's wait for the traced RI range.
//!
//! A design that chose "Pleochroma estimate" stores the choice only, never a number. The sheet's
//! number is the traced range of exactly the design the sheet is written for. When the worker has
//! no such result yet, the export traces the design it was started on itself (with Auto-Solve off
//! or before the worker's debounce has passed, no other trace would come) and shows "Computing
//! the RI range..." (`RiFieldModel.export_waiting`, the confirm dialog of `global_dialogs.slint`)
//! with two answers. "Export Without Range" ([`skip`]) writes the sheet
//! without the range. Cancel, Escape, the X and a click on the backdrop ([`cancel`]) abandon the
//! export: no file is written. A result that lands first writes the sheet with the range.
//!
//! [`details_then`] is the one call the export makes: it hands the header details to the rest of
//! the export once they are settled, at once for every other choice.

use crate::gui::messages::MessageKind;
use super::{DesignKey, Settled, WaitEnd, latest_for, trace_for};
use crate::{
    MainWindow, RiFieldModel,
    gui::{
        editor::{cut_sheet::sheet_details, verdict::open_design_key},
        show_toast,
        thread_start::start_thread,
    },
};
use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    Design,
    native::{DesignMetadata, RiRangeChoice},
};
use pleochroma_editor::{
    cut_sheet::SheetDetails,
    ri_range::{self, RiRange, RiStatement},
};
use slint::ComponentHandle as _;
use std::{
    panic::{AssertUnwindSafe, catch_unwind},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};

/// The design a sheet is written for, as the export solved it.
pub(in crate::gui::editor) struct SheetTrace {
    /// The design.
    design: Arc<Design>,
    /// The masts of its solve.
    solved: Vec<SolvedTier>,
    /// Its effective refractive index.
    n0: f64,
    /// The document and generation the export was started on.
    key: DesignKey,
}

impl SheetTrace {
    /// `design` with the masts of its solve, `key` as the export took it, and the index the
    /// design has among the `custom` materials.
    pub(in crate::gui::editor) fn new(
        design: &Arc<Design>,
        solved: &[SolvedTier],
        custom: &[GemMaterial],
        key: DesignKey,
    ) -> Self {
        Self {
            design: Arc::clone(design),
            solved: solved.to_vec(),
            n0: design.effective_refractive_index_with(custom),
            key,
        }
    }
}

/// What runs with the settled details.
type Continuation<C> = Box<dyn FnOnce(&C, SheetDetails)>;

/// An export that waits for the traced range.
struct Pending<C> {
    /// Stops the trace of this request once the request is settled. The flag is also the
    /// request's identity: a trace only settles the wait that holds its own flag.
    cancel: Arc<AtomicBool>,
    /// The details without the estimate.
    details: SheetDetails,
    /// The rest of the export.
    then: Continuation<C>,
}

crate::gui::window_local::window_local! {
    /// The export that waits, if any. The confirm dialog is modal, so there is at most one.
    static PENDING: Option<Pending<MainWindow>>, holds: Option::is_some;
}

/// Takes the waiting export out of `slot` and gives it `statement` as its RI range.
///
/// `None` when nothing waits: the export was cancelled or has already run. Whichever of Cancel
/// and the traced result comes first takes it; the other finds the slot empty and does nothing.
fn settle<C>(
    slot: &mut Option<Pending<C>>,
    statement: Option<RiStatement>,
) -> Option<(Continuation<C>, SheetDetails)> {
    let pending = slot.take()?;
    pending.cancel.store(true, Ordering::Relaxed);
    let mut details = pending.details;
    details.ri_range = statement;
    Some((pending.then, details))
}

/// Makes `pending` the waiting export; `true` when it replaced an earlier one, whose trace is
/// stopped and whose sheet is never written.
fn replace<C>(slot: &mut Option<Pending<C>>, pending: Pending<C>) -> bool {
    let earlier = slot.replace(pending);
    earlier
        .inspect(|earlier| earlier.cancel.store(true, Ordering::Relaxed))
        .is_some()
}

/// Whether the export that waits is the request that holds `cancel`.
fn waits_for<C>(slot: Option<&Pending<C>>, cancel: &Arc<AtomicBool>) -> bool {
    slot.is_some_and(|pending| Arc::ptr_eq(&pending.cancel, cancel))
}

/// Runs `then` with the header details of the sheet's design, once the RI range is settled.
///
/// Every choice but the estimate settles at once ([`sheet_details`]). The estimate takes the
/// traced range of `sheet.key` when the worker has it at the same index ([`latest_for`]: never
/// the range of an earlier solve of an edited design); otherwise the export waits behind
/// "Computing the RI range..." for a trace of exactly this design ([`start_trace`]), until the
/// user skips the range ([`skip`]) or cancels the export ([`cancel`]).
pub(in crate::gui::editor) fn details_then(
    ui: &MainWindow,
    sheet: SheetTrace,
    metadata: &DesignMetadata,
    date_text: &str,
    then: impl FnOnce(&MainWindow, SheetDetails) + 'static,
) {
    let design = &sheet.design;
    if metadata.ri_range_choice() != RiRangeChoice::Estimate {
        then(ui, sheet_details(design, metadata, date_text, None));
        return;
    }
    let traced = latest_for(&sheet.key)
        .filter(|range| ri_range::n0_key(range.n0) == ri_range::n0_key(sheet.n0));
    if let Some(range) = traced {
        then(
            ui,
            sheet_details(design, metadata, date_text, range.statement()),
        );
        return;
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let pending = Pending {
        cancel: Arc::clone(&cancel),
        details: sheet_details(design, metadata, date_text, None),
        then: Box::new(then),
    };
    if PENDING.with_mut(|slot| replace(slot, pending)) {
        show_toast(
            ui,
            "A newer export replaced the one that waited for its RI range. Only the newer sheet \
             is written.",
            MessageKind::Info,
        );
    }
    ui.global::<RiFieldModel>().set_export_waiting(true);
    start_trace(ui, sheet, &cancel);
}

/// Traces the design of `sheet` on a thread of its own and lands the answer on the wait that
/// holds `cancel`. A thread that does not start is a failed trace.
fn start_trace(ui: &MainWindow, sheet: SheetTrace, cancel: &Arc<AtomicBool>) {
    let ui_weak = ui.as_weak();
    let request = Arc::clone(cancel);
    let asked = sheet.key.clone();
    let asked_there = asked.clone();
    #[cfg(feature = "ui-harness")]
    let trace_id = crate::harness_support::open_sheet_trace();
    let started = start_thread("sheet-ri-range", move || {
        let range = catch_unwind(AssertUnwindSafe(|| {
            trace_for(&sheet.design, &sheet.solved, sheet.n0, &request)
        }))
        .ok()
        .flatten();
        let _ = ui_weak.upgrade_in_event_loop(move |ui| {
            #[cfg(feature = "ui-harness")]
            crate::harness_support::SHEET_TRACES
                .deliver(trace_id, &ui, move |ui| {
                    land(ui, &request, &asked_there, range)
                });
            #[cfg(not(feature = "ui-harness"))]
            land(&ui, &request, &asked_there, range);
        });
    });
    if let Err(error) = started {
        tracing::warn!("the RI range of the cutting sheet could not be traced: {error}");
        land(ui, cancel, &asked, None);
    }
}

/// Whether another document replaced the design an export asked about. Without an open design
/// nothing was replaced.
fn is_replaced(open: Option<&DesignKey>, asked: &DesignKey) -> bool {
    open.is_some_and(|open| !open.design.same_document(&asked.design))
}

/// The answer of the trace of request `cancel`, for the design `asked`, back on the UI
/// thread. Nothing happens when that request no longer waits (skipped, cancelled, replaced or
/// the window released), so each request is settled once. Returns whether the request still
/// waited.
fn land(
    ui: &MainWindow,
    cancel: &Arc<AtomicBool>,
    asked: &DesignKey,
    range: Option<Arc<RiRange>>,
) -> bool {
    if !PENDING.with(|slot| waits_for(slot.as_ref(), cancel)) {
        return false;
    }
    let replaced = is_replaced(open_design_key().as_ref(), asked);
    let settled = settled_of(range, replaced);
    match export_step(&settled) {
        ExportStep::Write(statement) => finish(ui, statement),
        // The range will not come (a failed trace, another document): the sheet is not written,
        // and the wait closes.
        ExportStep::Abandon => {
            if PENDING.with_mut(abandon) {
                ui.global::<RiFieldModel>().set_export_waiting(false);
                show_toast(ui, abandoned_text(replaced), MessageKind::Warning);
            }
        }
    }
    true
}

/// What a finished trace means for the wait: another document ends it whatever the trace gave.
fn settled_of(range: Option<Arc<RiRange>>, replaced: bool) -> Settled {
    if replaced {
        return Settled::Ended(WaitEnd::Superseded);
    }
    range.map_or(Settled::Ended(WaitEnd::Failed), Settled::Ready)
}

/// Why no sheet was written.
const fn abandoned_text(replaced: bool) -> &'static str {
    if replaced {
        "The cutting sheet was not written: another design was opened while its RI range was \
         traced. Export it again."
    } else {
        "The cutting sheet was not written: the RI range of this design could not be traced. \
         Export it again, or export without the range."
    }
}

/// What the waiting export does with the answer of its trace.
#[derive(Debug, PartialEq)]
enum ExportStep {
    /// Write the sheet with this range row.
    Write(Option<RiStatement>),
    /// Write nothing: the range of this design will not come.
    Abandon,
}

/// The export's step for `settled`: a traced range is written, an ended wait abandons the export.
fn export_step(settled: &Settled) -> ExportStep {
    match settled {
        Settled::Ready(range) => ExportStep::Write(range.statement()),
        Settled::Ended(_) => ExportStep::Abandon,
    }
}

/// "Export Without Range" of the waiting export: the sheet is written without the range.
///
/// Answers `RiFieldModel.skip_export_wait`. Nothing happens when no export waits.
pub(in crate::gui::editor) fn skip(ui: &MainWindow) {
    finish(ui, None);
}

/// Drops the waiting export out of `slot` without running it; `true` when one waited.
fn abandon<C>(slot: &mut Option<Pending<C>>) -> bool {
    slot
        .take()
        .inspect(|pending| pending.cancel.store(true, Ordering::Relaxed))
        .is_some()
}

/// Drops a waiting export out of `slot` without running it.
fn release<C>(slot: &mut Option<Pending<C>>) {
    abandon(slot);
}

/// Lets go of a waiting export: the window is closing, so nothing will settle it and the
/// continuation (which holds its library handle) must not outlive the window. See
/// `gui::window_release`.
pub(super) fn release_window_state() {
    PENDING.with_mut(release);
}

/// Cancel of the waiting export (the button, Escape, the X or the backdrop): the export is
/// abandoned and no sheet is written.
///
/// Answers `RiFieldModel.cancel_export_wait`. Nothing happens when no export waits.
pub(in crate::gui::editor) fn cancel(ui: &MainWindow) {
    if PENDING.with_mut(abandon) {
        ui.global::<RiFieldModel>().set_export_waiting(false);
    }
}

/// Closes the wait and runs the export with `statement` on its "RI range" row.
fn finish(ui: &MainWindow, statement: Option<RiStatement>) {
    let Some((then, details)) = PENDING.with_mut(|slot| settle(slot, statement)) else {
        return;
    };
    ui.global::<RiFieldModel>().set_export_waiting(false);
    then(ui, details);
}

#[cfg(test)]
mod tests {
    use super::super::worker::tests::{brilliant, edit_a_tier, editor_on};
    use super::*;
    use pleochroma_editor::ri_range::RiSource;
    use std::{cell::RefCell, rc::Rc};

    #[test]
    fn only_another_document_replaces_the_design_of_an_export() {
        let mut st = editor_on(brilliant());
        let asked = DesignKey::of(&st);
        assert!(!is_replaced(None, &asked));
        assert!(!is_replaced(Some(&asked), &asked));
        edit_a_tier(&mut st);
        assert!(!is_replaced(Some(&DesignKey::of(&st)), &asked));
        st.replace_wholesale(editor_on(brilliant()));
        assert!(is_replaced(Some(&DesignKey::of(&st)), &asked));
    }

    /// The ranges the continuation was called with, one entry per call (`None`: without a range).
    type Calls = Rc<RefCell<Vec<Option<RiStatement>>>>;

    fn traced() -> RiStatement {
        RiStatement {
            low: 1.63,
            high: None,
            source: RiSource::Estimate,
        }
    }

    /// One export request whose continuation records the range it was given.
    fn request(seen: &Calls) -> Pending<()> {
        let seen = Rc::clone(seen);
        Pending {
            cancel: Arc::new(AtomicBool::new(false)),
            details: SheetDetails::default(),
            then: Box::new(move |(), details| seen.borrow_mut().push(details.ri_range)),
        }
    }

    /// The flag of the request that waits in `slot`.
    fn flag_of(slot: Option<&Pending<()>>) -> Arc<AtomicBool> {
        Arc::clone(&slot.expect("an export waits").cancel)
    }

    /// Every request is settled once. A newer request stops the earlier one's
    /// trace and takes its place, so the earlier trace (late) settles nothing; Cancel and a
    /// finished trace each take the wait once and stop its trace. Fails when a late trace can
    /// settle whatever export waits (the old waiter list did), or when a settled request's
    /// trace runs on.
    #[test]
    fn every_request_is_settled_once_and_a_late_trace_settles_nothing() {
        let seen = Calls::default();
        let mut slot = Some(request(&seen));
        let first = flag_of(slot.as_ref());
        assert!(replace(&mut slot, request(&seen)), "an earlier export waited");
        assert!(first.load(Ordering::Relaxed), "its trace is stopped");
        assert!(!waits_for(slot.as_ref(), &first), "its late answer is not taken");

        let second = flag_of(slot.as_ref());
        assert!(
            waits_for(slot.as_ref(), &second),
            "the control: the newer one waits"
        );
        assert!(!second.load(Ordering::Relaxed));
        let (then, details) = settle(&mut slot, Some(traced())).expect("an export waits");
        then(&(), details);
        assert!(second.load(Ordering::Relaxed));
        assert!(!waits_for(slot.as_ref(), &second), "settled once");
        assert_eq!(*seen.borrow(), vec![Some(traced())], "one sheet, not two");

        assert!(!replace(&mut slot, request(&seen)), "nothing waited");
        let third = flag_of(slot.as_ref());
        assert!(abandon(&mut slot));
        assert!(third.load(Ordering::Relaxed), "Cancel stops the trace");
        assert!(!waits_for(slot.as_ref(), &third));
        assert_eq!(seen.borrow().len(), 1);
    }

    /// A trace that gave nothing (a refusal, a thread that did not start) and
    /// a replaced document both end the wait without a sheet; a traced range of the same
    /// document writes it.
    #[test]
    fn a_refused_trace_or_a_replaced_document_writes_no_sheet() {
        assert!(matches!(
            settled_of(None, false),
            Settled::Ended(WaitEnd::Failed)
        ));
        let range = traced_range();
        assert!(matches!(
            settled_of(Some(Arc::clone(&range)), true),
            Settled::Ended(WaitEnd::Superseded)
        ));
        assert!(matches!(settled_of(Some(range), false), Settled::Ready(_)));
        assert_ne!(abandoned_text(true), abandoned_text(false));
    }

    /// A range with a low bound, as a trace gives it.
    fn traced_range() -> Arc<RiRange> {
        Arc::new(pleochroma_editor::ri_range::test_ranges::range(
            1.5,
            Some(1.6),
            None,
        ))
    }

    /// The export's own trace of its design gives the range an independent
    /// computation on the same stone gives (no worker, no debounce, no Auto-Solve involved),
    /// and a stopped one gives nothing. Fails when the export does not trace its own snapshot.
    #[test]
    fn the_export_traces_its_own_design() {
        use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};
        use pleochroma_editor::solved_stone::SolvedStone;
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 4.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.material.name = Some("Sapphire".to_owned());
        let solved = design.solve().expect("every tier is pinned");
        let n0 = design.effective_refractive_index_with(&[]);

        let stone = SolvedStone::new(&design, &solved).expect("one mast per tier");
        let expected = ri_range::compute(stone.finished(), n0, &AtomicBool::new(false))
            .expect("computes");

        let own = trace_for(&design, &solved, n0, &AtomicBool::new(false)).expect("traced");
        assert_eq!(own.statement(), expected.statement());
        assert!(trace_for(&design, &solved, n0, &AtomicBool::new(true)).is_none());
        design.tiers.clear();
        assert!(trace_for(&design, &solved, n0, &AtomicBool::new(false)).is_none());
    }

    #[test]
    fn the_traced_range_lands_on_the_waiting_sheet() {
        let seen = Calls::default();
        let mut slot = Some(request(&seen));
        let (then, details) = settle(&mut slot, Some(traced())).expect("an export waits");
        then(&(), details);
        assert_eq!(*seen.borrow(), vec![Some(traced())]);
    }

    /// Cancel is its own outcome. It abandons the export, so the
    /// continuation that writes the sheet never runs, and a result landing afterwards finds
    /// nothing to write either. (Before, Cancel wrote the sheet without the range.)
    #[test]
    fn cancel_abandons_the_export_and_writes_no_sheet() {
        let seen = Calls::default();
        let mut slot = Some(request(&seen));
        assert!(abandon(&mut slot));
        assert!(seen.borrow().is_empty(), "no sheet was written");
        assert!(
            settle(&mut slot, Some(traced())).is_none(),
            "the late result writes nothing"
        );
        assert!(!abandon(&mut slot), "a second Cancel finds nothing");
        assert!(seen.borrow().is_empty());
    }

    /// The export's reaction to the worker's answer, without a window.
    /// A traced range is written; a failed trace or a replaced design abandons the export, so a
    /// sheet never carries a range that is not its design's.
    #[test]
    fn the_export_writes_a_traced_range_and_abandons_an_ended_wait() {
        use super::super::WaitEnd;
        let range = traced_range();
        let expected = range.statement();
        assert!(expected.is_some(), "the range states its low bound");
        assert_eq!(
            export_step(&Settled::Ready(range)),
            ExportStep::Write(expected)
        );
        assert_eq!(
            export_step(&Settled::Ended(WaitEnd::Failed)),
            ExportStep::Abandon
        );
        assert_eq!(
            export_step(&Settled::Ended(WaitEnd::Superseded)),
            ExportStep::Abandon
        );
        assert_eq!(
            export_step(&Settled::Ended(WaitEnd::Unsolved)),
            ExportStep::Abandon
        );
    }

    #[test]
    fn export_without_range_writes_the_sheet_without_the_range() {
        let seen = Calls::default();
        let mut slot = Some(request(&seen));
        let (then, details) = settle(&mut slot, None).expect("an export waits");
        then(&(), details);
        assert_eq!(*seen.borrow(), vec![None]);
    }

    #[test]
    fn the_second_of_cancel_and_the_result_finds_nothing_to_do() {
        let seen = Calls::default();
        let mut slot = Some(request(&seen));
        assert!(settle(&mut slot, None).is_some());
        // The result lands after Cancel: the export has already run, so nothing runs twice.
        assert!(settle(&mut slot, Some(traced())).is_none());
        assert!(settle(&mut None::<Pending<()>>, None).is_none());
    }

    /// A window that is let go drops the waiting export and its continuation, so neither
    /// runs later nor keeps what the continuation captured (the library handle).
    #[test]
    fn releasing_the_window_drops_the_waiting_export() {
        let seen = Calls::default();
        let mut slot = Some(request(&seen));
        release(&mut slot);
        assert!(slot.is_none(), "the waiting export was dropped");
        assert!(!abandon(&mut slot), "nothing is left to abandon");
        assert!(
            settle(&mut slot, Some(traced())).is_none(),
            "a late result finds nothing to settle"
        );
        assert!(
            seen.borrow().is_empty(),
            "the dropped continuation never runs"
        );
    }
}
