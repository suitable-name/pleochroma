//! Tests of the scored pass of a Preferred rule: every stage ranks poses and designs by
//! `volume * factor`, and the volume objective stays the scale bit for bit.

use glam::DVec3;
use pleochroma::optics::materials::GemMaterial;

use super::{
    DesignHull, EXACT_LEVEL, EXACT_SPINS, FitInput, FitPass, Objective, OrientCandidate,
    OrientRegion, SupportWorkspace, fit_shortlisted_for_pass, fit_single_stones_ruled,
    generate_orientations, opposite_pairs, rescale_pose, screen_designs_for_pass,
    search_orientations, shortlist, tests::make_box_hull,
};
use crate::{
    crystal_axis::{CrystalOrientation, OrientationRule, OrientationRuleKind, RuleStrength},
    rough_plan::{PlanSettings, orientation::ResolvedRule, shape::base::block_halfspaces},
};

const IDENTITY: [[f64; 3]; 3] = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];

/// A proper rotation whose table normal (`axes[1]`) is the rough's x axis: a stone lying down.
const LYING: [[f64; 3]; 3] = [[0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, -1.0]];

/// The rule "crystal axis along the table normal" (the axis is vertical, the rough's y) within
/// 5 degrees, Preferred at `percent_per_deg` percent of the value per degree beyond.
fn table_across(percent_per_deg: f64) -> ResolvedRule {
    ResolvedRule::from_rule(
        &OrientationRule {
            kind: OrientationRuleKind::TableAcross,
            tolerance_deg: 5.0,
            strength: RuleStrength::Preferred {
                weight_per_deg: percent_per_deg,
            },
        },
        CrystalOrientation::from_angles(0.0, 0.0, None),
        &GemMaterial::by_name("Sapphire").expect("sapphire is a built-in material"),
    )
    .expect("a rule that applies")
}

/// The settings of the fits here: a minimum width no stone of the tests comes near.
fn settings() -> PlanSettings {
    PlanSettings {
        min_width_mm: 0.01,
        ..PlanSettings::default()
    }
}

/// The value a fit delivers under `rule`: volume times the factor of its pose.
fn delivered(rule: &ResolvedRule, fit: &super::SingleFit) -> f64 {
    fit.volume_mm3 * rule.factor_for_exact_axes(&fit.pose.axes)
}

/// A 1.2 × 6 × 7 slab. Its thin axis `u` is `degrees` from vertical. The other
/// two axes are `w` in the same xy plane and the rough's z axis.
fn tilted_slab(degrees: f64) -> Vec<(DVec3, f64)> {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let u = DVec3::new(sin, cos, 0.0);
    let w = DVec3::new(-cos, sin, 0.0);
    vec![
        (u, 0.6),
        (-u, 0.6),
        (w, 3.0),
        (-w, 3.0),
        (DVec3::Z, 3.5),
        (-DVec3::Z, 3.5),
    ]
}

/// Checks that the preferred fit meets the entire exact table
/// and that the table itself beats the polished plain and cone passes.
///
/// A 45° slab puts both competing poses of the 1 × 6 × 5 plate on the grid.
/// With the long axis along z, a 45° spin aligns the thin axis with the slab normal.
/// This permits scale 7/6 but has zero value. With the long axis along the diagonal
/// `w`, the plate fits at unit scale and scores 30 × (1 − 40 × 0.02) = 6.
/// Inside the 5° cone the long axis alone projects at least 6 × cos(50°) onto
/// the thin axis of the slab, limiting the scale to 1.2 / (6 × cos(50°)).
#[test]
fn a_preferred_rule_finds_the_best_scored_pose_of_the_exact_table() {
    let rule = table_across(2.0);
    let region = tilted_slab(45.0);
    let hull = make_box_hull(1, 1.0, 6.0, 5.0);
    let settings = settings();
    let input = FitInput {
        region: &region,
        coarse_region: &region,
        hulls: std::slice::from_ref(&hull),
        settings: &settings,
        keep: 1,
        mesh: None,
    };
    assert!(
        (rule.factor_for_exact_axes(&IDENTITY) - 1.0).abs() < 1e-12,
        "the rule's axis is not the rough's y: the scenario assumes a vertical axis"
    );
    assert!(
        rule.factor_for_exact_axes(&LYING) < 1e-12,
        "a lying stone should be far outside the rule (factor {})",
        rule.factor_for_exact_axes(&LYING)
    );

    // The best value over the exact table, and the factor of its pose.
    let (mut brute, mut brute_factor) = (0.0_f64, 0.0_f64);
    for orient in generate_orientations(EXACT_LEVEL, EXACT_SPINS) {
        let Some(fit) = rescale_pose(&region, &hull, orient.axes, &settings, None) else {
            continue;
        };
        let factor = rule.factor_for_exact_axes(&orient.axes);
        if fit.volume_mm3 * factor > brute {
            brute = fit.volume_mm3 * factor;
            brute_factor = factor;
        }
    }

    let plain = fit_single_stones_ruled(&input, None, &mut |_| true).expect("not cancelled");
    let raw = plain.first().expect("the plain fit places the plate");
    let raw_scored = delivered(&rule, raw);
    assert!(
        raw_scored.abs() < 1e-12,
        "the horizontal plate has no value"
    );
    assert!(
        brute >= 6.0 * (1.0 - 1e-9),
        "the diagonal fits at unit scale"
    );
    let cone = fit_single_stones_ruled(&input, Some(&rule.as_required()), &mut |_| true)
        .expect("not cancelled");
    let cone_best = cone.first().map_or(0.0, |fit| delivered(&rule, fit));
    eprintln!(
        "RA_CK/1 (a): table best {brute:.5} (factor {brute_factor:.3}), raw best delivers \
         {raw_scored:.5} (volume {:.5}), cone pass delivers {cone_best:.5}",
        raw.volume_mm3
    );

    assert!(
        brute_factor > 0.0 && brute_factor < 1.0,
        "the table's best scored pose must lie in the penalty zone, its factor is {brute_factor}"
    );
    assert!(
        brute > 1.001 * raw_scored.max(cone_best),
        "the scenario lost its meaning: the table's best {brute} must beat the plain pass's \
         {raw_scored} and the cone pass's {cone_best}"
    );

    let fits = fit_single_stones_ruled(&input, Some(&rule), &mut |_| true).expect("not cancelled");
    let best = fits.first().expect("the design is placed");
    assert!(
        delivered(&rule, best) >= brute * (1.0 - 1e-9),
        "the delivered value {} is below the table's best {brute}",
        delivered(&rule, best)
    );
}

/// At 60° the raw optimum along z needs a spin between the table's 11.25° steps.
/// The plain and scored searches can polish the same diagonal seed.
///
/// The diagonal (-3, 5, 0) is about 30.96° from vertical. Polishing toward 30°
/// increases both scale and factor. Compare polished fits with each other and
/// independently require the preferred fit to cover the entire discrete table.
#[test]
fn the_preferred_fit_covers_the_exact_table_on_an_off_grid_slab() {
    let rule = table_across(2.0);
    let region = tilted_slab(60.0);
    let hull = make_box_hull(1, 1.0, 6.0, 5.0);
    let settings = settings();
    let input = FitInput {
        region: &region,
        coarse_region: &region,
        hulls: std::slice::from_ref(&hull),
        settings: &settings,
        keep: 1,
        mesh: None,
    };
    let mut brute = 0.0_f64;
    let mut factor = 0.0;
    for orient in generate_orientations(EXACT_LEVEL, EXACT_SPINS) {
        let fit = rescale_pose(&region, &hull, orient.axes, &settings, None)
            .expect("every orientation fits the slab above the minimum width");
        let value = delivered(&rule, &fit);
        if value > brute {
            brute = value;
            factor = rule.factor_for_exact_axes(&orient.axes);
        }
    }
    assert!(factor > 0.0 && factor < 1.0, "the best pose pays a penalty");
    let plain = fit_single_stones_ruled(&input, None, &mut |_| true).expect("not cancelled");
    let raw = plain.first().expect("the plain fit places the plate");
    let raw_scored = delivered(&rule, raw);
    let cone = fit_single_stones_ruled(&input, Some(&rule.as_required()), &mut |_| true)
        .expect("not cancelled");
    let cone_best = cone.first().map_or(0.0, |fit| delivered(&rule, fit));
    assert!(brute > 1.001 * cone_best, "the penalty zone beats the cone");
    let preferred =
        fit_single_stones_ruled(&input, Some(&rule), &mut |_| true).expect("not cancelled");
    let best = preferred.first().expect("the design is placed");
    let scored = delivered(&rule, best);
    assert!(scored >= brute * (1.0 - 1e-9));
    assert!(
        scored > 1.001 * raw_scored.max(cone_best),
        "polished scores: preferred {scored}, plain {raw_scored}, cone {cone_best}"
    );
}

/// A cube of side 1 turned by `degrees` about its z axis, in the design frame: its best pose
/// has the table normal (the design's y) that far off the rough's axes.
fn turned_cube(entry_id: i64, degrees: f64) -> DesignHull {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let mut vertices = Vec::new();
    for sx in [-0.5_f64, 0.5] {
        for sy in [-0.5_f64, 0.5] {
            for sz in [-0.5_f64, 0.5] {
                vertices.push([sy.mul_add(-sin, sx * cos), sy.mul_add(cos, sx * sin), sz]);
            }
        }
    }
    DesignHull {
        entry_id,
        vertices,
        volume: 1.0,
        width: 1.0,
    }
}

/// The shortlist of a scored pass is cut by `volume * factor`, not by the raw
/// screening volume. 48 bars (1 x L x 1, L from 8 to 16, table normal along the bar) fit a
/// 20 x 3 x 3 rough lying down with raw volumes 31 to 125, but lying down is far outside the
/// rule (factor 0 at 1.5 percent per degree), and upright they hardly fit. The design D, a unit
/// cube turned 25 degrees in its own frame (volume at most 27, below every bar), fits best with
/// its table normal 25 degrees off the vertical (factor 0.7): in the penalty zone. With
/// `keep = 1` the cap is 48 of 49 designs: the plain screening ranks D last and drops it, the
/// scored screening ranks it first. The exact stage then delivers D at more than 1.2 times what
/// the cone pass gets out of it (the cube misaligned by 20 degrees: k about 2.34, volume 12.8,
/// against about 18.9 at the aligned pose).
#[test]
fn the_scored_pass_shortlists_by_volume_times_factor() {
    const D: i64 = 100;
    let rule = table_across(1.5);
    let mut hulls: Vec<DesignHull> = (0..48_u32)
        .map(|index| {
            let length = 8.0 + 8.0 * f64::from(index) / 47.0;
            make_box_hull(1 + i64::from(index), 1.0, length, 1.0)
        })
        .collect();
    hulls.push(turned_cube(D, 25.0));
    let region = block_halfspaces(20.0, 3.0, 3.0);

    let plain = screen_designs_for_pass(&region, &hulls, None, &FitPass::Plain, &mut |_| true)
        .expect("not cancelled");
    let score_of =
        |scores: &[(i64, f64)], id: i64| scores.iter().find(|s| s.0 == id).expect("scored").1;
    let d_plain = score_of(&plain, D);
    let weakest_bar = plain
        .iter()
        .filter(|s| s.0 != D)
        .map(|s| s.1)
        .fold(f64::INFINITY, f64::min);
    eprintln!("RA_CK/1 (b): plain screening: D {d_plain:.3}, weakest bar {weakest_bar:.3}");
    assert!(
        d_plain < weakest_bar,
        "precondition: the cube ({d_plain}) must screen below every bar ({weakest_bar})"
    );
    assert!(
        !shortlist(&plain, 1).contains(&D),
        "precondition: the plain shortlist must drop the cube"
    );

    let scored =
        screen_designs_for_pass(&region, &hulls, None, &FitPass::Scored(rule), &mut |_| true)
            .expect("not cancelled");
    let best_bar = scored
        .iter()
        .filter(|s| s.0 != D)
        .map(|s| s.1)
        .fold(0.0_f64, f64::max);
    eprintln!(
        "RA_CK/1 (b): scored screening: D {:.3}, best bar {best_bar:.3}",
        score_of(&scored, D)
    );
    assert!(
        score_of(&scored, D) > best_bar,
        "the cube's value ({}) must beat every bar's ({best_bar})",
        score_of(&scored, D)
    );
    let chosen = shortlist(&scored, 1);
    assert_eq!(chosen.len(), 48);
    assert!(chosen.contains(&D), "the scored shortlist dropped the cube");
    assert_eq!(chosen.first(), Some(&D), "the cube ranks first by value");

    // The exact stage on D and two bars: the scored pass delivers D at a value well above what
    // the cone pass (the pose a plain pass reaches) gets out of D.
    let settings = settings();
    let few = [hulls[0].clone(), hulls[47].clone(), hulls[48].clone()];
    let fit_of_d = |pass: &FitPass, hulls: &[DesignHull]| {
        let fits = fit_shortlisted_for_pass(&region, hulls, &settings, None, pass, &mut |_| true)
            .expect("not cancelled");
        let fit = fits
            .into_iter()
            .find(|fit| fit.entry_id == D)
            .expect("the cube is fitted");
        fit.volume_mm3 * rule.factor_for_exact_axes(&fit.pose.axes)
    };
    let scored_value = fit_of_d(&FitPass::Scored(rule), &few);
    let cone_value = fit_of_d(&FitPass::Cone(rule.as_required()), &few[2..]);
    eprintln!("RA_CK/1 (b): D delivers {scored_value:.3} scored, {cone_value:.3} in the cone");
    assert!(
        scored_value > 1.2 * cone_value,
        "the scored pass must beat the cone pass for the cube: {scored_value} vs {cone_value}"
    );
}

/// The volume objective's key is the scale itself, bit for bit (no multiply),
/// so the plain and Required paths do exactly what they did; a scored key of a pose inside the
/// tolerance is the scale too (weight 1), and a pose the rule gives nothing for has weight 0.
#[test]
fn objective_volume_keys_are_the_scale_bit_for_bit() {
    let samples = [
        0.0,
        1.0,
        1.0 + f64::EPSILON,
        0.1,
        3.333_333_333_333_333_5,
        1e-300,
        f64::MIN_POSITIVE / 3.0,
        12_345.678,
        f64::MAX,
    ];
    let rule = table_across(2.0);
    for k in samples {
        for axes in [IDENTITY, LYING] {
            assert_eq!(Objective::Volume.key(k, &axes).to_bits(), k.to_bits());
        }
        assert_eq!(Objective::Volume.scored_weight(&IDENTITY), None);
        assert_eq!(
            Objective::Volume.weight(&IDENTITY).to_bits(),
            1.0_f64.to_bits()
        );
        assert_eq!(
            Objective::Scored(&rule).key(k, &IDENTITY).to_bits(),
            k.to_bits(),
            "inside the tolerance the weight is exactly 1"
        );
    }
    assert_eq!(Objective::Scored(&rule).scored_weight(&LYING), Some(0.0));
    assert_eq!(Objective::Scored(&rule).key(2.0, &LYING), 0.0);
}

/// The pruning of the exact search stays valid under a scored objective: the
/// bound `scale_bound * weight` never drops an orientation that would have entered, so the
/// pruned search holds the same candidates, key and scale bit for bit, as the search that solves
/// every orientation.
#[test]
fn pruning_under_a_scored_objective_leaves_the_search_bit_identical() {
    let rule = table_across(2.0);
    let region = tilted_slab(60.0);
    let hull = make_box_hull(1, 1.0, 6.0, 5.0);
    let orients = generate_orientations(EXACT_LEVEL, EXACT_SPINS);
    let pairs = opposite_pairs(&region);
    assert_eq!(pairs.len(), 3, "the slab has three pairs of opposite faces");
    let mut workspace = SupportWorkspace::new(region.len());
    let bits = |kept: &[OrientCandidate]| -> Vec<[u64; 3]> {
        kept.iter()
            .map(|held| [held.key.to_bits(), held.k.to_bits(), held.quat.w.to_bits()])
            .collect()
    };

    let objective = Objective::Scored(&rule);
    let (full, full_solves) = search_orientations(
        &hull,
        &orients,
        OrientRegion {
            region: &region,
            pairs: &[],
        },
        &mut workspace,
        None,
        objective,
        &mut || true,
    )
    .expect("not cancelled");
    let (pruned, pruned_solves) = search_orientations(
        &hull,
        &orients,
        OrientRegion {
            region: &region,
            pairs: &pairs,
        },
        &mut workspace,
        None,
        objective,
        &mut || true,
    )
    .expect("not cancelled");

    assert!(!full.is_empty(), "the scored search found nothing");
    assert_eq!(bits(&pruned), bits(&full), "pruning changed the result");
    assert!(
        pruned_solves <= full_solves,
        "pruning solved more LPs ({pruned_solves}) than the full search ({full_solves})"
    );
    for held in &full {
        assert!(
            held.key <= held.k,
            "a weight above 1: key {} k {}",
            held.key,
            held.k
        );
    }
}
