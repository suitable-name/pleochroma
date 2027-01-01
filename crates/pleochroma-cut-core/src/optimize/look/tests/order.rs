//! Row order: the equal-angle threshold, inversions by tier identity and the list cap.

use super::*;

const PAIR: [Zone; 2] = [Zone::Crown, Zone::Crown];

/// `(steeper, shallower)` of each swap.
fn identities(swaps: &[OrderSwap]) -> Vec<(usize, usize)> {
    swaps
        .iter()
        .map(|swap| (swap.steeper, swap.shallower))
        .collect()
}

/// Fails when a gap of exactly the equal angle counts as strict,
/// or the crossing limit of an equal pair is exclusive.
#[test]
fn a_gap_of_exactly_the_equal_angle_is_equal_and_may_cross_by_exactly_as_much() {
    let before = [0.0, EQUAL_ANGLE_DEG];
    let at = order_swaps(&PAIR, &before, &[EQUAL_ANGLE_DEG, 0.0]);
    assert_eq!(identities(&at), []);
    let past = order_swaps(&PAIR, &before, &[0.0625, 0.0]);
    assert_eq!(identities(&past), [(1, 0)]);
    assert_eq!(past[0].inversion_deg.to_bits(), 0.0625_f64.to_bits());
}

/// Fails when a strict pair may tie, or an equal pair may not.
#[test]
fn a_strict_pair_may_not_collapse_to_a_tie_but_an_equal_pair_may() {
    let strict = order_swaps(&PAIR, &[0.0, 0.0625], &[0.0, 0.0]);
    assert_eq!(identities(&strict), [(1, 0)]);
    assert_eq!(strict[0].inversion_deg.to_bits(), 0.0_f64.to_bits());
    let apart = order_swaps(&PAIR, &[0.0, 0.0625], &[0.0, 1.0 / 1_048_576.0]);
    assert_eq!(identities(&apart), []);
    let equal = order_swaps(&PAIR, &[0.0, 0.03125], &[0.0, 0.0]);
    assert_eq!(identities(&equal), []);
}

/// Fails when a comparison with a value that is not a number passes.
#[test]
fn an_angle_that_is_not_a_number_fails_strict_and_equal_pairs() {
    for before in [[0.0, 1.0], [1.0, 1.0]] {
        let swaps = order_swaps(&PAIR, &before, &[f64::NAN, 1.0]);
        assert_eq!(swaps.len(), 1, "{before:?}");
        assert!(swaps[0].inversion_deg.is_nan());
        assert_eq!(order_swaps(&PAIR, &before, &before), [], "control");
    }
}

/// The angles of `design` replaced by `angles`.
fn turned(design: &Design, angles: &[f64]) -> Design {
    let mut turned = design.clone();
    for (tier, &angle_deg) in turned.tiers.iter_mut().zip(angles) {
        tier.angle_deg = angle_deg;
    }
    turned
}

/// The full report of `after` against the look of `before`, with `rings` on both.
fn reported(
    before: &Design,
    after: &Design,
    rings: &[(usize, Vec<DVec3>)],
    guard: &LookGuard,
) -> LookReport {
    let look = measured(before, rings);
    look.report(
        guard,
        after,
        &solved_of(after),
        None,
        &mesh_of(after, rings),
        None,
    )
}

const ORDERED: LookGuard = LookGuard {
    share_tolerance: 0.25,
    share_floor: 0.015_625,
    keep_row_order: true,
    share_view: ShareView::TopView,
};

/// Fails when signed angles are compared: the steeper pavilion row
/// has the more negative angle.
#[test]
fn pavilion_rows_are_ordered_by_magnitude_not_by_signed_angle() {
    let design = design_of(&[(-40.0, 0.0), (-42.0, 24.0)]);
    let crossed = reported(&design, &turned(&design, &[-43.0, -42.0]), &[], &ORDERED);
    assert_eq!(identities(&crossed.order_swaps), [(1, 0)]);
    assert!((crossed.order_swaps[0].inversion_deg - 1.0).abs() < 1e-12);
    let kept = reported(&design, &turned(&design, &[-39.0, -42.0]), &[], &ORDERED);
    assert_eq!(identities(&kept.order_swaps), []);
}

/// Fails when the list is not sorted by inversion, ties lose their
/// tier order, or more than eight swaps are listed. Five rows are reversed: ten pairs.
#[test]
fn a_long_list_is_sorted_by_inversion_and_capped() {
    let design = design_of(&[
        (20.0, 0.0),
        (22.0, 12.0),
        (24.0, 24.0),
        (26.0, 36.0),
        (28.0, 48.0),
    ]);
    let report = reported(
        &design,
        &turned(&design, &[28.0, 26.0, 24.0, 22.0, 20.0]),
        &[],
        &ORDERED,
    );
    assert!(!report.kept);
    assert_eq!(
        identities(&report.order_swaps),
        [
            (4, 0),
            (3, 0),
            (4, 1),
            (2, 0),
            (3, 1),
            (4, 2),
            (1, 0),
            (2, 1)
        ]
    );
    let sizes: Vec<f64> = report
        .order_swaps
        .iter()
        .map(|swap| swap.inversion_deg)
        .collect();
    assert_eq!(sizes, [8.0, 6.0, 6.0, 4.0, 4.0, 4.0, 2.0, 2.0]);
}

/// Fails when the disabled option still gates, or a zone other than
/// the inverted one is judged. The shares are the same before and after, so only the order
/// option decides.
#[test]
fn turning_row_order_off_changes_only_the_verdict_of_a_real_inversion() {
    let design = design_of(&[(30.0, 0.0), (40.0, 24.0), (-40.0, 48.0), (90.0, 72.0)]);
    let rings: Vec<(usize, Vec<DVec3>)> = (0..4).map(|tier| (tier, flat(1.0))).collect();
    let free = LookGuard {
        keep_row_order: false,
        ..ORDERED
    };
    let inverted = turned(&design, &[41.0, 40.0, -40.0, 90.0]);
    // A crown row past a pavilion or girdle row is no inversion.
    let across = turned(&design, &[30.0, 89.0, -20.0, 90.0]);
    let look = measured(&design, &rings);
    for (after, ordered_passes) in [(&inverted, false), (&across, true)] {
        let mesh = mesh_of(after, &rings);
        let solved = solved_of(after);
        assert_eq!(
            look.kept_fast(&ORDERED, after, &solved, &[], &mesh),
            ordered_passes
        );
        assert!(look.kept_fast(&free, after, &solved, &[], &mesh));
    }
    let with = reported(&design, &inverted, &rings, &ORDERED);
    let without = reported(&design, &inverted, &rings, &free);
    assert_eq!(identities(&with.order_swaps), [(1, 0)]);
    assert!(!with.kept && !with.shares_and_order_kept());
    assert_eq!(identities(&without.order_swaps), []);
    assert!(without.kept);
    assert_eq!(with.largest_share_change, without.largest_share_change);
}
