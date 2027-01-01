//! Materials, color variants, color patterns and surface finish.
//!
//! The Material Editor is in `editor`, the Color Pattern window in `pattern`, the Stone tab's
//! color variants in `variants` and the inspector's Surface Finish in `surface`.

mod editor;
mod pattern;
mod surface;
mod variants;

pub use variants::SAVED_VARIANT;

pub(super) use surface::ground_and_back;

use super::table::{Route, event, goal};
use pleochroma_editor::guide::viewing_events::{
    AXIS_CURVE_SAVED, COEFFICIENT_MATERIAL_SAVED, CUSTOM_MATERIAL_SAVED, PATTERN_EDITOR_OPENED,
    PATTERN_SAVED, PATTERN_TEMPLATE_PICKED, PATTERN_WATERMELON_SAVED,
};

/// The routes of this group.
pub const ROUTES: &[Route] = &[
    event(CUSTOM_MATERIAL_SAVED, editor::glass)
        .for_steps(&[("viewing-custom-material", "Make a material")]),
    event(CUSTOM_MATERIAL_SAVED, editor::tourmaline)
        .for_steps(&[("viewing-color-pattern", "Make a material with a color")]),
    event(COEFFICIENT_MATERIAL_SAVED, editor::coefficients_saved),
    event(AXIS_CURVE_SAVED, editor::axis_curve_saved),
    event(PATTERN_EDITOR_OPENED, pattern::opened),
    event(PATTERN_TEMPLATE_PICKED, pattern::template_picked),
    event(PATTERN_SAVED, pattern::zones_from_variants),
    event(PATTERN_WATERMELON_SAVED, pattern::watermelon_saved),
    goal("a zone colored from a variant", pattern::zones_from_variants),
    goal("a color variant chosen", variants::built_in_chosen),
    goal("a Custom Color applied", variants::custom_color_applied),
    goal("a saved variant on the design", variants::variant_saved),
    goal("Crown Main polished to Commercial", surface::crown_commercial),
    goal("Crown Main polished to Prepolish", surface::crown_prepolish),
    goal("Crown Main back to Ideal", surface::crown_ideal),
    goal(
        "Pavilion Main polished to Prepolish",
        surface::pavilion_prepolish,
    ),
    goal(
        "Pavilion Main with a Custom Angle",
        surface::pavilion_custom_angle,
    ),
];
