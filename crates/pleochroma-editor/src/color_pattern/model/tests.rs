use super::*;
use pleochroma_cut_core::material::pattern::{TemplateId, template};

#[test]
fn a_window_below_1060_logical_pixels_is_narrow() {
    assert!(is_narrow(960, 1.0));
    assert!(!is_narrow(1120, 1.0));
    assert!(!is_narrow(1060, 1.0));
    // At a scale of 2 the window is half as wide in logical pixels.
    assert!(is_narrow(2000, 2.0));
    assert!(!is_narrow(2200, 2.0));
    // A window with no size yet is not narrow.
    assert!(!is_narrow(0, 1.0));
}

#[test]
fn every_default_shape_is_a_zone_the_editor_can_size() {
    for kind in ShapeKind::ALL {
        let shape = default_shape(kind);
        assert_eq!(kind_of(&shape), Some(kind));
        assert!(size_spec(&shape, true, 7.0).is_some(), "{kind:?}");
    }
}

#[test]
fn the_simple_slider_is_named_after_what_it_sets() {
    const ROD_PERCENT: &str = "How far the layer reaches from its axis. A radius of 25 % makes it half as wide as the stone. It scales with the stone.";
    const ROD_MM: &str = "How far the layer reaches from its axis. It is fixed in millimeters.";
    const WEDGE: &str = "How wide the wedge opens. Its first side stays where it is.";
    let rows = [
        (ShapeKind::Cylinder, "Radius", ROD_PERCENT, ROD_MM),
        (ShapeKind::Prism, "Radius", ROD_PERCENT, ROD_MM),
        (
            ShapeKind::Slab,
            "Thickness",
            "How thick the stripe is. Its middle stays where it is. It scales with the stone.",
            "How thick the stripe is. Its middle stays where it is. It is fixed in millimeters.",
        ),
        (
            ShapeKind::HalfSpace,
            "Position",
            "Where the plane cuts the stone. 0 is the center. It scales with the stone.",
            "Where the plane cuts the stone. 0 is the center. It is fixed in millimeters.",
        ),
        (ShapeKind::Sector, "Angle", WEDGE, WEDGE),
    ];
    for (kind, label, percent, millimeters) in rows {
        for (relative, hint) in [(true, percent), (false, millimeters)] {
            let spec = size_spec(&default_shape(kind), relative, 7.0).unwrap();
            assert_eq!(
                (spec.label, spec.hint.as_str()),
                (label, hint),
                "{kind:?} {relative}"
            );
        }
    }
    let freeform = ZoneShape::MeshShell {
        vertices: Vec::new(),
        triangles: Vec::new(),
    };
    assert!(size_spec(&freeform, true, 7.0).is_none());

    // The numbers of the slider are the same whatever it is called.
    for (relative, numbers, text) in [
        (true, [25.0, 2.0, 100.0, 1.0], "25 % of width"),
        (false, [0.25, 0.1, 14.0, 0.1], "0.2 mm"),
    ] {
        let spec = size_spec(&default_shape(ShapeKind::Cylinder), relative, 7.0).unwrap();
        let found = [spec.value, spec.min, spec.max, spec.step];
        for (value, wanted) in found.into_iter().zip(numbers) {
            assert!((value - wanted).abs() < 1e-9, "{relative}: {found:?}");
        }
        assert_eq!(spec.text, text);
    }
}

#[test]
fn a_layer_without_a_size_says_why() {
    assert_eq!(
        no_size_words(true),
        (
            "Size",
            "The base layer fills everything the other layers do not cover."
        )
    );
    assert_eq!(
        no_size_words(false),
        ("Size", "A freeform layer has no size to set.")
    );
}

#[test]
fn the_size_slider_round_trips_in_percent_and_in_millimeters() {
    let shape = default_shape(ShapeKind::Cylinder);
    let spec = size_spec(&shape, true, 7.0).unwrap();
    assert!((spec.value - 25.0).abs() < 1e-9);
    assert_eq!(spec.text, "25 % of width");
    let bigger = with_size(&shape, 40.0, true).unwrap();
    assert!(
        matches!(bigger, ZoneShape::CoaxialCylinder { r_out, .. } if (r_out - 0.4).abs() < 1e-9)
    );
    let millimeters = with_size(&shape, 3.0, false).unwrap();
    assert!(
        matches!(millimeters, ZoneShape::CoaxialCylinder { r_out, .. } if (r_out - 3.0).abs() < 1e-9)
    );
}

#[test]
fn a_stripe_keeps_its_center_when_it_is_resized() {
    let shape = ZoneShape::Slab {
        normal: DVec3::X,
        offset_min: 0.1,
        offset_max: 0.3,
    };
    let wider = with_size(&shape, 40.0, true).unwrap();
    assert!(
        matches!(wider, ZoneShape::Slab { offset_min, offset_max, .. }
        if (offset_min - 0.0).abs() < 1e-9 && (offset_max - 0.4).abs() < 1e-9)
    );
}

#[test]
fn a_prism_takes_between_three_and_twelve_sides() {
    let mut shape = default_shape(ShapeKind::Prism);
    assert!(set_param(&mut shape, ZoneParameter::NSides, 6.2));
    assert!(matches!(shape, ZoneShape::CoaxialPrism { n_sides: 6, .. }));
    assert!(!set_param(&mut shape, ZoneParameter::NSides, 2.0));
    assert!(!set_param(&mut shape, ZoneParameter::NSides, 13.0));
    assert!(!set_param(&mut shape, ZoneParameter::NSides, f64::NAN));
    assert!(matches!(shape, ZoneShape::CoaxialPrism { n_sides: 6, .. }));
}

#[test]
fn display_values_convert_both_ways() {
    for (parameter, stored) in [
        (ZoneParameter::ROut, 0.35),
        (ZoneParameter::AngleTo, 2.0),
        (ZoneParameter::NSides, 5.0),
    ] {
        for relative in [true, false] {
            let shown = to_display(parameter, stored, relative);
            assert!((from_display(parameter, shown, relative) - stored).abs() < 1e-9);
        }
    }
}

#[test]
fn the_axis_menu_knows_the_presets() {
    assert_eq!(axis_index(&PatternAxis::TABLE_NORMAL), 0);
    assert_eq!(axis_index(&PatternAxis::ACROSS), 1);
    assert_eq!(axis_index(&PatternAxis::ACROSS_TURNED), 2);
    assert_eq!(axis_index(&axis_from_deg(30.0, 10.0)), AXIS_CUSTOM);
    let frame = PatternAxis::Frame {
        rotation: [0.0, 0.0, 0.0, 1.0],
        translation: [1.0, 0.0, 0.0],
    };
    assert_eq!(axis_index(&frame), AXIS_IMPORTED);
    assert_eq!(axis_labels(&frame).len(), 6);
    assert_eq!(axis_labels(&PatternAxis::ACROSS).len(), 5);
}

#[test]
fn the_axis_menu_offers_follows_crystal_axis() {
    let labels = axis_labels(&PatternAxis::TABLE_NORMAL);
    let at = usize::try_from(AXIS_FOLLOWS).expect("a small index");
    assert_eq!(labels[at], "Follows Crystal Axis");
    assert_eq!(
        axis_index(&PatternAxis::FollowsCrystalAxis),
        AXIS_FOLLOWS,
        "the mode lights up its own entry"
    );
    assert_eq!(
        axis_for_index(AXIS_FOLLOWS),
        Some(PatternAxis::FollowsCrystalAxis)
    );
    assert_eq!(axis_for_index(AXIS_CUSTOM), None, "Custom is not a preset");
    assert_eq!(axis_for_index(AXIS_IMPORTED), None);
    assert_eq!(tilt_turn_deg(&PatternAxis::FollowsCrystalAxis), (0.0, 0.0));
}

#[test]
fn the_subtitle_counts_the_layers_and_names_the_axis() {
    let pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    assert_eq!(
        subtitle(&pattern),
        "Color pattern \u{b7} 2 layers \u{b7} pattern axis along the table normal"
    );
    let uniform = template(TemplateId::Uniform, PatternAxis::FollowsCrystalAxis);
    assert_eq!(
        subtitle(&uniform),
        "Color pattern \u{b7} 1 layer \u{b7} pattern axis following the crystal axis"
    );
    assert_eq!(
        axis_phrase(&axis_from_deg(10.0, 20.0)),
        "tilted 10\u{b0}, turned 20\u{b0}"
    );
    let frame = PatternAxis::Frame {
        rotation: [0.0, 0.0, 0.0, 1.0],
        translation: [0.0; 3],
    };
    assert_eq!(axis_phrase(&frame), "imported");
}

#[test]
fn softness_maps_between_the_slider_and_the_stored_value() {
    let stored = softness_from_slider(0.5, true, 7.0);
    assert!((stored - 0.25).abs() < 1e-6);
    assert!((softness_to_slider(stored, true, 7.0) - 0.5).abs() < 1e-6);
    let millimeters = softness_from_slider(1.0, false, 8.0);
    assert!((millimeters - 4.0).abs() < 1e-6);
}

#[test]
fn the_summary_names_the_template_the_zones_and_the_size_rule() {
    let pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    assert_eq!(
        pattern_summary(&pattern),
        "Watermelon \u{b7} 2 zones \u{b7} scales with stone size"
    );
    assert_eq!(new_zone_name(&pattern), "Zone 1");
}
