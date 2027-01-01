//! Holds the live editor state for a scenario, as a callback that is still running does.

/// Runs `body` while the live editor state is in use.
pub fn with_editor_held<R>(body: impl FnOnce() -> R) -> R {
    crate::gui::with_editor_held(body)
}
