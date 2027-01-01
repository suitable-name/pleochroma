//! The snackbar: show a message, dismiss it after four seconds.

use std::{
    cell::RefCell,
    time::{Duration, Instant},
};

use pleochroma_mobile_core::{app_state::AppState, design_state::TierRemovalUndo};

use slint::{ComponentHandle, Timer, TimerMode};

use crate::{AppWindow, Shell};

/// How long a toast stays up when nobody dismisses it.
pub const TOAST_DURATION: Duration = Duration::from_secs(4);

struct PendingUndo {
    action: TierRemovalUndo,
    expires_at: Instant,
}

impl PendingUndo {
    fn new(action: TierRemovalUndo, shown_at: Instant) -> Self {
        Self {
            action,
            expires_at: shown_at + TOAST_DURATION,
        }
    }

    fn is_current_at(&self, state: &AppState, now: Instant) -> bool {
        now < self.expires_at && self.action.is_current(state)
    }

    fn take_at(self, now: Instant) -> Option<TierRemovalUndo> {
        (now < self.expires_at).then_some(self.action)
    }
}

thread_local! {
    /// The single dismissal timer; showing a new toast restarts it.
    static DISMISS: Timer = Timer::default();
    /// Only the currently visible removal can offer Undo.
    static REMOVAL_UNDO: RefCell<Option<PendingUndo>> = const { RefCell::new(None) };
}

/// Shows a message without an action and restarts the dismissal timer.
pub fn show(window: &AppWindow, text: &str) {
    show_message(window, text, None);
}

/// Shows the removal notice with its adjacent Undo action.
pub fn show_removal(window: &AppWindow, text: &str, action: TierRemovalUndo) {
    show_message(window, text, Some(action));
}

fn show_message(window: &AppWindow, text: &str, removal: Option<TierRemovalUndo>) {
    let shell = window.global::<Shell>();
    shell.set_toast_can_undo(removal.is_some());
    REMOVAL_UNDO.set(removal.map(|action| PendingUndo::new(action, Instant::now())));
    shell.set_toast_text(text.into());
    shell.set_toast_visible(true);

    let weak = window.as_weak();
    DISMISS.with(|timer| {
        timer.start(TimerMode::SingleShot, TOAST_DURATION, move || {
            if let Some(window) = weak.upgrade() {
                dismiss(&window);
            }
        });
    });
}

/// Stops the timer and clears both the message and its action.
pub fn dismiss(window: &AppWindow) {
    DISMISS.with(Timer::stop);
    drop(REMOVAL_UNDO.take());
    let shell = window.global::<Shell>();
    shell.set_toast_can_undo(false);
    shell.set_toast_visible(false);
}

/// Consumes the visible action before its callback runs.
pub fn take_removal_undo(window: &AppWindow) -> Option<TierRemovalUndo> {
    let shell = window.global::<Shell>();
    if !shell.get_toast_visible() || !shell.get_toast_can_undo() {
        return None;
    }
    let action = REMOVAL_UNDO.take();
    dismiss(window);
    action.and_then(|pending| pending.take_at(Instant::now()))
}

/// The next edit or document replacement removes the old action from the window.
pub fn dismiss_stale_undo(window: &AppWindow, state: &AppState) {
    let now = Instant::now();
    let should_dismiss = REMOVAL_UNDO.with_borrow(|held| {
        held.as_ref()
            .is_some_and(|pending| !pending.is_current_at(state, now))
    });
    if should_dismiss {
        dismiss(window);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use pleochroma_cut_core::templates::TEMPLATES;
    use pleochroma_editor::EditorSession;
    use pleochroma_mobile_core::{
        design_state::{remove, set_name},
        platform_mock::MockPlatform,
    };

    use super::*;

    fn template_state() -> AppState {
        let template = &TEMPLATES[0];
        let mut state = AppState::new(Arc::new(MockPlatform::default()));
        state.session = EditorSession::from_template(
            template.fresh_spec(template.default_material_selection()),
            1,
        );
        state
    }

    fn remove_tier(state: &mut AppState, shown_at: Instant) -> PendingUndo {
        let edited = remove(state, 2, false).expect("remove the Lower Girdle");
        PendingUndo::new(
            edited.removal_undo.expect("a removal offers Undo"),
            shown_at,
        )
    }

    #[test]
    fn the_removal_action_undoes_the_tier_before_timeout() {
        let mut state = template_state();
        let before = state.session.design.clone();
        let shown_at = Instant::now();
        let pending = remove_tier(&mut state, shown_at);
        let last_moment = (shown_at + TOAST_DURATION)
            .checked_sub(Duration::from_millis(1))
            .expect("one millisecond before the toast expires");
        assert!(pending.is_current_at(&state, last_moment));
        assert_eq!(state.session.design.tiers.len() + 1, before.tiers.len());

        let action = pending.take_at(last_moment).expect("Undo is still offered");
        let undone = action
            .apply_to(&mut state)
            .expect("Undo still belongs to this edit")
            .expect("Undo succeeds");
        assert!(undone.changed);
        assert_eq!(state.session.design, before);
    }

    #[test]
    fn the_removal_action_expires_at_the_timeout() {
        let mut state = template_state();
        let shown_at = Instant::now();
        let pending = remove_tier(&mut state, shown_at);
        let removed = state.session.design.clone();
        let deadline = shown_at + TOAST_DURATION;

        assert!(!pending.is_current_at(&state, deadline));
        assert!(pending.take_at(deadline).is_none());
        assert_eq!(state.session.design, removed);
    }

    #[test]
    fn the_removal_action_cannot_undo_a_later_edit_before_timeout() {
        let mut state = template_state();
        let shown_at = Instant::now();
        let pending = remove_tier(&mut state, shown_at);
        set_name(&mut state, 0, "Renamed after removal").expect("rename a remaining tier");
        let renamed = state.session.design.clone();

        assert!(!pending.is_current_at(&state, shown_at));
        let action = pending
            .take_at(shown_at)
            .expect("the deadline has not passed");
        assert!(action.apply_to(&mut state).is_none());
        assert_eq!(state.session.design, renamed);
    }
}
