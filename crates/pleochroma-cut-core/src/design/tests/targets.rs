//! Tests for [`crate::design::TierTarget`] resolution.
//!
//! `GirdleThicknessMm`, `TableWidthMm` and `DepthMm` each resolve to their requested
//! figure on a real design, and several of them on one design hold together. An
//! incremental resolve re-derives a target exactly as a full solve does. The algorithm is
//! described in `crate::design::targets`.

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

/// Pentalume (the girdle-level fixture, tiers named by their codes): its girdle line is not
/// level, thinnest where G1 meets G2 (P3 and C3 cut into it there).
const PENTALUME: &str = include_str!("../girdle_level/pentalume.asc");

/// Pentalume's G1, the tier that sets its stone size.
const PENTALUME_G1: usize = 3;

/// The girdle-thickness target's own tolerance: `1e-4` of the girdle diameter.
fn target_tolerance_mm(design: &Design) -> f64 {
    1e-4 * design
        .girdle_diameter_mm
        .expect("the fixture sets a girdle diameter")
}

/// The girdle of `design`, solved (its targets resolved), in millimetres: the thinnest and the
/// thickest thickness at its girdle line, and the band's full height, each through the solid's
/// own `width_axis`. `None` for the line when the design has none.
fn girdle_mm(design: &Design) -> (Option<(f64, f64)>, f64) {
    let solved = design
        .solve()
        .expect("design with a resolved target must solve");
    let planes = design.planes_from_solved(&solved);
    let metrics = measure_solid(&planes).expect("must measure as a solid");
    let scale = crate::yield_metrics::mm_per_unit(
        design
            .girdle_diameter_mm
            .expect("fixture sets a girdle diameter"),
        metrics.width_axis,
    )
    .expect("must have a real width_axis to scale from");
    let line = design.girdle_level(&solved).map(|level| {
        // The thinnest is the figure the target aims at; the upper bound of the line shows how
        // unlevel it is.
        let (thinnest, _) = level.thickness;
        let (_, thickest) = level.thickness_range();
        (thinnest.max(0.0) * scale, thickest * scale)
    });
    let band = metrics
        .girdle_thickness
        .expect("the design has a girdle band")
        * scale;
    (line, band)
}

/// Tier indices in [`ConstraintTier::standard_round_brilliant`]'s own table.
const TABLE: usize = 0;
const UPPER_GIRDLE: usize = 3;
const GIRDLE: usize = 4;
const PAVILION_MAIN: usize = 5;
const LOWER_GIRDLE: usize = 6;

/// [`ConstraintTier::standard_round_brilliant`] over a block preform, with a
/// real 6.5 mm girdle diameter set -- the fixture every test below targets.
fn standard_round_brilliant_6_5mm_girdle() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.girdle_diameter_mm = Some(6.5);
    design
}

/// Solves `design` (through [`Design::solve`], which resolves any
/// [`TierTarget`] first) and returns `extract`'s measured mm figure for the
/// finished solid -- the same measurement `crate::design::targets::bisect_tier_mast`
/// itself checks against, built here from public API only.
fn measured_mm(design: &Design, extract: impl Fn(&StoneProportions, f64) -> Option<f64>) -> f64 {
    let solved = design
        .solve()
        .expect("design with a resolved target must solve");
    let planes = design.planes_from_solved(&solved);
    let metrics = measure_solid(&planes).expect("must measure as a solid");
    let SolidStatus::Closed(mesh) = build_solid_mesh(&planes) else {
        panic!("must close into a real solid");
    };
    let proportions = StoneProportions::from_solid(&metrics, &mesh, &planes);
    let scale = crate::yield_metrics::mm_per_unit(
        design
            .girdle_diameter_mm
            .expect("fixture sets a girdle diameter"),
        metrics.width_axis,
    )
    .expect("must have a real width_axis to scale from");
    extract(&proportions, metrics.width_axis)
        .expect("the requested figure must be measurable on this solid")
        * scale
}

/// `GirdleThicknessMm` aims at the girdle line, not the band: the round brilliant's
/// girdle faces carry the break facets' V-scallops, which the band's full height
/// includes and the line does not.
#[test]
fn girdle_thickness_mm_target_reaches_the_girdle_line_thickness() {
    let mut design = standard_round_brilliant_6_5mm_girdle();
    let id = design.tier_id_at(GIRDLE).expect("tier must exist");
    design
        .tier_targets
        .insert(id, TierTarget::GirdleThicknessMm(0.3));

    let (line, band) = girdle_mm(&design);
    let (thinnest, _) = line.expect("the brilliant has a girdle line");
    assert!(
        (thinnest - 0.3).abs() <= target_tolerance_mm(&design),
        "the girdle line is {thinnest:.5} mm thick, not the 0.3 mm target"
    );
    // The band, V-scallops and all, is much thicker: it is not what was targeted.
    assert!(band > 0.4, "band {band:.4} mm");
}

/// A girdle thickness on a crown tier above what the other tiers leave is refused by name:
/// the brilliant's crown mains, at their fixed scale value, hold its girdle, and its upper
/// girdle facets can only cut into it. The refusal names the thickest girdle a trial measured
/// and sends the cutter to the girdle tier.
#[test]
fn a_crown_tiers_girdle_thickness_beyond_its_reach_is_refused_by_name() {
    let mut design = standard_round_brilliant_6_5mm_girdle();
    author_target_as_the_editor_does(
        &mut design,
        UPPER_GIRDLE,
        TierTarget::GirdleThicknessRatio(0.5),
    );
    let Err(error) = design.resolved_meet_tier_inputs() else {
        panic!("no crown tier makes a girdle half as thick as the stone is wide");
    };
    let TargetResolveError::GirdleOutOfReach {
        tier_index,
        wanted,
        closest,
    } = &error
    else {
        panic!("expected GirdleOutOfReach, got {error:?}");
    };
    assert_eq!(*tier_index, UPPER_GIRDLE);
    assert_eq!(wanted, "50%");
    let thickest: f64 = closest
        .strip_suffix('%')
        .and_then(|number| number.parse().ok())
        .unwrap_or_else(|| panic!("the thickest girdle is a share: {closest}"));
    assert!(
        thickest > 0.0 && thickest < 50.0,
        "thickest girdle {closest}"
    );
    let message = error.to_string();
    assert!(
        message.contains("put the thickness on the girdle tier"),
        "{message}"
    );
}

/// An unlevel girdle is targeted at its thinnest line point: where G1 meets G2 on
/// Pentalume, not its thicker line points or its band.
#[test]
fn an_unlevel_girdles_target_is_its_thinnest_line_point() {
    let schedule = pleochroma_formats::asc::parse_asc(PENTALUME).expect("the fixture parses");
    let mut design = Design::from_asc_schedule(PreformSpec::block(3.0, 1.0, 4.0), &schedule);
    design.girdle_diameter_mm = Some(10.0);
    let id = design.tier_id_at(PENTALUME_G1).expect("tier must exist");
    design
        .tier_targets
        .insert(id, TierTarget::GirdleThicknessMm(0.3));

    let (line, band) = girdle_mm(&design);
    let (thinnest, thickest) = line.expect("Pentalume has a girdle line");
    assert!(
        (thinnest - 0.3).abs() <= target_tolerance_mm(&design),
        "the thinnest line point is {thinnest:.5} mm, not the 0.3 mm target"
    );
    // The line stays unlevel, and the band stays thicker than the line.
    assert!(thickest > 0.4, "thickest line point {thickest:.4} mm");
    assert!(band > 0.45, "band {band:.4} mm");
}

/// Without a girdle line the target sets the band's full height. The one girdle face
/// shares no corner with another girdle face, and no facet meets it along a level edge.
#[test]
fn without_a_girdle_line_the_target_is_the_band() {
    const MAINS: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    let pinned = |name: &str, angle_deg: f64, indices: &[f64], mast: f64| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            ..ScheduleMeta::default()
        },
        vec![
            pinned("Table", 0.0, &[], 0.32),
            pinned("Crown Main", 34.5, &MAINS, 0.59),
            pinned("Girdle", 90.0, &[6.0], 1.0),
            pinned("Pavilion Main", -41.0, &MAINS, 0.67),
        ],
    );
    design.girdle_diameter_mm = Some(6.5);
    let solved = design.solve().expect("every tier is pinned");
    assert_eq!(design.girdle_level(&solved), None, "no girdle line");

    let id = design.tier_id_at(2).expect("tier must exist");
    design
        .tier_targets
        .insert(id, TierTarget::GirdleThicknessMm(0.6));
    let (line, band) = girdle_mm(&design);
    assert_eq!(line, None, "still no girdle line");
    assert!(
        (band - 0.6).abs() <= target_tolerance_mm(&design),
        "the band is {band:.5} mm, not the 0.6 mm target"
    );
}

/// `TableWidthMm` resolves to within the search's own tolerance, `1e-4` of the girdle
/// diameter (0.02 % of this table's width), of the requested width.
#[test]
fn table_width_mm_target_resolves_within_the_search_tolerance() {
    let mut design = standard_round_brilliant_6_5mm_girdle();
    let id = design.tier_id_at(TABLE).expect("tier must exist");
    design
        .tier_targets
        .insert(id, TierTarget::TableWidthMm(3.5));

    let measured = measured_mm(&design, |p, width_axis| {
        p.table_percent.map(|pct| pct / 100.0 * width_axis)
    });
    assert!(
        (measured - 3.5).abs() <= target_tolerance_mm(&design),
        "measured table width {measured:.5} mm is not within {:.5} mm of the 3.5 mm target",
        target_tolerance_mm(&design)
    );
}

/// `DepthMm` is a fixed point: the target tier's resolved mast, converted back to mm
/// with the same solid's own `width_axis`, reproduces the requested depth to a millionth of
/// a millimeter, which a loop cut short could not.
#[test]
fn depth_mm_target_resolves_to_a_millionth_of_a_millimeter() {
    let mut design = standard_round_brilliant_6_5mm_girdle();
    let id = design.tier_id_at(PAVILION_MAIN).expect("tier must exist");
    design.tier_targets.insert(id, TierTarget::DepthMm(2.8));

    let solved = design
        .solve()
        .expect("design with a resolved target must solve");
    let planes = design.planes_from_solved(&solved);
    let metrics = measure_solid(&planes).expect("must measure as a solid");
    let scale = crate::yield_metrics::mm_per_unit(
        design
            .girdle_diameter_mm
            .expect("fixture sets a girdle diameter"),
        metrics.width_axis,
    )
    .expect("must have a real width_axis to scale from");
    let measured = solved[PAVILION_MAIN].mast * scale;
    assert!(
        (measured - 2.8).abs() <= 1e-6,
        "Pavilion Main's resolved mast measures {measured:.7} mm, not the 2.8 mm depth \
         target -- the fixed-point iteration must converge, not stop after a pass or two"
    );
}

/// `resolve_dirty` re-derives a `TierTarget`'s mast when something its conversion depends
/// on changes. Here that is the girdle's mast, which sets `width_axis` and so the
/// depth-to-mast scale. The result is that of a full solve, not the pre-edit mast in
/// `previous`.
#[test]
fn resolve_dirty_reresolves_a_depth_mm_target_when_the_girdle_changes() {
    let mut design = standard_round_brilliant_6_5mm_girdle();
    let id = design.tier_id_at(PAVILION_MAIN).expect("tier must exist");
    design.tier_targets.insert(id, TierTarget::DepthMm(2.8));

    let baseline = design.solve().expect("must solve");

    let mut edited = design.clone();
    let MeetConstraint::ScaleReference(mast) = edited.tiers[GIRDLE].constraint else {
        panic!("Girdle must be a ScaleReference");
    };
    edited.tiers[GIRDLE].constraint = MeetConstraint::ScaleReference(mast * 1.2);

    let dirty = std::collections::BTreeSet::from([GIRDLE]);
    let incremental = edited
        .resolve_dirty(&baseline, &dirty)
        .expect("must resolve");
    let full = edited.solve().expect("must solve");

    assert_eq!(
        incremental[PAVILION_MAIN].mast.to_bits(),
        full[PAVILION_MAIN].mast.to_bits(),
        "an incremental resolve must re-derive the DepthMm target exactly like a full solve, \
         not keep serving the pre-edit mast"
    );
}

/// Authors `target` on tier `tier` the way the editor does (`parse_tier_form`, Meets kinds
/// 3 to 5): the tier's own constraint becomes a `ScaleReference(0.0)` placeholder.
fn author_target_as_the_editor_does(design: &mut Design, tier: usize, target: TierTarget) {
    let id = design.tier_id_at(tier).expect("tier must exist");
    design.tiers[tier].constraint = MeetConstraint::ScaleReference(0.0);
    design.tier_targets.insert(id, target);
}

/// Tier `tier`'s solved mast in millimetres, through the solid's own `width_axis`: the
/// figure a depth target states.
fn depth_mm(design: &Design, tier: usize) -> f64 {
    let solved = design
        .solve()
        .expect("design with resolved targets must solve");
    let metrics =
        measure_solid(&design.planes_from_solved(&solved)).expect("must measure as a solid");
    let scale = crate::yield_metrics::mm_per_unit(
        design
            .girdle_diameter_mm
            .expect("fixture sets a girdle diameter"),
        metrics.width_axis,
    )
    .expect("must have a real width_axis to scale from");
    solved[tier].mast * scale
}

/// The table's width on `design` as solved, in millimetres.
fn table_width_mm(design: &Design) -> f64 {
    measured_mm(design, |p, width_axis| {
        p.table_percent.map(|pct| pct / 100.0 * width_axis)
    })
}

/// The three targets of the millimetre-targets tutorial on one brilliant, authored as the
/// editor authors them, all hold on the solved stone. Each moves the others: the girdle
/// target moves the girdle tier, and with it the width every millimetre figure is
/// converted through.
#[test]
fn three_targets_on_one_design_hold_together() {
    let mut design = standard_round_brilliant_6_5mm_girdle();
    author_target_as_the_editor_does(&mut design, PAVILION_MAIN, TierTarget::DepthMm(2.2));
    author_target_as_the_editor_does(&mut design, TABLE, TierTarget::TableWidthMm(3.2));
    author_target_as_the_editor_does(&mut design, GIRDLE, TierTarget::GirdleThicknessMm(0.3));

    if let Err(error) = design.solve() {
        panic!("three targets on one design must solve: {error}");
    }
    let tolerance = target_tolerance_mm(&design);
    let depth = depth_mm(&design, PAVILION_MAIN);
    assert!(
        (depth - 2.2).abs() <= 1e-6,
        "Pavilion Main sits at {depth:.7} mm, not the 2.2 mm target"
    );
    let table = table_width_mm(&design);
    assert!(
        (table - 3.2).abs() <= tolerance,
        "the table is {table:.5} mm wide, not the 3.2 mm target"
    );
    let (line, _) = girdle_mm(&design);
    let (thinnest, _) = line.expect("the brilliant has a girdle line");
    assert!(
        (thinnest - 0.3).abs() <= tolerance,
        "the girdle line is {thinnest:.5} mm thick, not the 0.3 mm target"
    );
}

/// A table-width and a girdle-thickness target hold together whichever of the two tiers is
/// stored first: template order (table first) and cutting order (girdle first).
#[test]
fn table_and_girdle_targets_hold_in_either_tier_order() {
    for cutting_order in [false, true] {
        let mut tiers = ConstraintTier::standard_round_brilliant();
        if cutting_order {
            tiers.reverse();
        }
        let position = |name: &str| {
            tiers
                .iter()
                .position(|tier| tier.name == name)
                .expect("the brilliant has this tier")
        };
        let (table_tier, girdle_tier) = (position("Table"), position("Girdle"));
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            tiers,
        );
        design.girdle_diameter_mm = Some(6.5);
        for (tier, target) in [
            (table_tier, TierTarget::TableWidthMm(3.2)),
            (girdle_tier, TierTarget::GirdleThicknessMm(0.3)),
        ] {
            let id = design.tier_id_at(tier).expect("tier must exist");
            design.tier_targets.insert(id, target);
        }

        if let Err(error) = design.solve() {
            panic!("cutting order {cutting_order}: both targets must solve: {error}");
        }
        let tolerance = target_tolerance_mm(&design);
        let table = table_width_mm(&design);
        assert!(
            (table - 3.2).abs() <= tolerance,
            "cutting order {cutting_order}: the table is {table:.5} mm wide, not 3.2 mm"
        );
        let (line, _) = girdle_mm(&design);
        let (thinnest, _) = line.expect("the brilliant has a girdle line");
        assert!(
            (thinnest - 0.3).abs() <= tolerance,
            "cutting order {cutting_order}: the girdle line is {thinnest:.5} mm, not 0.3 mm"
        );
    }
}

/// A depth target resolves on a design that has no girdle tier at all: the stone's width is
/// then the preform's, and the fixed point still has to settle on the target.
#[test]
fn a_depth_target_on_a_design_without_a_girdle_resolves() {
    const MAINS: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    let pinned = |name: &str, angle_deg: f64, indices: &[f64], mast: f64| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta {
            gear_teeth: 96,
            ..ScheduleMeta::default()
        },
        vec![
            pinned("Table", 0.0, &[], 0.32),
            pinned("Crown Main", 34.5, &MAINS, 0.59),
            pinned("Pavilion Main", -41.0, &MAINS, 0.67),
        ],
    );
    design.girdle_diameter_mm = Some(6.5);
    author_target_as_the_editor_does(&mut design, 2, TierTarget::DepthMm(2.2));

    if let Err(error) = design.solve() {
        panic!("a depth target without a girdle must solve: {error}");
    }
    let measured = depth_mm(&design, 2);
    assert!(
        (measured - 2.2).abs() <= 1e-6,
        "Pavilion Main sits at {measured:.7} mm, not the 2.2 mm target"
    );
}

/// Two depth targets hold together. Authored as the editor authors them, both tiers start
/// as planes through the stone's centre, and neither answer is right until the other is.
#[test]
fn two_depth_targets_hold_together() {
    let targets = [(PAVILION_MAIN, 2.2), (LOWER_GIRDLE, 2.25)];
    let mut design = standard_round_brilliant_6_5mm_girdle();
    for (tier, depth) in targets {
        author_target_as_the_editor_does(&mut design, tier, TierTarget::DepthMm(depth));
    }

    if let Err(error) = design.solve() {
        panic!("two depth targets on one design must solve: {error}");
    }
    for (tier, depth) in targets {
        let measured = depth_mm(&design, tier);
        assert!(
            (measured - depth).abs() <= 1e-6,
            "tier {tier} sits at {measured:.7} mm, not the {depth} mm target"
        );
    }
}

// --- Shares of the width, and center points ---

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

/// A share and the millimeter value that equals it (`share * girdle diameter`) are the same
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

/// A share needs no stone size: without a girdle diameter it resolves to the stone that has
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

/// A millimeter target still fails without a girdle diameter, and a design with only shares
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
fn the_missing_anchor_sentences_name_center_point() {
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
        "Girdle has no anchor: add a tier with an exact scale value."
    );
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
    // measurement; the run of 2026-12-02 printed 2.000000 for both.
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
