//! Parsing the editor's forms into `pleochroma-cut-core` edit payloads, and building
//! a design from a bare `.asc` text.
//!
//! [`tier_form`] parses the tier-edit form's text/enum fields (including the index
//! shorthand); [`concave_form`] parses the concave tier form; [`concave_picture`] draws its
//! tool on the stone; [`preform_and_new_design`]
//! parses the preform and New Design dialog
//! forms. [`material`] resolves library materials, controls suggestion eligibility
//! and preserves recorded indices on initial picks. [`design`] builds a
//! design from `.asc` text; [`naming`] picks the auto-name of a brand-new tier and
//! the collision-free names of duplicated, mirrored and generated tiers;
//! [`step_series`] parses the Generate steps form and reports [`StepSeriesError`];
//! [`number_expr`] evaluates arithmetic (`41 + 0.5`) in angles, scale references,
//! numeric targets, concave tool settings, step sizes and anchors, preform
//! dimensions and printed proportions. Index positions and the parts of an
//! index shorthand take literal numbers. Symmetry orders take whole numbers.
//!
//! Tier, target, relation, inline angle and concave parsers return [`FormError`].
//! Mark the control with [`FormError::field`] via [`FormField::as_str`]. Display the
//! error directly or convert it to a `String` for message-only callers. The separate
//! [`parse_index_list`] helper returns a message for the indices field alone.

pub mod concave_form;
pub mod concave_picture;
pub mod design;
pub mod material;
pub mod naming;
pub mod number_expr;
pub mod preform_and_new_design;
pub mod step_series;
pub mod tier_form;

pub use concave_form::{
    ConcaveGap, ConcaveTierFormFields, concave_form_gap, concave_tier_form_fields,
    parse_concave_tier_form,
};
pub use concave_picture::{ToolPicture, concave_tool_picture};
pub use design::{LoadedDesign, default_preform_for_schedule, design_from_asc_text};
pub use material::{
    LibraryMaterial, MaterialSuggestion, RI_PRESERVE_TOLERANCE, apply_library_material,
    material_selection_for_accepted_suggestion, material_suggestion, ri_override_for_material_pick,
    ri_override_to_preserve,
};
pub use naming::{
    name_collides, next_free_block_name, series_names, split_duplicate_suffix,
    unique_duplicate_name, unique_mirror_name,
};
pub use number_expr::{NumberExprError, eval_number};
pub use preform_and_new_design::{
    NewDesignField, new_design_field_problem, parse_new_design_form, parse_preform_form,
    preform_source_note,
};
pub use step_series::{
    StepSeriesError, StepSeriesField, parse_step_series_form, parse_tier_count,
};
pub use tier_form::{
    MAX_INDEX_LIST_LEN, TierFormFields, non_integral_index_warning, parse_angle_only,
    parse_angle_only_with_names, parse_index_list, parse_tier_form, parse_tier_form_with_relation,
    parse_tier_target, tier_form_error_field,
};

/// The control that needs attention, independent of the wording of a form error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FormField {
    /// A problem with the whole tier.
    General,
    /// Signed facet angle or angle relation.
    Angle,
    /// Tier name.
    Name,
    /// Index-wheel positions.
    Indices,
    /// Meets choice, scale reference or target.
    Constraint,
    /// Concave tool selector.
    Tool,
    /// Tool azimuth.
    Theta,
    /// X displacement.
    X,
    /// Y displacement.
    Y,
    /// Z displacement.
    Z,
    /// Ratio of tool diameter to girdle width.
    Diameter,
    /// Included angle of the tool.
    ToolAngle,
}

impl FormField {
    /// Control key, empty when the error has no single control.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::General => "",
            Self::Angle => "angle",
            Self::Name => "name",
            Self::Indices => "indices",
            Self::Constraint => "constraint",
            Self::Tool => "tool",
            Self::Theta => "theta",
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
            Self::Diameter => "diameter",
            Self::ToolAngle => "tool_angle",
        }
    }

    /// The field's name as the concave form shows it, empty when no field of it is meant.
    #[must_use]
    pub const fn concave_label(self) -> &'static str {
        match self {
            Self::General | Self::Constraint => "",
            Self::Angle => "Angle",
            Self::Name => "Name",
            Self::Indices => "Indices",
            Self::Tool => "Tool",
            Self::Theta => "Turn",
            Self::X => "Position X",
            Self::Y => "Position Y",
            Self::Z => "Position Z",
            Self::Diameter => "D/W",
            Self::ToolAngle => "Tool Angle",
        }
    }

    pub(crate) fn error(self, message: impl Into<String>) -> FormError {
        FormError {
            field: self,
            message: message.into(),
        }
    }
}

/// A tier form refusal, ready to display and highlight.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FormError {
    /// The control to mark, or [`FormField::General`].
    pub field: FormField,
    /// The complete message for the cutter.
    pub message: String,
}

impl std::fmt::Display for FormError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for FormError {}

impl From<FormError> for String {
    fn from(error: FormError) -> Self {
        error.message
    }
}
