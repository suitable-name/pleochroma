//! End-to-end invariants of the solver across transformations of a design that do not
//! change the stone: ASC text in, ordinary and verified solve with facts, reconstruction,
//! second solve.
//!
//! Three designs have one physical answer, each written out from plane equations with
//! `a = 1/sqrt(2)`. All are boxes of half width 1 in `x` (girdle `G1`) and 0.75 in `z`
//! (girdle `G2`) with the culet `U` at `y = -0.625`:
//!
//! * named: table at 0.5, a 45 degree facet `X` at azimuth 45 degrees meeting `G2` and `U`,
//!   so through `(1, -0.625, 0.75)` with mast `0.875 - 0.625 a`;
//! * picked: the same `X` cut to the corner `(-1, 0.5, 0.75)`, mast `0.5 a - 0.125`;
//! * roof: table at 0.75, a 45 degree facet `R` with `x + y = 1.25`, and a 30 degree facet
//!   `L` facing `-x` meeting `R` and the table at `(0.5, 0.75)`, mast `0.75 cos 30 - 0.25`.
//!
//! A fourth design leaves two facets to the file order and is the control that no
//! invariance is promised there.

use std::{
    collections::BTreeSet,
    f64::consts::{FRAC_1_SQRT_2, TAU},
    fmt::Write as _,
};

use glam::DVec3;
use pleochroma_formats::asc::{AscSchedule, parse_asc, to_asc_string};

use super::{
    ConstructiveCause, MeetPick, MeetPickPlane, MeetTierInput, SolveControl, SolveStrategy,
    SolvedTier, SolvedTierFacts, build_reconstructed_schedule, meet_tier_inputs_from_asc,
    solve_meet_points_verified_with_facts, solve_meet_points_with_facts, try_tier_instance_normals,
};
use crate::geometry::stone_metrics::{ExternalProportions, measure_solid};

/// One tier of a fixture with what the solve must say about it.
#[derive(Clone)]
struct Row {
    name: &'static str,
    angle: f64,
    indices: Vec<u32>,
    /// The mast written in the file; for a meet-derived tier a placeholder the solver
    /// must not use.
    stated: f64,
    note: &'static str,
    /// The mast by the plane equations.
    mast: f64,
    cause: ConstructiveCause,
    refs: &'static [&'static str],
}

impl Row {
    fn anchor(name: &'static str, angle: f64, indices: &[u32], mast: f64) -> Self {
        Self {
            name,
            angle,
            indices: indices.to_vec(),
            stated: mast,
            note: "Set stone size.",
            mast,
            cause: ConstructiveCause::Anchor,
            refs: &[],
        }
    }

    fn derived(
        name: &'static str,
        angle: f64,
        index: u32,
        note: &'static str,
        refs: &'static [&'static str],
        cause: ConstructiveCause,
        mast: f64,
    ) -> Self {
        Self {
            name,
            angle,
            indices: vec![index],
            stated: 0.1,
            note,
            mast,
            cause,
            refs,
        }
    }
}

/// A fixture and its hand-worked answer. The picked tier, where there is one, is `X`.
#[derive(Clone)]
struct Case {
    gear: u32,
    /// Whole gear turns added to every index after the file was read.
    turns: i32,
    scale: f64,
    rows: Vec<Row>,
    pick: Option<[(&'static str, u32); 3]>,
    /// The facet and the corner it is cut to.
    corner: (&'static str, DVec3),
    height: f64,
    volume: f64,
}

fn girdles_and_culet() -> Vec<Row> {
    vec![
        Row::anchor("G1", 90.0, &[96, 48], 1.0),
        Row::anchor("G2", 90.0, &[24, 72], 0.75),
        Row::anchor("U", -0.0, &[], 0.625),
    ]
}

fn case(rows: Vec<Row>, corner: (&'static str, DVec3), height: f64, volume: f64) -> Case {
    Case {
        gear: 96,
        turns: 0,
        scale: 1.0,
        rows,
        pick: None,
        corner,
        height,
        volume,
    }
}

/// The uncut box `2 x 1.125 x 1.5`.
const BOX_VOLUME: f64 = 3.375;

fn named_case() -> Case {
    let a = FRAC_1_SQRT_2;
    let mut rows = girdles_and_culet();
    rows.push(Row::anchor("T", 0.0, &[], 0.5));
    let mast = 0.625_f64.mul_add(-a, 0.875);
    rows.push(Row::derived(
        "X",
        45.0,
        12,
        "Meet G2 U",
        &["G2", "U"],
        ConstructiveCause::NamedLevel,
        mast,
    ));
    // `X` removes a tetrahedron at `(1, 0.5, 0.75)` with legs `2 e`, `e / a`, `2 e`, less
    // the tip past the far `z` face.
    let e = 1.125 * a;
    let (leg_x, leg_y, leg_z) = (e / 0.5, e / a, e / 0.5);
    let removed = leg_x * leg_y * leg_z / 6.0 * (1.0 - ((leg_z - 1.5) / leg_z).powi(3));
    let corner = ("X", DVec3::new(1.0, -0.625, 0.75));
    case(rows, corner, 1.125, BOX_VOLUME - removed)
}

fn picked_case() -> Case {
    let a = FRAC_1_SQRT_2;
    let mut rows = girdles_and_culet();
    rows.push(Row::anchor("T", 0.0, &[], 0.5));
    let mast = 0.5_f64.mul_add(a, -0.125);
    rows.push(Row::derived(
        "X",
        45.0,
        12,
        "",
        &[],
        ConstructiveCause::PickedCorner,
        mast,
    ));
    // The excess at `(1, 0.5, 0.75)` is 1: legs 2 (the whole `x` width), `1 / a` and 2,
    // less the tips past the culet and the far `z` face.
    let (u, v, w) = (2.0_f64, 1.0 / a, 2.0_f64);
    let tips = (1.0 - 1.125 / v).powi(3) + (1.0 - 1.5 / w).powi(3);
    let removed = u * v * w / 6.0 * (1.0 - tips);
    let corner = ("X", DVec3::new(-1.0, 0.5, 0.75));
    let mut case = case(rows, corner, 1.125, BOX_VOLUME - removed);
    case.pick = Some([("G1", 48), ("T", 0), ("G2", 24)]);
    case
}

fn roof_case() -> Case {
    let cos30 = 3.0_f64.sqrt() / 2.0;
    let mut rows = girdles_and_culet();
    rows.push(Row::anchor("T", 0.0, &[], 0.75));
    rows.push(Row::anchor("R", 45.0, &[96], 1.25 * FRAC_1_SQRT_2));
    let mast = 0.75_f64.mul_add(cos30, -0.25);
    rows.push(Row::derived(
        "L",
        30.0,
        48,
        "Meet R T",
        &["R", "T"],
        ConstructiveCause::NamedLevel,
        mast,
    ));
    // Cross-section: under `y = (mast + x / 2) / cos 30` up to `x = 0.5`, then under
    // `y = 1.25 - x`, above `y = -0.625`; the prism is 1.5 deep.
    let area = 1.5_f64.mul_add(mast, -0.1875) / cos30 + 1.5;
    let corner = ("L", DVec3::new(0.5, 0.75, 0.75));
    case(rows, corner, 1.375, 1.5 * area)
}

fn cases() -> [Case; 3] {
    [named_case(), picked_case(), roof_case()]
}

impl Case {
    fn scaled(&self, k: f64) -> Self {
        let mut out = self.clone();
        for row in &mut out.rows {
            row.stated *= k;
            row.mast *= k;
        }
        out.scale *= k;
        out.corner.1 *= k;
        out.height *= k;
        out.volume *= k * k * k;
        out
    }

    /// Every index a quarter of the gear further: `(x, y, z)` turns into `(-z, y, x)`.
    fn quarter_turned(&self) -> Self {
        let mut out = self.clone();
        let gear = self.gear;
        let turn = |index: u32| (index + gear / 4 - 1) % gear + 1;
        for row in &mut out.rows {
            for index in &mut row.indices {
                *index = turn(*index);
            }
        }
        if let Some(pick) = &mut out.pick {
            for plane in pick {
                plane.1 = turn(plane.1);
            }
        }
        let p = self.corner.1;
        out.corner.1 = DVec3::new(-p.z, p.y, p.x);
        out
    }

    /// The same azimuths on a wheel with twice the teeth.
    fn on_doubled_gear(&self) -> Self {
        let mut out = self.clone();
        out.gear *= 2;
        for row in &mut out.rows {
            for index in &mut row.indices {
                *index *= 2;
            }
        }
        if let Some(pick) = &mut out.pick {
            for plane in pick {
                plane.1 *= 2;
            }
        }
        out
    }

    fn reordered(&self, order: impl Fn(&mut [Row])) -> Self {
        let mut out = self.clone();
        order(&mut out.rows);
        out
    }

    fn position(&self, name: &str) -> usize {
        self.rows
            .iter()
            .position(|row| row.name == name)
            .expect("a fixture tier")
    }

    fn asc(&self) -> String {
        let mut text = format!("GemCad 5.0\ng {} 0\ny 1 n\nI 1.54\n", self.gear);
        for row in &self.rows {
            write!(text, "a {} {}", row.angle, row.stated).expect("writing to a String");
            let mut indices = row.indices.iter();
            if let Some(first) = indices.next() {
                write!(text, " {first}").expect("writing to a String");
            }
            write!(text, " n {}", row.name).expect("writing to a String");
            for index in indices {
                write!(text, " {index}").expect("writing to a String");
            }
            if !row.note.is_empty() {
                write!(text, " G {}", row.note).expect("writing to a String");
            }
            text.push('\n');
        }
        text
    }

    /// The solver's input for `schedule`: the file's tiers, the extra turns and the pick.
    fn inputs(&self, schedule: &AscSchedule) -> Vec<MeetTierInput> {
        let mut inputs = meet_tier_inputs_from_asc(schedule);
        assert_eq!(inputs.len(), self.rows.len());
        let shift = f64::from(self.turns) * f64::from(self.gear);
        for tier in &mut inputs {
            for index in &mut tier.indices {
                *index += shift;
            }
        }
        if let Some(pick) = self.pick {
            let planes = pick.map(|(name, index)| MeetPickPlane {
                tier: self.position(name),
                index: f64::from(index),
            });
            inputs[self.position("X")].pick = Some(MeetPick { planes });
        }
        inputs
    }

    /// The unit normal of one instance of `row`, from angle and tooth alone.
    fn normal(&self, row: &Row, index: Option<u32>) -> DVec3 {
        let theta = row.angle.abs().to_radians();
        let y = theta.cos().copysign(row.angle);
        index.map_or_else(
            || DVec3::new(0.0, y, theta.sin()),
            |index| {
                let phi = TAU * f64::from(index) / f64::from(self.gear);
                DVec3::new(theta.sin() * phi.cos(), y, theta.sin() * phi.sin())
            },
        )
    }

    fn normals(&self, row: &Row) -> Vec<DVec3> {
        if row.indices.is_empty() {
            return vec![self.normal(row, None)];
        }
        row.indices
            .iter()
            .map(|&index| self.normal(row, Some(index)))
            .collect()
    }

    /// The figures a diagram of this stone would print.
    fn targets(&self) -> ExternalProportions {
        let width = 1.5 * self.scale;
        ExternalProportions {
            vol_w3: Some(self.volume / width.powi(3)),
            lw: Some(2.0 / 1.5),
            hw: Some(self.height / width),
            ..ExternalProportions::default()
        }
    }

    /// Masts, strategies, provenance, exact references and measurement quality per tier.
    fn assert_rows(&self, solved: &[SolvedTier], facts: &[SolvedTierFacts]) {
        assert_eq!(solved.len(), self.rows.len());
        assert_eq!(facts.len(), self.rows.len());
        let names = |tiers: &[usize]| -> BTreeSet<&'static str> {
            tiers.iter().map(|&tier| self.rows[tier].name).collect()
        };
        for ((row, tier), fact) in self.rows.iter().zip(solved).zip(facts) {
            let name = row.name;
            assert!(
                (tier.mast - row.mast).abs() <= 1e-12 * self.scale,
                "{name}: {} for {}",
                tier.mast,
                row.mast
            );
            if row.cause == ConstructiveCause::Anchor {
                assert_eq!(tier.strategy, SolveStrategy::ScaleReference, "{name}");
                assert_eq!(tier.mast.to_bits(), row.stated.to_bits(), "{name}");
            } else {
                assert_eq!(tier.strategy, SolveStrategy::DependencyOrder, "{name}");
            }
            assert!(tier.mast_observation().coverage.is_measured(), "{name}");
            let wanted: BTreeSet<&str> = row.refs.iter().copied().collect();
            assert_eq!(fact.constructive.cause, row.cause, "{name}");
            assert!(!fact.constructive.released, "{name}");
            assert_eq!(
                names(&fact.resolved_named),
                wanted,
                "{name}: resolved references"
            );
            assert_eq!(names(&fact.constructive.available_named), wanted, "{name}");
            assert_eq!(names(&fact.constructive.enforced_named), wanted, "{name}");
            assert_eq!(names(&fact.final_incident_named), wanted, "{name}");
            assert_eq!(names(&fact.missing_named), BTreeSet::new(), "{name}");
            assert_eq!(fact.unknown_named, [] as [String; 0], "{name}");
            assert_eq!(fact.used_named, !wanted.is_empty(), "{name}");
            assert_eq!(fact.final_named_complete, !wanted.is_empty(), "{name}");
            let picked = fact
                .constructive
                .picked_planes
                .map(|planes| planes.map(|(t, instance)| (self.rows[t].name, instance)));
            let expected = self
                .pick
                .filter(|_| name == "X")
                .map(|pick| pick.map(|(plane, index)| (plane, self.instance(plane, index))));
            assert_eq!(picked, expected, "{name}");
        }
    }

    /// Which instance of tier `name` sits at tooth `index` (0 for a tier without indices).
    fn instance(&self, name: &str, index: u32) -> usize {
        let indices = &self.rows[self.position(name)].indices;
        if indices.is_empty() {
            return 0;
        }
        indices
            .iter()
            .position(|&candidate| candidate == index)
            .expect("a picked tooth of the fixture")
    }

    /// Signed normals, the feasible corner and the dimensions of the solved stone.
    fn assert_geometry(&self, inputs: &[MeetTierInput], solved: &[SolvedTier]) {
        let public = try_tier_instance_normals(self.gear, inputs).expect("valid fixture");
        let mut planes = Vec::new();
        for ((row, public), tier) in self.rows.iter().zip(&public).zip(solved) {
            let own = self.normals(row);
            assert_eq!(own.len(), public.len(), "{}", row.name);
            for (mine, theirs) in own.iter().zip(public) {
                assert!(
                    mine.distance(*theirs) < 1e-12,
                    "{}: signed normal {theirs}",
                    row.name
                );
                planes.push((*mine, tier.mast));
            }
        }
        let (facet, corner) = self.corner;
        let at = self.position(facet);
        let on_facet = self.normals(&self.rows[at])[0].dot(corner);
        assert!((on_facet - solved[at].mast).abs() <= 1e-12 * self.scale);
        for &(normal, mast) in &planes {
            assert!(normal.dot(corner) <= 1e-9_f64.mul_add(self.scale, mast));
        }
        let metrics = measure_solid(&planes).expect("a closed stone");
        for (measured, expected) in [
            (metrics.width_axis, 1.5 * self.scale),
            (metrics.length_axis, 2.0 * self.scale),
            (metrics.total_height, self.height),
            (metrics.volume, self.volume),
        ] {
            assert!(
                (measured - expected).abs() <= 1e-9 * expected,
                "{measured} for {expected}"
            );
        }
    }

    /// The whole route: file, solve, verified solve, reconstruction, second solve.
    fn check(&self) {
        let schedule = parse_asc(&self.asc()).expect("fixture parses");
        let inputs = self.inputs(&schedule);
        let control = SolveControl::default();
        let (solved, facts) =
            solve_meet_points_with_facts(self.gear, &inputs, &control).expect("solves");
        self.assert_rows(&solved, &facts);
        self.assert_geometry(&inputs, &solved);

        let (verified, verified_facts, report) = solve_meet_points_verified_with_facts(
            self.gear,
            &inputs,
            &self.targets(),
            &[],
            &control,
        )
        .expect("verifies");
        // The same input on the same path: equal, not merely close.
        assert_eq!(verified, solved);
        assert_eq!(verified_facts, facts);
        assert!(report.accepted, "{report:?}");
        assert!(report.final_score < 1e-9, "{report:?}");
        assert_eq!(report.pipeline_runs, 1);
        assert_eq!(report.overrides_applied, 0);
        assert_eq!(report.anchor_moves_applied, 0);
        let score = report.scores.final_score;
        assert_eq!(score.proportions.coverage.valid_samples, 3);
        assert_eq!(score.proportions.coverage.expected_samples, 3);
        assert!(score.masts.is_measured());
        assert_eq!(score.masts.valid_samples, self.rows.len());

        let rebuilt = build_reconstructed_schedule(&schedule, &solved).expect("all measured");
        let text = to_asc_string(&rebuilt).expect("serializes");
        let reread = parse_asc(&text).expect("reparses");
        let again = self.inputs(&reread);
        let (second, second_facts) =
            solve_meet_points_with_facts(self.gear, &again, &control).expect("solves again");
        self.assert_rows(&second, &second_facts);
        self.assert_geometry(&again, &second);
    }
}

/// The untransformed control of every transformation below. Fails
/// when a sign, a reference mapping or an anchor changes anywhere on the route.
#[test]
fn every_fixture_matches_its_plane_equations_through_a_second_solve() {
    let cases = cases();
    assert_eq!(cases.len(), 3);
    for case in cases {
        case.check();
    }
}

/// The row check compares references by name. Fails when a solve that used another
/// reference than the expected one passes.
#[test]
#[should_panic(expected = "X: resolved references")]
fn a_swapped_reference_name_fails_the_row_check() {
    let mut expected = named_case();
    let inputs = expected.inputs(&parse_asc(&expected.asc()).expect("fixture parses"));
    let (solved, facts) =
        solve_meet_points_with_facts(expected.gear, &inputs, &SolveControl::default())
            .expect("solves");
    let at = expected.position("X");
    expected.rows[at].refs = &["G1", "U"];
    expected.assert_rows(&solved, &facts);
}

/// The geometry check reads the sign of every angle. Fails when a facet on the other side
/// of the girdle plane passes for the expected one.
#[test]
#[should_panic(expected = "X: signed normal")]
fn a_flipped_angle_sign_fails_the_geometry_check() {
    let mut expected = named_case();
    let inputs = expected.inputs(&parse_asc(&expected.asc()).expect("fixture parses"));
    let (solved, _) =
        solve_meet_points_with_facts(expected.gear, &inputs, &SolveControl::default())
            .expect("solves");
    let at = expected.position("X");
    expected.rows[at].angle = -expected.rows[at].angle;
    expected.assert_geometry(&inputs, &solved);
}

/// Binary rescaling of every stated mast. Fails when a uniform
/// scale leaks into a threshold or a mast is not scaled back.
#[test]
fn binary_rescaling_scales_masts_and_dimensions_alone() {
    let mut ran = 0;
    for case in cases() {
        for k in [2.0_f64.powi(-10), 0.25, 4.0, 1024.0] {
            case.scaled(k).check();
            ran += 1;
        }
    }
    assert_eq!(ran, 12);
}

/// Rigid quarter turns of the whole stone. Fails on a sign flip
/// in an azimuth or a pick that does not follow its facet.
#[test]
fn quarter_turns_turn_normals_and_corners_and_keep_masts() {
    let mut ran = 0;
    for case in cases() {
        let mut turned = case;
        for _ in 0..3 {
            turned = turned.quarter_turned();
            turned.check();
            ran += 1;
        }
    }
    assert_eq!(ran, 9);
}

/// The same azimuths written with whole gear turns added or on a
/// wheel with twice the teeth. Fails when an index is not reduced modulo the gear.
#[test]
fn equivalent_gear_positions_give_the_same_stone() {
    let mut ran = 0;
    for case in cases() {
        case.on_doubled_gear().check();
        for turns in [1, -2] {
            let mut turned = case.clone();
            turned.turns = turns;
            turned.check();
        }
        ran += 3;
    }
    assert_eq!(ran, 9);
}

/// Tier orders that keep the references. Fails when a name or
/// pick keeps the tier number of the old order.
#[test]
fn reordering_tiers_keeps_each_answer_with_its_name() {
    let mut ran = 0;
    for case in cases() {
        case.reordered(<[Row]>::reverse).check();
        case.reordered(|rows| rows.rotate_left(2)).check();
        case.reordered(|rows| rows.rotate_right(1)).check();
        ran += 3;
    }
    assert_eq!(ran, 9);
}

/// A target the stone cannot reach makes the repair search move
/// levels; it must never move a recorded anchor. Fails when a repair changes an exact one.
#[test]
fn a_repair_toward_unreachable_figures_leaves_every_anchor_bit_exact() {
    let case = named_case();
    let inputs = case.inputs(&parse_asc(&case.asc()).expect("fixture parses"));
    let targets = ExternalProportions {
        vol_w3: Some(10.0),
        ..ExternalProportions::default()
    };
    let (solved, _, report) = solve_meet_points_verified_with_facts(
        case.gear,
        &inputs,
        &targets,
        &[],
        &SolveControl::default(),
    )
    .expect("verifies");
    assert!(!report.accepted);
    assert!(report.pipeline_runs > 1, "the search ran: {report:?}");
    assert_eq!(report.anchor_moves_applied, 0);
    let mut anchors = 0;
    for (row, tier) in case.rows.iter().zip(&solved) {
        if row.cause == ConstructiveCause::Anchor {
            assert_eq!(tier.mast.to_bits(), row.stated.to_bits(), "{}", row.name);
            anchors += 1;
        }
    }
    assert_eq!(anchors, 4);
}

/// The order-sensitive control. Two unnamed 45 degree facets at
/// azimuths 45 and 135 degrees in a capped box: the one listed first takes the box's rank-1
/// level `1 - 0.6 a`, the other the level `1.8 a` on the arrangement that holds the first.
/// Invariance under reordering is not promised here.
#[test]
fn unnamed_neighbors_depend_on_their_file_order() {
    let a = FRAC_1_SQRT_2;
    let facet =
        |name, index| Row::derived(name, 45.0, index, "", &[], ConstructiveCause::RankOne, 0.0);
    let box_rows = vec![
        Row::anchor("G1", 90.0, &[96, 24, 48, 72], 1.0),
        Row::anchor("T", 0.0, &[], 0.6),
        Row::anchor("U", -0.0, &[], 0.6),
    ];
    let (early, late) = (0.6_f64.mul_add(-a, 1.0), 1.8 * a);
    for (first, second) in [(("A", 12), ("B", 36)), (("B", 36), ("A", 12))] {
        let mut rows = box_rows.clone();
        rows.push(facet(first.0, first.1));
        rows.push(facet(second.0, second.1));
        let case = case(rows, ("T", DVec3::ZERO), 1.2, 0.0);
        let inputs = case.inputs(&parse_asc(&case.asc()).expect("fixture parses"));
        let (solved, _) =
            solve_meet_points_with_facts(96, &inputs, &SolveControl::default()).expect("solves");
        assert!((solved[3].mast - early).abs() < 1e-12, "{}", solved[3].mast);
        assert!((solved[4].mast - late).abs() < 1e-12, "{}", solved[4].mast);
    }
}
