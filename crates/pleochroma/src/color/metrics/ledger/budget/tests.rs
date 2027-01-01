//! The energy figures: against the closed series of the Plate and the Roof, against sums
//! worked out by hand on written cells, and as identities over whole poses.

use glam::Vec3;
use pleochroma_vault::test_designs::TestDesign;

use super::{
    super::{
        CellRecord, Ledger, path_facet,
        pose::trace_pose_ledger,
        test_stones::{self, AnalyticStone, PLATE_TABLE, library, plate, roof},
    },
    *,
};
use crate::{
    color::metrics::{SCREEN_GRID, STANDARD_HEAD_DEG, canonical_environment, metric_sky},
    geometry::plane::GpuFacetPlane,
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};

/// The unit direction `deg` degrees from `+y` toward `+x`.
fn at_angle(deg: f32) -> Vec3 {
    let (sin, cos) = deg.to_radians().sin_cos();
    Vec3::new(sin, cos, 0.0)
}

/// A leaf of a written cell, through an up-facing facet.
fn leaf(kind: LeafKind, dir: Vec3, weight: f32) -> Leaf {
    Leaf {
        dir,
        weight,
        exit_cos: 1.0,
        len: 0.0,
        exit_facet: 0,
        reflections: 0,
        kind,
        down_facing: false,
        ray: 0,
        guest: false,
        unsplit: false,
        path_start: 0,
        path_len: 0,
    }
}

fn near(value: f32, expected: f64, tolerance: f64, what: &str) {
    assert!(
        (f64::from(value) - expected).abs() <= tolerance,
        "{what}: {value} against {expected}"
    );
}

fn same(value: f32, expected: f32, what: &str) {
    assert_eq!(
        value.to_bits(),
        expected.to_bits(),
        "{what}: {value} against {expected}"
    );
}

/// The six shares of `budget` added up in `f64`.
fn total(budget: &LightBudget) -> f64 {
    [
        budget.brilliance_pct,
        budget.glare_pct,
        budget.head_shadow_pct,
        budget.leak_pct,
        budget.dark_sky_pct,
        budget.unresolved_pct,
    ]
    .into_iter()
    .map(f64::from)
    .sum()
}

/// The records of a kept ledger under `pairs`.
fn read<S: LeafSource>(
    ledger: &Ledger,
    pairs: impl IntoIterator<Item = (S, Head)>,
) -> Vec<EnergyRecord<S>> {
    let mut sink = BudgetSink::new(ledger.eye, pairs);
    ledger.replay(&mut sink);
    sink.finish().records.expect("cells on the stone")
}

/// The record under the standard with the soft head of `deg` degrees.
fn standard(ledger: &Ledger, deg: f32) -> EnergyRecord {
    read(ledger, [(Sky::standard(), Head::soft(deg))]).remove(0)
}

/// The head ladder of a kept ledger under `sky`.
fn ladder(ledger: &Ledger, sky: &Sky) -> HeadLadder {
    let pairs = ladder_pairs(sky).expect("a sky with a ladder");
    HeadLadder::from_records(&read(ledger, pairs)).expect("the ladder's pairs")
}

/// The kept ledger of one pose of `stone`.
fn view(stone: &AnalyticStone, yaw: f32, pitch: f32, grid: u16) -> Ledger {
    trace_pose_ledger(&stone.prepare(), yaw, pitch, grid, None, false).expect("a solid")
}

/// The round brilliant and, with the design library, three of its designs, in diamond.
fn designs() -> Vec<(&'static str, AnalyticStone)> {
    test_stones::designs()
        .into_iter()
        .map(|(name, planes)| {
            let material = GemMaterial::diamond();
            (name, AnalyticStone { planes, material })
        })
        .collect()
}

/// Fails when a share is booked to another place, the head takes the wrong leaves or the
/// ladder reads another angle.
///
/// Table-up under the standard, with `R0 = ((n-1)/(n+1))^2`. The Plate gives Glare `R0`,
/// Brilliance without a head `R0 (1-R0)/(1+R0)`, Leak `(1-R0)/(1+R0)` and no dark sky: for
/// n = 1.54 4.520, 4.129 and 91.351 %. The Roof gives Glare `R0` and Brilliance `1-R0`, 4.520
/// and 95.480 %, and no leak. Every upward leaf of both points at the eye, so from 10 degrees
/// on the head takes all of it: head shadow 8.649 % for the Plate and 100 % for the Roof, and
/// nothing is left under the comparison skies.
#[test]
fn the_plate_and_the_roof_match_section_3_4_5() {
    for n in [1.54_f32, 2.42] {
        let r0 = ((f64::from(n) - 1.0) / (f64::from(n) + 1.0)).powi(2);
        let up = r0 * (1.0 - r0) / (1.0 + r0);
        let leak = (1.0 - r0) / (1.0 + r0);
        for (stone, brilliance, leak) in [(plate(n), up, leak), (roof(n), 1.0 - r0, 0.0)] {
            let ledger = view(&stone, 0.0, FACE_UP_PITCH, 48);
            let (brilliance, glare, leak) = (100.0 * brilliance, 100.0 * r0, 100.0 * leak);
            for (deg, seen) in [(0.0, true), (STANDARD_HEAD_DEG, false)] {
                let budget = standard(&ledger, deg).budget.expect("an even dome");
                let (b, g, shadow) = if seen {
                    (brilliance, glare, 0.0)
                } else {
                    (0.0, 0.0, brilliance + glare)
                };
                near(budget.brilliance_pct, b, 0.2, "brilliance");
                near(budget.glare_pct, g, 0.2, "glare");
                near(budget.head_shadow_pct, shadow, 0.2, "head shadow");
                near(budget.leak_pct, leak, 0.2, "leak");
                near(budget.dark_sky_pct, 0.0, 0.2, "dark sky");
                near(budget.unresolved_pct, 0.0, 0.2, "unresolved");
                assert!((total(&budget) - 100.0).abs() <= 0.01, "n = {n}");
                assert!(budget.samples > 1000, "{}", budget.samples);
            }
            let ladder = ladder(&ledger, &Sky::standard());
            near(ladder.brilliance[0], brilliance, 0.2, "no head");
            near(ladder.glare[0], glare, 0.2, "no head");
            let rungs = ladder.brilliance.iter().zip(&ladder.glare).skip(1);
            for (b, g) in rungs {
                near(*b, 0.0, 0.2, "rung");
                near(*g, 0.0, 0.2, "rung");
            }
            for value in ladder.sky_brightness {
                near(value, 0.0, 0.2, "comparison sky");
            }
        }
    }
}

/// Fails when the standard's head leaves the eye direction lit, or takes less than all of
/// the light that points at the eye.
///
/// Table-up every upward leaf of the Roof points at the eye (3.4.5), inside the 14 degrees
/// within which the head of 16 degrees passes nothing. Without a head Brilliance is `1 - R0`
/// and Glare `R0 = (0.54 / 2.54)^2`, 95.480 and 4.520 % for n = 1.54; under the standard
/// both are 0 and the head shadow holds all of the light.
#[test]
fn the_roof_under_the_standard_is_all_head_shadow() {
    let ledger = view(&roof(1.54), 0.0, FACE_UP_PITCH, 48);
    let (sky, head) = metric_sky(&canonical_environment()).expect("white paper is lit");
    let rated = read(&ledger, [(sky, head)]).remove(0);
    let rated = rated.budget.expect("an even dome");
    near(rated.brilliance_pct, 0.0, 0.2, "brilliance");
    near(rated.glare_pct, 0.0, 0.2, "glare");
    near(rated.head_shadow_pct, 100.0, 0.2, "head shadow");

    let open = standard(&ledger, 0.0).budget.expect("an even dome");
    near(
        open.brilliance_pct,
        95.480,
        0.2,
        "brilliance without a head",
    );
    near(open.glare_pct, 4.520, 0.2, "glare without a head");
    same(open.head_shadow_pct, 0.0, "no head, no head shadow");
}

/// Fails when the six shares of some pose do not add up to all of its light.
#[test]
fn the_budget_adds_up_to_one_hundred() {
    let designs = designs();
    let head = Head::soft(STANDARD_HEAD_DEG);
    let mut seen = [0.0_f64; 3];
    let mut checked = 0;
    for (name, stone) in &designs {
        let eval = stone.prepare();
        for pose in 0..20_u8 {
            let yaw = 0.31 * f32::from(pose);
            let pitch = FACE_UP_PITCH - (12.0 * f32::from(pose % 5)).to_radians();
            let ledger =
                trace_pose_ledger(&eval, yaw, pitch, SCREEN_GRID, None, false).expect("a solid");
            let skies = [Sky::standard(), Sky::other_motion(), Sky::even_dome()];
            for record in read(&ledger, skies.map(|sky| (sky, head))) {
                let budget = record.budget.expect("an even dome");
                let sum = total(&budget);
                assert!((sum - 100.0).abs() <= 0.01, "{name}, pose {pose}: {sum}");
                seen[0] += f64::from(budget.head_shadow_pct);
                seen[1] += f64::from(budget.leak_pct);
                seen[2] += f64::from(budget.dark_sky_pct);
                checked += 1;
            }
        }
    }
    assert_eq!(checked, designs.len() * 60);
    // An identity of zeros would prove nothing: these shares occur.
    assert!(seen.iter().all(|&share| share > 1.0), "{seen:?}");
}

/// Fails when a wider head gives more light.
#[test]
fn the_ladder_never_rises_with_the_angle() {
    let mut drops = 0;
    for (name, stone) in designs() {
        for pitch in [FACE_UP_PITCH, FACE_UP_PITCH - 30.0_f32.to_radians()] {
            let ledger = view(&stone, 0.0, pitch, SCREEN_GRID);
            for sky in [Sky::standard(), Sky::other_motion()] {
                let ladder = ladder(&ledger, &sky);
                for values in [ladder.brilliance, ladder.glare] {
                    assert!(
                        values.windows(2).all(|pair| pair[1] <= pair[0]),
                        "{name}: {values:?}"
                    );
                }
                drops += usize::from(ladder.brilliance[4] < ladder.brilliance[0]);
            }
        }
    }
    assert!(drops >= 4, "{drops}");
}

/// Fails when the rung of 16 degrees is summed otherwise than the figures of the card, or
/// is not the third rung.
#[test]
fn the_sixteen_degree_rung_is_the_cards_brilliance() {
    let mut lit = 0;
    for (name, stone) in designs() {
        for pitch in [FACE_UP_PITCH, FACE_UP_PITCH - 30.0_f32.to_radians()] {
            let ledger = view(&stone, 0.0, pitch, 48);
            let card = standard(&ledger, STANDARD_HEAD_DEG);
            let ladder = ladder(&ledger, &Sky::standard());
            same(ladder.brilliance[2], card.brilliance_pct, name);
            same(ladder.glare[2], card.glare_pct, name);
            lit += usize::from(card.brilliance_pct > 1.0);
        }
    }
    assert!(lit >= 2, "{lit}");
}

/// Fails when the first comparison sky is not the dome of the standard under a hard head
/// of 10 degrees.
#[test]
fn the_even_dome_brightness_is_the_standards() {
    let mut lit = 0;
    for (name, stone) in designs() {
        for pitch in [FACE_UP_PITCH, FACE_UP_PITCH - 30.0_f32.to_radians()] {
            let ledger = view(&stone, 0.0, pitch, 48);
            let hard = read(&ledger, [(Sky::standard(), Head::hard(10.0))]).remove(0);
            let value = ladder(&ledger, &Sky::standard()).sky_brightness[0];
            same(value, hard.brilliance_pct + hard.glare_pct, name);
            same(value, hard.brightness_pct, name);
            lit += usize::from(value > 1.0);
        }
    }
    assert!(lit >= 2, "{lit}");
}

/// `(rs^2 + rp^2) / 2` of light from air at `degrees` on a face of index `n`, in the angle
/// forms of the Fresnel equations.
fn unpolarized_reflectance(n: f32, degrees: f32) -> f64 {
    let outside = f64::from(degrees).to_radians();
    let inside = (outside.sin() / f64::from(n)).asin();
    let (difference, sum) = (outside - inside, outside + inside);
    let across = (difference.sin() / sum.sin()).powi(2);
    let along = (difference.tan() / sum.tan()).powi(2);
    f64::midpoint(across, along)
}

/// The weight of the glare leaf of `cell`, when the cell's ray meets the table first.
fn table_glare(ledger: &Ledger, cell: &CellRecord) -> Option<f32> {
    let glare = ledger
        .leaves_of(cell)
        .iter()
        .find(|leaf| leaf.kind == LeafKind::Glare)?;
    let first = ledger.path(cell, glare).first()?;
    (path_facet(*first) == PLATE_TABLE).then_some(glare.weight)
}

/// Fails when the glare of a tilted face is not the Fresnel reflectance of its
/// angle.
///
/// The half side of the square stays 4.04, the half width of the Plate. A row `b` below the
/// middle meets the plane of the table at `z = b / cos + tan / 2` of the tilt, so the table
/// is met by the rows 2 to 42 at 30 degrees and 10 to 32 at 60, 48 cells each.
#[test]
fn a_tilted_plate_shows_the_fresnel_glare() {
    for n in [1.54_f32, 2.42] {
        for (tilt, cells) in [(30.0_f32, 41 * 48), (60.0, 23 * 48)] {
            let ledger = view(&plate(n), 0.0, FACE_UP_PITCH - tilt.to_radians(), 48);
            let expected = unpolarized_reflectance(n, tilt);
            let mut compared = 0;
            for cell in ledger.cells.iter().filter(|cell| cell.on_stone) {
                if let Some(weight) = table_glare(&ledger, cell) {
                    near(weight, expected, 1.0e-3, "glare");
                    compared += 1;
                }
            }
            assert_eq!(compared, cells, "n = {n} at {tilt}");
        }
    }
}

/// Fails when the reflection off a back facet counts as leak, which is light through the
/// stone.
#[test]
fn glare_off_a_pavilion_facet_is_dark_sky_not_leak() {
    let mut glare = leaf(LeafKind::Glare, at_angle(40.0), 0.25);
    glare.down_facing = true;
    let mut sink = BudgetSink::new(Vec3::Y, [(Sky::standard(), Head::none())]);
    sink.cell(0, 0, &[glare], &[], &[], 0.75);
    let record = sink.finish().records.expect("one cell").remove(0);
    let budget = record.budget.expect("an even dome");
    same(budget.leak_pct, 0.0, "leak");
    same(budget.dark_sky_pct, 25.0, "dark sky");
    same(budget.glare_pct, 0.0, "glare");
    same(budget.head_shadow_pct, 0.0, "head shadow");
    same(budget.unresolved_pct, 75.0, "unresolved");
}

/// Fails when a rung or a comparison sky reads another angle, edge or law, or when the
/// asked head angle is replaced by one of the ladder.
///
/// One cell, eye over `+y`: refracted leaves at 5, 13, 19.5, 26.5 and 40 degrees from the eye
/// with 0.1, 0.2, 0.3, 0.15 and 0.05 of the light, a glare leaf at 13 degrees with 0.1, and
/// 0.1 unresolved. A soft head of `H` hides what is within `H - 2` and shows what is past
/// `H + 2`, so the rungs see all, then from 13, 19.5, 26.5 and 40 degrees on. At 12 degrees
/// the leaves at 13 lie in the edge: with `t = (cos 13 - cos 14) / (cos 10 - cos 14)` =
/// 0.280755 the visibility is `t^2 (3 - 2 t)` hidden, 0.807790 seen. The hard head of 10
/// degrees hides the leaf at 5 only; the fading dome weighs by `cos a`, the middle dome by
/// `sin 2a`.
#[test]
fn each_rung_and_the_asked_angle_are_summed_by_hand() {
    let refracted = |deg, weight| leaf(LeafKind::Refracted, at_angle(deg), weight);
    let leaves = [
        leaf(LeafKind::Glare, at_angle(13.0), 0.1),
        refracted(5.0, 0.1),
        refracted(13.0, 0.2),
        refracted(19.5, 0.3),
        refracted(26.5, 0.15),
        refracted(40.0, 0.05),
    ];
    let asked = (Sky::standard(), Head::soft(12.0));
    let rungs = ladder_pairs(&Sky::standard()).expect("a dome has a ladder");
    let pairs = std::iter::once(asked).chain(rungs);
    let mut sink = BudgetSink::new(Vec3::Y, pairs);
    sink.miss(0, 0);
    sink.cell(1, 0, &leaves, &[], &[], 0.1);
    sink.miss(0, 1);
    let reading = sink.finish();
    assert_eq!((reading.on_stone, reading.samples), (1, 1));
    let records = reading.records.expect("one cell");

    let active = &records[0];
    near(active.brilliance_pct, 66.156, 0.01, "brilliance at 12");
    near(active.glare_pct, 8.0779, 0.01, "glare at 12");
    near(active.head_shadow_pct, 15.766, 0.01, "shadow at 12");
    near(active.unresolved_pct, 10.0, 1.0e-4, "unresolved");
    same(
        active.brightness_pct,
        active.brilliance_pct + active.glare_pct,
        "brightness",
    );
    assert_eq!(active.head, Head::soft(12.0));

    let ladder = HeadLadder::from_records(&records[1..]).expect("eight records");
    for (value, expected) in ladder
        .brilliance
        .into_iter()
        .zip([80.0, 70.0, 50.0, 20.0, 5.0])
    {
        near(value, expected, 0.01, "brilliance rung");
        assert!((f64::from(value) - f64::from(active.brilliance_pct)).abs() > 1.0);
    }
    for (value, expected) in ladder.glare.into_iter().zip([10.0, 10.0, 0.0, 0.0, 0.0]) {
        near(value, expected, 0.01, "glare rung");
    }
    let skies = ladder
        .sky_brightness
        .into_iter()
        .zip([80.0, 74.765, 48.934]);
    for (value, expected) in skies {
        near(value, expected, 0.01, "comparison sky");
    }
    assert!(HeadLadder::from_records(&records).is_none(), "nine records");
}

/// Fails when a pose without a cell on the stone reports zeros, a cell without returned
/// light is not measured, or a cell that is not finite enters a mean.
#[test]
fn a_pose_without_a_hit_has_no_figures() {
    let pairs = || [(Sky::standard(), Head::none())];
    let mut sink = BudgetSink::new(Vec3::Y, pairs());
    sink.miss(0, 0);
    let reading = sink.finish();
    assert_eq!((reading.on_stone, reading.samples), (0, 0));
    assert!(reading.records.is_none());

    let broken = [leaf(LeafKind::Refracted, Vec3::Y, f32::NAN)];
    let mut sink = BudgetSink::new(Vec3::Y, pairs());
    sink.cell(0, 0, &broken, &[], &[], 0.0);
    let reading = sink.finish();
    assert_eq!((reading.on_stone, reading.samples), (1, 0));
    assert!(reading.records.is_none());

    // A black hit is a measured zero, and the broken cell beside it is not in its mean.
    let mut sink = BudgetSink::new(Vec3::Y, pairs());
    sink.cell(0, 0, &broken, &[], &[], 0.0);
    sink.cell(1, 0, &[], &[], &[], 1.0);
    let reading = sink.finish();
    assert_eq!((reading.on_stone, reading.samples), (2, 1));
    let record = reading.records.expect("one finite cell").remove(0);
    same(record.brightness_pct, 0.0, "brightness");
    same(record.unresolved_pct, 100.0, "unresolved");
    assert_eq!(record.samples, 1);
}

/// A lighting with hand-written factors: 20 toward the eye and 2 to the side, as of a rig
/// with a lamp brighter than white.
struct Lamp {
    /// What it claims about shares; a light above 1 must overrule it.
    splits: bool,
}

impl LeafSource for Lamp {
    fn light_of(&self, leaf: &Leaf, _axis: Vec3, eye: Vec3, head: Head) -> LeafLight {
        let open = if leaf.dir.dot(eye) > 0.5 { 20.0 } else { 2.0 };
        LeafLight {
            open,
            seen: open * head.visibility(leaf.dir, eye),
        }
    }

    fn splits_into_shares(&self) -> bool {
        self.splits
    }

    fn at_most_one(&self) -> bool {
        false
    }
}

/// Fails when a lighting with a light above 1 gets a budget or claims that the unresolved
/// share bounds its error, or when a figure is clamped to 100.
///
/// 0.4 of the light to the eye, 0.3 and a glare of 0.2995 to the side, 0.0005 unresolved,
/// head 12 degrees. Lamp: Brilliance `0.3 * 2`, Glare `0.2995 * 2`, head shadow `0.4 * 20`:
/// 60, 59.9 and 800 points. The missing 0.05 points of light can be worth 1. The standard
/// reads 1 toward the eye and one half at the horizon: 15, 14.975, 40, dark sky 29.975.
#[test]
fn bright_rig_does_not_claim_a_unit_bound() {
    let leaves = [
        leaf(LeafKind::Refracted, Vec3::Y, 0.4),
        leaf(LeafKind::Refracted, Vec3::X, 0.3),
        leaf(LeafKind::Glare, Vec3::X, 0.2995),
    ];
    for splits in [false, true] {
        let mut sink = BudgetSink::new(Vec3::Y, [(Lamp { splits }, Head::soft(12.0))]);
        sink.cell(0, 0, &leaves, &[], &[], 0.0005);
        let record = sink.finish().records.expect("one cell").remove(0);
        near(record.brilliance_pct, 60.0, 1.0e-3, "brilliance");
        near(record.glare_pct, 59.9, 1.0e-3, "glare");
        near(record.brightness_pct, 119.9, 1.0e-3, "brightness");
        near(record.head_shadow_pct, 800.0, 1.0e-2, "head shadow");
        near(record.unresolved_pct, 0.05, 1.0e-6, "unresolved");
        assert!(record.budget.is_none(), "splits: {splits}");
        assert!(record.error_bound_pct.is_none(), "splits: {splits}");
    }

    let mut sink = BudgetSink::new(Vec3::Y, [(Sky::standard(), Head::soft(12.0))]);
    sink.cell(0, 0, &leaves, &[], &[], 0.0005);
    let record = sink.finish().records.expect("one cell").remove(0);
    let budget = record.budget.expect("an even dome");
    near(budget.brilliance_pct, 15.0, 1.0e-3, "brilliance");
    near(budget.glare_pct, 14.975, 1.0e-3, "glare");
    near(budget.head_shadow_pct, 40.0, 1.0e-3, "head shadow");
    near(budget.dark_sky_pct, 29.975, 1.0e-3, "dark sky");
    same(budget.leak_pct, 0.0, "leak");
    assert!((total(&budget) - 100.0).abs() <= 0.01);
    assert_eq!(record.error_bound_pct, Some(record.unresolved_pct));
}

/// A lighting of 1 everywhere whose lookup can fail toward `+x`.
struct Faulty {
    /// Whether the lookup toward `+x` gives NaN.
    fails: bool,
}

impl LeafSource for Faulty {
    fn light_of(&self, leaf: &Leaf, _axis: Vec3, _eye: Vec3, _head: Head) -> LeafLight {
        let light = if self.fails && leaf.dir.x > 0.5 {
            f32::NAN
        } else {
            1.0
        };
        LeafLight {
            open: light,
            seen: light,
        }
    }

    fn splits_into_shares(&self) -> bool {
        true
    }

    fn at_most_one(&self) -> bool {
        true
    }
}

/// Fails when a cell with a light that is not finite enters a sum, when it is left out
/// after part of it was added, or under one pair only.
///
/// The second cell has a finite leaf before the one the second pair cannot read. Only the
/// first cell counts: half its light to the eye, a quarter unresolved.
#[test]
fn a_light_that_is_not_finite_leaves_the_cell_out_of_every_pair() {
    let good = [leaf(LeafKind::Refracted, Vec3::Y, 0.5)];
    let broken = [
        leaf(LeafKind::Refracted, Vec3::Y, 0.25),
        leaf(LeafKind::Refracted, Vec3::X, 0.25),
    ];
    let pairs = [false, true].map(|fails| (Faulty { fails }, Head::none()));
    let mut sink = BudgetSink::new(Vec3::Y, pairs);
    sink.cell(0, 0, &good, &[], &[], 0.25);
    sink.cell(1, 0, &broken, &[], &[], 0.5);
    let reading = sink.finish();
    assert_eq!((reading.on_stone, reading.samples), (2, 1));
    let records = reading.records.expect("one finite cell");
    assert_eq!(records.len(), 2);
    for record in records {
        same(record.brilliance_pct, 50.0, "brilliance");
        same(record.unresolved_pct, 25.0, "unresolved");
        assert_eq!(record.samples, 1);
        let budget = record.budget.expect("shares");
        same(budget.dark_sky_pct, 0.0, "dark sky");
    }
}

/// Fails when the fading or the middle dome, which light nothing above white, lose the
/// error bound or get a budget.
#[test]
fn only_the_even_domes_have_a_budget() {
    let skies = [
        Sky::standard(),
        Sky::other_motion(),
        Sky::even_dome(),
        Sky::fading_dome(),
        Sky::mid_dome(),
    ];
    let mut sink = BudgetSink::new(Vec3::Y, skies.map(|sky| (sky, Head::none())));
    sink.cell(
        0,
        0,
        &[leaf(LeafKind::Refracted, Vec3::Y, 0.999)],
        &[],
        &[],
        0.001,
    );
    let records = sink.finish().records.expect("one cell");
    let budgets: Vec<bool> = records
        .iter()
        .map(|record| record.budget.is_some())
        .collect();
    assert_eq!(budgets, [true, true, true, false, false]);
    for record in &records {
        assert_eq!(record.error_bound_pct, Some(record.unresolved_pct));
    }
}

/// Fails when a field of the two stored types is renamed or lost on the way.
#[test]
fn the_budget_travels_under_the_names_of_the_definition() {
    let budget = LightBudget {
        brilliance_pct: 1.0,
        glare_pct: 2.0,
        head_shadow_pct: 3.0,
        leak_pct: 4.0,
        dark_sky_pct: 5.0,
        unresolved_pct: 6.0,
        samples: 7,
    };
    let text = toml::to_string(&budget).expect("a budget serializes");
    assert_eq!(
        text,
        "brilliance_pct = 1.0\nglare_pct = 2.0\nhead_shadow_pct = 3.0\nleak_pct = 4.0\n\
         dark_sky_pct = 5.0\nunresolved_pct = 6.0\nsamples = 7\n"
    );
    let read: LightBudget = toml::from_str(&text).expect("a budget reads back");
    assert_eq!(read, budget);

    let ladder = HeadLadder {
        brilliance: [5.0, 4.0, 3.0, 2.0, 1.0],
        glare: [0.5, 0.4, 0.3, 0.2, 0.1],
        sky_brightness: [9.0, 8.0, 7.0],
    };
    let text = toml::to_string(&ladder).expect("a ladder serializes");
    for name in ["brilliance = [", "glare = [", "sky_brightness = ["] {
        assert!(text.contains(name), "{text}");
    }
    let read: HeadLadder = toml::from_str(&text).expect("a ladder reads back");
    assert_eq!(read, ladder);
}

/// Fails when more than 3 % of the light of the library designs is not followed,
/// as the mean over them; prints the mean and the maximum per material.
#[test]
fn the_unresolved_share_of_the_library_is_reported() {
    let designs: Vec<(TestDesign, Vec<GpuFacetPlane>)> = TestDesign::ALL
        .into_iter()
        // The one design of the list that is not an `.asc` text.
        .filter(|&design| design != TestDesign::OctabarXGcs)
        .filter_map(|design| library(design).map(|planes| (design, planes)))
        .collect();
    if designs.is_empty() {
        return;
    }
    let quartz = GemMaterial::by_name("Quartz").expect("a built-in material");
    for material in [quartz, GemMaterial::diamond()] {
        let shares: Vec<(f64, TestDesign)> = designs
            .iter()
            .map(|(design, planes)| {
                let stone = AnalyticStone {
                    planes: planes.clone(),
                    material: material.clone(),
                };
                let ledger = view(&stone, 0.0, FACE_UP_PITCH, 48);
                let record = standard(&ledger, STANDARD_HEAD_DEG);
                (f64::from(record.unresolved_pct), *design)
            })
            .collect();
        let count = u32::try_from(shares.len()).expect("a few designs");
        let mean = shares.iter().map(|(share, _)| share).sum::<f64>() / f64::from(count);
        let (max, worst) = shares
            .iter()
            .copied()
            .max_by(|a, b| a.0.total_cmp(&b.0))
            .expect("at least one design");
        println!(
            "unresolved share, {}: mean {mean:.4} %, maximum {max:.4} % ({}), {count} designs",
            material.name,
            worst.name()
        );
        assert!(mean <= 3.0, "{}: {mean}", material.name);
    }
}
