//! Tests for [`crate::design::TierTarget`] resolution.
//!
//! `GirdleThicknessMm`, `TableWidthMm` and `DepthMm` each resolve to their requested
//! figure on a real design, and several of them on one design hold together. An
//! incremental resolve re-derives a target exactly as a full solve does. The algorithm is
//! described in `crate::design::targets`. The shares of the width and the center points are
//! tested in `targets_centers.rs`.

use crate::{
    design::{ConstraintTier, Design, ScheduleMeta, TargetResolveError, TierTarget},
    preform::PreformSpec,
};
use pleochroma::geometry::{
    meet_solver::MeetConstraint,
    stone_metrics::{SolidStatus, StoneProportions, build_solid_mesh, measure_solid},
};

/// Pentalume (the girdle-level fixture, tiers named by their codes): its girdle line is not
/// level, thinnest where G1 meets G2 (P3 and C3 cut into it there).
const PENTALUME: &str = include_str!("../girdle_level/pentalume.asc");

/// Pentalume's G1, the tier that sets its stone size.
const PENTALUME_G1: usize = 3;

/// The girdle-thickness target's own tolerance: `1e-4` of the girdle width.
fn target_tolerance_mm(design: &Design) -> f64 {
    1e-4 * design
        .girdle_diameter_mm
        .expect("the fixture sets a girdle width")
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
            .expect("fixture sets a girdle width"),
        pleochroma::render_setup::anchor_width_of(&metrics).expect("a real caliper width"),
    )
    .expect("must have a real caliper width to scale from");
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
pub(super) const TABLE: usize = 0;
const UPPER_GIRDLE: usize = 3;
pub(super) const GIRDLE: usize = 4;
const PAVILION_MAIN: usize = 5;
const LOWER_GIRDLE: usize = 6;

/// [`ConstraintTier::standard_round_brilliant`] over a block preform, with a
/// real 6.5 mm girdle width set -- the fixture every test below targets.
pub(super) fn standard_round_brilliant_6_5mm_girdle() -> Design {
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
/// finished solid -- the same measurement `crate::design::targets::search::bisect_tier_mast`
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
            .expect("fixture sets a girdle width"),
        pleochroma::render_setup::anchor_width_of(&metrics).expect("a real caliper width"),
    )
    .expect("must have a real caliper width to scale from");
    extract(&proportions, metrics.width_axis)
        .expect("the requested figure must be measurable on this solid")
        * scale
}

/// The targets hold to the search's own tolerance (`1e-4` of the girdle width), not
/// to 1 %. `GirdleThicknessMm` aims at the girdle line, not the band: the round brilliant's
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
            symmetry_order: 8,
            refractive_index: 1.54,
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
/// width (0.02 % of this table's width), of the requested width.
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
            .expect("fixture sets a girdle width"),
        pleochroma::render_setup::anchor_width_of(&metrics).expect("a real caliper width"),
    )
    .expect("must have a real caliper width to scale from");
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
pub(super) fn author_target_as_the_editor_does(
    design: &mut Design,
    tier: usize,
    target: TierTarget,
) {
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
            .expect("fixture sets a girdle width"),
        pleochroma::render_setup::anchor_width_of(&metrics).expect("a real caliper width"),
    )
    .expect("must have a real caliper width to scale from");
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

/// A table-width and a girdle-thickness target hold together whichever of the two tiers
/// is stored first: template order (table first) and cutting order (girdle first).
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

/// A depth target resolves on a design that has no girdle tier at all: the stone's width
/// is then the preform's, and the fixed point still has to settle on the target.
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
            symmetry_order: 8,
            refractive_index: 1.54,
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
