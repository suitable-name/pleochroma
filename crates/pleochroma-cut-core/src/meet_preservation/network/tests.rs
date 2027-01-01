use super::*;
use crate::{ConstraintTier, PreformSpec, ScheduleMeta};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveControl};

#[test]
fn residuals_detect_an_original_junction_clipped_by_another_plane() {
    let original = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let baseline = MeetPreservationBaseline::capture(&original).unwrap();
    baseline
        .validate(&original, PreservationPolicy::RETARGET)
        .expect("the captured source must validate against its own meet network");
    let control = SolveControl::default();
    let initial = baseline.residuals(&original, &control).unwrap();
    assert!(initial.iter().all(|r| r.abs() < 2e-6));

    let mut clipped = original;
    let culet = clipped
        .tiers
        .iter_mut()
        .find(|tier| tier.name == "Culet")
        .unwrap();
    culet.constraint = MeetConstraint::ScaleReference(1.2);
    let residual = baseline.residuals(&clipped, &control).unwrap();
    // The original support triples still intersect algebraically, but outside the solid.
    // Basis equalities alone cannot give the correction a direction to restore them.
    assert_eq!(
        residual.len(),
        initial.len(),
        "Jacobian row layout stays stable"
    );
    assert!(residual.iter().any(|r| r.abs() > 1e-3));
    assert!(
        baseline
            .validate(&clipped, PreservationPolicy::RETARGET)
            .is_err()
    );
}

#[test]
fn failed_projection_retains_the_actual_geometry_reason() {
    let original = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let baseline = MeetPreservationBaseline::capture(&original).unwrap();
    // A valid geometry with an intentionally impossible policy cannot be repaired by
    // an equality correction. Its final refusal must identify the actual shape gate.
    let options = crate::OptimizeOptions {
        preservation_baseline: Some(std::sync::Arc::new(baseline)),
        preservation_policy: PreservationPolicy {
            max_junction_displacement: -1.0,
            ..PreservationPolicy::RETARGET
        },
        ..Default::default()
    };
    let error = crate::optimize::project_preserved_design(&original, &original, &options, None)
        .expect_err("invalid policy must not be silently accepted");
    let PreservationViolation::ProjectionFailed { reason, .. } = error else {
        panic!("expected a projection failure, got {error:?}");
    };
    assert_eq!(*reason, PreservationViolation::ShapeLimit);
    assert_eq!(
        reason.to_string(),
        "The candidate exceeds the permitted change to the original shape."
    );
}

fn brilliant_baseline() -> (Design, MeetPreservationBaseline) {
    let original = Design::new(
        PreformSpec::block(2.0, 1.0, 4.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    let baseline = MeetPreservationBaseline::capture(&original).unwrap();
    (original, baseline)
}

/// Reading a candidate's planes and their surfaces builds one schedule, not two (the
/// planes and `surfaces` used to each build their own).
#[test]
fn a_candidates_surfaces_are_read_from_one_schedule() {
    let (design, baseline) = brilliant_baseline();
    let before = Design::full_schedule_build_count();
    let (_, masts) = baseline
        .candidate_geometry(&design, &SolveControl::default())
        .expect("the original reads");
    assert_eq!(Design::full_schedule_build_count() - before, 1);
    assert_eq!(masts.len(), design.tiers.len());
}

/// What the gauge check says of `baseline`'s own junctions with every gauge junction raised by
/// `lift` and pushed outward by `outward` (model units).
fn gauge_verdict(
    baseline: &MeetPreservationBaseline,
    lift: f64,
    outward: f64,
) -> Result<(), PreservationViolation> {
    let mut points: Vec<DVec3> = baseline.junctions.iter().map(|j| j.point).collect();
    for &i in &baseline.gauge_junctions {
        let radius = points[i].x.hypot(points[i].z);
        let grown = (radius + outward) / radius;
        points[i] = DVec3::new(points[i].x * grown, points[i].y + lift, points[i].z * grown);
    }
    let mapped: Vec<usize> = (0..points.len()).collect();
    baseline.check_girdle_gauge(&points, &mapped)
}

/// The gauge is read off junction positions, and where a design misses its own meets a position
/// is only defined to within that miss. The gate grants the design's own miss at the gauge
/// junctions on top of the reproduction bar, as it does when it maps a junction.
#[test]
fn the_girdle_gauge_allows_the_miss_the_design_has_at_its_gauge_junctions() {
    let (_, exact) = brilliant_baseline();
    let bar = exact.tolerance;
    // An exact design has no miss there: its bound is the bare reproduction bar.
    assert!(exact.gauge_slack <= bar, "{}", exact.gauge_slack);
    assert!(gauge_verdict(&exact, 0.0, 0.0).is_ok());
    assert!(gauge_verdict(&exact, 0.5 * bar, 0.0).is_ok());
    assert!(gauge_verdict(&exact, 0.0, 0.5 * bar).is_ok());
    for (lift, outward) in [(3.0 * bar, 0.0), (-3.0 * bar, 0.0), (0.0, 3.0 * bar)] {
        let error = gauge_verdict(&exact, lift, outward)
            .expect_err("an exact design's gauge may not move past the bar");
        assert_eq!(error.kind(), "girdle_gauge", "{error}");
    }

    // The same network, as a file with quantised masts gives it: its gauge junctions miss by
    // ten bars. A gauge that reads up to that miss plus the bar away is the same gauge.
    let mut loose = exact.clone();
    loose.gauge_slack = 10.0 * bar;
    for (lift, outward) in [
        (3.0 * bar, 0.0),
        (-10.5 * bar, 0.0),
        (0.0, 3.0 * bar),
        (0.0, 10.5 * bar),
    ] {
        gauge_verdict(&loose, lift, outward)
            .unwrap_or_else(|error| panic!("{lift} up, {outward} out: {error}"));
    }
    // Past it the gauge has moved, whatever the design's own miss.
    for (lift, outward) in [(12.0 * bar, 0.0), (0.0, 12.0 * bar)] {
        let error = gauge_verdict(&loose, lift, outward)
            .expect_err("a gauge past the design's own miss has moved");
        assert_eq!(error.kind(), "girdle_gauge", "{error}");
    }
    // A miss within the bar is rounding, not the design's own: the bound stays the bar.
    let mut rounding = exact;
    rounding.gauge_slack = 0.9 * bar;
    assert!(gauge_verdict(&rounding, 1.5 * bar, 0.0).is_err());
}

/// Whether two lists of rows are the same, bit for bit.
fn same_bits(left: &[f64], right: &[f64]) -> bool {
    left.len() == right.len()
        && left
            .iter()
            .zip(right)
            .all(|(one, other)| one.to_bits() == other.to_bits())
}

/// The projection's gauge rows read every junction's basis point, the capture reads its
/// position. A design that misses its own meets shows a gauge of its own in those rows, and
/// the rows aim at it instead of at zero, as the junction rows aim at the design's own miss.
#[test]
fn the_gauge_rows_aim_at_the_gauge_the_original_itself_shows() {
    let (original, exact) = brilliant_baseline();
    let control = SolveControl::default();
    let before = exact.residuals(&original, &control).unwrap();
    let rows = before.len();
    // An exact design: both readings agree, and the rows aim at zero.
    assert!(
        exact
            .gauge_targets
            .iter()
            .all(|target| target.abs() * exact.scale <= exact.tolerance),
        "{:?}",
        exact.gauge_targets
    );

    // Fractions of the stone above the bar: a design's own.
    let own = [7e-6, -9e-6];
    let mut loose = exact;
    loose.gauge_targets = own;
    let after = loose.residuals(&original, &control).unwrap();
    assert_eq!(after.len(), rows, "the row layout stays");
    assert!(
        same_bits(&after[..rows - 2], &before[..rows - 2]),
        "the junction rows are untouched"
    );
    for (row, target) in own.iter().enumerate() {
        let (was, now) = (before[rows - 2 + row], after[rows - 2 + row]);
        assert!(
            (now - (was - target)).abs() <= f64::EPSILON,
            "gauge row {row}: {was} became {now}"
        );
    }

    // One within the bar is rounding and is left alone.
    loose.gauge_targets = [1e-6, -1e-6];
    let left_alone = loose.residuals(&original, &control).unwrap();
    assert!(same_bits(&left_alone, &before), "{left_alone:?}");
}

/// The octahedron, its capture, and what the junction checks read of the unchanged stone.
struct ApexFixture {
    /// The capture of the octahedron: six exact apexes of four planes each.
    exact: MeetPreservationBaseline,
    /// The same capture with a miss of three bars claimed at the apex `at`.
    loose: MeetPreservationBaseline,
    /// The surfaces' planes, as the gate reads them.
    all: Vec<Plane>,
    /// The production planes.
    planes: Vec<Plane>,
    /// The junctions of the unchanged stone: the capture's own, in the same order.
    stone: Vec<Junction>,
    /// An apex that is not the first junction.
    at: usize,
    /// A plane of that apex outside its basis triple.
    fourth: usize,
}

fn apex_fixture() -> ApexFixture {
    let tier = |name: String, angle_deg, indices| ConstraintTier {
        name,
        angle_deg,
        indices,
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut tiers: Vec<_> = [0.0, 24.0, 48.0, 72.0]
        .into_iter()
        .enumerate()
        .map(|(i, index)| tier(format!("C{i}"), 45.0, vec![index]))
        .collect();
    tiers.push(tier("P".into(), -45.0, vec![0.0, 24.0, 48.0, 72.0]));
    let meta = ScheduleMeta {
        symmetry_order: 4,
        ..ScheduleMeta::standard_round_brilliant()
    };
    let design = Design::new(PreformSpec::block(4.0, 4.0, 4.0), meta, tiers);
    let exact = MeetPreservationBaseline::capture(&design).expect("the octahedron is captured");
    let control = SolveControl::default();
    let solved = crate::meet_preservation::solve_checked_controlled(&design, &control)
        .expect("the octahedron solves");
    let (planes, schedule) = design.planes_and_schedule_from_solved(&solved);
    let surfaces = provenance::surfaces_of_schedule(&design, &schedule, &planes)
        .expect("the surfaces resolve");
    let all: Vec<Plane> = surfaces.iter().map(|(_, plane)| *plane).collect();
    let stone = topology::arrangement_junctions(
        &all,
        exact.scale,
        exact.identify,
        Role::Candidate,
        &control,
    )
    .expect("the stone's junctions");
    assert_eq!(
        stone, exact.junctions,
        "the unchanged stone shows the captured junctions"
    );
    let at = 1;
    let apex = &exact.junctions[at];
    assert!(apex.slack <= exact.tolerance, "{apex:?}");
    let fourth = *apex
        .support
        .iter()
        .find(|&&surface| !apex.basis.contains(&surface))
        .expect("an apex of the octahedron has four planes");
    let mut loose = exact.clone();
    loose.junctions[at].slack = 3.0 * exact.tolerance;
    ApexFixture {
        exact,
        loose,
        all,
        planes,
        stone,
        at,
        fourth,
    }
}

/// A junction's position is one point of its meet. Where the design misses that meet, a stone
/// that keeps it can show another point of it, further from a plane than the design's own miss
/// allows. The gate then reads the meet where the capture's rows read it; a junction without a
/// miss of its own keeps the reading at its position.
#[test]
fn a_junction_with_its_own_miss_is_read_where_the_rows_read_it() {
    let fixture = apex_fixture();
    let (exact, loose, at) = (&fixture.exact, &fixture.loose, fixture.at);
    let control = SolveControl::default();
    let bar = exact.tolerance;
    // The stone shows this apex five bars off one of its planes: past the bar of an exact
    // junction, and past the four bars of one that misses by three.
    let mut shown = fixture.stone.clone();
    let normal = fixture.all[shown[at].support[0]].0;
    shown[at].point += normal * (5.0 * bar);
    let points: Vec<DVec3> = shown.iter().map(|junction| junction.point).collect();

    let error = exact
        .correspond_with(&fixture.all, &fixture.planes, &mut shown.clone(), &control)
        .expect_err("an exact junction is read at its position only");
    assert!(
        matches!(error, PreservationViolation::DetachedJunction(j) if j == at),
        "{error}"
    );
    let error = loose
        .map_junctions(&fixture.all, &points, &fixture.planes, &[], &control)
        .expect_err("the position alone does not show the apex");
    assert!(
        matches!(error, PreservationViolation::DetachedJunction(j) if j == at),
        "{error}"
    );

    // Every plane of the apex still passes its point: the rows establish it, and only it.
    let established = loose.junctions_by_rows(&fixture.all, &mut shown.clone());
    assert_eq!(established.iter().flatten().count(), 1, "{established:?}");
    let apex = established[at].expect("the apex is established");
    assert_eq!(apex.at, at);
    assert!(apex.open <= 2e-6, "{apex:?}");

    let kept = loose
        .correspond_with(&fixture.all, &fixture.planes, &mut shown, &control)
        .expect("the second reading finds the apex");
    let identity: Vec<usize> = (0..exact.junctions.len()).collect();
    assert_eq!(kept.mapped, identity);
    // The residual is the rows', not the five bars of the corner; the displacement is the
    // corner's.
    assert!(kept.max_residual <= 2e-6, "{}", kept.max_residual);
    assert!(
        kept.distance > 9e-6 && kept.distance < 1.1e-5,
        "{}",
        kept.distance
    );
}

/// The rows establish a meet only when the stone keeps it: no plane further from its point than
/// the design has it, the point not cut away, and one junction of the stone that carries it.
#[test]
fn the_rows_establish_nothing_for_a_meet_the_stone_does_not_keep() {
    let fixture = apex_fixture();
    let (loose, at, fourth) = (&fixture.loose, fixture.at, fixture.fourth);
    let bar = loose.tolerance;
    let by_rows = |all: &[Plane], stone: &[Junction]| {
        let mut stone = stone.to_vec();
        loose.junctions_by_rows(all, &mut stone)[at]
    };
    assert!(by_rows(&fixture.all, &fixture.stone).is_some());

    // A plane of the meet five bars further from its point than the design has it.
    let five_bars = 5.0 * bar;
    let mut opened = fixture.all.clone();
    opened[fourth].1 += five_bars;
    assert!(by_rows(&opened, &fixture.stone).is_none());

    // Another surface cuts the meet's point away by five bars.
    let outsider = (0..fixture.all.len())
        .find(|surface| !loose.junctions[at].support.contains(surface))
        .expect("a plane that is no part of the apex");
    let mut clipped = fixture.all.clone();
    clipped[outsider].1 = clipped[outsider].0.dot(loose.basis_points[at]) - five_bars;
    assert!(by_rows(&clipped, &fixture.stone).is_none());

    // Two junctions of the stone carry the meet's basis: neither is it.
    let mut doubled = fixture.stone.clone();
    doubled.push(fixture.stone[at].clone());
    assert!(by_rows(&fixture.all, &doubled).is_none());

    // A junction the rows establish is not given to two original junctions.
    let control = SolveControl::default();
    let mut points: Vec<DVec3> = fixture
        .stone
        .iter()
        .map(|junction| junction.point)
        .collect();
    points[at] += fixture.all[fixture.stone[at].support[0]].0 * (5.0 * bar);
    let mut established = vec![None; loose.junctions.len()];
    established[at] = Some(checks::ByRows { at: 0, open: 0.0 });
    let error = loose
        .map_junctions(
            &fixture.all,
            &points,
            &fixture.planes,
            &established,
            &control,
        )
        .expect_err("the first junction has that one");
    assert!(
        matches!(error, PreservationViolation::DetachedJunction(j) if j == at),
        "{error}"
    );
    established[at] = Some(checks::ByRows { at, open: 0.0 });
    let (mapped, ..) = loose
        .map_junctions(
            &fixture.all,
            &points,
            &fixture.planes,
            &established,
            &control,
        )
        .expect("a free junction is taken");
    assert_eq!(mapped[at], at);
}

/// The stone's arrangement builds a junction's support around its position, so a plane of a
/// meet the design misses can fall out of it and its facet loses a corner. The second reading
/// gives the junction every plane of the meet the rows establish.
#[test]
fn a_plane_that_fell_out_of_a_junction_of_the_stone_is_given_back_by_the_rows() {
    let fixture = apex_fixture();
    let (at, fourth) = (fixture.at, fixture.fourth);
    let control = SolveControl::default();
    let mut stripped = fixture.stone.clone();
    stripped[at].support.retain(|&surface| surface != fourth);

    let error = fixture
        .exact
        .correspond_with(
            &fixture.all,
            &fixture.planes,
            &mut stripped.clone(),
            &control,
        )
        .expect_err("a facet of an exact design that lost a corner is lost");
    assert!(
        matches!(error, PreservationViolation::LostFacet(facet) if facet == fourth),
        "{error}"
    );

    let kept = fixture
        .loose
        .correspond_with(&fixture.all, &fixture.planes, &mut stripped, &control)
        .expect("the second reading completes the junction");
    assert_eq!(stripped[at].support, fixture.stone[at].support);
    assert_eq!(kept.mapped[at], at);
}

/// The stone's arrangement drops a junction whose planes another junction lists in full, and a
/// junction lists every plane within the identification radius of its point. A flat corner
/// beside a wider meet is dropped that way although it lies far outside the radius and the
/// original has it as a junction of its own. The gate gives such a corner back where its planes
/// cross.
#[test]
fn a_corner_the_arrangement_dropped_is_given_back_where_its_planes_cross() {
    let fixture = apex_fixture();
    let (exact, at) = (&fixture.exact, fixture.at);
    let control = SolveControl::default();
    // The stone as its arrangement would list it with that apex dropped.
    let mut dropped = fixture.stone.clone();
    dropped.remove(at);
    let listed = dropped.len();

    let kept = exact
        .correspond_with(&fixture.all, &fixture.planes, &mut dropped, &control)
        .expect("the corner is given back");
    assert_eq!(dropped.len(), listed + 1, "one junction is given back");
    assert_eq!(kept.mapped[at], listed, "and the apex is that junction");
    assert_eq!(dropped[listed].support, fixture.stone[at].support);
    let moved = kept.points[listed].distance(exact.junctions[at].point);
    assert!(moved <= exact.tolerance, "{moved}");
    assert!(kept.max_residual <= 2e-6, "{}", kept.max_residual);
    assert!(kept.distance <= 2e-6, "{}", kept.distance);
    // Every other junction keeps the junction of the stone it had.
    let others: Vec<usize> = (0..exact.junctions.len())
        .filter(|&junction| junction != at)
        .map(|junction| kept.mapped[junction])
        .collect();
    let in_order: Vec<usize> = (0..listed).collect();
    assert_eq!(others, in_order);
}

/// A corner is given back only when the stone has it: not when another surface cuts it away,
/// not when one of its planes no longer passes where the others cross, and not when a junction
/// of the stone lies within the identification radius of it (corners that close are one meet).
#[test]
fn nothing_is_given_back_for_a_corner_the_stone_does_not_have() {
    let fixture = apex_fixture();
    let (exact, at, fourth) = (&fixture.exact, fixture.at, fixture.fourth);
    let control = SolveControl::default();
    let five_bars = 5.0 * exact.tolerance;
    let mut dropped = fixture.stone.clone();
    dropped.remove(at);
    let refused = |all: &[Plane], stone: &[Junction]| {
        let mut stone = stone.to_vec();
        let listed = stone.len();
        let error = exact
            .correspond_with(all, &fixture.planes, &mut stone, &control)
            .expect_err("the corner is not given back");
        assert_eq!(stone.len(), listed, "{error}");
    };

    // Another surface cuts the corner away by five bars.
    let outsider = (0..fixture.all.len())
        .find(|surface| !exact.junctions[at].support.contains(surface))
        .expect("a plane that is no part of the apex");
    let mut clipped = fixture.all.clone();
    clipped[outsider].1 = clipped[outsider].0.dot(exact.basis_points[at]) - five_bars;
    refused(&clipped, &dropped);

    // A plane of the corner passes five bars from the point where the other three cross.
    let mut opened = fixture.all.clone();
    opened[fourth].1 += five_bars;
    refused(&opened, &dropped);

    // A junction of the stone lies within the identification radius of the corner, five bars
    // off one of its planes: that junction is the corner, and it does not carry the apex.
    let mut beside = fixture.stone.clone();
    let normal = fixture.all[beside[at].support[0]].0;
    beside[at].point += normal * five_bars;
    refused(&fixture.all, &beside);
}

/// What the junction checks read of `design`'s own stone: the surfaces' planes, the production
/// planes and the stone's junctions, as the gate builds them.
fn stone_of(
    baseline: &MeetPreservationBaseline,
    design: &Design,
) -> (Vec<Plane>, Vec<Plane>, Vec<Junction>) {
    let control = SolveControl::default();
    let solved = crate::meet_preservation::solve_checked_controlled(design, &control)
        .expect("the design solves");
    let (planes, schedule) = design.planes_and_schedule_from_solved(&solved);
    let surfaces =
        provenance::surfaces_of_schedule(design, &schedule, &planes).expect("the surfaces resolve");
    let all: Vec<Plane> = surfaces.iter().map(|(_, plane)| *plane).collect();
    let junctions = topology::arrangement_junctions(
        &all,
        baseline.scale,
        baseline.identify,
        Role::Candidate,
        &control,
    )
    .expect("the stone's junctions");
    (all, planes, junctions)
}

/// The junction bound is the design's own miss PLUS the reproduction bar
/// (`slack + tolerance`), not the larger of the two. Read by the first reading alone
/// (`map_junctions` with no rows established), so the second reading of `correspond_with`
/// cannot rescue a stone: a stretched and a turned quantised import map every junction, and so
/// does the projection of the turned one under RETARGET. Fails with a `max(tolerance, slack)`
/// bound, which the stretched stone's miss growth of a fraction of the bar passes.
#[test]
fn the_first_reading_alone_keeps_the_own_miss_of_a_changed_quantised_import() {
    use crate::meet_preservation::tests::{crown_turned, quantised::quantised_octahedron, stretch};
    let design = quantised_octahedron();
    let baseline = MeetPreservationBaseline::capture(&design).expect("a quantised import captures");
    assert!(baseline.has_own_miss(), "the import misses its own meets");
    let control = SolveControl::default();
    let first_reading = |changed: &Design| {
        let (all, planes, junctions) = stone_of(&baseline, changed);
        let points: Vec<DVec3> = junctions.iter().map(|junction| junction.point).collect();
        baseline.map_junctions(&all, &points, &planes, &[], &control)
    };
    for axial in [1.04, 1.2] {
        first_reading(&stretch(&design, axial))
            .unwrap_or_else(|error| panic!("a stretch by {axial} maps every junction: {error}"));
    }
    let turned = crown_turned(&design, 2.0);
    first_reading(&turned).expect("a turned quantised import maps every junction");

    let options = crate::OptimizeOptions {
        preservation_baseline: Some(std::sync::Arc::new(baseline)),
        preservation_policy: PreservationPolicy::RETARGET,
        ..Default::default()
    };
    crate::optimize::project_preserved_design(&design, &turned, &options, None)
        .expect("the turned quantised import projects under RETARGET");
}

/// The junction capture must not depend on how large the rough is around the stone: the
/// display mesh welds in units of the rough, the preservation tolerance is the stone's.
#[test]
fn the_brilliant_network_is_captured_and_clipping_detected_whatever_the_rough_size() {
    for (half_width, length_over_width, depth) in
        [(2.0, 1.0, 4.0), (16.0, 8.0, 32.0), (128.0, 64.0, 256.0)]
    {
        let rough = format!("rough {half_width} x {length_over_width} x {depth}");
        let original = Design::new(
            PreformSpec::block(half_width, length_over_width, depth),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        let baseline = MeetPreservationBaseline::capture(&original)
            .unwrap_or_else(|error| panic!("{rough}: {error}"));
        baseline
            .validate(&original, PreservationPolicy::RETARGET)
            .unwrap_or_else(|error| panic!("{rough}: {error}"));
        let mut clipped = original;
        let culet = clipped
            .tiers
            .iter_mut()
            .find(|tier| tier.name == "Culet")
            .unwrap();
        culet.constraint = MeetConstraint::ScaleReference(1.2);
        assert!(
            baseline
                .validate(&clipped, PreservationPolicy::RETARGET)
                .is_err(),
            "{rough}"
        );
    }
}
