//! Tests for the shares of the width and the center points of [`crate::design::TierTarget`]
//! (the part of the target tests that follows `targets.rs`, which holds the millimeter kinds).

use super::targets::{
    GIRDLE, TABLE, author_target_as_the_editor_does, standard_round_brilliant_6_5mm_girdle,
};
use crate::{
    design::{
        ConstraintTier, Design, DesignSolveError, MissingAnchor, ScheduleMeta, TargetResolveError,
        TierTarget,
        tier::{BREAK_INDICES, MAIN_INDICES},
    },
    preform::PreformSpec,
};
use glam::DVec3;
use pleochroma::geometry::{
    meet_solver::{Block, MeetConstraint},
    stone_metrics::{SolidMetrics, SolidStatus, StoneProportions, build_solid_mesh, measure_solid},
};

/// A tier with an explicit constraint.
fn tier(name: &str, angle_deg: f64, indices: &[f64], constraint: MeetConstraint) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// The index positions between the eight mains: the corner facets of an octagon.
const CORNER_INDICES: [f64; 8] = [6.0, 18.0, 30.0, 42.0, 54.0, 66.0, 78.0, 90.0];

/// A design of `tiers` over a rough tall enough that it never cuts the stone, with no stone
/// size.
fn octagon_design(tiers: Vec<ConstraintTier>) -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 6.0),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    )
}

/// An octagonal stone: table, crown main, girdle at scale 1 (all eight faces at the mains'
/// azimuths, so the girdle line is level) and a pavilion main at `pavilion`.
fn octagon_tiers(pavilion: MeetConstraint) -> Vec<ConstraintTier> {
    vec![
        tier("Table", 0.0, &[], MeetConstraint::ScaleReference(0.32)),
        tier(
            "Crown Main",
            34.5,
            &MAIN_INDICES,
            MeetConstraint::ScaleReference(0.59),
        ),
        tier(
            "Girdle",
            90.0,
            &MAIN_INDICES,
            MeetConstraint::ScaleReference(1.0),
        ),
        tier("Pavilion Main", -41.0, &MAIN_INDICES, pavilion),
    ]
}

/// What the solved stone of a design measures, as shares of its width where they are shares.
struct Stone {
    metrics: SolidMetrics,
    /// The girdle's thinnest line thickness (the band without a line) over the width.
    girdle_share: f64,
    /// The table's width over the width, when the stone has a table.
    table_share: Option<f64>,
    /// Every ring corner of the solid, duplicates included.
    corners: Vec<DVec3>,
}

/// Solves `design` and measures its stone.
fn measure_stone(design: &Design) -> Stone {
    let solved = design
        .solve()
        .unwrap_or_else(|error| panic!("the design must solve: {error}"));
    let planes = design.planes_from_solved(&solved);
    let metrics = measure_solid(&planes).expect("must measure as a solid");
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("must close into a real solid");
    };
    let proportions = StoneProportions::from_solid(&metrics, &mesh, &planes);
    let girdle = design
        .girdle_level(&solved)
        .map_or(metrics.girdle_thickness, |level| {
            Some(level.thickness.0.max(0.0))
        })
        .expect("the stone has a girdle");
    Stone {
        girdle_share: girdle / metrics.width_axis,
        table_share: proportions.table_percent.map(|percent| percent / 100.0),
        corners: mesh
            .rings
            .iter()
            .flat_map(|(_, ring)| ring.iter().copied())
            .collect(),
        metrics,
    }
}

/// Fails unless `left` and `right` are within `tolerance`.
fn assert_close(label: &str, left: f64, right: f64, tolerance: f64) {
    assert!(
        (left - right).abs() <= tolerance,
        "{label}: {left:.6} and {right:.6} differ by more than {tolerance}"
    );
}

/// Authors a center point on `tier`, as the editor does.
fn author_center_point(design: &mut Design, tier: usize) {
    author_target_as_the_editor_does(design, tier, TierTarget::CenterPoint);
}

/// The constraint of tier `tier` in the resolved inputs, as an explicit mast.
fn resolved_mast(design: &Design, tier: usize) -> f64 {
    let inputs = design
        .resolved_meet_tier_inputs()
        .unwrap_or_else(|error| panic!("the targets must resolve: {error}"));
    match &inputs[tier].constraint {
        MeetConstraint::ScaleReference(mast) => *mast,
        other => panic!("tier {tier} resolved to {other:?}, not a scale reference"),
    }
}

#[test]
fn the_new_kinds_know_their_unit_and_their_usable_values() {
    assert!(TierTarget::CenterPoint.is_usable());
    assert!(!TierTarget::CenterPoint.is_millimeters());
    for target in [
        TierTarget::GirdleThicknessRatio(0.02),
        TierTarget::TableWidthRatio(0.55),
    ] {
        assert!(target.is_usable() && !target.is_millimeters(), "{target:?}");
    }
    for bad in [0.0, -0.1, f64::NAN, f64::INFINITY] {
        assert!(!TierTarget::GirdleThicknessRatio(bad).is_usable(), "{bad}");
        assert!(!TierTarget::TableWidthRatio(bad).is_usable(), "{bad}");
    }
    for target in [
        TierTarget::DepthMm(1.0),
        TierTarget::GirdleThicknessMm(1.0),
        TierTarget::TableWidthMm(1.0),
    ] {
        assert!(target.is_usable() && target.is_millimeters(), "{target:?}");
    }
}

/// A share and the millimeter value that equals it (`share * girdle width`) are the same
/// target, so they resolve to the same masts.
#[test]
fn a_share_resolves_to_the_masts_of_its_millimeter_twin() {
    for (tier, share, millimeters) in [
        (
            GIRDLE,
            TierTarget::GirdleThicknessRatio(0.045),
            TierTarget::GirdleThicknessMm(0.045 * 6.5),
        ),
        (
            TABLE,
            TierTarget::TableWidthRatio(0.54),
            TierTarget::TableWidthMm(0.54 * 6.5),
        ),
    ] {
        let mut by_share = standard_round_brilliant_6_5mm_girdle();
        let mut by_millimeters = by_share.clone();
        let id = by_share.tier_id_at(tier).expect("tier must exist");
        by_share.tier_targets.insert(id, share);
        by_millimeters.tier_targets.insert(id, millimeters);

        let shared = by_share.solve().expect("the share must solve");
        let twin = by_millimeters.solve().expect("the twin must solve");
        for (index, (left, right)) in shared.iter().zip(&twin).enumerate() {
            assert_close(
                &format!("{share:?}, tier {index}"),
                left.mast,
                right.mast,
                1e-9,
            );
        }
    }
}

/// A share needs no stone size: without a girdle width it resolves to the stone that has
/// that share, and to the masts it resolves to with one (to the search tolerance).
#[test]
fn a_share_needs_no_girdle_diameter() {
    for (tier, target) in [
        (GIRDLE, TierTarget::GirdleThicknessRatio(0.045)),
        (TABLE, TierTarget::TableWidthRatio(0.54)),
    ] {
        let mut sized = standard_round_brilliant_6_5mm_girdle();
        let mut bare = sized.clone();
        bare.girdle_diameter_mm = None;
        let id = sized.tier_id_at(tier).expect("tier must exist");
        sized.tier_targets.insert(id, target);
        bare.tier_targets.insert(id, target);

        let stone = measure_stone(&bare);
        match target {
            TierTarget::GirdleThicknessRatio(ratio) => {
                assert_close("girdle share", stone.girdle_share, ratio, 3e-4);
            }
            TierTarget::TableWidthRatio(ratio) => {
                let share = stone.table_share.expect("the stone has a table");
                assert_close("table share", share, ratio, 3e-4);
            }
            _ => unreachable!("the loop holds shares only"),
        }
        let with_size = sized.solve().expect("the sized design must solve");
        let without = bare.solve().expect("the bare design must solve");
        for (index, (left, right)) in with_size.iter().zip(&without).enumerate() {
            assert_close(&format!("tier {index}"), left.mast, right.mast, 5e-3);
        }
    }
}

/// A millimeter target still fails without a girdle width, and a design with only shares
/// does not; an unusable share is refused as any unusable target is.
#[test]
fn only_a_millimeter_target_needs_a_girdle_diameter() {
    let mut design = standard_round_brilliant_6_5mm_girdle();
    design.girdle_diameter_mm = None;
    let girdle = design.tier_id_at(GIRDLE).expect("tier must exist");
    let table = design.tier_id_at(TABLE).expect("tier must exist");

    design
        .tier_targets
        .insert(girdle, TierTarget::GirdleThicknessMm(0.3));
    assert_eq!(
        design.resolved_meet_tier_inputs().err(),
        Some(TargetResolveError::MissingGirdleDiameter)
    );
    // A share beside it does not make the millimeter value resolvable.
    design
        .tier_targets
        .insert(table, TierTarget::TableWidthRatio(0.54));
    assert_eq!(
        design.resolved_meet_tier_inputs().err(),
        Some(TargetResolveError::MissingGirdleDiameter)
    );

    design
        .tier_targets
        .insert(girdle, TierTarget::GirdleThicknessRatio(0.045));
    assert!(design.resolved_meet_tier_inputs().is_ok());

    design
        .tier_targets
        .insert(girdle, TierTarget::GirdleThicknessRatio(0.0));
    assert_eq!(
        design.resolved_meet_tier_inputs().err(),
        Some(TargetResolveError::InvalidTarget { tier_index: GIRDLE })
    );
}

#[test]
fn the_missing_anchor_sentences_name_what_anchors_a_block() {
    assert_eq!(
        MissingAnchor::block_sentence(Block::Crown),
        "Crown has no anchor: set one of its tiers to Center Point, or give one a depth or a \
         girdle thickness."
    );
    assert_eq!(
        MissingAnchor::block_sentence(Block::Pavilion),
        "Pavilion has no anchor: set one of its tiers to Center Point, or give one a depth or a \
         girdle thickness."
    );
    assert_eq!(
        MissingAnchor::block_sentence(Block::Girdle),
        "Girdle has no anchor: give a girdle tier a scale value or a girdle thickness."
    );
    let missing = MissingAnchor {
        blocks: vec![Block::Crown, Block::Girdle],
    };
    assert_eq!(
        missing.to_string(),
        "Crown has no anchor: set one of its tiers to Center Point, or give one a depth or a \
         girdle thickness. Girdle has no anchor: give a girdle tier a scale value or a girdle \
         thickness."
    );
}

/// The sentence about the girdle is the one of a design whose girdle has no size, and each
/// remedy it names makes the design solve.
#[test]
fn both_remedies_of_the_girdle_sentence_make_the_design_solve() {
    let mut bare = standard_round_brilliant_6_5mm_girdle();
    bare.tiers[GIRDLE].constraint = MeetConstraint::MeetExisting;
    let refusal = bare
        .solve()
        .expect_err("the girdle has no anchor")
        .to_string();
    let mut scaled = bare.clone();
    scaled.tiers[GIRDLE].constraint = MeetConstraint::ScaleReference(1.0);
    let mut thick = bare.clone();
    author_target_as_the_editor_does(&mut thick, GIRDLE, TierTarget::GirdleThicknessMm(0.3));

    assert_eq!(refusal, MissingAnchor::block_sentence(Block::Girdle));
    for remedy in ["a scale value", "a girdle thickness"] {
        assert!(refusal.contains(remedy), "{remedy}: {refusal}");
    }
    assert!(scaled.solve().is_ok(), "a scale value anchors the girdle");
    assert!(thick.solve().is_ok(), "a girdle thickness anchors the girdle");
}

/// A pavilion whose first tier is a center point, with the girdle on a scale value, solves: the
/// program places the tier through the unit circle at height 0, which is `sin(angle)` as a mast.
#[test]
fn a_pavilion_cut_to_a_center_point_needs_no_other_anchor() {
    const PAVILION: usize = 3;
    let mut design = octagon_design(octagon_tiers(MeetConstraint::MeetExisting));
    let Err(DesignSolveError::MissingAnchor(missing)) = design.solve() else {
        panic!("a pavilion that meets, with no anchor, cannot solve");
    };
    assert_eq!(missing.blocks, [Block::Pavilion]);
    assert_eq!(
        missing.to_string(),
        "Pavilion has no anchor: set one of its tiers to Center Point, or give one a depth or a \
         girdle thickness."
    );

    author_center_point(&mut design, PAVILION);
    let solved = design
        .solve()
        .unwrap_or_else(|error| panic!("a center point anchors its block: {error}"));
    assert_close(
        "the placed mast",
        solved[PAVILION].mast,
        41.0_f64.to_radians().sin(),
        1e-9,
    );
    assert!(design.is_closed(), "the placed stone closes");
}

/// When another tier of the block states a scale value, the center point tier follows its meets.
#[test]
fn a_center_point_gives_way_to_another_tier_with_a_scale_value() {
    const PAVILION: usize = 3;
    const LOWER_GIRDLE: usize = 4;
    let mut tiers = octagon_tiers(MeetConstraint::ScaleReference(0.0));
    tiers.push(tier(
        "Lower Girdle",
        -42.5,
        &BREAK_INDICES,
        MeetConstraint::ScaleReference(0.68),
    ));
    let mut design = octagon_design(tiers);
    author_center_point(&mut design, PAVILION);

    let inputs = design.resolved_meet_tier_inputs().expect("resolves");
    assert_eq!(inputs[PAVILION].constraint, MeetConstraint::MeetExisting);
    assert_eq!(
        inputs[LOWER_GIRDLE].constraint,
        MeetConstraint::ScaleReference(0.68)
    );
    assert_eq!(design.placed_center_point_tiers(), [] as [usize; 0]);
}

/// Two center point tiers of one placed block pass through the same point on the axis.
#[test]
fn two_center_point_tiers_of_a_placed_block_share_their_axis_point() {
    const FIRST: usize = 3;
    const SECOND: usize = 4;
    let mut tiers = octagon_tiers(MeetConstraint::ScaleReference(0.0));
    tiers.push(tier(
        "Pavilion Second",
        -48.0,
        &CORNER_INDICES,
        MeetConstraint::ScaleReference(0.0),
    ));
    let mut design = octagon_design(tiers);
    author_center_point(&mut design, FIRST);
    author_center_point(&mut design, SECOND);
    assert_eq!(design.placed_center_point_tiers(), [FIRST, SECOND]);

    let (first, second) = (
        resolved_mast(&design, FIRST),
        resolved_mast(&design, SECOND),
    );
    assert_close("the first mast", first, 41.0_f64.to_radians().sin(), 1e-12);
    // A plane `n . x = mast` with a unit normal tilted by `a` from the axis meets the axis at
    // `mast / cos(a)`.
    let height = |mast: f64, angle_deg: f64| mast / angle_deg.to_radians().cos();
    assert_close(
        "the axis point",
        height(first, 41.0),
        height(second, 48.0),
        1e-12,
    );
}

/// Crown and pavilion both placed by center points have no distance of their own: a girdle
/// thickness, in millimeters or as a share, gives them one.
#[test]
fn crown_and_pavilion_both_placed_need_a_girdle_thickness() {
    const CROWN: usize = 0;
    const GIRDLE_TIER: usize = 1;
    const PAVILION: usize = 2;
    let tiers = vec![
        tier(
            "Crown Main",
            34.5,
            &MAIN_INDICES,
            MeetConstraint::ScaleReference(0.0),
        ),
        tier(
            "Girdle",
            90.0,
            &MAIN_INDICES,
            MeetConstraint::ScaleReference(1.0),
        ),
        tier(
            "Pavilion Main",
            -41.0,
            &MAIN_INDICES,
            MeetConstraint::ScaleReference(0.0),
        ),
    ];
    let mut design = octagon_design(tiers);
    author_center_point(&mut design, CROWN);
    author_center_point(&mut design, PAVILION);

    assert_eq!(
        design.resolved_meet_tier_inputs().err(),
        Some(TargetResolveError::NeedsGirdleThickness)
    );
    assert!(matches!(
        design.solve(),
        Err(DesignSolveError::Target(
            TargetResolveError::NeedsGirdleThickness
        ))
    ));

    author_target_as_the_editor_does(
        &mut design,
        GIRDLE_TIER,
        TierTarget::GirdleThicknessRatio(0.05),
    );
    let stone = measure_stone(&design);
    assert_close("the girdle share", stone.girdle_share, 0.05, 3e-4);
}

/// A center point needs a crown or pavilion tier with a slope: not a girdle, a table or a culet.
#[test]
fn a_center_point_on_a_flat_or_vertical_tier_is_refused() {
    let mut tiers = octagon_tiers(MeetConstraint::ScaleReference(0.67));
    tiers.push(tier(
        "Culet",
        -0.0,
        &[],
        MeetConstraint::ScaleReference(0.88),
    ));
    for tier_index in [0, 2, 4] {
        let mut design = octagon_design(tiers.clone());
        author_center_point(&mut design, tier_index);
        let Err(error) = design.resolved_meet_tier_inputs() else {
            panic!("a center point without a slope is refused");
        };
        assert_eq!(
            error,
            TargetResolveError::CenterPointNeedsSlope { tier_index }
        );
        assert_eq!(
            error.to_string(),
            format!(
                "tier {} cannot be cut to a center point: that takes a crown or pavilion tier \
                 with an angle between 0 and 90 degrees",
                tier_index + 1
            )
        );
        assert!(matches!(
            design.solve(),
            Err(DesignSolveError::Target(
                TargetResolveError::CenterPointNeedsSlope { .. }
            ))
        ));
    }
}

/// The instruction each row of the cutting sheet of `design` prints, by tier name.
fn sheet_instructions(design: &Design) -> Vec<(String, String)> {
    let solved = design.solve().expect("the design must solve");
    design
        .try_cutting_sheet(&solved)
        .expect("the solved masts are aligned")
        .rows
        .into_iter()
        .map(|row| (row.name, row.meet_instruction))
        .collect()
}

/// A placed center point tier prints "Cut to centerpoint.", and a share prints what its
/// millimeter twin prints.
#[test]
fn the_cutting_sheet_words_a_center_point_and_a_share_like_their_twins() {
    let mut design = octagon_design(octagon_tiers(MeetConstraint::ScaleReference(0.0)));
    author_center_point(&mut design, 3);
    let rows = sheet_instructions(&design);
    let pavilion = rows
        .iter()
        .find(|(name, _)| name == "Pavilion Main")
        .expect("the sheet has the tier");
    assert_eq!(pavilion.1, "Cut to centerpoint.");

    let mut by_share = standard_round_brilliant_6_5mm_girdle();
    let mut by_millimeters = by_share.clone();
    for (tier, share, millimeters) in [
        (
            GIRDLE,
            TierTarget::GirdleThicknessRatio(0.045),
            TierTarget::GirdleThicknessMm(0.045 * 6.5),
        ),
        (
            TABLE,
            TierTarget::TableWidthRatio(0.54),
            TierTarget::TableWidthMm(0.54 * 6.5),
        ),
    ] {
        let id = by_share.tier_id_at(tier).expect("tier must exist");
        by_share.tier_targets.insert(id, share);
        by_millimeters.tier_targets.insert(id, millimeters);
    }
    assert_eq!(
        sheet_instructions(&by_share),
        sheet_instructions(&by_millimeters)
    );
}

/// The proof that the program picks no number that shapes the stone: an octagonal stone with
/// the pavilion placed by a center point, and the same stone with the pavilion's first tier at
/// another explicit depth, are one stone shifted along the axis, when the crown is tied by a
/// girdle thickness and the table by a table width.
#[test]
fn the_placement_of_a_center_point_changes_nothing_about_the_stone() {
    let proof = |pavilion: MeetConstraint, center: bool| {
        let mut tiers = octagon_tiers(pavilion);
        tiers.push(tier(
            "Pavilion Corner",
            -41.0,
            &CORNER_INDICES,
            MeetConstraint::MeetExisting,
        ));
        let mut design = octagon_design(tiers);
        author_target_as_the_editor_does(&mut design, 0, TierTarget::TableWidthRatio(0.55));
        author_target_as_the_editor_does(&mut design, 1, TierTarget::GirdleThicknessRatio(0.045));
        if center {
            author_center_point(&mut design, 3);
        }
        measure_stone(&design)
    };
    let placed = proof(MeetConstraint::ScaleReference(0.0), true);
    // Not the placed mast, `sin(41 degrees)`.
    let explicit = proof(MeetConstraint::ScaleReference(0.70), false);

    for stone in [&placed, &explicit] {
        assert_close("girdle share", stone.girdle_share, 0.045, 3e-4);
        assert_close(
            "table share",
            stone.table_share.expect("the stone has a table"),
            0.55,
            3e-4,
        );
    }
    let (left, right) = (&placed.metrics, &explicit.metrics);
    // The width is measured on the solid, so the two stones agree to the accuracy of that
    // measurement; both print 2.000000.
    assert_close("width", left.width_axis, right.width_axis, 1e-6);
    assert_close(
        "volume",
        left.volume / left.width_axis.powi(3),
        right.volume / right.width_axis.powi(3),
        2e-3 * left.volume / left.width_axis.powi(3),
    );
    assert_close("total height", left.total_height, right.total_height, 1e-3);
    for (label, one, other) in [
        ("crown height", left.crown_height, right.crown_height),
        ("pavilion depth", left.pavilion_depth, right.pavilion_depth),
        ("girdle band", left.girdle_thickness, right.girdle_thickness),
    ] {
        assert_close(
            label,
            one.expect("the stone has a girdle"),
            other.expect("the stone has a girdle"),
            1e-3,
        );
    }
    assert_same_corners_after_a_shift(&placed.corners, &explicit.corners, 1e-3);
}

/// Fails unless every corner of `left` has one of `right` within `tolerance` after `right` is
/// shifted along the axis by the difference of the two lowest points, and the other way round.
fn assert_same_corners_after_a_shift(left: &[DVec3], right: &[DVec3], tolerance: f64) {
    let lowest = |corners: &[DVec3]| corners.iter().map(|c| c.y).fold(f64::INFINITY, f64::min);
    let shift = DVec3::new(0.0, lowest(left) - lowest(right), 0.0);
    let has_partner = |corner: DVec3, others: &[DVec3], offset: DVec3| {
        others
            .iter()
            .any(|&other| (other + offset - corner).length() <= tolerance)
    };
    for &corner in left {
        assert!(
            has_partner(corner, right, shift),
            "no partner for {corner:?}"
        );
    }
    for &corner in right {
        assert!(
            has_partner(corner + shift, left, DVec3::ZERO),
            "no partner for {corner:?}"
        );
    }
}
