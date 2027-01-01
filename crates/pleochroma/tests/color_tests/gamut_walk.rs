//! The gamut walk of `project_to_gamut` / `project_to_gamut_bounded` along a chromaticity ramp.
//! The shared helpers are in the parent module.

use glam::Vec3;
use pleochroma::color::{
    ColorSpace,
    gamut::{project_to_gamut, project_to_gamut_bounded},
};

use super::xyz_from_xy;

/// A green outside sRGB (an emerald body color seen through a softly shaded tray) swept in
/// small chromaticity steps: the gamut walk must follow it smoothly. A walk searched in whole
/// steps toward white jumps at each step boundary, by about 0.024 in red here, which shows as
/// contour bands across a deeply colored stone.
#[test]
fn the_gamut_walk_follows_a_smooth_chromaticity_ramp_without_steps() {
    for (big_y, max) in [(0.4, f32::INFINITY), (0.8, 1.0)] {
        let mut previous: Option<Vec3> = None;
        for step in 0..=400u16 {
            let x = 0.04f32.mul_add(f32::from(step) / 400.0, 0.18);
            let rgb = project_to_gamut_bounded(xyz_from_xy(x, 0.70, big_y), ColorSpace::Srgb, max);
            if let Some(before) = previous {
                let jump = (rgb - before).abs().max_element();
                assert!(jump < 1e-3, "Y {big_y}, x {x}: the walk jumped by {jump}");
            }
            previous = Some(rgb);
        }
    }
}

/// The walk stops exactly where the color enters the gamut: the limiting channel lands on its
/// bound instead of a step past it.
#[test]
fn the_gamut_walk_stops_on_the_gamut_boundary() {
    for x in [0.16f32, 0.18, 0.20, 0.22] {
        let rgb = project_to_gamut(xyz_from_xy(x, 0.70, 0.4), ColorSpace::Srgb);
        assert!(rgb.min_element() >= 0.0, "x {x}: {rgb:?}");
        assert!(
            rgb.min_element() < 1e-5,
            "x {x}: the walk went past the boundary, {rgb:?}"
        );
    }
    let capped = project_to_gamut_bounded(xyz_from_xy(0.20, 0.70, 0.8), ColorSpace::Srgb, 1.0);
    assert!(capped.max_element() <= 1.0, "{capped:?}");
    assert!(
        capped.min_element() < 1e-5 || capped.max_element() > 1.0 - 1e-5,
        "a bound is met exactly: {capped:?}"
    );
}
