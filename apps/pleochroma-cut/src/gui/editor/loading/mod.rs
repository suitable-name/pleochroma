//! Resolving a [`Design`](pleochroma_cut_core::Design) from a catalogue entry's full
//! record (`super::callbacks::setup_load_selected_callback`), plus the form parsers.
//!
//! # Module split
//!
//! [`design`] resolves a design from a catalogue record (vault types, desktop only);
//! [`catalogue_planes`] resolves a record's facet planes for the detail view and
//! the preview/tilt batches from the same design file; [`recovery`] reads the marker lines of a
//! design that is not the designer's own file.
//!
//! This module re-exports the shared New Design and preform parsers (`parse_new_design_form`
//! and `parse_preform_form`), the bare-`.asc` loader (`design_from_asc_text`), and
//! `material_selection_for_accepted_suggestion` from `pleochroma_editor::loading`.
//! The tier form, tier target, angle, index shorthand and RI-preservation helpers are
//! re-exported here only for tests.

mod catalogue_planes;
mod design;
mod recovery;

pub use catalogue_planes::{
    CataloguePlanes, CataloguePlanesSource, GeometryFidelity, resolve_catalogue_planes,
    resolve_catalogue_planes_with_frosting,
};

pub(in crate::gui::editor) use design::{
    AttachedDesign, design_from_full_record, external_proportions_from_full_record,
    load_catalogue_design, load_notes_suffix,
};
use recovery::mark_recovered;
pub(in crate::gui::editor) use recovery::{RecoveryNotice, is_reconstructed, recovery_notice};

pub(in crate::gui::editor) use pleochroma_editor::loading::{
    LoadedDesign, design_from_asc_text, material_selection_for_accepted_suggestion,
    NewDesignField, new_design_field_problem, parse_new_design_form, parse_preform_form,
};
// The identity pins exercise the parsers directly. Save uses the shared editor form.
#[cfg(test)]
pub(in crate::gui::editor) use pleochroma_editor::loading::{
    TierFormFields, parse_tier_form, parse_tier_target, ri_override_to_preserve,
};
// Only the identity pins and the history tests call these two directly: the inline
// angle commit and the step generator reach them through `EditorSession`
// (`set_tier_angle_from_text`, `generate_step_series`).
#[cfg(test)]
pub(in crate::gui::editor) use pleochroma_editor::loading::{parse_angle_only, parse_index_list};
