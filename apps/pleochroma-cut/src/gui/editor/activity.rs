//! [`ActivityRegistry`] is the single place every long-running operation registers itself.
//!
//! Every long-running action registers here while it runs: inside the editor through
//! [`ActivityRegistry::start`] or the job ticket (`long_jobs::JobTicket`), from elsewhere
//! through `ActivityModel.start_external`. The Slint side is [`crate::ActivityModel`]
//! (`ui/models/activity.slint`); this module is its only writer.
//!
//! # Two layers, for testability
//!
//! [`ActivityList`] is the pure bookkeeping (start/progress/finish over a plain `Vec`,
//! no Slint handle), so tests can run without a windowing backend. [`CancelMap`] is
//! the matching pure bookkeeping for "which closure does cancelling activity N
//! invoke." [`ActivityRegistry`] wraps both with the [`slint::Weak`] handle that
//! pushes [`crate::ActivityItem`] rows and the one-second elapsed-time ticker; only
//! the app exercises this outer layer.
//!
//! # Why `started_ms`/`now_ms` are a per-registry epoch, not wall-clock time
//!
//! [`crate::ActivityItem::started_ms`] and [`crate::ActivityModel::now_ms`] are Slint
//! `int` (`i32`) properties; Unix-epoch milliseconds would overflow them within about
//! 25 days. Values are measured from [`ActivityRegistry::epoch`] instead, which keeps
//! them in `i32` for a whole process lifetime. The `.slint` side only shows the
//! difference between the two, so the epoch itself is invisible to callers.

use crate::{ActivityItem, ActivityModel, MainWindow, gui::model_sync::sync_rows};
use slint::{ComponentHandle, Weak};
use std::{
    cell::RefCell,
    collections::BTreeMap,
    rc::{Rc, Weak as RcWeak},
    time::{Duration, Instant},
};

/// How often [`ActivityRegistry`]'s elapsed-time ticker refreshes
/// [`crate::ActivityModel::now_ms`] while an activity runs. Coarse on purpose: it only
/// drives an "N s elapsed" label, and must not compete with the 16 ms frame budget.
const TICK_INTERVAL: Duration = Duration::from_secs(1);

/// A negative "no fraction known" marker for [`ActivityEntry::progress`]/
/// [`crate::ActivityItem::progress`] -- see that field's own doc comment
/// (`ui/models/activity.slint`) for why most callers pass this rather than a real
/// fraction.
pub(in crate::gui::editor) const INDETERMINATE: f32 = -1.0;

/// One running activity's pure bookkeeping -- everything [`crate::ActivityItem`]
/// needs, plus the internal `id` [`ActivityList`] uses to find it again.
#[derive(Debug, Clone, PartialEq)]
struct ActivityEntry {
    id: u64,
    kind: String,
    label: String,
    progress: f32,
    cancellable: bool,
    /// A Cancel was taken and the run has not ended yet.
    stopping: bool,
    started_ms: i64,
}

/// The pure, Slint-free half of [`ActivityRegistry`] -- see the module doc comment.
/// Entries are kept in START order (a plain `Vec` push/retain, never sorted), which
/// is also the order [`ActivityRegistry::sync_model`] hands to
/// [`crate::ActivityModel::activities`], so the status strip lists the
/// longest-running activity first.
#[derive(Debug, Default)]
struct ActivityList {
    next_id: u64,
    entries: Vec<ActivityEntry>,
}

impl ActivityList {
    /// Registers a new activity and returns its id. Ids are never reused, even after
    /// `finish`, so a stale id can never match a newer activity.
    fn start(&mut self, kind: String, label: String, cancellable: bool, started_ms: i64) -> u64 {
        self.next_id += 1;
        let id = self.next_id;
        self.entries.push(ActivityEntry {
            id,
            kind,
            label,
            progress: INDETERMINATE,
            cancellable,
            stopping: false,
            started_ms,
        });
        id
    }

    /// Marks `id` as stopping: its label reads "Cancelling ..." and it loses its Cancel.
    /// `false`, with nothing changed, if `id` is unknown or stopping already.
    fn set_stopping(&mut self, id: u64) -> bool {
        let Some(entry) = self
            .entries
            .iter_mut()
            .find(|e| e.id == id && !e.stopping)
        else {
            return false;
        };
        entry.stopping = true;
        entry.cancellable = false;
        entry.label = format!("Cancelling {}...", entry.label);
        true
    }

    /// Updates `id`'s progress fraction in place. `false` (a silent no-op for the
    /// caller) if `id` has already finished -- a progress tick racing a completion
    /// is expected, never an error.
    fn set_progress(&mut self, id: u64, progress: f32) -> bool {
        self.entries
            .iter_mut()
            .find(|e| e.id == id)
            .map(|e| e.progress = progress)
            .is_some()
    }

    /// Removes `id`. `false` if it was already gone (a duplicate `finish`, or one
    /// racing a cancel that already removed it) -- again a silent no-op, never an
    /// error, matching [`Self::set_progress`]'s own convention.
    fn finish(&mut self, id: u64) -> bool {
        let before = self.entries.len();
        self.entries.retain(|e| e.id != id);
        self.entries.len() != before
    }

    /// The current entries, in start order -- see the struct's own doc comment.
    fn entries(&self) -> &[ActivityEntry] {
        &self.entries
    }
}

/// The pure "which closure does cancelling activity N invoke" bookkeeping --
/// `BTreeMap`, not `HashMap` (house rule: no hash-map iteration in a decision path;
/// this app's activity count is always tiny, but the rule is unconditional).
#[derive(Default)]
struct CancelMap {
    entries: BTreeMap<u64, Rc<dyn Fn()>>,
}

impl CancelMap {
    /// Registers `cancel` for `id`, replacing anything already registered for that
    /// id (cannot happen in practice -- ids are never reused, see
    /// [`ActivityList::start`] -- kept total rather than panicking on a
    /// same-id double-register).
    fn insert(&mut self, id: u64, cancel: Rc<dyn Fn()>) {
        self.entries.insert(id, cancel);
    }

    /// Drops `id`'s cancel closure, if any -- called once an activity finishes, so
    /// a stray later `cancel` call cannot reach back into a closure whose
    /// underlying handle (a `DeepSolveHandle`, say) may itself have been dropped.
    fn remove(&mut self, id: u64) {
        self.entries.remove(&id);
    }

    /// `id`'s registered cancel closure, `None` for an unknown or non-cancellable id. The
    /// caller ends its borrow of the map before it calls the closure, which may change the map.
    fn get(&self, id: u64) -> Option<Rc<dyn Fn()>> {
        self.entries.get(&id).cloned()
    }
}

/// Runs the cancel closure of `id`, if it has one. The table is not borrowed while the closure
/// runs, so the closure may finish its own activity.
fn cancel_activity(cancels: &RefCell<CancelMap>, id: u64) {
    let cancel = cancels.borrow().get(id);
    if let Some(cancel) = cancel {
        cancel();
    }
}

/// The row [`crate::ActivityModel::activities`] shows for `entry`; an `id` or a start time
/// above `i32` reads as `i32::MAX`.
fn activity_row(entry: &ActivityEntry) -> ActivityItem {
    ActivityItem {
        id: i32::try_from(entry.id).unwrap_or(i32::MAX),
        kind: entry.kind.as_str().into(),
        label: entry.label.as_str().into(),
        progress: entry.progress,
        cancellable: entry.cancellable,
        started_ms: i32::try_from(entry.started_ms).unwrap_or(i32::MAX),
    }
}

/// Owns [`ActivityList`]/[`CancelMap`] plus the Slint-facing half: pushing
/// [`crate::ActivityItem`] rows into [`crate::ActivityModel`] and ticking
/// [`crate::ActivityModel::now_ms`] once a second while anything is running. See the
/// module doc comment for the two-layer split.
pub(in crate::gui) struct ActivityRegistry {
    list: RefCell<ActivityList>,
    cancels: RefCell<CancelMap>,
    ui: Weak<MainWindow>,
    /// See the module doc comment, "Why `started_ms`/`now_ms` are a per-registry
    /// epoch".
    epoch: Instant,
    ticker: slint::Timer,
    /// Weak handle to this registry, for the ticker closure. A strong `Rc` here would
    /// form a reference cycle through `ticker`, which this struct owns.
    self_weak: RcWeak<Self>,
}

impl ActivityRegistry {
    /// Builds a new, empty registry bound to `ui`. One instance is constructed in
    /// [`super::setup_editor_callbacks`] and shared (via `Rc::clone`) with every
    /// module that registers a long-running activity -- see each `start` call site.
    pub(in crate::gui::editor) fn new(ui: &MainWindow) -> Rc<Self> {
        let registry = Rc::new_cyclic(|weak_self| Self {
            list: RefCell::new(ActivityList::default()),
            cancels: RefCell::new(CancelMap::default()),
            ui: ui.as_weak(),
            epoch: Instant::now(),
            ticker: slint::Timer::default(),
            self_weak: weak_self.clone(),
        });
        ui.global::<ActivityModel>().on_cancel({
            let registry = Rc::clone(&registry);
            move |id| {
                let Ok(id) = u64::try_from(id) else {
                    return;
                };
                cancel_activity(&registry.cancels, id);
            }
        });
        Self::wire_external_bridge(&registry, ui);
        registry
    }

    /// Wires the `start_external`/`progress_external`/`finish_external` callbacks of
    /// `ActivityModel` (see `ui/models/activity.slint`). Takes `&Rc<Self>` so it can
    /// run right after `Rc::new_cyclic` in [`Self::new`].
    fn wire_external_bridge(registry: &Rc<Self>, ui: &MainWindow) {
        ui.global::<ActivityModel>().on_start_external({
            let registry = Rc::clone(registry);
            move |kind, label, cancellable| {
                let id = registry.start_external(kind.to_string(), label.to_string(), cancellable);
                i32::try_from(id).unwrap_or(i32::MAX)
            }
        });
        ui.global::<ActivityModel>().on_progress_external({
            let registry = Rc::clone(registry);
            move |id, progress| {
                if let Ok(id) = u64::try_from(id) {
                    registry.progress(id, progress);
                }
            }
        });
        ui.global::<ActivityModel>().on_finish_external({
            let registry = Rc::clone(registry);
            move |id| {
                if let Ok(id) = u64::try_from(id) {
                    registry.finish(id);
                }
            }
        });
    }

    /// Body of the `start_external` callback. A Slint callback carries only plain data,
    /// so a cancellable external activity cannot hold a Rust closure; its registered
    /// cancel instead invokes `ActivityModel.external_cancel(id)` (see
    /// `ui/models/activity.slint`).
    pub(in crate::gui::editor) fn start_external(
        &self,
        kind: String,
        label: String,
        cancellable: bool,
    ) -> u64 {
        let started_ms = self.elapsed_ms();
        let was_empty = self.list.borrow().entries().is_empty();
        let id = self
            .list
            .borrow_mut()
            .start(kind, label, cancellable, started_ms);
        if cancellable {
            let ui = self.ui.clone();
            self.cancels.borrow_mut().insert(
                id,
                Rc::new(move || {
                    if let Some(ui) = ui.upgrade() {
                        ui.global::<ActivityModel>()
                            .invoke_external_cancel(i32::try_from(id).unwrap_or(i32::MAX));
                    }
                }),
            );
        }
        self.push_now();
        self.sync_model();
        if was_empty {
            self.start_ticker();
        }
        id
    }

    /// Milliseconds since [`Self::epoch`], saturating on overflow. See the module doc
    /// for why `i32` is never approached in practice.
    fn elapsed_ms(&self) -> i64 {
        i64::try_from(self.epoch.elapsed().as_millis()).unwrap_or(i64::MAX)
    }

    /// Registers a new activity, pushes it into [`crate::ActivityModel`], and starts
    /// the elapsed-time ticker if it is the first one running. `cancel` is `None` for
    /// an activity with no cancellation handle, which hides its Cancel button;
    /// `Some` is called when the user cancels.
    pub(in crate::gui) fn start(
        &self,
        kind: impl Into<String>,
        label: impl Into<String>,
        cancel: Option<Box<dyn Fn()>>,
    ) -> u64 {
        let started_ms = self.elapsed_ms();
        let was_empty = self.list.borrow().entries().is_empty();
        let id =
            self.list
                .borrow_mut()
                .start(kind.into(), label.into(), cancel.is_some(), started_ms);
        if let Some(cancel) = cancel {
            self.cancels.borrow_mut().insert(id, Rc::from(cancel));
        }
        self.push_now();
        self.sync_model();
        if was_empty {
            self.start_ticker();
        }
        id
    }

    /// Updates `id`'s progress fraction (see [`crate::ActivityItem::progress`]'s own
    /// doc comment for the `-1.0` "indeterminate" convention) and re-syncs the
    /// model. A no-op if `id` already finished.
    pub(in crate::gui) fn progress(&self, id: u64, progress: f32) {
        if self.list.borrow_mut().set_progress(id, progress) {
            self.sync_model();
        }
    }

    /// The cutter pressed Cancel on `id` and the work has not stopped yet: the row stays,
    /// reads "Cancelling ..." and loses its Cancel. A no-op for a finished or stopping one.
    pub(in crate::gui) fn stopping(&self, id: u64) {
        self.cancels.borrow_mut().remove(id);
        if self.list.borrow_mut().set_stopping(id) {
            self.sync_model();
        }
    }

    /// Removes `id`, drops its cancel closure, and re-syncs the model. Stops the
    /// elapsed-time ticker once the list is empty.
    pub(in crate::gui) fn finish(&self, id: u64) {
        self.cancels.borrow_mut().remove(id);
        if self.list.borrow_mut().finish(id) {
            self.sync_model();
        }
        if self.list.borrow().entries().is_empty() {
            self.ticker.stop();
        }
    }

    /// Starts the one-second elapsed-time ticker. Called only when the list goes from
    /// empty to non-empty, so the ticker is not restarted for every activity.
    fn start_ticker(&self) {
        let registry = self.self_weak.clone();
        self.ticker
            .start(slint::TimerMode::Repeated, TICK_INTERVAL, move || {
                let Some(registry) = registry.upgrade() else {
                    return;
                };
                if registry.list.borrow().entries().is_empty() {
                    registry.ticker.stop();
                    return;
                }
                registry.push_now();
            });
    }

    /// Moves [`crate::ActivityModel::now_ms`] to the present. The rows are not touched.
    fn push_now(&self) {
        if let Some(ui) = self.ui.upgrade() {
            ui.global::<ActivityModel>()
                .set_now_ms(i32::try_from(self.elapsed_ms()).unwrap_or(i32::MAX));
        }
    }

    /// Brings [`crate::ActivityModel::activities`] up to date with the current entries. A row
    /// keeps its identity while its activity runs, so the chip that shows it keeps the
    /// keyboard and a held press.
    fn sync_model(&self) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let rows: Vec<ActivityItem> = self.list.borrow().entries().iter().map(activity_row).collect();
        let model = ui.global::<ActivityModel>();
        sync_rows(
            &model.get_activities(),
            rows,
            |row| row.id,
            |rows| model.set_activities(rows),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_ui_units::{on_ui_thread, pump};
    use slint::{ModelRc, VecModel};
    use std::cell::Cell;

    // --- ActivityList: ordering, progress, finish ---

    #[test]
    fn start_returns_monotonically_increasing_ids() {
        let mut list = ActivityList::default();
        let a = list.start("solve".into(), "Solving".into(), true, 0);
        let b = list.start("optimize".into(), "Optimizing".into(), true, 10);
        let c = list.start("deep_solve".into(), "Deep Solve".into(), false, 20);
        assert_eq!((a, b, c), (1, 2, 3));
    }

    #[test]
    fn entries_are_kept_in_start_order() {
        let mut list = ActivityList::default();
        list.start("a".into(), "A".into(), false, 0);
        list.start("b".into(), "B".into(), false, 0);
        list.start("c".into(), "C".into(), false, 0);
        let kinds: Vec<&str> = list.entries().iter().map(|e| e.kind.as_str()).collect();
        assert_eq!(kinds, ["a", "b", "c"]);
    }

    #[test]
    fn finishing_the_middle_entry_preserves_the_order_of_the_rest() {
        let mut list = ActivityList::default();
        let a = list.start("a".into(), "A".into(), false, 0);
        let b = list.start("b".into(), "B".into(), false, 0);
        let c = list.start("c".into(), "C".into(), false, 0);
        assert!(list.finish(b));
        let ids: Vec<u64> = list.entries().iter().map(|e| e.id).collect();
        assert_eq!(ids, [a, c]);
    }

    #[test]
    fn finish_of_an_unknown_id_is_a_harmless_no_op() {
        let mut list = ActivityList::default();
        list.start("a".into(), "A".into(), false, 0);
        assert!(!list.finish(999));
        assert_eq!(list.entries().len(), 1, "the real entry must be untouched");
    }

    #[test]
    fn set_progress_updates_the_matching_entry_only() {
        let mut list = ActivityList::default();
        let a = list.start("a".into(), "A".into(), false, 0);
        let b = list.start("b".into(), "B".into(), false, 0);
        assert!(list.set_progress(b, 0.5));
        let entry_a = list.entries().iter().find(|e| e.id == a).unwrap();
        let entry_b = list.entries().iter().find(|e| e.id == b).unwrap();
        assert_eq!(
            entry_a.progress, INDETERMINATE,
            "untouched entry must stay indeterminate"
        );
        assert_eq!(entry_b.progress, 0.5);
    }

    #[test]
    fn set_progress_on_an_unknown_id_returns_false() {
        let mut list = ActivityList::default();
        list.start("a".into(), "A".into(), false, 0);
        assert!(!list.set_progress(999, 0.5));
    }

    #[test]
    fn ids_are_never_reused_even_after_a_finish() {
        let mut list = ActivityList::default();
        let a = list.start("a".into(), "A".into(), false, 0);
        list.finish(a);
        let b = list.start("b".into(), "B".into(), false, 0);
        assert_ne!(a, b, "a finished id must never be handed out again");
    }

    // --- CancelMap: cancel wiring ---

    #[test]
    fn a_cancel_may_finish_its_own_activity() {
        let cancels = Rc::new(RefCell::new(CancelMap::default()));
        let calls = Rc::new(Cell::new(0));
        cancels.borrow_mut().insert(
            1,
            Rc::new({
                let (cancels, calls) = (Rc::clone(&cancels), Rc::clone(&calls));
                move || {
                    cancels.borrow_mut().remove(1);
                    calls.set(calls.get() + 1);
                }
            }),
        );
        cancel_activity(&cancels, 1);
        assert_eq!(calls.get(), 1);
        cancel_activity(&cancels, 1);
        assert_eq!(calls.get(), 1);
        assert!(cancels.borrow().get(1).is_none());
    }

    #[test]
    fn invoking_a_registered_cancel_calls_the_closure_exactly_once() {
        let calls = Rc::new(RefCell::new(0));
        let mut map = CancelMap::default();
        map.insert(
            1,
            Rc::new({
                let calls = Rc::clone(&calls);
                move || *calls.borrow_mut() += 1
            }),
        );
        let cancels = RefCell::new(map);
        cancel_activity(&cancels, 1);
        assert_eq!(*calls.borrow(), 1);
    }

    #[test]
    fn invoking_an_unregistered_id_does_nothing() {
        let cancels = RefCell::new(CancelMap::default());
        cancel_activity(&cancels, 42);
        assert!(cancels.borrow().get(42).is_none());
    }

    #[test]
    fn removing_a_cancel_stops_it_from_firing() {
        let calls = Rc::new(RefCell::new(0));
        let mut map = CancelMap::default();
        map.insert(
            1,
            Rc::new({
                let calls = Rc::clone(&calls);
                move || *calls.borrow_mut() += 1
            }),
        );
        map.remove(1);
        let cancels = RefCell::new(map);
        cancel_activity(&cancels, 1);
        assert!(cancels.borrow().get(1).is_none(), "a removed cancel must never fire");
        assert_eq!(*calls.borrow(), 0);
    }

    #[test]
    fn a_second_register_for_the_same_id_replaces_the_first() {
        // Documented as unreachable in practice (ids are never reused), but kept
        // total rather than panicking -- see `CancelMap::insert`'s own doc comment.
        let first_calls = Rc::new(RefCell::new(0));
        let second_calls = Rc::new(RefCell::new(0));
        let mut map = CancelMap::default();
        map.insert(1, {
            let c = Rc::clone(&first_calls);
            Rc::new(move || *c.borrow_mut() += 1)
        });
        map.insert(1, {
            let c = Rc::clone(&second_calls);
            Rc::new(move || *c.borrow_mut() += 1)
        });
        cancel_activity(&RefCell::new(map), 1);
        assert_eq!(*first_calls.borrow(), 0);
        assert_eq!(*second_calls.borrow(), 1);
    }

    /// Pins a stopping activity: its row stays, its Cancel goes, a second call changes
    /// nothing.
    #[test]
    fn a_stopping_activity_keeps_its_row_and_loses_its_cancel() {
        let mut list = ActivityList::default();
        let id = list.start("optimize".into(), "Optimize".into(), true, 0);
        assert!(list.set_stopping(id));
        let row = |list: &ActivityList| {
            list.entries()
                .iter()
                .map(|e| (e.label.clone(), e.cancellable))
                .collect::<Vec<_>>()
        };
        let cancelling = vec![("Cancelling Optimize...".to_string(), false)];
        assert_eq!(row(&list), cancelling);
        assert!(!list.set_stopping(id));
        assert_eq!(row(&list), cancelling);
        assert!(!list.set_stopping(999));
    }

    // --- ActivityRegistry: what reaches the window ---

    #[test]
    fn the_rows_of_running_work_stay_the_same_while_time_and_progress_move() {
        on_ui_thread(|| {
            use slint::Model as _;

            let ui = MainWindow::new().expect("the window builds");
            let registry = ActivityRegistry::new(&ui);
            let model = ui.global::<ActivityModel>();
            let rows = || model.get_activities().iter().collect::<Vec<ActivityItem>>();

            model.set_now_ms(-1);
            let first = registry.start("solve", "Solving... (8 tiers)", None);
            let held = model.get_activities();
            assert!(model.get_now_ms() >= rows()[0].started_ms);
            assert_eq!(rows()[0].progress, INDETERMINATE);

            registry.progress(first, 0.5);
            assert_eq!(model.get_activities(), held);
            assert_eq!(rows()[0].progress, 0.5);
            let before = rows();
            registry.progress(99, 0.9);
            assert_eq!(model.get_activities(), held);
            assert_eq!(rows(), before);

            let second = registry.start("trace", "Rendering", None);
            assert_eq!(model.get_activities(), held);
            let ids: Vec<i32> = rows().iter().map(|row| row.id).collect();
            assert_eq!(
                ids,
                [first, second].map(|id| i32::try_from(id).expect("a small id"))
            );

            let before = rows();
            model.set_now_ms(-1);
            pump(1000);
            assert_eq!(model.get_activities(), held);
            assert!(model.get_now_ms() >= 0);
            assert_eq!(rows(), before);

            registry.finish(first);
            assert_eq!(model.get_activities(), held);
            assert_eq!(rows().len(), 1);
            registry.finish(first);
            assert_eq!(rows().len(), 1);
            registry.finish(second);
            assert_eq!(model.get_activities(), held);
            assert_eq!(rows(), [] as [crate::ActivityItem; 0]);
            model.set_now_ms(-1);
            pump(1000);
            assert_eq!(model.get_activities(), held);
            assert_eq!(model.get_now_ms(), -1, "the ticker has stopped");
        });
    }

    #[test]
    fn a_chips_cancel_may_end_its_chip_in_the_window() {
        on_ui_thread(|| {
            use slint::Model as _;

            let ui = MainWindow::new().expect("the window builds");
            let slot = Rc::new(Cell::new(0));
            let registry = ActivityRegistry::new(&ui);
            let cancel = Box::new({
                let registry = Rc::downgrade(&registry);
                let slot = Rc::clone(&slot);
                move || {
                    registry
                        .upgrade()
                        .expect("the registry lives")
                        .finish(slot.get());
                }
            });
            let id = registry.start("solve", "Solving... (8 tiers)", Some(cancel));
            slot.set(id);
            let model = ui.global::<ActivityModel>();
            model.invoke_cancel(i32::try_from(id).expect("a small id"));
            assert_eq!(model.get_activities().row_count(), 0);
            model.invoke_cancel(-1);
            model.invoke_cancel(99);
            assert_eq!(model.get_activities().row_count(), 0);
        });
    }

    /// Code outside the editor registers through the external callbacks: a row, its
    /// progress, its Cancel only when it is cancellable, and its end.
    #[test]
    fn outside_code_registers_through_start_external() {
        on_ui_thread(|| {
            use slint::Model as _;

            let ui = MainWindow::new().expect("the window builds");
            let _registry = ActivityRegistry::new(&ui);
            let model = ui.global::<ActivityModel>();
            let calls = pleochroma_cut_ui_units::Calls::<i32>::default();
            model.on_external_cancel(calls.sink());

            let id = model.invoke_start_external("trace".into(), "Rendering".into(), true);
            model.invoke_progress_external(id, 0.5);
            assert_eq!(model.get_activities().row_count(), 1);
            let row = model.get_activities().row_data(0).expect("a row");
            assert_eq!(row.kind, "trace");
            assert_eq!(row.progress, 0.5);
            model.invoke_cancel(id);
            assert_eq!(calls.take(), [id]);
            model.invoke_finish_external(id);
            assert_eq!(model.get_activities().row_count(), 0);

            model.invoke_progress_external(-1, 0.5);
            model.invoke_finish_external(-1);
            assert_eq!(model.get_activities().row_count(), 0);

            let fixed = model.invoke_start_external("trace".into(), "Rendering".into(), false);
            model.invoke_cancel(fixed);
            assert_eq!(calls.take(), [] as [i32; 0]);
        });
    }

    #[test]
    fn a_row_says_what_its_activity_says() {
        let mut entry = ActivityEntry {
            id: 3,
            kind: "trace".into(),
            label: "Rendering".into(),
            progress: 0.25,
            cancellable: true,
            stopping: false,
            started_ms: 1500,
        };
        let mut expected = ActivityItem {
            id: 3,
            kind: "trace".into(),
            label: "Rendering".into(),
            progress: 0.25,
            cancellable: true,
            started_ms: 1500,
        };
        assert_eq!(activity_row(&entry), expected);

        entry.id = u64::MAX;
        entry.started_ms = i64::MAX;
        expected.id = i32::MAX;
        expected.started_ms = i32::MAX;
        assert_eq!(activity_row(&entry), expected);
    }

    #[test]
    fn a_registry_without_its_window_changes_nothing() {
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window builds");
            let registry = ActivityRegistry::new(&ui);
            // The window's handlers hold the registry, which these take away.
            let model = ui.global::<ActivityModel>();
            model.on_cancel(|_| {});
            model.on_start_external(|_, _, _| 0);
            model.on_progress_external(|_, _| {});
            model.on_finish_external(|_| {});
            drop(ui);

            let id = registry.start("solve", "Solving... (8 tiers)", None);
            registry.progress(id, 0.5);
            registry.finish(id);
            assert_eq!(registry.list.borrow().entries(), []);
        });
    }

    #[test]
    fn rust_still_sets_what_components_only_read() {
        on_ui_thread(|| {
            use slint::Model as _;

            let ui = MainWindow::new().expect("the window builds");
            let model = ui.global::<ActivityModel>();
            model.set_activities(ModelRc::new(VecModel::from(vec![ActivityItem {
                id: 1,
                kind: "solve".into(),
                label: "Solving".into(),
                progress: INDETERMINATE,
                cancellable: false,
                started_ms: 0,
            }])));
            model.set_now_ms(1500);
            assert_eq!(model.get_activities().row_count(), 1);
            assert_eq!(model.get_now_ms(), 1500);
            assert!(model.get_busy());
            model.set_activities(ModelRc::default());
            assert!(!model.get_busy());
        });
    }
}
