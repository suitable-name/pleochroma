//! Tests of the direction-match rule of the channel families (`directions_match`,
//! `narrow_compat`).

use super::super::{DIRECTION_MATCH_COS_TOL, DIRECTION_MATCH_DISTANCE_SQ, directions_match};
use glam::Vec3;

/// A unit direction `mrad` milliradians off +Z.
fn off_axis(mrad: f32) -> Vec3 {
    let angle = mrad * 1e-3;
    Vec3::new(angle.sin(), 0.0, angle.cos())
}

#[test]
fn the_squared_distance_is_the_cosine_tolerance() {
    // |a - b|^2 = 2 (1 - cos) for unit vectors. The f32 cosine constant is itself 1.3 % off
    // 1 - 1e-6 (it is 17 steps of 2^-24 below 1).
    let from_cosine = 2.0 * (1.0 - f64::from(DIRECTION_MATCH_COS_TOL));
    let relative = (f64::from(DIRECTION_MATCH_DISTANCE_SQ) - from_cosine).abs() / from_cosine;
    assert!(relative < 0.02, "relative difference {relative}");
}

#[test]
fn a_direction_matches_inside_the_tolerance_and_not_outside() {
    // The tolerance is 1.414 mrad.
    let hero = Vec3::Z;
    assert!(directions_match(hero, hero));
    for mrad in [0.1f32, 1.0, 1.40] {
        assert!(directions_match(off_axis(mrad), hero), "{mrad} mrad");
        assert!(
            directions_match(hero, off_axis(mrad)),
            "{mrad} mrad, swapped"
        );
    }
    for mrad in [1.43f32, 2.0, 10.0] {
        assert!(!directions_match(off_axis(mrad), hero), "{mrad} mrad");
    }
    // A channel without a direction and a non-finite one never match.
    assert!(!directions_match(Vec3::ZERO, hero));
    assert!(!directions_match(Vec3::splat(f32::NAN), hero));
}

/// The pairs without the hero are tested at the bound of the trace's own rule.
///
/// Three channels 0.5 mrad apart with the middle one as hero: both neighbours match the hero.
/// The outer two are 1.0 mrad apart, inside the default bound (1.414 mrad) and outside a bound
/// of 0.7 mrad. Under the tighter rule each outer channel must leave the other's family.
#[test]
fn narrow_compat_tests_the_other_pairs_at_the_bound_of_the_rule() {
    use super::super::{DirectionMatch, context::narrow_compat};
    use crate::optics::raytracer::NUM_CHANNELS;

    let mut dirs = [None; NUM_CHANNELS];
    let mut hero_match = [false; NUM_CHANNELS];
    for (channel, mrad) in [(0_usize, 0.0_f32), (1, 0.5), (2, 1.0)] {
        dirs[channel] = Some(off_axis(mrad));
        hero_match[channel] = true;
    }
    let tight = DirectionMatch::Tolerance(0.7e-3 * 0.7e-3);

    let mut compat = [u8::MAX; NUM_CHANNELS];
    narrow_compat(&mut compat, &dirs, 1, hero_match, tight);
    assert_eq!(
        compat[0] & 0b100,
        0,
        "channel 2 left the family of channel 0"
    );
    assert_eq!(
        compat[2] & 0b001,
        0,
        "channel 0 left the family of channel 2"
    );
    assert_eq!(
        compat[0] & 0b011,
        0b011,
        "channel 0 keeps itself and the hero"
    );
    assert_eq!(compat[1] & 0b111, 0b111, "the hero keeps both neighbours");

    let mut compat = [u8::MAX; NUM_CHANNELS];
    narrow_compat(&mut compat, &dirs, 1, hero_match, DirectionMatch::default());
    assert_eq!(
        compat[0] & 0b111,
        0b111,
        "all three share a family at the default bound"
    );
    assert_eq!(
        compat[2] & 0b111,
        0b111,
        "all three share a family at the default bound"
    );
}
