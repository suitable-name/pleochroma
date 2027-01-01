//! The rough base as plain form values: reading the size fields into a [`RoughBase`],
//! switching the base kind and writing a base back into the fields.

use super::{cuts::fmt_num, problem::FieldProblem};
use pleochroma_cut_core::rough_plan::{Axis, RoughBase, RoughModel};

/// The base kind number of a block.
const KIND_BLOCK: i32 = 0;
/// The base kind number of a cylinder.
const KIND_CYLINDER: i32 = 1;
/// The base kind number of a water-worn pebble.
const KIND_PEBBLE: i32 = 2;
/// An imported mesh (convex outline); only [`RoughBase::Hull`] has this kind.
const KIND_HULL: i32 = 3;

/// The base fields exactly as typed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BaseFields {
    /// 0 block, 1 cylinder, 2 pebble, 3 imported mesh.
    pub kind: i32,
    /// Block and pebble X.
    pub x: String,
    /// Block and pebble Y.
    pub y: String,
    /// Block and pebble Z.
    pub z: String,
    /// Cylinder diameter.
    pub diameter: String,
    /// Cylinder length.
    pub length: String,
    /// Cylinder axis: 0 x, 1 y, 2 z.
    pub axis: i32,
}

/// One size field: an empty field is 0 (the size is not entered yet).
fn size(text: &str, label: &str, field: &'static str) -> Result<f64, FieldProblem> {
    if text.trim().is_empty() {
        Ok(0.0)
    } else {
        super::inputs::parse_mm(text, label).map_err(FieldProblem::in_field(field))
    }
}

/// The axis for the form's number (anything unknown is y).
#[must_use]
pub const fn axis_from_number(number: i32) -> Axis {
    match number {
        0 => Axis::X,
        2 => Axis::Z,
        _ => Axis::Y,
    }
}

/// The form's number of `axis`.
#[must_use]
pub const fn axis_number(axis: Axis) -> i32 {
    match axis {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    }
}

/// The base the typed fields describe. Empty fields count as 0 (see [`is_blank`]).
///
/// # Errors
///
/// Returns the problem of the field that is not a number.
pub fn parse_base(fields: &BaseFields) -> Result<RoughBase, FieldProblem> {
    if fields.kind == KIND_CYLINDER {
        return Ok(RoughBase::Cylinder {
            diameter_mm: size(&fields.diameter, "Diameter", "cylinder-diameter")?,
            length_mm: size(&fields.length, "Length", "cylinder-length")?,
            axis: axis_from_number(fields.axis),
        });
    }
    let (x_mm, y_mm, z_mm) = (
        size(&fields.x, "Rough X", "rough-x")?,
        size(&fields.y, "Rough Y", "rough-y")?,
        size(&fields.z, "Rough Z", "rough-z")?,
    );
    if fields.kind == KIND_PEBBLE {
        Ok(RoughBase::Pebble { x_mm, y_mm, z_mm })
    } else {
        Ok(RoughBase::Block { x_mm, y_mm, z_mm })
    }
}

/// The base kind number of `base`.
#[must_use]
pub const fn kind_of(base: &RoughBase) -> i32 {
    match base {
        RoughBase::Block { .. } => KIND_BLOCK,
        RoughBase::Cylinder { .. } => KIND_CYLINDER,
        RoughBase::Pebble { .. } => KIND_PEBBLE,
        RoughBase::Hull { .. } => KIND_HULL,
    }
}

/// The base of kind `kind` that keeps the size of `current` as far as the shapes agree.
///
/// Block and pebble share their box, a cylinder becomes the box of its extents and a
/// box becomes an upright cylinder of its narrower horizontal side.
#[must_use]
pub const fn switch_base_kind(current: &RoughBase, kind: i32) -> RoughBase {
    let [x_mm, y_mm, z_mm] = current.bounding_box_extents();
    if kind == KIND_CYLINDER {
        if matches!(current, RoughBase::Cylinder { .. }) {
            *current
        } else {
            RoughBase::Cylinder {
                diameter_mm: x_mm.min(z_mm),
                length_mm: y_mm,
                axis: Axis::Y,
            }
        }
    } else if kind == KIND_PEBBLE {
        RoughBase::Pebble { x_mm, y_mm, z_mm }
    } else {
        RoughBase::Block { x_mm, y_mm, z_mm }
    }
}

/// Whether the model has no usable size yet (some dimension is not entered). Such a
/// model is not evaluated and shows no error.
#[must_use]
pub fn is_blank(model: &RoughModel) -> bool {
    model
        .base
        .bounding_box_extents()
        .iter()
        .any(|extent| extent.abs() < f64::EPSILON)
}

/// A model that gives no solid, with the reason the evaluation found.
#[derive(Debug, Clone, PartialEq)]
pub struct ImpossibleModel {
    model: RoughModel,
    why: String,
}

impl ImpossibleModel {
    /// Remembers that `model` gives no solid because of `why`.
    #[must_use]
    pub const fn new(model: RoughModel, why: String) -> Self {
        Self { model, why }
    }

    /// The reason, when `now` is the very model that was judged.
    #[must_use]
    pub fn reason_for(&self, now: &RoughModel) -> Option<&str> {
        (*now == self.model).then_some(self.why.as_str())
    }

    /// The reason, whatever the model is now.
    #[must_use]
    pub fn why(&self) -> &str {
        &self.why
    }
}

/// Why the rough as it is now cannot be planned or weighed, for both apps; `None` when it can.
#[must_use]
pub fn plan_refusal(
    model: &RoughModel,
    bad_cut_field: bool,
    impossible: Option<&ImpossibleModel>,
) -> Option<String> {
    if is_blank(model) {
        return Some(super::inputs::NO_SIZE_MESSAGE.to_string());
    }
    if bad_cut_field {
        return Some(super::inputs::BAD_CUT_FIELD_MESSAGE.to_string());
    }
    impossible
        .and_then(|found| found.reason_for(model))
        .map(str::to_owned)
}

/// The empty model: a block without a size and no cuts.
#[must_use]
pub const fn blank_model() -> RoughModel {
    RoughModel::new(
        RoughBase::Block {
            x_mm: 0.0,
            y_mm: 0.0,
            z_mm: 0.0,
        },
        Vec::new(),
    )
}

/// A size field's text that reads back as exactly `value`.
///
/// Empty for 0, otherwise at most two decimals when those read back as exactly `value`,
/// else the shortest text that does. A shown size therefore always parses to the size
/// the model holds, so committing an untouched field is never an edit, and any other
/// typed value is one.
#[must_use]
pub fn size_string(value: f64) -> String {
    if value.abs() < f64::EPSILON {
        return String::new();
    }
    let short = fmt_num(value, 2);
    if short
        .parse::<f64>()
        .is_ok_and(|parsed| parsed.to_bits() == value.to_bits())
    {
        short
    } else {
        format!("{value}")
    }
}

/// The base the typed `fields` describe when it differs from `current`.
///
/// `None` when the typed sizes are exactly the sizes `current` holds (whatever the
/// spelling). The window shows a size in full precision (see [`size_string`]), so a value
/// typed over a shown one is an edit even when it only differs beyond the second decimal.
///
/// # Errors
///
/// Returns the problem of the field that is not a number.
pub fn pending_base(
    fields: &BaseFields,
    current: &RoughBase,
) -> Result<Option<RoughBase>, FieldProblem> {
    // An imported mesh's sizes are shown, not edited.
    if fields.kind == KIND_HULL && matches!(current, RoughBase::Hull { .. }) {
        return Ok(None);
    }
    let typed = parse_base(fields)?;
    if typed == *current {
        Ok(None)
    } else {
        Ok(Some(typed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rough_planner::inputs::{BAD_CUT_FIELD_MESSAGE, NO_SIZE_MESSAGE};

    #[test]
    fn an_impossible_model_is_refused_until_it_changes() {
        let block = |x_mm| {
            RoughModel::new(
                RoughBase::Block {
                    x_mm,
                    y_mm: 30.0,
                    z_mm: 25.0,
                },
                Vec::new(),
            )
        };
        let judged = ImpossibleModel::new(block(40.0), "Nothing is left.".into());
        assert_eq!(judged.why(), "Nothing is left.");
        assert_eq!(judged.reason_for(&block(40.0)), Some("Nothing is left."));
        assert_eq!(judged.reason_for(&block(42.0)), None);
        assert_eq!(judged.reason_for(&block(40.0)), Some("Nothing is left."));

        let refusal = |model: &RoughModel, bad| plan_refusal(model, bad, Some(&judged));
        assert_eq!(refusal(&blank_model(), true).as_deref(), Some(NO_SIZE_MESSAGE));
        assert_eq!(
            refusal(&block(40.0), true).as_deref(),
            Some(BAD_CUT_FIELD_MESSAGE)
        );
        assert_eq!(refusal(&block(40.0), false).as_deref(), Some("Nothing is left."));
        assert_eq!(refusal(&block(42.0), false), None);
        assert_eq!(plan_refusal(&block(40.0), false, None), None);
    }

    /// The fields as a window writes `base` into its size fields.
    fn fields_of(base: &RoughBase) -> BaseFields {
        let mut fields = BaseFields {
            kind: kind_of(base),
            ..BaseFields::default()
        };
        match *base {
            RoughBase::Block { x_mm, y_mm, z_mm }
            | RoughBase::Pebble { x_mm, y_mm, z_mm }
            | RoughBase::Hull {
                x_mm, y_mm, z_mm, ..
            } => {
                fields.x = size_string(x_mm);
                fields.y = size_string(y_mm);
                fields.z = size_string(z_mm);
            }
            RoughBase::Cylinder {
                diameter_mm,
                length_mm,
                axis,
            } => {
                fields.diameter = size_string(diameter_mm);
                fields.length = size_string(length_mm);
                fields.axis = axis_number(axis);
            }
        }
        fields
    }

    fn block_fields(x: &str, y: &str, z: &str) -> BaseFields {
        BaseFields {
            kind: KIND_BLOCK,
            x: x.into(),
            y: y.into(),
            z: z.into(),
            ..BaseFields::default()
        }
    }

    #[test]
    fn typed_sizes_become_the_base_and_empty_ones_count_as_blank() {
        let base = parse_base(&block_fields("12,5", " 9 ", "8.25")).expect("valid sizes");
        assert_eq!(
            base,
            RoughBase::Block {
                x_mm: 12.5,
                y_mm: 9.0,
                z_mm: 8.25,
            }
        );
        let partial = parse_base(&block_fields("12", "", "")).expect("empty fields are allowed");
        assert!(is_blank(&RoughModel::new(partial, Vec::new())));
        assert!(!is_blank(&RoughModel::new(base, Vec::new())));
    }

    #[test]
    fn a_field_that_is_not_a_number_names_itself() {
        let error = parse_base(&block_fields("12", "abc", "8")).unwrap_err();
        assert_eq!(error.field, "rough-y");
        assert!(error.message.starts_with("Rough Y"), "{}", error.message);
        let cylinder = BaseFields {
            kind: KIND_CYLINDER,
            diameter: "x".into(),
            ..BaseFields::default()
        };
        let error = parse_base(&cylinder).unwrap_err();
        assert_eq!(error.field, "cylinder-diameter");
        assert!(error.message.starts_with("Diameter"), "{}", error.message);
    }

    #[test]
    fn a_refused_text_names_its_field() {
        for (field, label) in [("rough-x", "Rough X"), ("rough-y", "Rough Y"), ("rough-z", "Rough Z")] {
            let mut fields = block_fields("1", "1", "1");
            match field {
                "rough-x" => fields.x = "abc".into(),
                "rough-y" => fields.y = "abc".into(),
                _ => fields.z = "abc".into(),
            }
            let problem = parse_base(&fields).unwrap_err();
            assert_eq!(problem.field, field);
            assert_eq!(problem.message, format!("{label} must be a number in mm."));
        }
        for (field, label, diameter, length) in [
            ("cylinder-diameter", "Diameter", "abc", "1"),
            ("cylinder-length", "Length", "1", "abc"),
        ] {
            let fields = BaseFields {
                kind: KIND_CYLINDER,
                diameter: diameter.into(),
                length: length.into(),
                ..BaseFields::default()
            };
            let problem = parse_base(&fields).unwrap_err();
            assert_eq!(problem.field, field);
            assert_eq!(problem.message, format!("{label} must be a number in mm."));
        }
    }

    #[test]
    fn the_cylinder_fields_and_axis_are_read() {
        let fields = BaseFields {
            kind: KIND_CYLINDER,
            diameter: "10".into(),
            length: "24".into(),
            axis: 2,
            ..BaseFields::default()
        };
        assert_eq!(
            parse_base(&fields),
            Ok(RoughBase::Cylinder {
                diameter_mm: 10.0,
                length_mm: 24.0,
                axis: Axis::Z,
            })
        );
    }

    fn block(x: f64, y: f64, z: f64) -> RoughBase {
        RoughBase::Block {
            x_mm: x,
            y_mm: y,
            z_mm: z,
        }
    }

    #[test]
    fn the_fields_of_a_base_are_what_the_window_shows_for_it() {
        let fields = fields_of(&block(12.5, 9.0, 0.0));
        assert_eq!(
            (fields.x.as_str(), fields.y.as_str(), fields.z.as_str()),
            ("12.5", "9", ""),
            "no trailing zeros, empty for 0"
        );
        assert_eq!(fields.kind, KIND_BLOCK);
        let cylinder = fields_of(&RoughBase::Cylinder {
            diameter_mm: 10.0,
            length_mm: 24.25,
            axis: Axis::Z,
        });
        assert_eq!(cylinder.kind, KIND_CYLINDER);
        assert_eq!(
            (cylinder.diameter.as_str(), cylinder.length.as_str()),
            ("10", "24.25")
        );
        assert_eq!(cylinder.axis, 2);
    }

    #[test]
    fn typed_sizes_that_change_the_base_are_pending() {
        let current = block(10.0, 8.0, 6.0);
        // Nothing typed differently: no edit.
        assert_eq!(pending_base(&fields_of(&current), &current), Ok(None));
        // The same values in another spelling: no edit either.
        assert_eq!(
            pending_base(&block_fields("10.00", " 8,0", "6"), &current),
            Ok(None)
        );
        // A changed size is an edit.
        assert_eq!(
            pending_base(&block_fields("12", "8", "6"), &current),
            Ok(Some(block(12.0, 8.0, 6.0)))
        );
        // Sizes typed into a blank rough are an edit too.
        assert_eq!(
            pending_base(&block_fields("12", "9", "8"), &block(0.0, 0.0, 0.0)),
            Ok(Some(block(12.0, 9.0, 8.0)))
        );
        // Text that is not a number is an error, not an edit.
        assert!(
            pending_base(&block_fields("12", "x", "6"), &current)
                .unwrap_err()
                .message
                .starts_with("Rough Y")
        );
    }

    #[test]
    fn a_size_is_shown_in_full_so_committing_it_untouched_is_no_edit() {
        // 12.345 mm is shown as 12.345, not rounded to 12.35: the text reads back as the
        // very size the base holds.
        let current = block(12.345, 8.0, 6.0);
        let shown = fields_of(&current);
        assert_eq!(shown.x, "12.345");
        assert_eq!(pending_base(&shown, &current), Ok(None));
        // A size that two decimals spell exactly stays short.
        assert_eq!(fields_of(&block(12.5, 8.0, 6.0)).x, "12.5");
    }

    #[test]
    fn a_value_typed_over_a_shown_one_is_an_edit_even_beyond_the_second_decimal() {
        let current = block(12.345, 8.0, 6.0);
        // 12.35 is the rounded display of 12.345 but not the same number: an edit.
        assert_eq!(
            pending_base(&block_fields("12.35", "8", "6"), &current),
            Ok(Some(block(12.35, 8.0, 6.0)))
        );
        assert_eq!(
            pending_base(&block_fields("12.4", "8", "6"), &current),
            Ok(Some(block(12.4, 8.0, 6.0)))
        );
        // The same number spelled differently is not.
        assert_eq!(
            pending_base(&block_fields("12,3450", "8.0", "6"), &current),
            Ok(None)
        );
    }

    #[test]
    fn a_cylinder_axis_change_is_pending() {
        let current = RoughBase::Cylinder {
            diameter_mm: 10.0,
            length_mm: 24.0,
            axis: Axis::Y,
        };
        let mut fields = fields_of(&current);
        assert_eq!(pending_base(&fields, &current), Ok(None));
        fields.axis = 0;
        assert_eq!(
            pending_base(&fields, &current),
            Ok(Some(RoughBase::Cylinder {
                diameter_mm: 10.0,
                length_mm: 24.0,
                axis: Axis::X,
            }))
        );
    }

    #[test]
    fn switching_the_kind_keeps_the_size() {
        let block = RoughBase::Block {
            x_mm: 12.0,
            y_mm: 9.0,
            z_mm: 8.0,
        };
        assert_eq!(
            switch_base_kind(&block, KIND_PEBBLE),
            RoughBase::Pebble {
                x_mm: 12.0,
                y_mm: 9.0,
                z_mm: 8.0,
            }
        );
        let cylinder = switch_base_kind(&block, KIND_CYLINDER);
        assert_eq!(
            cylinder,
            RoughBase::Cylinder {
                diameter_mm: 8.0,
                length_mm: 9.0,
                axis: Axis::Y,
            }
        );
        // Back to a box: the cylinder's bounding box.
        assert_eq!(
            switch_base_kind(&cylinder, KIND_BLOCK),
            RoughBase::Block {
                x_mm: 8.0,
                y_mm: 9.0,
                z_mm: 8.0,
            }
        );
        assert_eq!(switch_base_kind(&cylinder, KIND_CYLINDER), cylinder);
    }
}
