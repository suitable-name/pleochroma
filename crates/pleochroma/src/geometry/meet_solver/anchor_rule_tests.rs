//! Block assignment at the vertical cutoff and ratio-anchor precedence.

use super::{Block, MeetConstraint, MeetTierInput, apply_ratio_anchors, classify_blocks};

const OPEN: MeetConstraint = MeetConstraint::MeetExisting;

fn tier(angle_deg: f64, indices: &[f64], constraint: MeetConstraint) -> MeetTierInput {
    MeetTierInput {
        angle_deg,
        indices: indices.to_vec(),
        constraint,
        names: Vec::new(),
        pick: None,
    }
}

fn girdle(constraint: MeetConstraint) -> MeetTierInput {
    tier(90.0, &[0.0], constraint)
}

fn anchored(mast: f64) -> MeetConstraint {
    MeetConstraint::ScaleReference(mast)
}

/// Applies the ratios and returns the flags and every `(row, mast)` that changed.
fn apply(
    tiers: &mut [MeetTierInput],
    cw: Option<f64>,
    pw: Option<f64>,
) -> ((bool, bool), Vec<(usize, f64)>) {
    let before: Vec<MeetConstraint> = tiers.iter().map(|t| t.constraint.clone()).collect();
    let flags = apply_ratio_anchors(tiers, cw, pw);
    let changed = tiers
        .iter()
        .zip(&before)
        .enumerate()
        .filter(|(_, (after, before))| after.constraint != **before)
        .map(|(row, (after, _))| match after.constraint {
            MeetConstraint::ScaleReference(mast) => (row, mast),
            _ => panic!("row {row} changed to something else than an anchor"),
        })
        .collect();
    (flags, changed)
}

fn assert_changed(changed: &[(usize, f64)], expected: &[(usize, f64)]) {
    assert_eq!(changed.len(), expected.len(), "{changed:?}");
    for (&(row, mast), &(want_row, want)) in changed.iter().zip(expected) {
        assert_eq!(row, want_row, "{changed:?}");
        assert!((mast - want).abs() <= 1e-15, "row {row}: {mast} vs {want}");
    }
}

/// A tier is girdle when the vertical component `|cos(angle)|` is at most `1e-6`, on
/// both signs, and a signed zero decides the side of a flat end. Fails when the cutoff moves
/// across one of the two near-vertical pairs or `-0.0` is read as the table.
#[test]
fn blocks_follow_the_sign_and_the_vertical_cutoff() {
    // 1e-6 of vertical component is 5.73e-5 degrees from vertical.
    let near = 90.0 - 5e-5;
    let past = 90.0 - 6e-5;
    let component = |angle: f64| (90.0 - angle).to_radians().sin();
    assert!(component(near) < 1e-6 && component(past) > 1e-6);
    let table = [
        (0.0, Block::Crown),
        (-0.0, Block::Pavilion),
        (45.0, Block::Crown),
        (-45.0, Block::Pavilion),
        (90.0, Block::Girdle),
        (-90.0, Block::Girdle),
        (near, Block::Girdle),
        (-near, Block::Girdle),
        (past, Block::Crown),
        (-past, Block::Pavilion),
    ];
    let tiers: Vec<MeetTierInput> = table
        .iter()
        .map(|&(angle, _)| tier(angle, &[], OPEN))
        .collect();
    let blocks = classify_blocks(&tiers);
    for (&(angle, expected), block) in table.iter().zip(blocks) {
        assert_eq!(block, expected, "angle {angle}");
    }
}

/// With girdle radius 2 (the smallest stated one, in either row order) a flat end is
/// `ratio * 4` and a second application changes nothing. Fails when the first radius is taken
/// instead of the smallest, or a later call overwrites an anchor.
#[test]
fn flat_ends_scale_with_their_ratio_and_the_smallest_girdle_once() {
    for radii in [[3.0, 2.0], [2.0, 3.0]] {
        for (cw, pw) in [(0.25, 0.5), (0.5, 0.25)] {
            let mut tiers = vec![
                girdle(anchored(radii[0])),
                girdle(anchored(radii[1])),
                tier(30.0, &[0.0], OPEN),
                tier(0.0, &[], OPEN),
                tier(-30.0, &[0.0], OPEN),
                tier(-0.0, &[], OPEN),
            ];
            let (flags, changed) = apply(&mut tiers, Some(cw), Some(pw));
            assert_eq!(flags, (true, true));
            assert_changed(&changed, &[(3, cw * 4.0), (5, pw * 4.0)]);
            let (flags, changed) = apply(&mut tiers, Some(cw), Some(pw));
            assert_eq!(flags, (false, false), "both blocks are anchored now");
            assert_changed(&changed, &[]);
        }
    }
}

/// Without a flat end the first sloped tier is pinned to `sin(30) * 2 = 1` whatever
/// the ratio. Fails when the sloped projection uses the ratio.
#[test]
fn a_sloped_first_tier_ignores_the_ratio() {
    for ratio in [0.25, 0.5] {
        let mut tiers = vec![
            girdle(anchored(2.0)),
            tier(30.0, &[0.0], OPEN),
            tier(30.0, &[1.0], OPEN),
            tier(-30.0, &[0.0], OPEN),
        ];
        let (flags, changed) = apply(&mut tiers, Some(ratio), Some(ratio));
        assert_eq!(flags, (true, true));
        assert_changed(&changed, &[(1, 1.0), (3, 1.0)]);
    }
}

/// A flat row with several index instances is not the explicit end, wherever it stands
/// in the block, and a block with nothing else stays unanchored. Fails when such a row is
/// taken as the flat end, or is pinned at `sin(0) * radius = 0` because it comes first.
#[test]
fn a_multi_index_flat_row_is_never_the_anchored_end() {
    let flat = || tier(0.0, &[0.0, 1.0], OPEN);
    let mut after = vec![girdle(anchored(2.0)), tier(30.0, &[0.0], OPEN), flat()];
    let (flags, changed) = apply(&mut after, Some(0.25), None);
    assert_eq!(flags, (true, false));
    assert_changed(&changed, &[(1, 1.0)]);

    let mut first = vec![girdle(anchored(2.0)), flat(), tier(30.0, &[0.0], OPEN)];
    let (flags, changed) = apply(&mut first, Some(0.25), None);
    assert_eq!(flags, (true, false));
    assert_changed(&changed, &[(2, 1.0)]);

    let mut alone = vec![girdle(anchored(2.0)), flat()];
    let (flags, changed) = apply(&mut alone, Some(0.25), None);
    assert_eq!(flags, (false, false));
    assert_changed(&changed, &[]);
}

/// Absent and unanchored girdles fall back to radius 1, only the first unanchored
/// girdle is pinned, and a missing side or ratio anchors nothing.
#[test]
fn absent_girdles_sides_and_ratios_change_only_what_they_name() {
    let mut without = vec![tier(30.0, &[0.0], OPEN)];
    let (flags, changed) = apply(&mut without, Some(0.25), Some(0.25));
    assert_eq!(flags, (true, false), "there is no pavilion");
    assert_changed(&changed, &[(0, 0.5)]);

    let mut open = vec![tier(0.0, &[], OPEN), girdle(OPEN), girdle(OPEN)];
    let (flags, changed) = apply(&mut open, Some(0.25), None);
    assert_eq!(flags, (true, false));
    assert_changed(&changed, &[(0, 0.5), (1, 1.0)]);

    let mut silent = vec![tier(30.0, &[0.0], OPEN), tier(-30.0, &[0.0], OPEN)];
    let (flags, changed) = apply(&mut silent, None, None);
    assert_eq!(flags, (false, false));
    assert_changed(&changed, &[]);
}

/// An explicit zero anchor is a stated value and is never overwritten.
#[test]
fn a_zero_anchor_is_kept() {
    let mut tiers = vec![
        girdle(anchored(0.0)),
        tier(0.0, &[], anchored(0.0)),
        tier(-30.0, &[0.0], OPEN),
    ];
    let (flags, changed) = apply(&mut tiers, Some(0.25), None);
    assert_eq!(flags, (false, false));
    assert_changed(&changed, &[]);
    assert_eq!(tiers[0].constraint, anchored(0.0));
    assert_eq!(tiers[1].constraint, anchored(0.0));
}
