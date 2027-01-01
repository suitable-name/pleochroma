//! Proportion limits: presence, sign, the bound itself and the worst violation, and the full
//! report beside the fast gate.

use super::*;

/// All figures zero, so a figure of exactly the limit gives a change of exactly the limit.
const ZERO: ShapeMeasures = ShapeMeasures {
    aspect: 0.0,
    table_percent: Some(0.0),
    crown: Some(0.0),
    pavilion: Some(0.0),
    girdle: Some(0.0),
};

/// The keep-look bounds, written out: aspect 0.05, table 5 points, depths 0.05, girdle 0.02,
/// meets 0.05.
const LIMITS: [(ShapeLimitKind, f64); 5] = [
    (ShapeLimitKind::Aspect, 0.05),
    (ShapeLimitKind::Table, 5.0),
    (ShapeLimitKind::Crown, 0.05),
    (ShapeLimitKind::Pavilion, 0.05),
    (ShapeLimitKind::Girdle, 0.02),
];

/// `ZERO` with one figure set; an absent figure is `None` (the aspect is always present).
fn with(kind: ShapeLimitKind, value: Option<f64>) -> ShapeMeasures {
    let mut shape = ZERO;
    match kind {
        ShapeLimitKind::Aspect => shape.aspect = value.expect("the aspect is always measured"),
        ShapeLimitKind::Table => shape.table_percent = value,
        ShapeLimitKind::Crown => shape.crown = value,
        ShapeLimitKind::Pavilion => shape.pavilion = value,
        ShapeLimitKind::Girdle => shape.girdle = value,
        ShapeLimitKind::MeetMovement => unreachable!("not a measure"),
    }
    shape
}

fn assert_hit(
    before: &ShapeMeasures,
    now: &ShapeMeasures,
    kind: ShapeLimitKind,
    change: f64,
    limit: f64,
) {
    let hit = shape_limit_between(before, now, None).expect("past the bound");
    assert_eq!(hit.kind, kind);
    assert_eq!(hit.change.to_bits(), change.to_bits(), "{kind:?}");
    assert_eq!(hit.limit.to_bits(), limit.to_bits(), "{kind:?}");
}

/// Fails when the bound is exclusive, one sign is not checked, or a
/// kind takes another's bound.
#[test]
fn each_proportion_passes_at_its_bound_and_fails_past_it_in_both_directions() {
    for (kind, limit) in LIMITS {
        let past = limit * 1.5;
        for sign in [1.0, -1.0] {
            let at = with(kind, Some(sign * limit));
            assert_eq!(shape_limit_between(&ZERO, &at, None), None, "{kind:?}");
            assert_hit(
                &ZERO,
                &with(kind, Some(sign * past)),
                kind,
                sign * past,
                limit,
            );
        }
    }
}

/// Fails when an appearing figure is not read as its own size, a
/// lost one not as minus the old, or two absent figures report a change.
#[test]
fn an_appearing_or_lost_figure_counts_as_its_full_size() {
    for (kind, limit) in LIMITS.into_iter().skip(1) {
        let none = with(kind, None);
        let past = limit * 1.5;
        let present = with(kind, Some(past));
        assert_hit(&none, &present, kind, past, limit);
        assert_hit(&present, &none, kind, -past, limit);
        assert_eq!(shape_limit_between(&none, &none, None), None, "{kind:?}");
        let small = with(kind, Some(limit));
        assert_eq!(shape_limit_between(&none, &small, None), None, "{kind:?}");
        assert_eq!(shape_limit_between(&small, &none, None), None, "{kind:?}");
    }
}

/// Fails when an unmeasurable change passes.
#[test]
fn a_change_that_is_not_a_number_is_past_every_bound() {
    for (kind, limit) in LIMITS {
        let hit = shape_limit_between(&ZERO, &with(kind, Some(f64::NAN)), None)
            .expect("an unmeasurable figure is not kept");
        assert_eq!(hit.kind, kind);
        assert!(hit.change.is_nan());
        assert_eq!(hit.limit.to_bits(), limit.to_bits());
    }
    let meets = shape_limit_between(&ZERO, &ZERO, Some(f64::NAN)).expect("an unmeasured travel");
    assert_eq!(meets.kind, ShapeLimitKind::MeetMovement);
}

/// Fails when the meets are not held to 0.05 or an unmeasured
/// travel is taken as one.
#[test]
fn meet_travel_is_held_to_its_own_bound_and_skipped_when_not_measured() {
    assert_eq!(shape_limit_between(&ZERO, &ZERO, Some(0.05)), None);
    assert_eq!(shape_limit_between(&ZERO, &ZERO, None), None);
    let hit = shape_limit_between(&ZERO, &ZERO, Some(0.0625)).expect("past the bound");
    assert_eq!(hit.kind, ShapeLimitKind::MeetMovement);
    assert_eq!(hit.change.to_bits(), 0.0625_f64.to_bits());
    assert_eq!(hit.limit.to_bits(), 0.05_f64.to_bits());
}

/// Fails when the largest raw change is reported instead of the
/// largest change over its own bound.
#[test]
fn the_worst_violation_is_the_largest_multiple_of_its_own_bound() {
    let both = |table: f64, crown: f64| ShapeMeasures {
        table_percent: Some(table),
        crown: Some(crown),
        ..ZERO
    };
    let kind = |shape: ShapeMeasures, meets: Option<f64>| {
        shape_limit_between(&ZERO, &shape, meets).map(|hit| hit.kind)
    };
    // Table 7 is 1.4 bounds, crown 0.1 is 2 bounds.
    assert_eq!(kind(both(7.0, 0.1), None), Some(ShapeLimitKind::Crown));
    assert_eq!(kind(both(-7.0, -0.1), None), Some(ShapeLimitKind::Crown));
    // Meets 0.12 are 2.4 bounds; a table of 40 is 8.
    assert_eq!(
        kind(both(7.0, 0.1), Some(0.12)),
        Some(ShapeLimitKind::MeetMovement)
    );
    assert_eq!(
        kind(both(40.0, 0.1), Some(0.12)),
        Some(ShapeLimitKind::Table)
    );
}

const PRESERVED: LookGuard = LookGuard {
    share_tolerance: 0.25,
    share_floor: 0.015_625,
    keep_row_order: true,
    share_view: ShareView::TopView,
};

/// Preservation facts with these proportions and this meet travel.
fn facts(shape: ShapeMeasures, shape_distance: f64) -> PreservationFacts {
    PreservationFacts {
        original_meets: 6,
        max_normalized_residual: 0.0,
        shape_distance,
        added_meets: 0,
        max_residual_units: 0.0,
        max_residual_mm: None,
        shape,
    }
}

/// Fails when supplied facts are ignored (their table or meet
/// travel), or the measured proportions override them. The shares and order pass throughout,
/// so only the proportions can fail the report.
#[test]
fn supplied_facts_decide_the_proportions_after_a_passing_fast_gate() {
    let design = design_of(&[(30.0, 0.0), (40.0, 24.0)]);
    let rings: Vec<(usize, Vec<DVec3>)> = vec![(0, flat(1.0)), (1, flat(1.0))];
    let look = measured(&design, &rings);
    let solved = solved_of(&design);
    let mesh = mesh_of(&design, &rings);
    assert!(look.kept_fast(&PRESERVED, &design, &solved, &[], &mesh));
    let wide = ShapeMeasures {
        table_percent: Some(64.0),
        ..SHAPE
    };
    let report = |measured: ShapeMeasures, facts: Option<&PreservationFacts>| {
        look.report(&PRESERVED, &design, &solved, Some(measured), &mesh, facts)
    };
    let table = |report: &LookReport| {
        let hit = report.shape_limit.expect("the table moved nine points");
        assert_eq!(hit.kind, ShapeLimitKind::Table);
        assert_eq!(hit.change.to_bits(), 9.0_f64.to_bits());
        assert_eq!(hit.limit.to_bits(), 5.0_f64.to_bits());
        assert!(!report.kept);
        assert!(report.shares_and_order_kept());
    };

    let control = report(SHAPE, None);
    assert!(control.kept && control.shape_limit.is_none());
    table(&report(wide, None));
    table(&report(SHAPE, Some(&facts(wide, 0.0))));
    let overridden = report(wide, Some(&facts(SHAPE, 0.0)));
    assert!(overridden.kept && overridden.shape_limit.is_none());
    let moved = report(SHAPE, Some(&facts(SHAPE, 0.125)));
    let hit = moved.shape_limit.expect("the meets moved past 0.05");
    assert_eq!(hit.kind, ShapeLimitKind::MeetMovement);
    assert_eq!(hit.change.to_bits(), 0.125_f64.to_bits());
    assert!(!moved.kept && moved.shares_and_order_kept());
}
