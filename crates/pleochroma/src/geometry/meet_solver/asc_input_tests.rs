//! An original ASC box from text to solved and reconstructed schedule.

use std::f64::consts::FRAC_1_SQRT_2;

use pleochroma_formats::asc::{AscSchedule, parse_asc};

use super::{
    Block, MeetConstraint, SolveControl, SolveStrategy, build_reconstructed_schedule,
    classify_blocks, meet_tier_inputs_from_asc, solve_meet_points_with_facts,
};

/// A box of half-width 1 and half-height 0.6 on a 4-tooth gear: a girdle with two aliases, a
/// flat table, a flat culet (negative distance), a crown facet with a stated meet, two
/// pavilion facets with an unrecognised and an ordinary instruction, and a row without notes.
/// The masts of the meet rows are not the solved ones.
const BOX_ASC: &str = "GemCad 5.0
g 4 0.0
y 1 n
I 1.54
a 90 1.0 0 n G2 1 2 3 n G1 G Set stone size
a 0 0.6 n T G Level girdle
a 0 -0.6 n Culet G Set girdle width
a 45 0.9 0.5 n C1 G Meet G1, T
a -45 0.7 0.5 n P1 G Polish with care
a -45 0.7 2.5 n P2 G Cut to centerpoint
a -45 0.7 1.5 n P3
";

/// The rows of [`BOX_ASC`] that form the solved box (all but the row without notes).
const SOLVED_ROWS: usize = 6;

fn schedule() -> AscSchedule {
    parse_asc(BOX_ASC).expect("an original box schedule")
}

/// Every instruction becomes its own constraint. Fails when `LevelGirdle` is read as
/// `MeetExisting`, when aliases are reordered, when the culet loses its sign or when a pick
/// is manufactured.
#[test]
fn asc_rows_convert_to_their_constraints_names_indices_and_signs() {
    use MeetConstraint::{MeetExisting, MeetNamed, ScaleReference};
    let parsed = schedule();
    let before = parsed.clone();
    let inputs = meet_tier_inputs_from_asc(&parsed);
    assert_eq!(parsed, before, "the conversion reads the schedule only");

    let angles: [f64; 7] = [90.0, 0.0, -0.0, 45.0, -45.0, -45.0, -45.0];
    let indices: [&[f64]; 7] = [
        &[0.0, 1.0, 2.0, 3.0],
        &[],
        &[],
        &[0.5],
        &[0.5],
        &[2.5],
        &[1.5],
    ];
    let names: [&[&str]; 7] = [
        &["G2", "G1"],
        &["T"],
        &["Culet"],
        &["C1"],
        &["P1"],
        &["P2"],
        &["P3"],
    ];
    let constraints = [
        ScaleReference(1.0),
        ScaleReference(0.6),
        ScaleReference(0.6),
        MeetNamed(vec!["G1".to_owned(), "T".to_owned()]),
        MeetExisting,
        MeetExisting,
        MeetExisting,
    ];
    assert_eq!(inputs.len(), constraints.len());
    for (row, input) in inputs.iter().enumerate() {
        assert_eq!(
            input.angle_deg.to_bits(),
            angles[row].to_bits(),
            "row {row}"
        );
        assert_eq!(input.indices, indices[row], "row {row}");
        assert_eq!(input.names, names[row], "row {row}");
        assert_eq!(input.constraint, constraints[row], "row {row}");
        assert!(input.pick.is_none(), "row {row}: no pick is manufactured");
    }
    let blocks = classify_blocks(&inputs);
    assert_eq!(
        blocks[..3],
        [Block::Girdle, Block::Crown, Block::Pavilion],
        "the two flat rows differ only by the sign of their zero"
    );
}

/// `n . x` for the facet at `angle_deg` and tooth `index` of the 4-tooth gear.
fn height(angle_deg: f64, index: f64, x: [f64; 3]) -> f64 {
    let theta = angle_deg.abs().to_radians();
    let phi = std::f64::consts::TAU * index / 4.0;
    let up = if angle_deg > 0.0 { 1.0 } else { -1.0 };
    let normal = [
        theta.sin() * phi.cos(),
        up * theta.cos(),
        theta.sin() * phi.sin(),
    ];
    normal[2].mul_add(x[2], normal[0].mul_add(x[0], normal[1] * x[1]))
}

/// The closed subset solves to the corners worked out by hand and reconstructs into
/// the schedule. The stated meet takes the corner `(1, 0.6, 1)` of girdle and table, the
/// unnamed pavilion rows the first level past first touch. Fails when an anchor is moved,
/// a meet row keeps its file mast or the stated names are ignored.
#[test]
fn the_solved_box_reconstructs_with_retained_anchors_and_calculated_corners() {
    let mut original = schedule();
    original.tiers.truncate(SOLVED_ROWS);
    let inputs = meet_tier_inputs_from_asc(&original);
    let before = format!("{inputs:?}");
    let (solved, facts) =
        solve_meet_points_with_facts(original.gear_teeth_abs(), &inputs, &SolveControl::default())
            .expect("a small box");
    assert_eq!(
        format!("{inputs:?}"),
        before,
        "the solve reads its input only"
    );

    // Stated meet: the corner (1, 0.6, 1); n = (1/2, 1/sqrt 2, 1/2).
    let crown = 0.6_f64.mul_add(FRAC_1_SQRT_2, 1.0);
    // Rank one: the first corner below first touch, 1 - 0.6 / sqrt 2.
    let pavilion = 0.6_f64.mul_add(-FRAC_1_SQRT_2, 1.0);
    let expected = [1.0, 0.6, 0.6, crown, pavilion, pavilion];
    for (row, tier) in solved.iter().enumerate() {
        if row < 3 {
            assert_eq!(tier.mast.to_bits(), expected[row].to_bits(), "anchor {row}");
            assert_eq!(tier.strategy, SolveStrategy::ScaleReference, "row {row}");
        } else {
            assert!(
                (tier.mast - expected[row]).abs() <= 1e-12,
                "row {row}: {} vs {}",
                tier.mast,
                expected[row]
            );
            assert_eq!(tier.strategy, SolveStrategy::DependencyOrder, "row {row}");
        }
    }
    assert_eq!(facts[3].constructive.enforced_named, [0, 1]);
    assert!(facts[3].final_named_complete);

    let rebuilt = build_reconstructed_schedule(&original, &solved).expect("every row is solved");
    for (row, (tier, source)) in rebuilt.tiers.iter().zip(&original.tiers).enumerate() {
        assert_eq!(tier.mast.to_bits(), solved[row].mast.to_bits(), "row {row}");
        assert_eq!(tier.angle_deg.to_bits(), source.angle_deg.to_bits());
        assert_eq!(tier.indices, source.indices);
        assert_eq!(tier.notes, source.notes);
        assert_eq!(tier.names(), source.names());
    }
    // Each reconstructed facet plane passes through its calculated corner.
    for (row, corner) in [
        (3, [1.0, 0.6, 1.0]),
        (4, [1.0, 0.6, 1.0]),
        (5, [-1.0, 0.6, -1.0]),
    ] {
        let tier = &rebuilt.tiers[row];
        let on_corner = height(tier.angle_deg, tier.indices[0], corner);
        assert!((on_corner - tier.mast).abs() <= 1e-12, "row {row}");
    }
}
