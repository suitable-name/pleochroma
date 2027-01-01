//! What a tier edit and a pan of the picture must have moved to count.

use pleochroma_cut_core::{mirror_indices, rotate_indices};

/// How far apart two positions may stand and still be the same tooth.
const SAME_POSITION: f64 = 1e-4;

/// How far two positions stand apart on a wheel of `gear` teeth; the plain distance without a
/// wheel.
#[must_use]
pub const fn ring_distance(a: f64, b: f64, gear: f64) -> f64 {
    let diff = (a - b).abs();
    if gear > 0.0 {
        diff.min((gear - diff).abs())
    } else {
        diff
    }
}

/// Whether `after` is `before` plus exactly the positions of `orbit`, in any order.
#[must_use]
pub fn facet_added(before: &[f64], orbit: &[f64], after: &[f64], gear: f64) -> bool {
    if after.len() != before.len() + orbit.len() {
        return false;
    }
    let mut taken = vec![false; after.len()];
    before.iter().chain(orbit).all(|&wanted| {
        let found = after.iter().zip(&taken).position(|(&position, &used)| {
            !used && ring_distance(position, wanted, gear) < SAME_POSITION
        });
        if let Some(at) = found {
            taken[at] = true;
        }
        found.is_some()
    })
}

/// Whether a drag to the right moved the picture right and nowhere else.
#[must_use]
pub const fn panned_right(before: [f32; 2], after: [f32; 2]) -> bool {
    after[0] > before[0] && (after[1] - before[1]).abs() < 1e-6
}

/// The chip positions on a wheel of `gear` teeth, folded into `0..gear` and sorted.
///
/// A position a rounding error below the last tooth is tooth 0.
fn folded(positions: &[f64], gear: f64) -> Vec<f64> {
    let mut folded: Vec<f64> = positions
        .iter()
        .map(|position| {
            let turned = position.rem_euclid(gear);
            if gear - turned < 1e-3 { 0.0 } else { turned }
        })
        .collect();
    folded.sort_by(f64::total_cmp);
    folded
}

/// Whether two folded, sorted position lists are the same up to rounding.
fn same_positions(left: &[f64], right: &[f64]) -> bool {
    left.len() == right.len() && left.iter().zip(right).all(|(a, b)| (a - b).abs() < 1e-3)
}

/// Whether the chips `after` stand on the positions `expected` of a wheel of `gear` teeth.
///
/// A wheel without teeth and an empty set are never right.
fn positions_are(expected: &[f64], after: &[f32], gear: u32) -> bool {
    if gear == 0 || expected.is_empty() {
        return false;
    }
    let gear = f64::from(gear);
    let after = widened(after);
    same_positions(&folded(expected, gear), &folded(&after, gear))
}

/// The chip positions as the app's index arithmetic takes them.
fn widened(positions: &[f32]) -> Vec<f64> {
    positions.iter().map(|position| f64::from(*position)).collect()
}

/// Whether Rotate Up by `teeth` did what it says: every chip stands `teeth` further round a
/// wheel of `gear` teeth, and no chip came or went.
#[must_use]
pub fn rotation_applied(before: &[f32], after: &[f32], teeth: f64, gear: u32) -> bool {
    positions_are(&rotate_indices(&widened(before), teeth, gear), after, gear)
}

/// Whether Mirror put every facet at the reflection of its position about tooth 0, and no facet
/// came or went.
#[must_use]
pub fn mirror_applied(before: &[f32], after: &[f32], gear: u32) -> bool {
    positions_are(&mirror_indices(&widened(before), gear), after, gear)
}

#[cfg(test)]
mod tests {
    use super::{facet_added, mirror_applied, panned_right, ring_distance, rotation_applied};

    /// Rotate and Mirror are judged by the chip set they leave, not by "moved".
    #[test]
    fn rotate_and_mirror_are_judged_by_the_chips_they_leave() {
        let before = [6.0_f32, 12.0, 84.0];
        assert!(rotation_applied(&before, &[12.0, 18.0, 90.0], 6.0, 96));
        assert!(rotation_applied(&[90.0], &[0.0], 6.0, 96));
        assert!(!rotation_applied(&before, &[7.0, 13.0, 85.0], 6.0, 96));
        assert!(!rotation_applied(&before, &[12.0, 18.0], 6.0, 96));
        // 6, 12, 84 reflected on the wheel: 90, 84, 12.
        assert!(mirror_applied(&before, &[12.0, 84.0, 90.0], 96));
        assert!(!mirror_applied(&before, &[12.0, 18.0, 90.0], 96));
        assert!(!mirror_applied(&before, &[12.0, 84.0], 96));
    }

    #[test]
    fn mirror_is_judged_by_the_reflection_and_not_by_the_gaps() {
        let before = [6.0_f32, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0];
        let up = [18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0];
        assert!(mirror_applied(&before, &up, 96));
        let down = [90.0, 78.0, 66.0, 54.0, 42.0, 30.0, 18.0];
        assert!(mirror_applied(&before, &down, 96));
        let one_tooth = [7.0, 19.0, 31.0, 43.0, 55.0, 67.0, 79.0];
        assert!(!mirror_applied(&before, &one_tooth, 96));
        let thirteen_teeth = [19.0, 31.0, 43.0, 55.0, 67.0, 79.0, 91.0];
        assert!(!mirror_applied(&before, &thirteen_teeth, 96));
        assert!(!mirror_applied(&before, &before, 96));
        assert!(mirror_applied(&[6.0], &[90.0], 96));
        assert!(!mirror_applied(&[6.0], &[7.0], 96));
    }

    #[test]
    fn a_position_at_tooth_zero_is_the_same_from_both_sides() {
        assert!(rotation_applied(&[0.7], &[0.0], -0.7, 96));
        assert!(rotation_applied(&[95.0], &[0.0], 1.0, 96));
        assert!(rotation_applied(&[95.0], &[96.0], 1.0, 96));
        assert!(!rotation_applied(&[95.0], &[0.5], 1.0, 96));
        assert!(!rotation_applied(&[6.0], &[6.0], 0.0, 0));
        assert!(!rotation_applied(&[], &[], 1.0, 96));
        assert!(mirror_applied(&[0.0], &[0.0], 96));
        assert!(!mirror_applied(&[6.0], &[6.0], 0));
        assert!(!mirror_applied(&[], &[], 96));
    }


    /// Exactly the new orbit is added, and a pan to the right moves right only.
    #[test]
    fn an_added_facet_and_a_pan_are_judged_by_what_moved() {
        for (a, b, gear, expected) in [
            (95.5, 0.5, 96.0, 1.0),
            (3.0, 5.0, 96.0, 2.0),
            (3.0, 5.0, 0.0, 2.0),
            (0.0, 96.0, 96.0, 0.0),
        ] {
            let apart: f64 = ring_distance(a, b, gear);
            assert!((apart - expected).abs() < 1e-9, "{a} and {b} on {gear}: {apart}");
        }

        let before = [0.0, 24.0, 48.0, 72.0];
        let orbit = [12.0, 36.0, 60.0, 84.0];
        let full = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
        let shuffled = [84.0, 12.0, 96.0, 72.0, 36.0, 24.0, 60.0, 48.0];
        let short = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0];
        let wrong = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 85.0];
        let extra = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0, 90.0];
        let twice = [0.0, 12.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0];
        for (after, expected) in [
            (&full[..], true),
            (&shuffled[..], true),
            (&before[..], false),
            (&short[..], false),
            (&wrong[..], false),
            (&extra[..], false),
            (&twice[..], false),
        ] {
            assert_eq!(facet_added(&before, &orbit, after, 96.0), expected, "{after:?}");
        }
        assert!(facet_added(&before, &[], &before, 96.0));

        for (from, to, expected) in [
            ([0.0, 0.0], [0.1, 0.0], true),
            ([0.2, 0.0], [0.2, 0.0], false),
            ([0.2, 0.0], [0.1, 0.0], false),
            ([0.0, 0.0], [0.1, 0.01], false),
        ] {
            assert_eq!(panned_right(from, to), expected, "{from:?} to {to:?}");
        }
    }
}
