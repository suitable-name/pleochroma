//! The color fill, the three sums of Fire on ledgers written by hand, and the spreads of
//! traced stones.
//!
//! The two bounds of the fill are computed here from their lengths, `atan(2.0 / 300)` and
//! `atan(6.4 / 300)`.

use glam::Vec3;

use super::{
    super::{
        budget::BudgetSink,
        pose::{tests::prepare, trace_pose_ledger},
        record::LedgerSink,
        test_stones::{designs, shallow_roof, table_up_ledger},
    },
    *,
};
use crate::{
    color::metrics::{STANDARD_HEAD_DEG, path_events},
    optics::{materials::GemMaterial, raytracer::camera::FACE_UP_PITCH},
};

/// The spread in degrees at which the fill is `fill`, between the two bounds.
fn angle_of_fill(fill: f64) -> f32 {
    let low = (2.0_f64 / 300.0).atan().to_degrees();
    let high = (6.4_f64 / 300.0).atan().to_degrees();
    let rise = fill * (high - low);
    f64_to_f32(low + rise)
}

/// A leaf of `weight` that leaves `degrees` from `+y`, the eye of the hand-written ledgers.
fn leaf(weight: f32, degrees: f32) -> Leaf {
    let (sin, cos) = degrees.to_radians().sin_cos();
    Leaf {
        dir: Vec3::new(sin, cos, 0.0),
        weight,
        exit_cos: 1.0,
        len: 1.0,
        exit_facet: 0,
        reflections: 0,
        kind: LeafKind::Refracted,
        down_facing: false,
        ray: 0,
        guest: false,
        unsplit: false,
        path_start: 0,
        path_len: 0,
    }
}

/// A 2 x 2 ledger: one entry per cell in row order, `None` a miss, and the spreads of the
/// leaves in the order of the cells.
fn written(cells: [Option<&[(Leaf, Spread)]>; 4]) -> (Ledger, LeafSpreads) {
    let mut ledger = table_up_ledger(2, 1.0, 1.0);
    let mut spreads = Vec::new();
    for ((i, j), cell) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().zip(cells) {
        let Some(cell) = cell else {
            ledger.miss(i, j);
            continue;
        };
        let leaves: Vec<Leaf> = cell.iter().map(|&(leaf, _)| leaf).collect();
        ledger.cell(i, j, &leaves, &[], &[], 0.0);
        spreads.extend(
            cell.iter()
                .map(|&(leaf, spread)| (leaf.weight.to_bits(), spread)),
        );
    }
    (ledger, LeafSpreads { leaves: spreads })
}

/// Fire of one cell under the dome that fades with the cosine to the eye, without a head.
fn of_cell(cell: &[(Leaf, Spread)]) -> FireFigures {
    let (ledger, spreads) = written([Some(cell), None, None, None]);
    fire_figures(&ledger, &spreads, &Sky::fading_dome(), Head::none()).expect("one sample")
}

fn near(got: f32, expected: f64, what: &str) {
    assert!(
        (f64::from(got) - expected).abs() < 1.0e-4,
        "{what}: {got} against {expected}"
    );
}

/// Fails when the bounds are not the angles of 2.0 mm and 6.4 mm at 300 mm, or the fill is
/// not linear between them and flat outside.
#[test]
fn color_fill_is_zero_at_the_low_bound_and_one_at_the_high() {
    assert!((fire_spread_lo_deg() - 0.382).abs() < 5.0e-4);
    assert!((fire_spread_hi_deg() - 1.222).abs() < 5.0e-4);
    for (delta, fill) in [
        (0.0, 0.0),
        (angle_of_fill(-0.1), 0.0),
        (angle_of_fill(0.0), 0.0),
        (angle_of_fill(0.5), 0.5),
        (angle_of_fill(1.0), 1.0),
        (angle_of_fill(1.1), 1.0),
        (40.0, 1.0),
    ] {
        near(color_fill(delta), fill, "fill");
    }
}

/// Fails when the threshold of a strong leaf is another, or glare has a spread.
#[test]
fn a_leaf_is_strong_from_a_twentieth_of_its_cell_on() {
    let of = |weight: f32| is_strong(&leaf(weight, 0.0));
    assert!(!of(0.05_f32.next_down()));
    assert!(of(0.05));
    assert!(of(0.05_f32.next_up()));
    let glare = Leaf {
        kind: LeafKind::Glare,
        ..leaf(1.0, 0.0)
    };
    assert!(!is_strong(&glare));
}

/// Fails when Fire is not `100/M` times `sum w f L V`, the mean spread is not weighted by
/// `w L V`, the unpaired share reads the light, or a figure without light is not as stated.
///
/// Under the fading dome the leaf along the eye has the light 1 and the leaf at 60 degrees
/// 0.5. With the weights 0.25 and 0.5 and the fills 0.25 and 0.75:
/// `100 x (0.25 x 0.25 x 1 + 0.5 x 0.75 x 0.5) = 25`. Both `w L` are 0.25, so the mean spread
/// is the mean of the two angles.
#[test]
fn positive_weight_and_empty_denominators() {
    let (first, second) = (angle_of_fill(0.25), angle_of_fill(0.75));
    let paired = [
        (leaf(0.25, 0.0), Spread::Paired(first)),
        (leaf(0.5, 60.0), Spread::Paired(second)),
    ];
    let unpaired = (leaf(0.25, 0.0), Spread::Unpaired);
    let figures = of_cell(&[paired[0], paired[1], unpaired]);
    near(figures.fire, 25.0, "fire");
    near(figures.unpaired_pct, 25.0, "unpaired");
    near(
        figures.spread_deg.expect("returned light"),
        f64::midpoint(f64::from(first), f64::from(second)),
        "spread",
    );

    // Both paired returns leave through the back.
    let blocked = paired.map(|(leaf, spread)| {
        let down = Leaf {
            down_facing: true,
            ..leaf
        };
        (down, spread)
    });
    let dark = of_cell(&[blocked[0], blocked[1], unpaired]);
    assert_eq!(dark.fire.to_bits(), 0);
    assert_eq!(dark.spread_deg, None);
    near(dark.unpaired_pct, 25.0, "unpaired in the dark");

    // One of them again, both wavelengths leaving alike: a measured zero.
    let alike = (paired[0].0, Spread::Paired(0.0));
    let zero = of_cell(&[alike, blocked[1]]);
    assert_eq!(zero.fire.to_bits(), 0);
    assert_eq!(zero.spread_deg, Some(0.0));

    let none = of_cell(&[unpaired]);
    assert_eq!((none.fire.to_bits(), none.spread_deg), (0, None));
}

/// Fails when a miss or a cell that is not finite counts in the mean, a hit without a leaf
/// does not, or a pose without a sample has a figure.
#[test]
fn the_figures_are_means_over_the_cells_on_the_stone() {
    let lit = [(leaf(0.25, 0.0), Spread::Paired(angle_of_fill(1.0)))];
    let broken = [(leaf(f32::NAN, 0.0), Spread::NotRead)];
    let (ledger, spreads) = written([Some(&lit), Some(&[]), Some(&broken), None]);
    let figures =
        fire_figures(&ledger, &spreads, &Sky::fading_dome(), Head::none()).expect("two samples");
    // 100 x 0.25 / 2.
    near(figures.fire, 12.5, "fire");

    let (ledger, spreads) = written([None; 4]);
    let figures = fire_figures(&ledger, &spreads, &Sky::standard(), Head::none());
    assert_eq!(figures, None);
}

/// Fails when the spreads of one ledger are summed over another of the same length.
#[test]
#[should_panic(expected = "the spreads are those of another ledger")]
fn spreads_of_another_ledger_are_refused() {
    let one = [(leaf(0.25, 0.0), Spread::Unpaired)];
    let other = [(leaf(0.5, 0.0), Spread::Unpaired)];
    let (_, spreads) = written([Some(&one), None, None, None]);
    let (ledger, _) = written([Some(&other), None, None, None]);
    let _ = fire_figures(&ledger, &spreads, &Sky::standard(), Head::none());
}

/// Fails when a wider unsaturated spread does not raise Fire at the same light.
#[test]
fn paired_unsaturated_spreads_increase_fire_at_fixed_light() {
    let fire = |fill| of_cell(&[(leaf(0.4, 0.0), Spread::Paired(angle_of_fill(fill)))]).fire;
    near(fire(0.25), 10.0, "a quarter");
    near(fire(0.75), 30.0, "three quarters");
}

/// Fails when the mean spread of one leaf is not its spread, or two are not weighted by
/// `w L V`, or a traced leaf's spread is not the difference of Snell's law at 420 and 620 nm.
///
/// Light goes straight down through the table of a diamond prism and leaves a slope that is
/// tilted by 15 degrees, at `asin(n sin 15)` from its normal at each wavelength.
#[test]
fn the_mean_spread_of_a_prism_is_its_snell_difference() {
    let one = of_cell(&[(leaf(0.3, 0.0), Spread::Paired(0.8))]);
    near(one.spread_deg.expect("light"), 0.8, "one leaf");
    // (0.2 x 0.4 + 0.6 x 1.0) / 0.8.
    let two = of_cell(&[
        (leaf(0.2, 0.0), Spread::Paired(0.4)),
        (leaf(0.6, 0.0), Spread::Paired(1.0)),
    ]);
    near(two.spread_deg.expect("light"), 0.85, "two leaves");

    let planes = shallow_roof(15.0);
    let material = GemMaterial::diamond();
    let eval = prepare(&planes, &material);
    let ledger = trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, 24, Some(2), false).expect("a solid");
    let spreads = leaf_spreads(eval.stone(), &eval, &ledger);
    let sine = 15.0_f64.to_radians().sin();
    let [blue, red] =
        [420.0, 620.0].map(|nm| (f64::from(material.dispersion.evaluate(nm)) * sine).asin());
    let expected = (blue - red).to_degrees();
    let mut checked = 0;
    let mut rest = spreads.leaves.as_slice();
    for cell in &ledger.cells {
        let leaves = ledger.leaves_of(cell);
        let (of_cell, later) = rest.split_at(leaves.len());
        rest = later;
        for (leaf, &(_, spread)) in leaves.iter().zip(of_cell) {
            if !is_strong(leaf) {
                assert_eq!(spread, Spread::NotRead);
                continue;
            }
            // Through the table and straight out of a slope.
            if path_events(ledger.path(cell, leaf)).count() != 2 {
                continue;
            }
            let Spread::Paired(delta) = spread else {
                panic!("a leaf out of a slope is paired: {spread:?}");
            };
            assert!(
                (f64::from(delta) - expected).abs() < 2.0e-3,
                "{delta} against {expected}"
            );
            checked += 1;
        }
    }
    assert!(checked > 100, "{checked}");
}

/// Fails when the figure does not read the sky and the head it is handed, or summing again
/// under another light follows a path again.
#[test]
fn fire_follows_the_sky_and_the_head_it_is_handed() {
    let material = GemMaterial::diamond();
    for (name, planes) in designs() {
        let eval = prepare(&planes, &material);
        let ledger =
            trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, 24, Some(2), false).expect("a solid");
        assert_eq!(eval.leaf_retraces(), 0, "{name}");
        let spreads = leaf_spreads(eval.stone(), &eval, &ledger);
        let strong = ledger.leaves.iter().filter(|leaf| is_strong(leaf)).count();
        assert!(strong > 0, "{name}");
        assert_eq!(eval.leaf_retraces(), strong, "{name}");

        let fire = |sky: &Sky, head| {
            fire_figures(&ledger, &spreads, sky, head)
                .expect("samples")
                .fire
        };
        let without = fire(&Sky::standard(), Head::none());
        let with = fire(&Sky::standard(), Head::soft(STANDARD_HEAD_DEG));
        assert!(with < without, "{name}: {with} against {without}");
        let fading = fire(&Sky::fading_dome(), Head::none());
        assert!(fading.to_bits() != without.to_bits(), "{name}: {fading}");
        assert_eq!(eval.leaf_retraces(), strong, "{name}: relighting traced");
    }
}

/// Fails when Fire counts light that Brilliance does not, under any dome.
#[test]
fn fire_never_exceeds_brilliance() {
    let material = GemMaterial::diamond();
    for (name, planes) in designs() {
        let eval = prepare(&planes, &material);
        let ledger =
            trace_pose_ledger(&eval, 0.0, FACE_UP_PITCH, 24, Some(2), false).expect("a solid");
        let spreads = leaf_spreads(eval.stone(), &eval, &ledger);
        for sky in [
            Sky::standard(),
            Sky::other_motion(),
            Sky::even_dome(),
            Sky::fading_dome(),
            Sky::mid_dome(),
        ] {
            let head = Head::soft(STANDARD_HEAD_DEG);
            let mut energy = BudgetSink::new(ledger.eye, [(sky.clone(), head)]);
            ledger.replay(&mut energy);
            let records = energy.finish().records.expect("samples");
            let fire = fire_figures(&ledger, &spreads, &sky, head)
                .expect("samples")
                .fire;
            assert!(
                fire > 0.0 && fire <= records[0].brilliance_pct + 1.0e-4,
                "{name}, {sky:?}: {fire} against {}",
                records[0].brilliance_pct
            );
        }
    }
}
