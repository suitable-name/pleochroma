//! Tests of the Preform tab's sliders.

use super::{PreformField, format_slider_number, preform_slider, preform_spec_data};
use crate::loading::eval_number;

#[test]
fn preform_ranges_follow_the_stone_units() {
    let half_width = preform_slider(PreformField::HalfWidth, "1.20", "", "");
    assert_eq!((half_width.range.min, half_width.range.max), (1.0, 3.0));
    assert_eq!(half_width.value, Some(1.2));
    assert!(half_width.usable && half_width.note.is_empty());
    let ratio = preform_slider(PreformField::LengthOverWidth, "1.00", "", "");
    assert_eq!((ratio.range.min, ratio.range.max), (1.0, 2.5));
    let depth = preform_slider(PreformField::Depth, "1.5", "", "");
    assert_eq!((depth.range.min, depth.range.max), (1.0, 3.5));
    for slider in [&half_width, &ratio, &depth] {
        assert_eq!(slider.range.step, 0.05);
        assert_eq!(slider.range.fine_step, 0.01);
    }
}

#[test]
fn preform_fields_take_arithmetic_and_switch_off_on_junk() {
    let sum = preform_slider(PreformField::Depth, "1.2+0.3", "", "");
    assert!((sum.value.expect("a value") - 1.5).abs() < 1e-9);
    assert!(sum.usable);
    let junk = preform_slider(PreformField::Depth, "deep", "", "");
    assert_eq!(junk.value, None);
    assert!(!junk.usable);
    let blank = preform_slider(PreformField::HalfWidth, "", "", "");
    assert_eq!(blank.value, None);
    assert!(!blank.usable);
    let infinite = preform_slider(PreformField::HalfWidth, "inf", "", "");
    assert_eq!(infinite.value, None);
}

#[test]
fn the_y_offset_range_is_half_the_depth_in_millimeters() {
    // Depth 1.5 units on a 6.5 mm girdle: 1.5 * 6.5 / 4 = 2.4375, rounded up to 2.5.
    let slider = preform_slider(PreformField::YOffsetMm, "0.00", "1.5", "6.5");
    assert_eq!((slider.range.min, slider.range.max), (-2.5, 2.5));
    assert!(slider.usable && slider.note.is_empty());
    assert_eq!(slider.range.mark, 0.5);
    // A negative offset is a position inside the range.
    let below = preform_slider(PreformField::YOffsetMm, "-1.25", "1.5", "6.5");
    assert_eq!(below.value, Some(-1.25));
    assert!(below.usable);
    // The range grows with the depth and the girdle width.
    let bigger = preform_slider(PreformField::YOffsetMm, "0", "3.0", "12");
    assert_eq!(bigger.range.max, 9.0);
}

#[test]
fn the_y_offset_slider_is_off_until_a_girdle_width_is_set() {
    for girdle in ["", "unset", "0", "-4"] {
        let slider = preform_slider(PreformField::YOffsetMm, "0.00", "1.5", girdle);
        assert!(!slider.usable, "{girdle:?}");
        assert_eq!(
            slider.note,
            "Set a Girdle Width (Yield section below) to use this slider."
        );
        assert_eq!(slider.value, Some(0.0));
    }
    let no_depth = preform_slider(PreformField::YOffsetMm, "0.00", "deep", "6.5");
    assert!(!no_depth.usable);
}

/// The Y-offset slider's note names the field that is actually missing.
#[test]
fn the_y_offset_note_names_the_missing_field() {
    let no_depth = preform_slider(PreformField::YOffsetMm, "0", "deep", "6.5");
    assert!(!no_depth.usable);
    assert_eq!(no_depth.note, "Enter a Depth to use this slider.");
    assert_eq!((no_depth.range.min, no_depth.range.max), (-1.0, 1.0));
    let no_girdle = preform_slider(PreformField::YOffsetMm, "0", "1.5", "");
    assert!(!no_girdle.usable);
    assert_eq!(
        no_girdle.note,
        "Set a Girdle Width (Yield section below) to use this slider."
    );
    let neither = preform_slider(PreformField::YOffsetMm, "0", "", "");
    assert!(!neither.usable);
    assert_eq!(
        neither.note,
        "Enter a Depth and set a Girdle Width (Yield section below) to use this slider."
    );
}

#[test]
fn preform_spec_data_maps_the_field_names() {
    let data = preform_spec_data(PreformField::HalfWidth, "1.50", "1.5", "");
    assert!(data.visible && data.usable);
    assert_eq!(data.value, 1.5);
    assert_eq!(data.value_text, "1.50");
    assert_eq!(data.side, None);
    assert_eq!(data.band, None);
    assert_eq!((data.range.min, data.range.max), (1.0, 3.0));
    assert!(preform_spec_data(PreformField::Depth, "1.5", "", "").visible);
    assert!(preform_spec_data(PreformField::LengthOverWidth, "1", "", "").visible);
    assert!(preform_spec_data(PreformField::YOffsetMm, "0", "1.5", "6.5").usable);
    assert_eq!(
        PreformField::from_name("half_width"),
        Some(PreformField::HalfWidth)
    );
    assert_eq!(
        PreformField::from_name("length_over_width"),
        Some(PreformField::LengthOverWidth)
    );
    assert_eq!(PreformField::from_name("depth"), Some(PreformField::Depth));
    assert_eq!(
        PreformField::from_name("y_offset"),
        Some(PreformField::YOffsetMm)
    );
    assert_eq!(PreformField::from_name("unknown_field"), None);
}

#[test]
fn the_screen_reader_value_has_no_negative_zero() {
    assert_eq!(
        preform_spec_data(PreformField::YOffsetMm, "-0.004", "1.5", "6.5").value_text,
        "0.00"
    );
}

#[test]
fn preform_numbers_are_written_with_two_decimals() {
    assert_eq!(format_slider_number(1.2), "1.20");
    assert_eq!(format_slider_number(1.456), "1.46");
    assert_eq!(format_slider_number(-1.25), "-1.25");
    assert_eq!(format_slider_number(-0.001), "0.00");
    assert_eq!(format_slider_number(0.0), "0.00");
    // And it reads back.
    for hundredths in -500..=500 {
        let value = f64::from(hundredths) / 100.0;
        let text = format_slider_number(value);
        let read = eval_number(&text, None).expect("a number");
        assert!((read - value).abs() < 1e-9, "{value} -> {text:?}");
    }
}
