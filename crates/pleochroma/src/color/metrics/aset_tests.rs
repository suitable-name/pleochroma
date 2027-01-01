//! Tests of the zone weights of [`super::aset`].

use super::aset::AsetZoneWeights;
use glam::Vec3;

/// A direction at `elevation_deg` above the horizontal plane.
fn direction(elevation_deg: f32) -> Vec3 {
    let e = elevation_deg.to_radians();
    Vec3::new(e.cos(), e.sin(), 0.0)
}

fn weights_sum(w: AsetZoneWeights) -> f32 {
    w.red + w.green + w.blue + w.leak + w.lost
}

#[test]
fn from_exit_puts_the_below_horizon_part_in_leak() {
    let down = AsetZoneWeights::from_exit(Vec3::NEG_Y);
    assert_eq!(down.leak, 1.0);
    assert_eq!(
        (down.red, down.green, down.blue, down.lost),
        (0.0, 0.0, 0.0, 0.0)
    );

    let up = AsetZoneWeights::from_exit(Vec3::Y);
    assert!(up.blue > 0.999);
    assert_eq!(up.leak, 0.0);

    let red = AsetZoneWeights::from_exit(direction(60.0));
    assert!(red.red > 0.999);
    let green = AsetZoneWeights::from_exit(direction(20.0));
    assert!(green.green > 0.999);

    for elevation in [
        -30.0, -3.0, 0.0, 10.0, 44.0, 45.0, 46.0, 73.0, 76.0, 80.0, 89.0,
    ] {
        let w = AsetZoneWeights::from_exit(direction(elevation));
        assert!((weights_sum(w) - 1.0).abs() < 1e-5, "elevation {elevation}");
        assert_eq!(w.lost, 0.0);
    }
}

#[test]
fn leak_and_lost_are_unit_weights() {
    assert_eq!(weights_sum(AsetZoneWeights::LEAK), 1.0);
    assert_eq!(AsetZoneWeights::LEAK.leak, 1.0);
    assert_eq!(weights_sum(AsetZoneWeights::LOST), 1.0);
    assert_eq!(AsetZoneWeights::LOST.lost, 1.0);
    assert_eq!(
        AsetZoneWeights::default(),
        AsetZoneWeights {
            red: 0.0,
            green: 0.0,
            blue: 0.0,
            leak: 0.0,
            lost: 0.0,
        }
    );
}

/// Fails when the documentation of the zone shares or of the module calls the Leak share and
/// the Windowing figure one number. Comment marks and line breaks do not hide the words.
#[test]
fn the_doc_comments_do_not_equate_leak_and_windowing() {
    let needles = [concat!("same ", "value"), concat!("same ", "bits")];
    for (file, text) in [
        ("aset.rs", include_str!("aset.rs")),
        ("mod.rs", include_str!("mod.rs")),
    ] {
        let words: Vec<&str> = text
            .split_whitespace()
            .filter(|word| !["//", "///", "//!"].contains(word))
            .collect();
        let prose = words.join(" ");
        assert!(prose.contains("Windowing"), "{file}: not the text");
        for needle in needles {
            assert!(!prose.contains(needle), "{file}: {needle}");
        }
    }
}
