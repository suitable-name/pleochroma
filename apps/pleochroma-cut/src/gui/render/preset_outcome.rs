//! What applying a saved lighting says once its HDR map answered.

use crate::gui::messages::MessageKind;
use pleochroma::renderer::env_map::EnvironmentMap;
use std::sync::Arc;

/// The toast after applying a saved lighting: one message, true to what happened. A map that
/// could not be reloaded is a partial success (the look is applied, the current environment is
/// kept) and says so instead of a failure followed by a contradicting success.
pub(super) fn apply_outcome(
    name: &str,
    env_map_result: Option<&Result<Arc<EnvironmentMap>, String>>,
) -> (String, MessageKind) {
    match env_map_result {
        Some(Err(err)) => (
            format!(
                "Applied lighting '{name}', but its HDR map could not be reloaded: \
                 {err}. The current environment is kept."
            ),
            MessageKind::Warning,
        ),
        _ => (format!("Applied lighting '{name}'"), MessageKind::Info),
    }
}
