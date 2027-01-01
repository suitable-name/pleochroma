//! Resolves and displays the retarget dialog's own target material. The logic lives in
//! `pleochroma_editor::retarget::view`, shared with the web app, and is re-exported here.

#[cfg(test)]
pub(super) use pleochroma_editor::retarget::view::initial_target_index;
pub(super) use pleochroma_editor::retarget::view::{
    TargetForm, initial_target, resolve_target, resolve_target_selection, target_display_name,
};
