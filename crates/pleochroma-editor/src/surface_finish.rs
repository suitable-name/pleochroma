//! Surface finish as both front ends show and edit it: the Tier tab section, the Show
//! Surface Finish marks and the Faceting Machine figure. Pure: no clock, no threads, no
//! toolkit.
//!
//! - [`section`]: the Tier tab's Surface Finish section and the surface-finish edit each
//!   control commits.
//! - [`marks`]: the Show Surface Finish overlay's marks, their tints and their placement in a
//!   frame.
//! - [`machine`]: the Faceting Machine preference's values and its drawing.

pub mod machine;
pub mod marks;
pub mod section;

#[cfg(test)]
mod tests;

pub use machine::{
    CUSTOM_PRESET, MachineFigure, machine_angles_text, machine_figure, machine_from_values,
    sweep_preset_index, sweep_range_of_preset, within_lap,
};
pub use marks::{
    PlacedMark, SurfaceMark, TICK_HALF_LENGTH, facet_finishes, facets_in_frame, place_marks,
    surface_facets, surface_marks, surface_tint,
};
pub use section::{
    FACET_POSITION_GONE, FOLLOW_TIER, FacetFinishRefusal, InvalidFacetFinish, SurfaceControls,
    SurfaceSection, TierFinish, facet_option_names, facet_option_of, finish_from_controls,
    finish_with_grade, grade_at, grade_index, grade_labels, ground_note, polish_edit,
    position_label, stored_facet_position, surface_edit, surface_section, tier_finish,
    tier_with_facet_option, tier_with_finish, tier_with_shown_facet_option,
};
