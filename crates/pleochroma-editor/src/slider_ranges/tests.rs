//! Tests of the slider ranges, steps and presets.

use super::*;
use pleochroma_cut_core::{Risk, tier_margin_deg, windowing_risk};

const QUARTZ: f64 = 1.544;
const FLUORITE: f64 = 1.434;
const SAPPHIRE: f64 = 1.762;
const DIAMOND: f64 = 2.417;

/// An empty "Typical" menu, to compare against.
fn no_presets() -> Vec<AnglePreset> {
    Vec::new()
}

fn on_step(value: f64) -> bool {
    let steps = value / ANGLE_STEP_DEG;
    (steps - steps.round()).abs() < 1e-6
}

#[test]
fn a_pavilion_slider_spans_30_to_55_with_the_band_over_the_critical_angle() {
    let slider = angle_slider(AngleSide::Pavilion, QUARTZ);
    let critical = critical_angle_deg(QUARTZ);
    assert_eq!(slider.critical_deg, Some(critical));
    let (from, to) = slider.band.expect("a band");
    assert!((from - (critical + 1.0)).abs() < 1e-12);
    assert!((to - (critical + 6.0)).abs() < 1e-12);
    assert_eq!((slider.range.min, slider.range.max), (30.0, 55.0));
    assert_eq!(slider.range.step, 0.05);
    assert_eq!(slider.range.fine_step, 0.01);
    assert_eq!(slider.range.mark, 0.5);
}

#[test]
fn the_band_edges_are_one_and_six_degrees_of_margin() {
    for n_d in [QUARTZ, SAPPHIRE, DIAMOND] {
        let slider = angle_slider(AngleSide::Pavilion, n_d);
        let (from, to) = slider.band.expect("a band");
        assert!((tier_margin_deg(-from, n_d) - 1.0).abs() < 1e-9, "n={n_d}");
        assert!((tier_margin_deg(-to, n_d) - 6.0).abs() < 1e-9, "n={n_d}");
        assert_eq!(windowing_risk(-from, n_d), Risk::Marginal);
        assert_eq!(windowing_risk(-to, n_d), Risk::Safe);
    }
}

#[test]
fn a_high_index_band_that_starts_below_30_widens_the_range() {
    // Diamond: critical 24.4, band 25.4 to 30.4.
    let diamond = angle_slider(AngleSide::Pavilion, DIAMOND);
    assert_eq!(diamond.range.min, 25.0);
    assert_eq!(diamond.range.max, 55.0);
    // Moissanite-like: critical about 22.2, band from 23.2.
    let high = angle_slider(AngleSide::Pavilion, 2.65);
    assert_eq!(high.range.min, 20.0);
    let (from, to) = high.band.expect("a band");
    assert!(high.range.min <= from && to <= high.range.max);
}

#[test]
fn every_band_sits_inside_its_range_for_any_usable_index() {
    for step in 0..=70 {
        let n_d = f64::from(step).mul_add(0.07, 1.05);
        let slider = angle_slider(AngleSide::Pavilion, n_d);
        let (from, to) = slider.band.expect("a band");
        assert!(
            slider.range.min <= from && to <= slider.range.max,
            "n={n_d}: band {from}..{to} outside {}..{}",
            slider.range.min,
            slider.range.max
        );
        assert!(
            slider.range.min >= 5.0 && slider.range.max <= 85.0,
            "n={n_d}"
        );
    }
}

#[test]
fn a_crown_slider_spans_5_to_55_and_has_no_band() {
    let slider = angle_slider(AngleSide::Crown, QUARTZ);
    assert_eq!((CROWN_MIN_DEG, CROWN_MAX_DEG), (5.0, 55.0));
    assert_eq!(
        (slider.range.min, slider.range.max),
        (CROWN_MIN_DEG, CROWN_MAX_DEG)
    );
    assert_eq!(slider.band, None);
    assert_eq!(slider.range.step, 0.05);
    assert_eq!(slider.range.mark, 0.5);
}

#[test]
fn an_unusable_index_gives_no_critical_angle_and_no_band() {
    for n_d in [f64::NAN, f64::INFINITY, 1.0, 0.5, -2.0, 9.0] {
        let slider = angle_slider(AngleSide::Pavilion, n_d);
        assert_eq!(slider.critical_deg, None, "n={n_d}");
        assert_eq!(slider.band, None, "n={n_d}");
        assert_eq!((slider.range.min, slider.range.max), (30.0, 55.0));
    }
}

#[test]
fn the_plus_two_preset_is_always_safe_and_never_loses_margin_to_rounding() {
    // The Safe margin is the cut-core rule's own constant, not a copy.
    assert_eq!(
        SAFE_MARGIN_DEG,
        pleochroma_cut_core::optics_hints::SAFE_MARGIN_DEG
    );
    for step in 0..150 {
        let n_d = f64::from(step).mul_add(0.01, 1.40);
        let presets = angle_presets(AngleSide::Pavilion, n_d, "Test");
        let plus_two = presets
            .iter()
            .find(|entry| entry.label.starts_with("Critical Angle + 2"))
            .or_else(|| presets.first())
            .expect("a preset");
        let critical = critical_angle_deg(n_d);
        assert!(
            plus_two.value_deg - critical >= 2.0,
            "n={n_d}: {} over {critical}",
            plus_two.value_deg
        );
        assert_eq!(
            windowing_risk(-plus_two.value_deg, n_d),
            Risk::Safe,
            "n={n_d}"
        );
    }
}

#[test]
fn the_plus_two_preset_is_safe_at_the_full_index() {
    let mut rounded_gap = 0_usize;
    for k in 0..200_000_u32 {
        let n = f64::from(k).mul_add(1e-6, 1.5);
        let plus_two = angle_presets(AngleSide::Pavilion, n, "Test")
            .into_iter()
            .find(|entry| entry.label.starts_with("Critical Angle + 2"))
            .expect("a Critical Angle + 2 preset");
        assert_eq!(
            windowing_risk(-plus_two.value_deg, n),
            Risk::Safe,
            "n={n}: {}",
            plus_two.value_deg
        );
        // The four-decimal index text the menu used to read can pick a step one lower than
        // the full index needs: the gap the numeric index removes.
        let rounded_text = format!("{n:.4}");
        let Ok(rounded) = rounded_text.parse::<f64>() else {
            panic!("{rounded_text:?} is a number");
        };
        let old = angle_presets(AngleSide::Pavilion, rounded, "Test")
            .into_iter()
            .find(|entry| entry.label.starts_with("Critical Angle + 2"))
            .expect("a Critical Angle + 2 preset");
        if windowing_risk(-old.value_deg, n) != Risk::Safe {
            rounded_gap += 1;
        }
    }
    assert!(
        rounded_gap > 0,
        "the four-decimal text loses the Safe margin for some index"
    );
}

#[test]
fn pavilion_presets_are_step_aligned_inside_the_range_and_in_a_plain_order() {
    for n_d in [QUARTZ, SAPPHIRE, DIAMOND, 2.65, 1.434] {
        let slider = angle_slider(AngleSide::Pavilion, n_d);
        let presets = angle_presets(AngleSide::Pavilion, n_d, "Stone");
        assert!(presets.len() >= 2, "n={n_d}");
        for entry in &presets {
            assert!(on_step(entry.value_deg), "n={n_d}: {}", entry.value_deg);
            assert!(
                entry.value_deg >= slider.range.min && entry.value_deg <= slider.range.max,
                "n={n_d}: {} outside the range",
                entry.value_deg
            );
            assert!(!entry.label.is_empty() && !entry.reason.is_empty());
            assert!(entry.value_text.ends_with('\u{b0}'));
        }
        assert!(presets[0].label.starts_with("Standard for Stone"));
    }
}

#[test]
fn standard_for_diamond_is_the_middle_of_the_published_window() {
    let presets = angle_presets(AngleSide::Pavilion, DIAMOND, "Diamond");
    let standard = &presets[0];
    assert_eq!(standard.label, "Standard for Diamond");
    // AGS/GIA pavilion window 40.6 to 41.8.
    assert!(
        (standard.value_deg - 41.2).abs() < 1e-9,
        "{}",
        standard.value_deg
    );
    assert!(!standard.reason.contains("Raised"));
    // 41.2 is far over the plus-2 and plus-4 margins of diamond, so all three stay.
    assert_eq!(presets.len(), 3);
}

#[test]
fn standard_for_quartz_is_the_middle_of_the_low_index_window() {
    // Quartz: critical 40.35, the low-index window 42.5 to 45.5, middle 44.0 is already +3.6, so
    // its standard is not raised.
    let quartz = angle_presets(AngleSide::Pavilion, QUARTZ, "Quartz");
    assert!((quartz[0].value_deg - 44.0).abs() < 1e-9);
    assert!(!quartz[0].reason.contains("Raised"));
    assert_eq!(
        quartz[0].reason,
        "The middle of the usual 42.5\u{b0} to 45.5\u{b0} range for low-index stones such as quartz."
    );
}

#[test]
fn standard_for_fluorite_is_raised_to_the_safe_margin() {
    // Fluorite: critical 44.2, the same window, whose middle 44.0 is below the critical angle.
    let presets = angle_presets(AngleSide::Pavilion, FLUORITE, "Fluorite");
    let standard = &presets[0];
    let safe = angle_over_critical(critical_angle_deg(FLUORITE), 2.0);
    assert!((standard.value_deg - safe).abs() < 1e-9);
    assert!(standard.reason.contains("Raised to keep 2"));
    assert_eq!(windowing_risk(-standard.value_deg, FLUORITE), Risk::Safe);
    // The plus-2 entry repeats that angle and is dropped; plus-4 stays.
    assert_eq!(presets.len(), 2);
    assert!(presets[1].label.starts_with("Critical Angle + 4"));
}

#[test]
fn the_plus_four_preset_keeps_four_degrees_of_margin() {
    let presets = angle_presets(AngleSide::Pavilion, DIAMOND, "Diamond");
    let critical = critical_angle_deg(DIAMOND);
    let plus_four = presets
        .iter()
        .find(|entry| entry.label.starts_with("Critical Angle + 4"))
        .expect("plus four");
    assert!(plus_four.value_deg - critical >= 4.0);
    assert!(plus_four.value_deg - critical < 4.0 + ANGLE_STEP_DEG + 1e-9);
}

#[test]
fn a_pavilion_menu_without_a_usable_index_is_empty() {
    assert_eq!(
        angle_presets(AngleSide::Pavilion, f64::NAN, "Stone"),
        no_presets()
    );
    assert_eq!(
        angle_presets(AngleSide::Pavilion, 1.0, "Stone"),
        no_presets()
    );
}

#[test]
fn crown_presets_are_standard_then_low_medium_high() {
    let colored = angle_presets(AngleSide::Crown, SAPPHIRE, "Sapphire");
    let values: Vec<f64> = colored.iter().map(|entry| entry.value_deg).collect();
    assert_eq!(values, [35.0, 25.0, 32.0, 40.0]);
    assert_eq!(colored[0].label, "Standard for Sapphire");
    assert_eq!(colored[1].label, "Low Crown");
    assert_eq!(colored[2].label, "Medium Crown");
    assert_eq!(colored[3].label, "High Crown");
    // Diamond's AGS/GIA crown window is 34 to 35.
    let diamond = angle_presets(AngleSide::Crown, DIAMOND, "Diamond");
    assert!((diamond[0].value_deg - 34.5).abs() < 1e-9);
    // Without an index the crown menu still works, on the colored-stone window.
    let no_index = angle_presets(AngleSide::Crown, f64::NAN, "");
    assert_eq!(no_index[0].label, "Standard for This Stone");
    assert_eq!(no_index[0].value_deg, 35.0);
    let slider = angle_slider(AngleSide::Crown, SAPPHIRE);
    assert!(colored.iter().all(
            |entry| entry.value_deg >= slider.range.min && entry.value_deg <= slider.range.max
        ));
}

#[test]
fn a_material_without_a_name_reads_as_this_stone() {
    for name in ["", "  ", "(none)"] {
        let presets = angle_presets(AngleSide::Pavilion, DIAMOND, name);
        assert_eq!(presets[0].label, "Standard for This Stone");
    }
    let named = angle_presets(AngleSide::Pavilion, DIAMOND, " Sapphire ");
    assert_eq!(named[0].label, "Standard for Sapphire");
}

#[test]
fn menu_text_by_side_name_is_empty_for_an_unknown_side() {
    assert_eq!(AngleSide::from_name("Girdle"), None);
    assert_eq!(AngleSide::from_name(""), None);
    assert_eq!(AngleSide::from_name("Pavilion"), Some(AngleSide::Pavilion));
    let pavilion = AngleSide::from_name("Pavilion");
    assert_eq!(
        pavilion.map(|side| angle_presets(side, 1.544, "Quartz")),
        Some(angle_presets(AngleSide::Pavilion, 1.544, "Quartz"))
    );
    assert_eq!(
        angle_presets(AngleSide::Pavilion, f64::NAN, "Quartz"),
        no_presets()
    );
}

// ---- value and text -------------------------------------------------------------

#[test]
fn a_value_written_by_the_slider_reads_back_as_the_same_number() {
    let mut hundredths = 0;
    while hundredths <= 9000 {
        let value = f64::from(hundredths) / 100.0;
        let text = format_angle_text(value, "");
        let AngleField::Degrees(read) = read_angle_field(&text) else {
            panic!("{text:?} should read as degrees");
        };
        assert!((read - value).abs() < 1e-9, "{value} -> {text:?} -> {read}");
        hundredths += 1;
    }
}

#[test]
fn the_minus_sign_convention_of_the_field_is_kept() {
    assert_eq!(format_angle_text(41.2, "-40"), "-41.20");
    assert_eq!(format_angle_text(41.2, "  -40.5 "), "-41.20");
    assert_eq!(format_angle_text(41.2, "40"), "41.20");
    assert_eq!(format_angle_text(41.2, ""), "41.20");
    // A value that rounds to zero never gets a minus sign.
    assert_eq!(format_angle_text(0.004, "-40"), "0.00");
    // The slider hands over a magnitude; a negative value is written as one.
    assert_eq!(format_angle_text(-41.256, "-40"), "-41.26");
    assert_eq!(
        read_angle_field("-41.20"),
        AngleField::Degrees(-41.2),
        "the written text is a pavilion angle again"
    );
}

#[test]
fn up_and_down_step_a_plain_number_by_the_given_amount() {
    assert_eq!(stepped_angle_text("41.2", 0.1).as_deref(), Some("41.30"));
    assert_eq!(stepped_angle_text("41.2", -0.1).as_deref(), Some("41.10"));
    assert_eq!(stepped_angle_text(" 41.2 ", 1.0).as_deref(), Some("42.20"));
    assert_eq!(stepped_angle_text("41.2", 0.01).as_deref(), Some("41.21"));
    // Negative text steps its magnitude: Down makes the shown number smaller.
    assert_eq!(stepped_angle_text("-41.2", -0.1).as_deref(), Some("-41.10"));
    // A blank field steps from 0 on the crown side; Down stops at zero.
    assert_eq!(stepped_angle_text("", 0.1).as_deref(), Some("0.10"));
    assert_eq!(stepped_angle_text("  ", -0.1).as_deref(), Some("0.00"));
    // The result is the plain number the field reads back.
    let text = stepped_angle_text("41.07", 0.1).expect("a plain number steps");
    assert_eq!(read_angle_field(&text), AngleField::Degrees(41.17));
    // A number typed with more decimals steps at the precision it was typed at.
    assert_eq!(stepped_angle_text("12.345", 0.1).as_deref(), Some("12.445"));
    assert_eq!(
        stepped_angle_text("12.345", -0.1).as_deref(),
        Some("12.245")
    );
    assert_eq!(
        stepped_angle_text("-12.345", 0.1).as_deref(),
        Some("-12.445")
    );
    // More than twelve decimals are rounded to twelve.
    assert_eq!(
        stepped_angle_text("0.1234567890123", 0.0).as_deref(),
        Some("0.123456789012")
    );
}

#[test]
fn stepping_does_not_drift_over_many_presses() {
    let mut text = "40.00".to_owned();
    for _ in 0..100 {
        text = stepped_angle_text(&text, 0.1).expect("a plain number steps");
    }
    assert_eq!(text, "50.00");
    for _ in 0..1000 {
        text = stepped_angle_text(&text, -0.01).expect("a plain number steps");
    }
    assert_eq!(text, "40.00");
}

#[test]
fn stepping_never_crosses_zero() {
    assert_eq!(stepped_angle_text("-0.05", -0.05).as_deref(), Some("-0.00"));
    assert_eq!(stepped_angle_text("-0.00", 0.05).as_deref(), Some("-0.05"));
    assert_eq!(stepped_angle_text("-0.00", -0.05).as_deref(), Some("-0.00"));
    assert_eq!(stepped_angle_text("0.03", -0.05).as_deref(), Some("0.00"));
    assert_eq!(stepped_angle_text("-41.2", 0.1).as_deref(), Some("-41.30"));
    assert_eq!(stepped_angle_text("0", 0.004).as_deref(), Some("0.00"));
    // A typed number below the default precision keeps its decimals and its minus.
    assert_eq!(stepped_angle_text("-0.004", 0.0).as_deref(), Some("-0.004"));
    assert_eq!(
        stepped_angle_text("-0.004", -0.1).as_deref(),
        Some("-0.000")
    );
    assert_eq!(stepped_angle_text("-0.004", 0.1).as_deref(), Some("-0.104"));
}

#[test]
fn calculations_relations_and_junk_are_left_as_typed() {
    for text in ["41.5+0.3", "=P1-2", "abc", "41.5+", "NaN", "inf", "4 1"] {
        assert_eq!(stepped_angle_text(text, 0.1), None, "{text:?}");
    }
    assert_eq!(stepped_angle_text("1e308", 1e308), None, "overflow");
}

#[test]
fn the_field_reads_numbers_calculations_relations_and_junk() {
    assert_eq!(read_angle_field("41.5"), AngleField::Degrees(41.5));
    assert_eq!(read_angle_field(" -41.5 "), AngleField::Degrees(-41.5));
    assert_eq!(read_angle_field(""), AngleField::Degrees(0.0));
    assert_eq!(read_angle_field("   "), AngleField::Degrees(0.0));
    let AngleField::Degrees(sum) = read_angle_field("41.5+0.3") else {
        panic!("a calculation");
    };
    assert!((sum - 41.8).abs() < 1e-9);
    assert_eq!(read_angle_field("=P1-2"), AngleField::Relation);
    assert_eq!(read_angle_field("  = C1 + 1"), AngleField::Relation);
    for junk in ["abc", "-", "41.5+", "NaN", "inf", "1/0", "4 1"] {
        assert_eq!(read_angle_field(junk), AngleField::Unreadable, "{junk:?}");
    }
}

// ---- which tiers get a slider ----------------------------------------------------

#[test]
fn loaded_pavilion_and_crown_tiers_get_their_own_side() {
    let pavilion = angle_slider_state(TierKind::Pavilion, "41", "P1", QUARTZ).expect("a slider");
    assert_eq!(pavilion.side, AngleSide::Pavilion);
    assert_eq!(pavilion.value_deg, Some(41.0));
    assert_eq!(pavilion.slider.range.min, 30.0);
    let crown = angle_slider_state(TierKind::Crown, "34.5", "C1", QUARTZ).expect("a slider");
    assert_eq!(crown.side, AngleSide::Crown);
    assert_eq!(crown.slider.range.min, 5.0);
}

#[test]
fn a_loaded_crown_typed_negative_becomes_a_pavilion() {
    let moved = angle_slider_state(TierKind::Crown, "-34.5", "C1", QUARTZ).expect("a slider");
    assert_eq!(moved.side, AngleSide::Pavilion);
    assert_eq!(moved.value_deg, Some(34.5));
    let pavilion = angle_slider_state(TierKind::Pavilion, "41", "P1", QUARTZ).expect("a slider");
    assert_eq!(pavilion.side, AngleSide::Pavilion);
}

#[test]
fn girdle_flat_and_driven_tiers_have_no_slider() {
    for kind in [TierKind::Girdle, TierKind::Horizontal, TierKind::Driven] {
        assert_eq!(
            angle_slider_state(kind, "30", "X", QUARTZ),
            None,
            "{kind:?}"
        );
    }
}

#[test]
fn an_unknown_kind_word_gives_no_slider() {
    assert_eq!(TierKind::from_ui_name("Drivn"), None);
    assert_eq!(TierKind::from_ui_name(""), Some(TierKind::New));
    // A word the tier table never sends gives no slider rather than a crown one.
    let spec = TierKind::from_ui_name("Drivn").map_or_else(SliderSpecData::default, |kind| {
        angle_spec_data(kind, "34.5", "C1", QUARTZ)
    });
    assert_eq!(spec, SliderSpecData::default());
}

#[test]
fn a_relation_or_exactly_90_degrees_has_no_slider() {
    assert_eq!(angle_slider_state(TierKind::New, "=P1-2", "", QUARTZ), None);
    assert_eq!(
        angle_slider_state(TierKind::Crown, "=P1-2", "", QUARTZ),
        None
    );
    assert_eq!(angle_slider_state(TierKind::New, "90", "", QUARTZ), None);
    assert_eq!(angle_slider_state(TierKind::New, "-90", "", QUARTZ), None);
    assert_eq!(angle_slider_state(TierKind::New, "45+45", "", QUARTZ), None);
    assert!(angle_slider_state(TierKind::New, "89.9", "", QUARTZ).is_some());
}

#[test]
fn an_angle_outside_the_slider_range_keeps_the_slider_shown_but_switched_off() {
    // A new tier's blank field reads 0 degrees: below the crown slider's 5-degree floor.
    let blank = angle_slider_state(TierKind::New, "0.0", "", QUARTZ).expect("a slider");
    assert_eq!(blank.side, AngleSide::Crown);
    assert_eq!(blank.value_deg, None);
    let data = angle_spec_data(TierKind::New, "0.0", "", QUARTZ);
    assert!(data.visible && !data.usable);
    assert_eq!(data.value, 0.0);
    assert_eq!(data.value_text, "");
    // A draft beyond 90 degrees is outside the pavilion range too.
    let over = angle_slider_state(TierKind::Pavilion, "95", "P1", QUARTZ).expect("a slider");
    assert_eq!(over.value_deg, None);
    let data = angle_spec_data(TierKind::Pavilion, "95", "P1", QUARTZ);
    assert!(data.visible && !data.usable);
    assert_eq!(data.value_text, "");
    // Both ends of the range are inclusive and stay usable.
    for (kind, text, expected) in [
        (TierKind::Crown, "5", 5.0),
        (TierKind::Crown, "55", 55.0),
        (TierKind::Pavilion, "30", 30.0),
        (TierKind::Pavilion, "55", 55.0),
    ] {
        let state = angle_slider_state(kind, text, "X", QUARTZ).expect("a slider");
        assert_eq!(state.value_deg, Some(expected), "{kind:?} {text}");
    }
    // Just outside either end is off.
    for (kind, text) in [
        (TierKind::Crown, "4.99"),
        (TierKind::Crown, "55.01"),
        (TierKind::Crown, "89.9"),
        (TierKind::Pavilion, "29.99"),
        (TierKind::Pavilion, "55.01"),
    ] {
        let state = angle_slider_state(kind, text, "X", QUARTZ).expect("a slider");
        assert_eq!(state.value_deg, None, "{kind:?} {text}");
    }
    // A high-index pavilion's band widens the range down to 25 degrees: 24.9 is still off.
    assert!(angle_slider(AngleSide::Pavilion, DIAMOND).range.min < 30.0);
    assert_eq!(
        angle_slider_state(TierKind::Pavilion, "24.9", "P1", DIAMOND)
            .expect("a slider")
            .value_deg,
        None
    );
    assert_eq!(
        angle_slider_state(TierKind::Pavilion, "25", "P1", DIAMOND)
            .expect("a slider")
            .value_deg,
        Some(25.0)
    );
}

#[test]
fn a_new_tier_takes_its_side_from_the_evaluated_angle() {
    let side = |text: &str, name: &str| {
        angle_slider_state(TierKind::New, text, name, QUARTZ)
            .expect("a slider")
            .side
    };
    // The sign of the evaluated value decides, not the first character of the text.
    assert_eq!(side("-41+82", ""), AngleSide::Crown);
    assert_eq!(side("0-41", ""), AngleSide::Pavilion);
    assert_eq!(side("-0.00", ""), AngleSide::Pavilion);
    assert_eq!(side("41", "P1"), AngleSide::Pavilion);
    // Unreadable text falls back to its leading minus.
    assert_eq!(side("-", ""), AngleSide::Pavilion);
    assert_eq!(side("0.0", ""), AngleSide::Crown);
    assert_eq!(side("34", "C1"), AngleSide::Crown);
    assert_eq!(side("41", "PF2"), AngleSide::Pavilion);
    assert_eq!(side("41", "Pavilion Main"), AngleSide::Pavilion);
    assert_eq!(side("-41", ""), AngleSide::Pavilion);
    assert_eq!(side("34", "Star"), AngleSide::Crown);
}

#[test]
fn unreadable_text_keeps_the_slider_but_switches_it_off() {
    let state = angle_slider_state(TierKind::Pavilion, "41.5+", "P1", QUARTZ).expect("a slider");
    assert_eq!(state.value_deg, None);
    let data = angle_spec_data(TierKind::Pavilion, "41.5+", "P1", 1.544);
    assert!(data.visible && !data.usable);
    assert_eq!(data.value_text, "");
}

#[test]
fn a_calculation_is_shown_at_its_result() {
    let state = angle_slider_state(TierKind::Pavilion, "41.5+0.3", "P1", QUARTZ).expect("a slider");
    assert!((state.value_deg.expect("a value") - 41.8).abs() < 1e-9);
}

// ---- the data the screen gets -------------------------------------------------------

#[test]
fn the_pavilion_spec_carries_the_range_the_band_and_the_words() {
    let data = angle_spec_data(TierKind::Pavilion, "41.25", "P1", 1.544);
    assert!(data.visible && data.usable);
    assert_eq!(data.side, Some(AngleSide::Pavilion));
    assert_eq!(data.value, 41.25);
    assert_eq!(data.value_text, "41.25 degrees");
    assert_eq!((data.range.min, data.range.max), (30.0, 55.0));
    let (from, to) = data.band.expect("a band");
    assert!(from < to);
    assert!(data.note.starts_with("Green band: "), "{}", data.note);
    assert!(data.note.contains("critical angle"), "{}", data.note);
}

/// Each material class names its own stones, and window edges print through one formatter.
#[test]
fn low_and_mid_index_reasons_name_their_own_window() {
    let quartz = angle_presets(AngleSide::Pavilion, QUARTZ, "Quartz");
    assert_eq!(
        quartz[0].reason,
        "The middle of the usual 42.5\u{b0} to 45.5\u{b0} range for low-index stones such as quartz."
    );
    let sapphire = angle_presets(AngleSide::Pavilion, SAPPHIRE, "Sapphire");
    assert_eq!(
        sapphire[0].reason,
        "The middle of the usual 40\u{b0} to 43\u{b0} range for mid-index stones such as sapphire."
    );
    assert_eq!(window_edge_text(34.5), "34.5\u{b0}");
    assert_eq!(window_edge_text(30.0), "30\u{b0}");
}

#[test]
fn the_crown_spec_names_the_usual_range_instead_of_a_band() {
    let sapphire = angle_spec_data(TierKind::Crown, "34.5", "C1", 1.762);
    assert_eq!(sapphire.side, Some(AngleSide::Crown));
    assert_eq!(sapphire.band, None);
    assert_eq!(
        sapphire.note,
        "The usual crown range for mid-index stones such as sapphire is 30\u{b0} to 40\u{b0}."
    );
    let diamond = angle_spec_data(TierKind::Crown, "34.5", "C1", 2.417);
    assert_eq!(
        diamond.note,
        "The usual crown range for high-index stones such as diamond is 34\u{b0} to 35\u{b0}."
    );
}

#[test]
fn a_hidden_slider_is_the_default_spec() {
    assert_eq!(
        angle_spec_data(TierKind::Girdle, "30", "", 1.544),
        SliderSpecData::default()
    );
    assert!(!angle_spec_data(TierKind::New, "=P1", "", 1.544).visible);
}

#[test]
fn a_missing_index_still_gives_a_working_slider_without_a_band() {
    let data = angle_spec_data(TierKind::Pavilion, "41", "P1", f64::NAN);
    assert!(data.visible && data.usable);
    assert_eq!(data.band, None);
    assert_eq!(data.note, "");
}

#[test]
fn the_side_names_round_trip() {
    for side in [AngleSide::Pavilion, AngleSide::Crown] {
        assert_eq!(AngleSide::from_name(side.name()), Some(side));
    }
    assert_eq!(AngleSide::from_name("Girdle"), None);
    assert_eq!(AngleSide::from_name(""), None);
}
