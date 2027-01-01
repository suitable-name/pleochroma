//! Clipboard and opener receipts belong to the scope that dispatched the action.

use crate::harness_effects::judges::captures::Captures;
use std::{
    cell::RefCell,
    marker::PhantomData,
    mem,
    rc::Rc,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
};

thread_local! {
    static CURRENT: RefCell<Option<CaptureScope>> = const { RefCell::new(None) };
}

/// How the harness judges a scope whose captures have not already been consumed.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CaptureKind {
    /// An ordinary scenario. Its specific action checks can consume receipts.
    Scenario,
    /// A smoke sweep visits controls without making a claim about their payloads.
    Smoke,
    /// A reach scenario must account for its receipts.
    Checked,
    /// Unjudged effects of a direct invocation fail its row in the ledger.
    Direct(Captures),
}

/// The captures of one scope. Worker actions retain this scope across UI transitions.
#[derive(Clone)]
pub struct CaptureScope(Arc<Scope>);

struct Scope {
    name: String,
    state: Mutex<State>,
}

struct State {
    kind: CaptureKind,
    receipts: Receipts,
    children: Vec<CaptureScope>,
}

/// The unconsumed captures of a scope and the worker actions still in progress.
#[derive(Default)]
pub struct Receipts {
    /// Texts copied through the clipboard seam.
    pub copies: Vec<String>,
    /// Targets opened through the external opener seam.
    pub opens: Vec<String>,
    /// Worker actions registered at dispatch but not finished at the time of this read.
    pub pending: usize,
}

/// A payload-free summary of the captures left in one scope.
pub(crate) struct Unclaimed {
    pub name: String,
    pub kind: CaptureKind,
    pub copies: usize,
    pub opens: usize,
    pub pending: usize,
    pub direct_problems: Vec<String>,
}

impl CaptureScope {
    fn state(&self) -> MutexGuard<'_, State> {
        self.0.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Enters a named scope. A scenario, including a nested scenario, reports its own results.
    /// A smoke sweep or checked row is included under its enclosing scenario.
    pub fn enter(name: impl Into<String>, kind: CaptureKind) -> CaptureGuard {
        let scope = Self(Arc::new(Scope {
            name: name.into(),
            state: Mutex::new(State { kind, receipts: Receipts::default(), children: Vec::new() }),
        }));
        let guard = CaptureGuard::install(Some(scope.clone()));
        if kind != CaptureKind::Scenario
            && let Some(parent) = &guard.previous
        {
            parent.state().children.push(scope);
        }
        guard
    }

    /// Runs work attributable to this scope after its original guard has ended.
    pub fn within<T>(&self, work: impl FnOnce() -> T) -> T {
        let _scope = CaptureGuard::install(Some(self.clone()));
        work()
    }

    /// Takes this scope's receipts and reads the outstanding action count in the same interval.
    #[must_use]
    pub fn take(&self) -> Receipts {
        let mut state = self.state();
        let receipts = &mut state.receipts;
        let drained = Receipts {
            copies: mem::take(&mut receipts.copies),
            opens: mem::take(&mut receipts.opens),
            pending: receipts.pending,
        };
        drop(state);
        drained
    }

    /// Claims the one smoke pass under an explicit test scope. Late receipts from the pass
    /// are then checked with the other effects the test owns.
    #[must_use]
    pub fn claim_smoke_pass(&self) -> Option<Self> {
        let smoke: Vec<_> = self.state().children.iter()
            .filter(|child| child.state().kind == CaptureKind::Smoke)
            .cloned()
            .collect();
        let [pass] = smoke.as_slice() else {
            return None;
        };
        pass.state().kind = CaptureKind::Checked;
        Some(pass.clone())
    }

    pub(crate) fn unclaimed(&self, out: &mut Vec<Unclaimed>) {
        let Receipts { copies, opens, pending } = self.take();
        let (kind, children) = {
            let state = self.state();
            (state.kind, state.children.clone())
        };
        if !copies.is_empty() || !opens.is_empty() || pending > 0 {
            out.push(Unclaimed {
                name: self.0.name.clone(),
                kind,
                copies: copies.len(),
                opens: opens.len(),
                pending,
                direct_problems: match kind {
                    CaptureKind::Direct(contract) => contract.late_problems(&copies, &opens),
                    _ => Vec::new(),
                },
            });
        }
        for child in children {
            child.unclaimed(out);
        }
    }
}

/// Restores the outer scope on return or unwind.
#[must_use]
pub struct CaptureGuard {
    previous: Option<CaptureScope>,
    scope: Option<CaptureScope>,
    _thread: PhantomData<Rc<()>>,
}

impl CaptureGuard {
    fn install(scope: Option<CaptureScope>) -> Self {
        Self {
            previous: CURRENT.replace(scope.clone()),
            scope,
            _thread: PhantomData,
        }
    }

    pub(crate) fn with_outer<T>(&self, work: impl FnOnce() -> T) -> T {
        let _outer = Self::install(self.previous.clone());
        work()
    }

    /// A read handle for the installed scope. It remains valid after this guard is dropped.
    ///
    /// # Panics
    ///
    /// Panics if the guard was internally installed without a scope. Guards returned by
    /// [`CaptureScope::enter`] always have a scope.
    #[must_use]
    pub fn scope(&self) -> CaptureScope {
        self.scope.clone().expect("a capture scope was installed")
    }
}

impl Drop for CaptureGuard {
    fn drop(&mut self) {
        CURRENT.replace(self.previous.take());
    }
}

fn current() -> Option<CaptureScope> {
    CURRENT.with_borrow(Clone::clone)
}

/// The current scope should report any receipts that arrive after its explicit reach checks.
pub fn require_claims() {
    if let Some(scope) = current() {
        scope.state().kind = CaptureKind::Checked;
    }
}

struct Pending(CaptureScope);

impl Drop for Pending {
    fn drop(&mut self) {
        self.0.state().receipts.pending -= 1;
    }
}

/// Carries the dispatching scope to a clipboard or opener worker. A refused start also drops
/// the pending action.
pub(crate) fn worker<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let pending = current().map(|scope| {
        scope.state().receipts.pending += 1;
        Pending(scope)
    });
    move || {
        let _scope = CaptureGuard::install(pending.as_ref().map(|pending| pending.0.clone()));
        work()
    }
}

/// Captures a clipboard write in the harness, or lets the OS copy run when disarmed.
pub(crate) fn capture_clipboard_write(text: &str) -> bool {
    super::seams_armed() && copied(text)
}

/// Captures a validated opener target in the harness, or lets the OS opener run when disarmed.
pub(crate) fn capture_opened(target: &str) -> bool {
    super::seams_armed() && opened(target)
}

fn copied(text: &str) -> bool {
    current().map_or_else(
        || uiprobe_hooks::clipboard::capture(text),
        |scope| {
            scope.state().receipts.copies.push(text.to_owned());
            true
        },
    )
}

fn opened(target: &str) -> bool {
    current().map_or_else(
        || uiprobe_hooks::opener::capture(target),
        |scope| {
            scope.state().receipts.opens.push(target.to_owned());
            true
        },
    )
}

/// Returns the clipboard writes made in the current scope since the previous read.
#[must_use]
pub fn take_clipboard_writes() -> Vec<String> {
    current().map_or_else(uiprobe_hooks::clipboard::take, |scope| {
        mem::take(&mut scope.state().receipts.copies)
    })
}

/// Returns the opener targets of the current scope since the previous read.
#[must_use]
pub fn take_opened() -> Vec<String> {
    current().map_or_else(uiprobe_hooks::opener::take, |scope| {
        mem::take(&mut scope.state().receipts.opens)
    })
}

#[cfg(test)]
mod tests {
    use super::{CaptureKind, CaptureScope, Captures, copied, opened, take_clipboard_writes as take_copies, take_opened, worker};

    #[test]
    fn a_nested_scenario_restores_the_parent_inbox_even_on_unwind() {
        const EXPECTED_UNWIND: &str = "the nested scenario unwinds";
        let _outer = CaptureScope::enter("outer", CaptureKind::Scenario);
        assert!(copied("outer copy"));
        let nested = std::panic::catch_unwind(|| {
            let _nested = CaptureScope::enter("nested", CaptureKind::Scenario);
            assert_eq!(take_copies(), Vec::<String>::new());
            assert!(copied("inner copy"));
            assert!(opened("inner target"));
            assert_eq!(take_copies(), ["inner copy"]);
            assert_eq!(take_opened(), ["inner target"]);
            std::panic::panic_any(EXPECTED_UNWIND);
        });
        let payload = nested.expect_err("the nested scope unwinds");
        assert_eq!(payload.downcast_ref::<&str>().copied(), Some(EXPECTED_UNWIND));
        assert_eq!(take_copies(), ["outer copy"]);
        assert_eq!(take_opened(), Vec::<String>::new());
    }

    #[test]
    fn a_late_worker_captures_only_to_its_dispatching_row() {
        let _scenario = CaptureScope::enter("direct group", CaptureKind::Scenario);
        let first = CaptureScope::enter("row A", CaptureKind::Direct(Captures::Nothing));
        let scope = first.scope();
        let write = worker(|| {
            assert!(copied("only A's clipboard effect"));
            assert!(opened("only A's opener effect"));
        });
        assert_eq!(scope.take().pending, 1);
        drop(first);

        let _second = CaptureScope::enter("row B", CaptureKind::Direct(Captures::Nothing));
        assert!(opened("B's own opener effect"));
        std::thread::Builder::new().name("late-capture-test".to_owned()).spawn(write)
            .expect("the delayed worker starts").join().expect("the delayed worker finishes");
        assert_eq!(take_copies(), Vec::<String>::new());
        assert_eq!(take_opened(), ["B's own opener effect"]);
        let late = scope.take();
        assert_eq!(late.copies, ["only A's clipboard effect"]);
        assert_eq!(late.opens, ["only A's opener effect"]);
        assert_eq!(late.pending, 0);
    }

    #[test]
    fn a_worker_dropped_before_start_releases_its_capture_count() {
        let row = CaptureScope::enter("refused row", CaptureKind::Direct(Captures::Nothing));
        let work = worker(|| panic!("refused work must never run"));
        assert_eq!(row.scope().take().pending, 1);
        drop(work);
        let after = row.scope().take();
        assert_eq!(after.pending, 0);
        assert_eq!(after.copies, Vec::<String>::new());
        assert_eq!(after.opens, Vec::<String>::new());
    }
}
