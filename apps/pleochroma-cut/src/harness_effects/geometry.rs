//! Whether a rebuilt tier is the original one, and how a tier reads in the report.
//!
//! Plain rules about two lists of numbers, for tests and for the harness only.

use pleochroma_editor::guide::same_index_set;

/// One flat tier's geometry, signed as the design stores it.
#[derive(Clone, Debug, PartialEq)]
pub struct GeometryTier {
    /// The signed angle in degrees (`-0` is a culet, `+0` a table).
    pub angle_deg: f64,
    /// The raw index positions as stored.
    pub indices: Vec<f64>,
}

/// How far a rebuilt tier's angle may sit from the original's and still be the same cut.
///
/// The lesson prints an angle with at most four decimals (`build_text::angle_text`), so the typed
/// value is off by at most half a unit of the fourth decimal; the rest absorbs float noise.
const GEOMETRY_ANGLE_TOL_DEG: f64 = 0.5e-4 + 1e-9;
/// An angle this close to zero is a table or a culet.
const ZERO_ANGLE_EPSILON: f64 = 1e-9;
/// An angle at least this steep is a girdle.
const GIRDLE_MIN_ANGLE_DEG: f64 = 90.0 - 1e-6;

/// Whether a blank Indices field and a lone `0` mean the same cut at this angle: true for a
/// table, a culet and a girdle.
const fn blank_equals_zero(angle_deg: f64) -> bool {
    angle_deg.abs() < ZERO_ANGLE_EPSILON || angle_deg.abs() >= GIRDLE_MIN_ANGLE_DEG
}

/// The index list with a blank one read as the lone `0` it stands for.
fn blank_as_zero(indices: &[f64]) -> Vec<f64> {
    if indices.is_empty() {
        vec![0.0]
    } else {
        indices.to_vec()
    }
}

/// Whether two angles name the same side of zero: a culet (`-0`) is not a table (`+0`).
fn same_zero_side(a: f64, b: f64) -> bool {
    if a.abs() < ZERO_ANGLE_EPSILON && b.abs() < ZERO_ANGLE_EPSILON {
        a.is_sign_negative() == b.is_sign_negative()
    } else {
        true
    }
}

/// Whether `actual` and `expected` are the same index positions on a gear of `gear` teeth.
fn same_indices(angle_deg: f64, actual: &[f64], expected: &[f64], gear: f64) -> bool {
    if blank_equals_zero(angle_deg) {
        same_index_set(&blank_as_zero(actual), &blank_as_zero(expected), gear)
    } else if expected.is_empty() {
        actual.is_empty()
    } else {
        same_index_set(actual, expected, gear)
    }
}

/// Whether the built tier `have` is the original tier `wanted`.
///
/// That takes the same signed angle (within the typed four-decimal rounding), the same side of
/// zero and the same index positions on the gear (a ring closes modulo the gear, so 96 reads as
/// 0 on a 96-tooth gear, and a blank field on a table, culet or girdle reads as the lone 0).
#[must_use]
pub fn same_geometry(have: &GeometryTier, wanted: &GeometryTier, gear: f64) -> bool {
    (have.angle_deg - wanted.angle_deg).abs() <= GEOMETRY_ANGLE_TOL_DEG
        && same_zero_side(have.angle_deg, wanted.angle_deg)
        && same_indices(wanted.angle_deg, &have.indices, &wanted.indices, gear)
}

/// `value` with `decimals` decimals, without trailing zeros and without a trailing point.
fn exact(value: f64, decimals: usize) -> String {
    let text = format!("{value:.decimals$}");
    if text.contains('.') {
        text.trim_end_matches('0').trim_end_matches('.').to_owned()
    } else {
        text
    }
}

/// One tier's geometry as comparable text for the report: the signed angle and the sorted index
/// positions.
///
/// The angle has up to 5 decimals and a position up to 6, so two tiers that [`same_geometry`]
/// tells apart by angle or by position have different labels.
#[must_use]
pub fn geometry_label(tier: &GeometryTier) -> String {
    let mut indices = tier.indices.clone();
    indices.sort_by(f64::total_cmp);
    let listed: Vec<String> = indices.iter().map(|&at| exact(at, 6)).collect();
    format!("{}|{}", exact(tier.angle_deg, 5), listed.join(" "))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tier(angle_deg: f64, indices: &[f64]) -> GeometryTier {
        GeometryTier {
            angle_deg,
            indices: indices.to_vec(),
        }
    }

    #[test]
    fn signed_angles_must_match_both_value_and_side() {
        assert!(same_geometry(
            &tier(-40.0, &[4.0, 12.0]),
            &tier(-40.0, &[4.0, 12.0]),
            96.0
        ));
        assert!(!same_geometry(
            &tier(40.0, &[4.0, 12.0]),
            &tier(-40.0, &[4.0, 12.0]),
            96.0
        ));
        assert!(!same_geometry(&tier(0.0, &[]), &tier(-0.0, &[]), 96.0));
        assert!(same_geometry(&tier(-0.0, &[]), &tier(-0.0, &[0.0]), 96.0));
    }

    #[test]
    fn typed_four_decimal_angle_rounding_is_accepted() {
        let cases = [
            (29.7395, 29.73954, true),
            // Exactly half a unit of the fourth decimal.
            (29.7395, 29.73955, true),
            (29.7395, 29.73956, false),
            (29.7395, 29.7396, false),
            (29.739, 29.742, false),
            (-40.0, 40.0, false),
        ];
        for (have, wanted, same) in cases {
            assert_eq!(
                same_geometry(&tier(have, &[26.0, 70.0]), &tier(wanted, &[26.0, 70.0]), 96.0),
                same,
                "{have} against {wanted}"
            );
        }
    }

    #[test]
    fn tiers_that_differ_have_different_labels() {
        let pairs = [
            (tier(41.7003, &[4.0]), tier(41.7, &[4.0])),
            (tier(29.7395, &[4.0]), tier(29.7396, &[4.0])),
            (tier(41.7, &[4.0]), tier(41.7, &[4.0004])),
        ];
        for (have, wanted) in pairs {
            assert!(!same_geometry(&have, &wanted, 96.0), "{have:?} {wanted:?}");
            assert_ne!(geometry_label(&have), geometry_label(&wanted));
        }
        assert_eq!(geometry_label(&tier(41.7003, &[12.5, 0.0])), "41.7003|0 12.5");
        assert_eq!(geometry_label(&tier(-0.0, &[])), "-0|");
        assert_eq!(geometry_label(&tier(0.0, &[])), "0|");
        assert_eq!(geometry_label(&tier(90.0, &[96.0])), "90|96");
    }

    #[test]
    fn index_sets_close_modulo_the_gear_and_treat_blank_as_zero_on_flat_and_girdle_tiers() {
        assert!(same_geometry(
            &tier(10.0, &[0.0, 16.0, 32.0]),
            &tier(10.0, &[16.0, 32.0, 96.0]),
            96.0
        ));
        assert!(!same_geometry(
            &tier(10.0, &[16.0, 32.0]),
            &tier(10.0, &[16.0, 32.0, 96.0]),
            96.0
        ));
        assert!(same_geometry(&tier(0.0, &[]), &tier(0.0, &[96.0]), 96.0));
        assert!(same_geometry(
            &tier(-90.0, &[0.0]),
            &tier(-90.0, &[80.0]),
            80.0
        ));
        assert!(!same_geometry(&tier(34.5, &[]), &tier(34.5, &[0.0]), 96.0));
    }
}
