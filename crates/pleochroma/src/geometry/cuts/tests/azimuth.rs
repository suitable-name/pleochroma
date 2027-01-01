//! [`StandardGemCuts::index_to_azimuth`] coverage.
//!
//! It checks bit-identical agreement
//! with the plain `2*pi*index/gear_teeth` formula at a zero reference angle,
//! additivity of a nonzero reference angle, and [`StandardGemCuts::from_asc_schedule`]'s
//! use of it end to end.

use std::f32::consts::PI;

use glam::Vec3;
use pleochroma_formats::asc::{AscSchedule, AscTier};

use crate::{
    cast::f64_to_f32,
    geometry::{cuts::StandardGemCuts, plane::GpuFacetPlane},
};

/// Asserts `got` is within one unit in the last place of `want` (both non-negative, so
/// the bit patterns order like the values).
fn assert_within_one_ulp(got: f32, want: f32, what: &str) {
    let distance = got.to_bits().abs_diff(want.to_bits());
    assert!(
        distance <= 1,
        "{what}: got {got} ({:#010x}), expected {want} ({:#010x}), {distance} ULP apart",
        got.to_bits(),
        want.to_bits()
    );
}

/// `index_to_azimuth` maps tooth `index` of a `gear_teeth` wheel to the angle
/// `2*pi*(index + reference) / gear_teeth`. Expectations are written as exact turn
/// fractions, not by repeating the formula:
///
/// - `(0, 96)` is the zero turn: `0`.
/// - `(24, 96)` is `24/96 = 1/4` turn: `pi/2`.
/// - `(48, 96)` is `1/2` turn: `pi`.
/// - `(1, 8)` is `1/8` turn: `pi/4`.
///
/// All index offsets are zero. `pi/2`, `pi` and `pi/4` are the `f32` constants
/// (exact power-of-two scalings of `f32` pi); the computed value may differ from them
/// by the rounding of the multiply and divide, hence a 1-ULP tolerance.
#[test]
fn index_to_azimuth_zero_index_offset_gives_exact_turn_fractions() {
    assert_eq!(StandardGemCuts::index_to_azimuth(0.0, 96.0, 0.0), 0.0);
    assert_within_one_ulp(
        StandardGemCuts::index_to_azimuth(24.0, 96.0, 0.0),
        std::f32::consts::FRAC_PI_2,
        "24/96 turn",
    );
    assert_within_one_ulp(
        StandardGemCuts::index_to_azimuth(48.0, 96.0, 0.0),
        PI,
        "48/96 turn",
    );
    assert_within_one_ulp(
        StandardGemCuts::index_to_azimuth(1.0, 8.0, 0.0),
        std::f32::consts::FRAC_PI_4,
        "1/8 turn",
    );
}

/// A nonzero index offset adds to the index before the turn fraction is taken:
/// index 12 with offset 6 on a 96-tooth wheel is tooth 18, i.e. `18/96 = 3/16` turn,
/// which is `2*pi*3/16 = 3*pi/8 = 1.178_097_245...` rad (1-ULP tolerance for `f32`
/// rounding of the literal and of the computation).
#[test]
fn index_to_azimuth_nonzero_index_offset_offsets_the_turn_fraction() {
    assert_within_one_ulp(
        StandardGemCuts::index_to_azimuth(12.0, 96.0, 6.0),
        1.178_097_2,
        "(12 + 6)/96 turn",
    );
}

/// The mapping does not reduce modulo a turn: tooth 96 of a 96-tooth wheel is the full
/// turn `2*pi` (not `0`), which points in the same direction as tooth 0 (`cos == 1`).
#[test]
fn index_to_azimuth_full_turn_is_two_pi() {
    let full = StandardGemCuts::index_to_azimuth(96.0, 96.0, 0.0);
    assert_within_one_ulp(full, 2.0 * PI, "96/96 turn");
    assert!(
        (full.cos() - 1.0).abs() < 1e-6,
        "cos of a full turn: {}",
        full.cos()
    );
}

/// A nonzero index offset is a pure additive offset on the raw index,
/// not a rescale or a sign flip: shifting every index in a set by `k` and
/// leaving the index offset at zero must land on the same azimuth as
/// leaving the index alone and setting the index offset to `k` (both
/// in tooth units, per the function's doc comment).
#[test]
fn index_to_azimuth_index_offset_is_additive_on_the_index() {
    let gear_teeth = 96.0f32;
    for &(index, index_offset) in &[(0.0, 48.0), (5.0, 20.0), (84.0, -6.0)] {
        let via_index_offset = StandardGemCuts::index_to_azimuth(index, gear_teeth, index_offset);
        let via_shifted_index =
            StandardGemCuts::index_to_azimuth(index + index_offset, gear_teeth, 0.0);
        assert!(
            (via_index_offset - via_shifted_index).abs() < 1e-6,
            "index {index}, index offset {index_offset}"
        );
    }
}

/// At `gear_index_offset == 0.0`, `from_asc_schedule` maps each index to the plain
/// `2*pi*index/gear_teeth_abs()` azimuth bit for bit, so existing scenes do not move.
#[test]
fn from_asc_schedule_zero_index_offset_reproduces_the_previous_mapping_bit_for_bit() {
    let gear_teeth = 96.0f32;
    let mast = 0.6f64;
    let indices = vec![3.0, 17.0, 55.0, 90.0];
    let schedule = AscSchedule {
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        refractive_index: 1.0,
        tiers: vec![AscTier::new(-41.0, mast, "", indices.clone())],
        ..Default::default()
    };
    let planes = StandardGemCuts::from_asc_schedule(&schedule);
    assert_eq!(planes.len(), indices.len());

    let theta = 41.0f32.to_radians();
    // GpuFacetPlane stores f32; the mast is a small distance.
    let d = -f64_to_f32(mast.abs());
    for (&idx, plane) in indices.iter().zip(&planes) {
        // The pre-fix formula worked in f32; an index is a small whole number.
        let phi = 2.0 * PI * f64_to_f32(idx) / gear_teeth; // plain index-to-azimuth formula
        let expected = GpuFacetPlane::new(
            Vec3::new(
                theta.sin() * phi.cos(),
                -theta.cos(),
                theta.sin() * phi.sin(),
            ),
            d,
        );
        assert_eq!(*plane, expected, "index {idx}");
    }
}

/// An asymmetric index set (so a mirror-transform bug would show) with a nonzero
/// index offset of `gear_teeth / 2` maps to the expected azimuths.
#[test]
fn from_asc_schedule_asymmetric_indices_map_to_expected_azimuths_with_index_offset() {
    let gear_teeth = 96.0f32;
    let index_offset = 48.0f64; // gear_teeth / 2, a common real value
    let mast = 0.6f64;
    // Asymmetric under i -> 96 - i: the mirrored indices 91, 76 and 49 are not in the set.
    let indices = vec![5.0, 20.0, 47.0];
    let schedule = AscSchedule {
        gear_teeth: 96,
        gear_index_offset: index_offset,
        symmetry_order: 1,
        refractive_index: 1.0,
        tiers: vec![AscTier::new(40.0, mast, "", indices.clone())],
        ..Default::default()
    };
    let planes = StandardGemCuts::from_asc_schedule(&schedule);
    assert_eq!(planes.len(), indices.len());

    let theta = 40.0f32.to_radians();
    for (&idx, plane) in indices.iter().zip(&planes) {
        // The planes are f32; an index and an index offset are small numbers.
        let phi = 2.0 * PI * (f64_to_f32(idx) + f64_to_f32(index_offset)) / gear_teeth;
        let expected = [
            theta.sin() * phi.cos(),
            theta.cos(),
            theta.sin() * phi.sin(),
        ];
        for (component, &value) in plane.normal.iter().zip(expected.iter()) {
            assert!(
                (component - value).abs() < 1e-5,
                "index {idx}: got {component}, expected {value}"
            );
        }
    }
}

/// A tier with indices spaced evenly around the wheel (8-fold symmetric) is rotated
/// as one rigid set by a nonzero index offset, never distorted per facet.
#[test]
fn from_asc_schedule_symmetric_design_is_globally_rotated_by_index_offset() {
    let gear_teeth = 96.0f32;
    let mast = 0.59f64;
    let indices = vec![0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    // Deliberately not a multiple of gear/8 (the set's own symmetry step),
    // so the rotated plane set is genuinely distinct from the base one
    // rather than mapping onto itself.
    let index_offset = 6.0f64;

    let base = AscSchedule {
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 8,
        refractive_index: 1.0,
        tiers: vec![AscTier::new(34.5, mast, "", indices.clone())],
        ..Default::default()
    };
    let mut rotated = base.clone();
    rotated.gear_index_offset = index_offset;

    let planes_base = StandardGemCuts::from_asc_schedule(&base);
    let planes_rotated = StandardGemCuts::from_asc_schedule(&rotated);
    assert_eq!(planes_base.len(), planes_rotated.len());
    assert_eq!(planes_base.len(), indices.len());

    // The planes are f32; the index offset is a small number of teeth.
    let delta = 2.0 * PI * f64_to_f32(index_offset) / gear_teeth;
    let (sin_delta, cos_delta) = (delta.sin(), delta.cos());
    for base_plane in &planes_base {
        let n = base_plane.normal;
        let rotated_normal = [
            n[0].mul_add(cos_delta, -(n[2] * sin_delta)),
            n[1],
            n[0].mul_add(sin_delta, n[2] * cos_delta),
        ];
        let matches_one = planes_rotated.iter().any(|p| {
            (p.normal[0] - rotated_normal[0]).abs() < 1e-5
                && (p.normal[1] - rotated_normal[1]).abs() < 1e-5
                && (p.normal[2] - rotated_normal[2]).abs() < 1e-5
                && (p.d - base_plane.d).abs() < 1e-5
        });
        assert!(
            matches_one,
            "base normal {n:?} rotated by {delta} rad must reappear in the \
             index-offset-shifted schedule's plane set"
        );
    }
}

#[test]
fn checked_azimuth_matches_exact_integer_modular_reduction() {
    use crate::geometry::cuts::{GearAngleError, MAX_GEAR_TEETH};

    let largest = (1_i64 << 52) - 1;
    for teeth in [1_u32, 8, 96, MAX_GEAR_TEETH] {
        let wheel = i64::from(teeth);
        for index in [-largest, -wheel, -1, 0, 1, wheel, largest] {
            for offset in [-largest, -wheel, 0, wheel, largest] {
                let residue =
                    (index.rem_euclid(wheel) + offset.rem_euclid(wheel)).rem_euclid(wheel);
                let reference = std::f64::consts::TAU * (residue as f64 / f64::from(teeth));
                let actual =
                    StandardGemCuts::try_index_to_azimuth(index as f64, teeth, offset as f64)
                        .expect("resolvable integer positions");
                assert_eq!(
                    actual,
                    f64_to_f32(reference),
                    "{index} {offset} gear {teeth}"
                );
            }
        }
    }
    assert_eq!(
        StandardGemCuts::try_index_to_azimuth(1e38, 96, 0.0),
        Err(GearAngleError::IndexPrecision),
    );
    assert_eq!(
        StandardGemCuts::try_index_to_azimuth(0.0, 0, 0.0),
        Err(GearAngleError::ToothCount { teeth: 0 }),
    );
    assert_eq!(
        StandardGemCuts::try_index_to_azimuth(0.0, 96, f64::INFINITY),
        Err(GearAngleError::NonFiniteIndex),
    );
}

#[test]
fn asc_azimuth_preserves_offset_cancellation_and_rejects_bad_planes() {
    use crate::geometry::cuts::{AscPlaneError, GearAngleError};

    let ordinary = AscSchedule {
        gear_teeth: 96,
        gear_index_offset: -2.0,
        tiers: vec![AscTier::new(-41.0, 0.6, "", vec![2.125, 12.0, 36.0])],
        ..Default::default()
    };
    let expected =
        StandardGemCuts::try_from_asc_schedule(&ordinary).expect("small indexed schedule");
    assert_eq!(expected, StandardGemCuts::from_asc_schedule(&ordinary));
    let mut large = ordinary.clone();
    let shift = f64::from(96) * 2.0_f64.powi(24);
    large.gear_index_offset -= shift;
    large.tiers[0]
        .indices
        .iter_mut()
        .for_each(|index| *index += shift);
    assert_eq!(
        StandardGemCuts::try_from_asc_schedule(&large).unwrap(),
        expected
    );

    let mut bad = ordinary;
    bad.tiers[0].indices[1] = -1e38;
    assert!(matches!(
        StandardGemCuts::try_from_asc_schedule(&bad),
        Err(AscPlaneError::Gear(GearAngleError::IndexPrecision)),
    ));
    assert_eq!(
        StandardGemCuts::from_asc_schedule(&bad),
        [] as [GpuFacetPlane; 0]
    );
    bad.tiers[0].indices[1] = 12.0;
    bad.tiers[0].angle_deg = f64::MAX;
    assert!(matches!(
        StandardGemCuts::try_from_asc_schedule(&bad),
        Err(AscPlaneError::Coefficients { tier: 0 }),
    ));
    bad.tiers[0].angle_deg = 41.0;
    bad.tiers[0].mast = f64::MAX;
    assert!(matches!(
        StandardGemCuts::try_from_asc_schedule(&bad),
        Err(AscPlaneError::Coefficients { tier: 0 }),
    ));
}
