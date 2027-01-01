//! Parses the preform-edit form and the New Design dialog's own fields into
//! `pleochroma-cut-core` spec types, and words the note the Preform tab shows for a
//! planned piece of rough.

use super::number_expr::{echo, eval_number};
use crate::material::{material_name_from_index, parse_gear_teeth};
use pleochroma_cut_core::{Design, FreshDesignSpec, MaterialSelection, PreformShape, PreformSpec};

/// The note the Preform tab shows under the shape choice when the design's rough is a
/// planned piece from the Rough Planner (a plane set), and `""` for a block or cylinder.
///
/// It names where the piece came from (the set's source, when it has one) and how many
/// planes it has, and says that the three size fields show its bounding box and that
/// Apply Preform replaces it with the shape chosen above.
#[must_use]
pub fn preform_source_note(preform: &PreformSpec) -> String {
    let PreformShape::Planes(set) = &preform.shape else {
        return String::new();
    };
    let count = set.planes.len();
    let origin = if set.source.is_empty() {
        format!("Planned piece ({count} planes)")
    } else {
        format!(
            "Planned piece from the Rough Planner: {} ({count} planes)",
            set.source
        )
    };
    format!(
        "{origin}. The fields show its bounding box; Apply Preform replaces it with the shape above."
    )
}

/// A typed field of New Design's Empty form.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NewDesignField {
    /// Half the width of the rough, in mast units.
    HalfWidth,
    /// The rough's length divided by its width.
    LengthOverWidth,
    /// The rough's height, in mast units.
    Depth,
    /// The tooth count of a typed index gear.
    GearTeeth,
    /// How many times the pattern repeats around the stone.
    SymmetryOrder,
}

impl NewDesignField {
    /// The field at `index` in the order above; `None` for any other number.
    #[must_use]
    pub const fn from_index(index: i32) -> Option<Self> {
        match index {
            0 => Some(Self::HalfWidth),
            1 => Some(Self::LengthOverWidth),
            2 => Some(Self::Depth),
            3 => Some(Self::GearTeeth),
            4 => Some(Self::SymmetryOrder),
            _ => None,
        }
    }
}

/// Why `text` cannot be used in `field`; `None` when Create takes it.
#[must_use]
pub fn new_design_field_problem(field: NewDesignField, text: &str) -> Option<String> {
    match field {
        NewDesignField::HalfWidth => preform_size("Half-width", text).err(),
        NewDesignField::LengthOverWidth => preform_size("Length/width", text).err(),
        NewDesignField::Depth => preform_size("Depth", text).err(),
        NewDesignField::GearTeeth => parse_gear_teeth(text).err(),
        NewDesignField::SymmetryOrder => symmetry_order(text).err(),
    }
}

/// A size of the rough, typed as a number or a calculation and above 0; `label` names the field
/// in the message.
fn preform_size(label: &str, text: &str) -> Result<f64, String> {
    let above_zero = || format!("{label}: enter a number above 0.");
    if text.trim().is_empty() {
        return Err(above_zero());
    }
    let value = eval_number(text, None).map_err(|error| error.message(label, text))?;
    if value.is_finite() && value > 0.0 {
        Ok(value)
    } else {
        Err(above_zero())
    }
}

/// A symmetry order, a literal positive whole number.
fn symmetry_order(text: &str) -> Result<u32, String> {
    let order: u32 = text
        .trim()
        .parse()
        .map_err(|_| format!("Symmetry order '{}' is not a whole number.", echo(text)))?;
    if order < 1 {
        return Err("Symmetry order must be a positive whole number.".to_string());
    }
    Ok(order)
}

/// Parses the preform form's shape choice and three dimension fields into a
/// [`PreformSpec`].
///
/// `cylinder_sides` is the caller's fixed choice, not read from the design, so a reapply
/// after a gear change keeps it. This differs from
/// [`pleochroma_cut_core::PreformSpec::cylinder_for_schedule`], which sets the side count to
/// the index gear for a preform rebuilt from an authored schedule.
///
/// # Errors
///
/// An unknown shape (0 means block, 1 means cylinder), an invalid number
/// or a dimension that is not positive and finite.
pub fn parse_preform_form(
    shape_index: i32,
    half_width: &str,
    length_over_width: &str,
    depth: &str,
    cylinder_sides: usize,
) -> Result<PreformSpec, String> {
    let half_width = preform_size("Half-width", half_width)?;
    let length_over_width = preform_size("Length/width", length_over_width)?;
    let depth = preform_size("Depth", depth)?;

    match shape_index {
        0 => Ok(PreformSpec::block(half_width, length_over_width, depth)),
        1 => Ok(PreformSpec::cylinder(
            cylinder_sides,
            half_width,
            length_over_width,
            depth,
        )),
        other => Err(format!("Unknown preform shape {other}.")),
    }
}

/// Builds a [`FreshDesignSpec`] from the New Design dialog's fields.
///
/// The complete spec must pass [`Design::try_fresh_from_spec`]. Resolve the gear
/// before calling [`parse_preform_form`] so a cylinder can use its tooth count.
///
/// `symmetry_order_text` takes a literal positive whole number. `material_index` reuses
/// [`material_name_from_index`] (the fixed built-in list); the material is only a starting
/// point that the design settings can change afterwards.
///
/// # Errors
///
/// A message when `symmetry_order_text` is not a positive whole number, or when the gear, the
/// symmetry order or a size of the rough is one a design cannot be built on
/// ([`pleochroma_cut_core::FreshDesignError`]).
pub fn parse_new_design_form(
    gear_teeth: i32,
    preform: PreformSpec,
    symmetry_order_text: &str,
    mirror: bool,
    material_index: i32,
) -> Result<FreshDesignSpec, String> {
    let symmetry_order = symmetry_order(symmetry_order_text)?;
    let spec = FreshDesignSpec {
        gear_teeth,
        symmetry_order,
        mirror,
        material: MaterialSelection {
            name: material_name_from_index(material_index),
            ..MaterialSelection::none()
        },
        preform,
    };
    Design::try_fresh_from_spec(spec.clone())
        .map_err(|error| error.to_string())
        .map(|_| spec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_block_or_cylinder_has_no_source_note() {
        assert_eq!(preform_source_note(&PreformSpec::block(1.0, 1.0, 1.0)), "");
        assert_eq!(
            preform_source_note(&PreformSpec::cylinder(96, 1.0, 1.0, 1.0)),
            ""
        );
    }

    #[test]
    fn a_planned_piece_names_its_source_and_plane_count() {
        let planes = PreformSpec::block(1.0, 1.0, 1.0).planes();
        let named = PreformSpec::from_planes(planes.clone(), "plan 'Aqua', stone 1".to_string())
            .expect("a block's planes close");
        assert_eq!(
            preform_source_note(&named),
            "Planned piece from the Rough Planner: plan 'Aqua', stone 1 (6 planes). The fields \
             show its bounding box; Apply Preform replaces it with the shape above."
        );
        let unnamed = PreformSpec::from_planes(planes, String::new()).expect("closes");
        assert_eq!(
            preform_source_note(&unnamed),
            "Planned piece (6 planes). The fields show its bounding box; Apply Preform replaces \
             it with the shape above."
        );
    }

    #[test]
    fn parse_preform_form_builds_a_block_at_index_zero() {
        let preform = parse_preform_form(0, "1.2", "1.5", "0.8", 96).unwrap();
        assert_eq!(preform.shape, PreformShape::Block);
        assert_eq!(preform.half_width, 1.2);
        assert_eq!(preform.length_over_width, 1.5);
        assert_eq!(preform.depth, 0.8);
    }

    #[test]
    fn parse_preform_form_takes_arithmetic_in_every_dimension() {
        let preform = parse_preform_form(0, "2.4 / 2", "1 + 0.5", "(0.4 + 0.4)", 96).unwrap();
        assert_eq!(preform.half_width, 1.2);
        assert_eq!(preform.length_over_width, 1.5);
        assert_eq!(preform.depth, 0.8);
        let message = parse_preform_form(0, "1", "1 / 0", "1", 96).unwrap_err();
        assert_eq!(
            message,
            "Length/width '1 / 0' cannot be calculated: it divides by zero."
        );
        let message = parse_preform_form(0, "wide", "1", "1", 96).unwrap_err();
        assert_eq!(message, "Half-width 'wide' is not a number.");
    }

    #[test]
    fn parse_preform_form_builds_a_cylinder_with_the_given_side_count() {
        let preform = parse_preform_form(1, "1.0", "1.0", "0.8", 64).unwrap();
        assert_eq!(preform.shape, PreformShape::Cylinder { sides: 64 });
    }

    #[test]
    fn parse_preform_form_rejects_zero_or_negative_dimensions() {
        assert!(parse_preform_form(0, "0.0", "1.0", "0.8", 96).is_err());
        assert!(parse_preform_form(0, "1.0", "-1.0", "0.8", 96).is_err());
        assert!(parse_preform_form(0, "1.0", "1.0", "0.0", 96).is_err());
    }

    #[test]
    fn parse_preform_form_rejects_unparseable_text() {
        assert!(parse_preform_form(0, "wide", "1.0", "0.8", 96).is_err());
    }

    #[test]
    fn an_unknown_preform_shape_is_refused() {
        for shape in [7, 2, -1, i32::MIN] {
            assert_eq!(
                parse_preform_form(shape, "1", "1", "1", 96).unwrap_err(),
                format!("Unknown preform shape {shape}.")
            );
        }
    }

    #[test]
    fn the_symmetry_order_takes_a_literal_whole_number() {
        let preform = PreformSpec::cylinder(96, 1.0, 1.0, 1.0);
        let spec = parse_new_design_form(96, preform.clone(), " 8 ", true, 0).unwrap();
        assert_eq!(spec.symmetry_order, 8);
        let error = parse_new_design_form(96, preform, " 96/12 ", true, 0).unwrap_err();
        assert_eq!(error, "Symmetry order '96/12' is not a whole number.");
    }

    #[test]
    fn parse_new_design_form_round_trips_gear_symmetry_mirror_and_material() {
        let preform = PreformSpec::cylinder(80, 1.5, 1.0, 1.5);
        let quartz = crate::material::builtin_preset_names()
            .iter()
            .position(|name| name == "Quartz")
            .and_then(|index| i32::try_from(index).ok())
            .expect("Quartz is a built-in preset");
        let spec = parse_new_design_form(80, preform, "6", false, quartz).unwrap();
        assert_eq!(spec.gear_teeth, 80);
        assert_eq!(spec.symmetry_order, 6);
        assert!(!spec.mirror);
        assert_eq!(
            spec.material,
            MaterialSelection {
                name: Some("Quartz".into()),
                ..MaterialSelection::none()
            }
        );
        assert_eq!(spec.preform.half_width, 1.5);
    }

    #[test]
    fn parse_new_design_form_none_material_index_means_no_material_selected() {
        let preform = PreformSpec::cylinder(50, 1.0, 1.0, 1.0);
        let spec = parse_new_design_form(50, preform, "8", true, 0).unwrap();
        assert_eq!(spec.gear_teeth, 50);
        assert_eq!(spec.material, MaterialSelection::none());
    }

    #[test]
    fn parse_new_design_form_rejects_a_non_positive_symmetry_order() {
        let preform = PreformSpec::cylinder(96, 1.0, 1.0, 1.0);
        assert!(parse_new_design_form(96, preform.clone(), "0", true, 0).is_err());
        assert!(parse_new_design_form(96, preform, "wide", true, 0).is_err());
    }

    /// Whether the reader behind Create takes `text` in the size field at `place`, the other
    /// two sizes being good.
    fn size_taken(place: usize, text: &str) -> bool {
        let mut sizes = ["1", "1", "1"];
        sizes[place] = text;
        parse_preform_form(0, sizes[0], sizes[1], sizes[2], 96).is_ok()
    }

    #[test]
    fn each_field_of_new_design_agrees_with_the_whole_form() {
        let sizes = [
            ("1.5", true),
            ("3/2", true),
            ("1.5+0.1", true),
            (" 2 ", true),
            ("1,5", true),
            ("0.0001", true),
            ("", false),
            ("  ", false),
            ("0", false),
            ("-1", false),
            ("inf", false),
            ("NaN", false),
            ("abc", false),
            ("1/0", false),
        ];
        for (place, field) in [
            NewDesignField::HalfWidth,
            NewDesignField::LengthOverWidth,
            NewDesignField::Depth,
        ]
        .into_iter()
        .enumerate()
        {
            for (text, ok) in sizes {
                let answer = new_design_field_problem(field, text).is_none();
                assert_eq!(answer, ok, "{field:?} {text:?}");
                assert_eq!(size_taken(place, text), ok, "{field:?} {text:?}");
            }
        }
        for (text, ok) in [
            ("1", true),
            ("8", true),
            (" 8 ", true),
            ("0", false),
            ("8.0", false),
            ("4.5", false),
            ("-2", false),
            ("x", false),
            ("", false),
        ] {
            let preform = PreformSpec::cylinder(96, 1.0, 1.0, 1.0);
            let whole = parse_new_design_form(96, preform, text, true, 0).is_ok();
            let answer = new_design_field_problem(NewDesignField::SymmetryOrder, text).is_none();
            assert_eq!(answer, ok, "{text:?}");
            assert_eq!(whole, ok, "{text:?}");
        }
        for (text, ok) in [
            ("1", true),
            (" 96 ", true),
            ("720", true),
            ("0", false),
            ("-5", false),
            ("721", false),
            ("5000", false),
            ("96.5", false),
            ("", false),
        ] {
            let custom = i32::try_from(crate::material::GEAR_PRESETS.len()).unwrap();
            let whole = crate::material::gear_choice_to_teeth(custom, text).is_ok();
            let answer = new_design_field_problem(NewDesignField::GearTeeth, text).is_none();
            assert_eq!(answer, ok, "{text:?}");
            assert_eq!(whole, ok, "{text:?}");
        }
    }

    #[test]
    fn the_sentence_of_a_field_is_the_readers() {
        use NewDesignField::{Depth, GearTeeth, HalfWidth, LengthOverWidth, SymmetryOrder};

        let half = "Half-width: enter a number above 0.";
        for (field, text, sentence) in [
            (HalfWidth, "", half),
            (HalfWidth, "0", half),
            (HalfWidth, "inf", half),
            (LengthOverWidth, "-1", "Length/width: enter a number above 0."),
            (Depth, "abc", "Depth 'abc' is not a number."),
            (
                LengthOverWidth,
                "1 / 0",
                "Length/width '1 / 0' cannot be calculated: it divides by zero.",
            ),
            (
                SymmetryOrder,
                "8.0",
                "Symmetry order '8.0' is not a whole number.",
            ),
            (
                SymmetryOrder,
                "0",
                "Symmetry order must be a positive whole number.",
            ),
            (
                GearTeeth,
                "5000",
                "Gear tooth count must be between 1 and 720.",
            ),
            (
                GearTeeth,
                "0",
                "Gear tooth count must be a positive whole number.",
            ),
            (
                GearTeeth,
                "x",
                "Gear tooth count 'x' is not a whole number.",
            ),
        ] {
            assert_eq!(
                new_design_field_problem(field, text).as_deref(),
                Some(sentence),
                "{field:?} {text:?}"
            );
        }
        // The first wrong field of the whole form speaks.
        assert_eq!(parse_preform_form(0, "0", "x", "1", 96).unwrap_err(), half);
        assert!(parse_preform_form(0, "1", "1", "1", 96).is_ok());
    }

    #[test]
    fn a_field_number_of_the_dialog_names_its_field() {
        let fields = [
            NewDesignField::HalfWidth,
            NewDesignField::LengthOverWidth,
            NewDesignField::Depth,
            NewDesignField::GearTeeth,
            NewDesignField::SymmetryOrder,
        ];
        for (index, field) in (0..).zip(fields) {
            assert_eq!(NewDesignField::from_index(index), Some(field));
        }
        assert_eq!(NewDesignField::from_index(-1), None);
        assert_eq!(NewDesignField::from_index(5), None);
    }

    #[test]
    fn parse_new_design_form_rejects_a_gear_with_no_teeth() {
        let preform = PreformSpec::cylinder(96, 1.0, 1.0, 1.0);
        let error = parse_new_design_form(0, preform, "8", true, 0).unwrap_err();
        assert_eq!(error, "The index gear needs at least one tooth.");
    }
}
