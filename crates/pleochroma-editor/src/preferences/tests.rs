//! Tests of the shared preference rules: the interface scale choices and the Larger Handles
//! scale.

use super::*;

#[test]
fn larger_handles_scale_the_drag_handles_by_one_point_six() {
    assert_eq!(handle_scale(false), 1.0);
    assert_eq!(handle_scale(true), LARGE_HANDLE_SCALE);
    assert_eq!(LARGE_HANDLE_SCALE, 1.6);
}

#[test]
fn the_scale_combo_starts_with_automatic_and_lists_every_choice_in_order() {
    let labels = ui_scale_labels();
    assert_eq!(labels.len(), UI_SCALE_CHOICES.len() + 1);
    assert_eq!(labels[0], "Automatic");
    assert_eq!(labels[1], "75 %");
    assert_eq!(labels[3], "100 %");
    assert_eq!(labels.last().map(String::as_str), Some("200 %"));
}

#[test]
fn every_combo_entry_maps_to_a_percentage_and_back() {
    assert_eq!(ui_scale_percent_for_index(0), 0);
    for (position, &percent) in UI_SCALE_CHOICES.iter().enumerate() {
        let index = i32::try_from(position + 1).expect("a small index");
        assert_eq!(ui_scale_percent_for_index(index), percent);
        assert_eq!(ui_scale_index_for_percent(percent), index);
    }
    assert_eq!(ui_scale_index_for_percent(0), 0);
}

#[test]
fn an_out_of_range_entry_or_percentage_means_automatic() {
    assert_eq!(ui_scale_percent_for_index(-1), 0);
    assert_eq!(ui_scale_percent_for_index(99), 0);
    assert_eq!(ui_scale_index_for_percent(133), 0);
    assert_eq!(ui_scale_index_for_percent(u16::MAX), 0);
}

#[test]
fn a_stored_scale_is_kept_when_allowed_and_automatic_otherwise() {
    for percent in UI_SCALE_CHOICES {
        assert_eq!(normalize_ui_scale_percent(i64::from(percent)), percent);
    }
    assert_eq!(normalize_ui_scale_percent(0), 0);
    assert_eq!(normalize_ui_scale_percent(133), 0);
    assert_eq!(normalize_ui_scale_percent(-100), 0);
    assert_eq!(normalize_ui_scale_percent(65_636), 0);
    assert_eq!(normalize_ui_scale_percent(i64::MAX), 0);
}

#[test]
fn automatic_and_the_offered_percentages_are_the_allowed_scales() {
    assert!(is_allowed_ui_scale_percent(0));
    for percent in UI_SCALE_CHOICES {
        assert!(is_allowed_ui_scale_percent(percent), "{percent} %");
    }
    assert!(!is_allowed_ui_scale_percent(133));
    assert!(!is_allowed_ui_scale_percent(u16::MAX));
    assert_eq!(AUTOMATIC_LABEL, "Automatic");
}
