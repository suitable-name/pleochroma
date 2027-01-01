//! Which guide steps have a scripted route. Only the director asks, so this lives outside
//! `pure_tables.rs` (which the app library unit-tests).

use crate::scripts::pure_tables::{MODULE_SCRIPTED, SCRIPTED};

/// Whether a step has a scripted route that must run before the director can advance it.
#[must_use]
pub fn has_script(guide_id: &str, step: usize) -> bool {
    SCRIPTED
        .iter()
        .any(|(id, index, _)| *id == guide_id && *index == step)
        || MODULE_SCRIPTED
            .iter()
            .any(|(id, titles)| *id == guide_id && step < titles.len())
}
