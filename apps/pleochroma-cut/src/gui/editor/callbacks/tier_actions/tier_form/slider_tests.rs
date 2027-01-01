//! Tests for the tier form's slider specs and the Typical menu rows.

use super::*;
use pleochroma_editor::slider_ranges::{PreformField, TierKind, angle_presets, preform_spec_data};
use slint::Model;

#[test]
fn a_hidden_slider_maps_to_an_invisible_spec() {
    let spec = slider_spec_from(angle_spec_data(TierKind::Girdle, "30", "", 1.544));
    assert!(!spec.visible && !spec.usable);
    assert!(spec.band_to <= spec.band_from);
    assert!(spec.note.is_empty());
}

#[test]
fn a_pavilion_slider_maps_number_for_number() {
    let spec = slider_spec_from(angle_spec_data(TierKind::Pavilion, "41.25", "P1", 1.544));
    assert!(spec.visible && spec.usable);
    assert_eq!(spec.side.as_str(), "Pavilion");
    assert_eq!(spec.value, 41.25);
    assert_eq!((spec.minimum, spec.maximum), (30.0, 55.0));
    assert_eq!((spec.step, spec.fine_step, spec.mark), (0.05, 0.01, 0.5));
    assert!(spec.band_from > 40.0 && spec.band_to > spec.band_from);
    assert_eq!(spec.value_text.as_str(), "41.25 degrees");
    assert!(spec.note.starts_with("Green band"));
}

#[test]
fn an_out_of_range_angle_slider_is_shown_switched_off() {
    for (kind, text) in [
        (TierKind::New, "0.0"),
        (TierKind::Crown, "0.00"),
        (TierKind::Pavilion, "95"),
    ] {
        let spec = slider_spec_from(angle_spec_data(kind, text, "", 1.544));
        assert!(spec.visible, "{kind:?} {text}");
        assert!(!spec.usable, "{kind:?} {text}");
        assert_eq!(spec.value, 0.0, "{kind:?} {text}");
        assert_eq!(spec.value_text.as_str(), "", "{kind:?} {text}");
    }
}

#[test]
fn a_crown_slider_has_an_empty_band() {
    let spec = slider_spec_from(angle_spec_data(TierKind::Crown, "34.5", "C1", 1.762));
    assert_eq!(spec.side.as_str(), "Crown");
    assert!(spec.band_to <= spec.band_from);
    assert_eq!((spec.minimum, spec.maximum), (5.0, 55.0));
}

#[test]
fn a_preform_slider_maps_like_an_angle_one() {
    let spec = slider_spec_from(preform_spec_data(PreformField::Depth, "1.50", "1.50", ""));
    assert!(spec.visible && spec.usable);
    assert_eq!(spec.side.as_str(), "");
    assert_eq!((spec.minimum, spec.maximum), (1.0, 3.5));
    assert!(spec.band_to <= spec.band_from);
    let y_offset = slider_spec_from(preform_spec_data(
        PreformField::YOffsetMm,
        "0.00",
        "1.50",
        "",
    ));
    assert!(y_offset.visible && !y_offset.usable);
    assert!(!y_offset.note.is_empty());
}

#[test]
fn the_typical_menu_rows_carry_label_value_and_reason() {
    let presets = angle_presets(AngleSide::Pavilion, 2.417, "Diamond");
    let count = presets.len();
    let rows = preset_rows(presets);
    assert_eq!(rows.row_count(), count);
    let first = rows.row_data(0).expect("a first row");
    assert_eq!(first.label.as_str(), "Standard for Diamond");
    assert_eq!(first.value_text.as_str(), "41.20\u{b0}");
    assert!((first.value - 41.2).abs() < 1e-4);
    assert!(!first.reason.is_empty());
}

#[test]
fn the_index_of_the_slider_menu_reads_the_shown_text() {
    assert!((index_from_text(" 1.76 ") - 1.76).abs() < 1e-12);
    assert!(index_from_text("").is_nan());
    assert!(index_from_text("abc").is_nan());
}
