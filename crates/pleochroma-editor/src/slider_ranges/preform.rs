//! The Preform tab's sliders: which number fields have one and how each one scales.
//!
//! Every decision is made here as plain functions, so the desktop wiring only carries values
//! between this module and the screen. The text fields stay the authority: a slider only
//! shows what the field says and writes plain numbers into it; the field keeps its
//! arithmetic (`1.2+0.3`). Nothing here saves anything: the Preform tab is saved by
//! "Apply Preform".

use super::{SliderRange, SliderSpecData, ceil_to, two_decimals};
use crate::loading::eval_number;

/// A number field of the Preform tab that has a slider.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PreformField {
    /// Half-Width, in model units (the stone's girdle half-width is 1).
    HalfWidth,
    /// Length / Width, a ratio.
    LengthOverWidth,
    /// Depth, in model units.
    Depth,
    /// Girdle Y-Offset, in millimeters.
    YOffsetMm,
}

impl PreformField {
    /// The field named `"half_width"`, `"length_over_width"`, `"depth"` or `"y_offset"`.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        match name {
            "half_width" => Some(Self::HalfWidth),
            "length_over_width" => Some(Self::LengthOverWidth),
            "depth" => Some(Self::Depth),
            "y_offset" => Some(Self::YOffsetMm),
            _ => None,
        }
    }
}

/// A Preform slider as the fields currently ask for it.
#[derive(Debug, Clone, PartialEq)]
pub struct NumberSlider {
    /// The scale.
    pub range: SliderRange,
    /// The field's value, or `None` while it holds text that is no number.
    pub value: Option<f64>,
    /// Whether the slider can be used: the field holds a number and, for the Y-offset, both
    /// the Depth and the Girdle Width that fix its scale are set.
    pub usable: bool,
    /// Why the slider is off, in a line; empty while it works.
    pub note: String,
}

const HALF_WIDTH_RANGE: SliderRange = SliderRange {
    min: 1.0,
    max: 3.0,
    step: 0.05,
    fine_step: 0.01,
    mark: 0.25,
};
const LENGTH_OVER_WIDTH_RANGE: SliderRange = SliderRange {
    min: 1.0,
    max: 2.5,
    step: 0.05,
    fine_step: 0.01,
    mark: 0.25,
};
const DEPTH_RANGE: SliderRange = SliderRange {
    min: 1.0,
    max: 3.5,
    step: 0.05,
    fine_step: 0.01,
    mark: 0.5,
};
/// The Y-offset's range while the Depth or the Girdle Width leaves its scale unknown: shown
/// switched off.
const Y_OFFSET_PLACEHOLDER_RANGE: SliderRange = SliderRange {
    min: -1.0,
    max: 1.0,
    step: 0.05,
    fine_step: 0.01,
    mark: 0.5,
};

/// A positive, finite number in a Preform field (arithmetic allowed); `None` otherwise.
fn positive_number(text: &str) -> Option<f64> {
    eval_number(text, None)
        .ok()
        .filter(|value| value.is_finite() && *value > 0.0)
}

/// Which input the Y-offset slider's range is missing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum YOffsetInput {
    /// The Depth field holds no positive number.
    Depth,
    /// The Girdle Width field holds no positive number.
    GirdleWidth,
    /// Neither field holds a positive number.
    Both,
}

impl YOffsetInput {
    /// The line under the switched-off slider, naming the field to fill in.
    const fn note(self) -> &'static str {
        match self {
            Self::Depth => "Enter a Depth to use this slider.",
            Self::GirdleWidth => "Set a Girdle Width (Yield section below) to use this slider.",
            Self::Both => {
                "Enter a Depth and set a Girdle Width (Yield section below) to use this slider."
            }
        }
    }
}

/// The Y-offset slider's range: plus and minus half the rough's depth, in millimeters.
///
/// The depth is in model units and the girdle width in millimeters; the stone's girdle
/// half-width is 1 unit, so one unit is about half the width. The range only limits the
/// slider: the field takes any value, and Apply converts it exactly. An input that holds no
/// positive number gives the [`YOffsetInput`] that names it.
fn y_offset_range(depth_text: &str, girdle_width_text: &str) -> Result<SliderRange, YOffsetInput> {
    let (depth, girdle) = match (
        positive_number(depth_text),
        positive_number(girdle_width_text),
    ) {
        (Some(depth), Some(girdle)) => (depth, girdle),
        (None, Some(_)) => return Err(YOffsetInput::Depth),
        (Some(_), None) => return Err(YOffsetInput::GirdleWidth),
        (None, None) => return Err(YOffsetInput::Both),
    };
    let reach = ceil_to(depth * girdle / 4.0, 0.5).max(0.5);
    Ok(SliderRange {
        min: -reach,
        max: reach,
        step: 0.05,
        fine_step: 0.01,
        mark: 0.5,
    })
}

/// The slider for one Preform field.
///
/// `text` is the field itself; `depth_text` and `girdle_width_text` only matter for the
/// Y-offset, whose range is half the depth in millimeters and so needs both. Ranges:
/// Half-Width 1 to 3, Length / Width 1 to 2.5, Depth 1 to 3.5 (1 is the stone's own
/// half-width: a rough is never narrower), each in steps of 0.05 (0.01 with Shift).
/// Block and Cylinder roughs share them, because both have to enclose the same stone. The
/// Y-offset's note names whichever of Depth and Girdle Width is missing.
#[must_use]
pub fn preform_slider(
    field: PreformField,
    text: &str,
    depth_text: &str,
    girdle_width_text: &str,
) -> NumberSlider {
    let value = eval_number(text, None)
        .ok()
        .filter(|value| value.is_finite());
    let (range, note) = match field {
        PreformField::HalfWidth => (HALF_WIDTH_RANGE, String::new()),
        PreformField::LengthOverWidth => (LENGTH_OVER_WIDTH_RANGE, String::new()),
        PreformField::Depth => (DEPTH_RANGE, String::new()),
        PreformField::YOffsetMm => match y_offset_range(depth_text, girdle_width_text) {
            Ok(range) => (range, String::new()),
            Err(missing) => (Y_OFFSET_PLACEHOLDER_RANGE, missing.note().to_owned()),
        },
    };
    NumberSlider {
        range,
        value,
        usable: value.is_some() && note.is_empty(),
        note,
    }
}

/// The text a Preform slider writes into its field: two decimals, never `-0.00`.
#[must_use]
pub fn format_slider_number(value: f64) -> String {
    two_decimals(value)
}

/// A Preform slider as plain data (see [`SliderSpecData`]).
///
/// `field` is the Preform field to describe; a front end reads it from the UI's field name with
/// [`PreformField::from_name`].
#[must_use]
pub fn preform_spec_data(
    field: PreformField,
    text: &str,
    depth_text: &str,
    girdle_width_text: &str,
) -> SliderSpecData {
    let slider = preform_slider(field, text, depth_text, girdle_width_text);
    SliderSpecData {
        visible: true,
        usable: slider.usable,
        side: None,
        value: slider.value.unwrap_or(0.0),
        range: slider.range,
        band: None,
        note: slider.note,
        value_text: slider.value.map_or_else(String::new, two_decimals),
    }
}

#[cfg(test)]
mod tests;
