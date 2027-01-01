//! [`EditorState`] is the editor's live state, plus the view-model helpers for `Design`.
//!
//! The state is the shared [`pleochroma_editor::EditorSession`] plus the desktop's own
//! bookkeeping. The helpers read a `Design` into the strings and flags `EditorView`
//! (`types.slint`'s `EditorTierItem`) and the validation banner need. The session is the only
//! thing that edits the design. Opening one writes the RI range its file states into it once
//! ([`EditorState::replace_wholesale`]), before any edit.
//!
//! The pure view-model logic (row builders, formatting, yield/proportion texts, the
//! banner, material/gear helpers) lives in `pleochroma_editor` and is shared with the
//! web app; this module re-exports it under the desktop's paths and keeps only the
//! desktop's adapters to its Slint row types. Split into sibling files: [`core`]
//! ([`EditorState`] itself plus construction/replacement), [`design_identity`] (the id
//! that names a design in the library), [`file_extras`] (what a design file carries
//! besides the design), [`history`] (the session-routed edit entry points with the
//! desktop's clock), [`material`] (the combo cache accessor and the gear-remap row
//! adapter), [`row_format`] (the Slint push helpers and row/chip adapters), [`rows`]
//! (the tier-row adapters) and [`yield_report`] (the cut-order row adapter).

mod core;
mod design_identity;
mod file_extras;
mod history;
mod material;
mod row_format;
mod rows;
mod yield_report;

// `AfterSave` is consumed by `gui::window_close` (a sibling of `editor`, not a
// descendant), so it is re-exported one level wider than the rest of `core`.
pub(super) use core::{
    LoadRequest, PendingGearRemap, anchor_explainer_suppress_permanently,
    should_open_anchor_explainer,
};
pub(in crate::gui) use core::{AfterSave, EditorState, PendingUnsavedAction};
#[cfg(feature = "ui-harness")]
pub(super) use core::forget_anchor_card;
pub(in crate::gui) use design_identity::fresh_design_uuid;
pub(super) use file_extras::DesignFileExtras;
pub(super) use history::{coalesce_timestamp, flat_tier_identity};
pub(super) use material::gear_remap_preview;
pub(super) use pleochroma_editor::embedded_material::EmbeddedMaterial;
#[cfg(test)]
pub(super) use pleochroma_editor::material::{
    design_material_index_from_name, material_name_from_index, parse_design_material_form,
};
// Production nudges go through `EditorState::nudge_angles`; only tests name the key.
#[cfg(test)]
pub(super) use pleochroma_editor::session::angle_nudge_coalesce_key;
#[cfg(test)]
pub(super) use pleochroma_editor::view_model::row_format::{
    first_unresolved_meet_name, representative_crown_and_pavilion_angles_deg,
};
pub(super) use pleochroma_editor::{
    material::{
        body_color_custom_index, body_color_index_for, builtin_preset_names,
        design_material_options, gear_choice_to_teeth,
        parse_yield_form, ri_source_text, with_body_color_choice,
    },
    scratch::{ScratchGroup, ScratchGroups},

    view_model::{
        row_format::tiers_incomplete_under_proposed_symmetry,
        solid_status::{
            design_to_gpu_planes, status_text_and_is_problem,
            status_text_and_is_problem_from_solved, tier_matches_filter,
        },
    },
};
pub(super) use row_format::{
    apply_multi_selection, concave_tier_index, index_chip_items, push_multi_selected_count,
    push_rows, push_tiers,
};
// The identity pins (a test module) are the only user since the strip counts the worker's findings.
#[cfg(test)]
pub(super) use rows::manufacturability_warnings_tagged;
#[cfg(test)]
pub(super) use rows::{checks_run_here, tier_items_from_solved};
pub(super) use rows::{
    tier_items, tier_items_from_result, tier_items_from_solved_with_warnings,
    tier_items_stale_with_last_solved,
};
// Only the identity pins (a test module) read these.
#[cfg(test)]
pub(super) use yield_report::{
    girdle_and_ratio_texts, preform_mm_texts, proportion_verdicts, proportions_texts,
};
pub(super) use yield_report::{
    cutting_instructions_rows, design_label_text, preform_girdle_label, preform_size_label,
    preform_y_offset_mm_text, yield_report_texts, yield_report_texts_from_solved,
};

#[cfg(test)]
pub(in crate::gui::editor) mod tests;
