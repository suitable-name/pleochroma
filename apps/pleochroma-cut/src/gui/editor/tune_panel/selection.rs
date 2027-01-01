//! Tune uses the editor's design-tier selection, shared with Solid and Diagram picking.

use super::{handles, is_tunable, tick_now, tune_showing, with_hub};
use crate::{
    EditorModel, GuideModel,
    gui::editor::{callbacks::clear_selected_facet, state::EditorState},
};
use pleochroma_editor::tune_view::tunable_at;
use slint::ComponentHandle;

/// The design position of the flat tier `identity` names in the design now, when it can be
/// tuned; `None` for a tier that is gone, one of another design and an empty identity.
pub(super) fn selectable(state: &EditorState, identity: &str) -> Option<usize> {
    if identity.is_empty() {
        return None;
    }
    (0..state.design.tiers.len())
        .find(|&row| state.tier_form_identity(row) == identity)
        .filter(|&row| tunable_at(&state.design, row))
}

/// What a pick does: nothing (the row is out of date or cannot be tuned), a click on the tier
/// picked already, or a move.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Pick {
    Refused,
    Same,
    Moved(i32),
}

/// `selected`: the editor's selection; `wanted`: the row found for the identity.
const fn pick(selected: i32, wanted: Option<i32>) -> Pick {
    match wanted {
        None => Pick::Refused,
        Some(at) if at == selected => Pick::Same,
        Some(at) => Pick::Moved(at),
    }
}

/// A row click or Next Tier selects the same design tier in all views. `true` only when another
/// tier was picked.
pub(super) fn select_tier(identity: &str) -> bool {
    let Some((ui, deps)) = handles() else {
        return false;
    };
    if !tune_showing(&ui) || !ui.global::<GuideModel>().invoke_allows_advanced() {
        return false;
    }
    let position = {
        let Ok(state) = deps.state.try_borrow() else {
            return false;
        };
        selectable(&state, identity)
    };
    let wanted = position.and_then(|tier| i32::try_from(tier).ok());
    let editor = ui.global::<EditorModel>();
    let selected = editor.get_selected_tier_index();
    match pick(selected, wanted) {
        // The tier may be gone before the timer rebuilt the rows: then the list is rebuilt now.
        Pick::Refused => {
            tick_now();
            false
        }
        Pick::Same => {
            clear_selected_facet(&ui, &deps.preview_state);
            // Like a same-row click in the tier table: finish coalescing and clear multi-select.
            editor.invoke_selected_tier_changed(selected);
            tick_now();
            false
        }
        Pick::Moved(index) => {
            clear_selected_facet(&ui, &deps.preview_state);
            editor.invoke_pick_tier(index);
            tick_now();
            true
        }
    }
}

/// An arrow key on the row of `identity`: picks the next tier that can be tuned in that
/// direction. `true` only when another tier was picked.
pub(super) fn step_tier(identity: &str, delta: i32) -> bool {
    with_hub(|hub| hub.neighbour(identity, delta))
        .flatten()
        .is_some_and(|target| select_tier(&target))
}

/// Keep the first-open default, but make it the shared selection too.
pub(super) fn select_initial() {
    let Some((ui, _)) = handles() else {
        return;
    };
    if ui.global::<EditorModel>().get_selected_tier_index() >= 0 {
        return;
    }
    let first = with_hub(|hub| {
        let first = hub
            .order
            .iter()
            .copied()
            .find(|&tier| is_tunable(&hub.infos, tier))?;
        hub.identity_at(first)
    })
    .flatten();
    if let Some(identity) = first {
        let _ = select_tier(&identity);
    }
}

#[cfg(test)]
mod tests;
