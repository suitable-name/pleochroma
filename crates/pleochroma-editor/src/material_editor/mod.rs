//! The Gem Material Editor's rules, shared by the desktop and browser dialogs.
//!
//! The submodules are the preset templates ([`templates`]), the optics validity and
//! Save-blocking checks ([`optics`]), the form a dialog edits ([`form`]) and its default
//! crystal axis ([`axis`]), the stored record ([`record`]), resolving a save into that record
//! and the live material ([`save`]), the toasts and confirmation texts ([`text`]), the opening
//! prefill and unsaved-changes baseline ([`prefill`](mod@prefill)), the Refractive Index Curve
//! section's coefficient logic ([`dispersion`]), the Per-Axis Curves section's curve rules
//! ([`curves`]), a custom material's own Play-of-Color section ([`structure`]) and the host
//! material the color picker solves against ([`host`]), what a save keeps of the replaced
//! material or carries over from a zoned source ([`source`]) and what a new body color does to stored zones ([`zone_colors`]).
//!
//! Neither dialog keeps a rule of its own: each maps its controls to a [`MaterialForm`], calls
//! these functions, and stores the resulting [`LibraryMaterialRecord`].

pub mod axis;
pub mod carried;
pub mod curves;
pub mod dispersion;
pub mod form;
pub mod host;
pub mod kept;
pub mod optics;
pub mod prefill;
pub mod record;
pub mod save;
pub mod source;
pub mod structure;
pub mod templates;
pub mod text;
pub mod zone_colors;

#[cfg(test)]
mod tests;

pub use axis::DefaultAxisForm;
pub use carried::{CarriedMaterial, carried_copy_name, carried_material, carried_record};
pub use curves::CurvesForm;
pub use form::{
    CUSTOM_KEEP_COLOR_INDEX, Keep, MaterialForm, absorption_rgb_for_color_index,
    color_index_for_absorption_rgb, crystal_system_from_index, crystal_system_to_index, is_biaxial,
    optical_character_from_index, optical_character_to_index,
};
pub use host::host_material;
pub use kept::{KeptColorFields, pick_swatch};
pub use optics::{
    SaveBlocker, SaveBlockers, advanced_in_use, index_problem, optics_message, optics_problem,
    save_blocked_reason,
};
pub use prefill::{EditorBaseline, MaterialPrefill, prefill};
pub use record::{LibraryMaterialRecord, recipe_fluorescence};
pub use save::{
    ResolvedSave, color_refusal, removed_gravity_note, resolve_material_save,
    specific_gravity_problem, specific_gravity_value, without_unusable_gravity,
};
pub use source::{
    PHYSICS_WITH_PATTERN_SENTENCE, ZonedBuiltIn, check_zoning_fits, kept_side, zoned_built_in,
};
pub use structure::StructureForm;
pub use templates::{MaterialTemplate, TEMPLATES, apply_template, template_labels};
pub use text::{
    DELETE_TITLE, DISCARD_TEXT, DISCARD_TITLE, KeptFrom, OVERWRITE_TITLE, PICK_APPLY_HINT,
    TEMPLATES_NOTE, birefringence_hint, birefringence_label, delete_text, deleted_toast,
    overwrite_text, save_failed_text, saved_toast,
};
