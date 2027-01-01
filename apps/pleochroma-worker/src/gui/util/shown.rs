//! Noticing that a page now shows another coordinator.
//!
//! A page keeps state that belongs to one coordinator: the error of its last action, a
//! confirmation about one of its jobs or devices. When the owner switches coordinator, that
//! state is not about the new one and must go. [`ShownCoordinator`] remembers which coordinator
//! the page showed at its last refresh and says when that changed.

use crate::control::backend::CoordinatorBackend;
use std::sync::Arc;

/// The coordinator a page showed at its last refresh.
#[derive(Default)]
pub struct ShownCoordinator {
    last: Option<Arc<dyn CoordinatorBackend>>,
}

impl ShownCoordinator {
    /// A page that has shown nothing yet.
    #[must_use]
    pub const fn new() -> Self {
        Self { last: None }
    }

    /// Records that the page shows `now` and says whether that is another coordinator than
    /// the one it showed before. The first look is no change.
    pub fn changed(&mut self, now: &Arc<dyn CoordinatorBackend>) -> bool {
        let changed = self
            .last
            .as_ref()
            .is_some_and(|before| !Arc::ptr_eq(before, now));
        if changed || self.last.is_none() {
            self.last = Some(Arc::clone(now));
        }
        changed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{control::backend::CoordinatorState, test_support::gui::FakeBackend};

    fn coordinator() -> Arc<dyn CoordinatorBackend> {
        Arc::new(FakeBackend::new(CoordinatorState::Running))
    }

    #[test]
    fn a_switch_of_coordinator_is_noticed_once() {
        let (first, second) = (coordinator(), coordinator());
        let mut shown = ShownCoordinator::new();
        assert!(!shown.changed(&first), "the first look is no switch");
        assert!(!shown.changed(&first));
        assert!(shown.changed(&second));
        assert!(!shown.changed(&second), "the switch is reported once");
        assert!(shown.changed(&first), "switching back is a switch too");
    }
}
