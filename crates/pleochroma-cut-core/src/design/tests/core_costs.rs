//! Tests of what the design core builds per solve and of the answers a target resolution may
//! give: work done twice, a depth that has not settled and an edit
//! that clears the last target).

use crate::{
    design::{
        ConstraintTier, Design, ScheduleMeta, TargetResolveError, TierTarget, tier_plane_ranges,
    },
    edit::Edit,
    preform::PreformSpec,
    yield_metrics::mm_per_unit,
};
use pleochroma::geometry::{
    meet_solver::{MeetConstraint, SolveControl},
    stone_metrics::{SolidStatus, build_solid_mesh_and_measure, measure_solid},
};

/// Tier indices in [`ConstraintTier::standard_round_brilliant`]'s own table.
const GIRDLE: usize = 4;
const PAVILION_MAIN: usize = 5;

/// The standard round brilliant over a block preform with a 6.5 mm girdle width.
fn brilliant() -> Design {
    let mut design = Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    );
    design.girdle_diameter_mm = Some(6.5);
    design
}

/// The girdle thickness the explore figures state for an uneven girdle is its thinnest
/// corner, each corner's top over its own bottom, not the lowest top corner over the highest
/// bottom corner (a pair that stands at two places). Iris: 0.065 06 of 2.0 wide, not 0.064 03.
#[test]
fn the_explore_figure_of_an_uneven_girdle_is_its_thinnest_corner() {
    use crate::explore::BaseAnalysis;
    use pleochroma::optics::materials::GemMaterial;

    let schedule = pleochroma_formats::asc::parse_asc(include_str!("../girdle_level/iris.asc"))
        .expect("the fixture parses");
    let design = Design::from_asc_schedule(PreformSpec::block(3.0, 1.0, 4.0), &schedule);
    let base = BaseAnalysis::build(&design, &GemMaterial::diamond(), None).expect("Iris analyses");
    let level = base.girdle_level.as_ref().expect("Iris has a girdle line");
    let (thin_pct, thick_pct) = base
        .shape
        .girdle_thickness_pct
        .expect("the stone has a girdle thickness");
    let width = level.width;
    assert!(
        (thin_pct - 100.0 * level.thickness.0 / width).abs() < 1e-9,
        "{thin_pct}"
    );
    assert!(
        (thick_pct - 100.0 * level.thickness.1 / width).abs() < 1e-9,
        "{thick_pct}"
    );
    assert!(
        (thin_pct - 3.253).abs() < 2e-3,
        "thinnest corner {thin_pct} %"
    );
    let cross_pair = 100.0 * level.thickness_range().0 / width;
    assert!(
        thin_pct > cross_pair + 0.02,
        "{thin_pct} % is not above the cross-corner pairing {cross_pair} %"
    );
}

/// A plane range and a girdle read of a stone that is already built build no
/// schedule of their own. The ranges once came from a full schedule (names, notes, headers and a
/// material lookup for the `I` line), and a girdle read built the planes and the mesh again.
#[test]
fn plane_ranges_and_a_girdle_read_of_a_built_stone_build_no_schedule() {
    let design = brilliant();
    let solved = design.solve().expect("every tier is pinned");

    let before = Design::full_schedule_build_count();
    let planes = design.planes_from_solved(&solved);
    let per_planes = Design::full_schedule_build_count() - before;
    assert!(
        per_planes >= 1,
        "the counter sees the schedule the planes are built from"
    );

    let before = Design::full_schedule_build_count();
    let ranges = tier_plane_ranges(&design, &solved);
    assert_eq!(ranges.len(), design.tiers.len());
    let last_tier = ranges
        .iter()
        .rposition(|range| !range.is_empty())
        .expect("a tier cuts planes");
    assert_eq!(
        design.tier_for_plane_index(&solved, ranges[last_tier].end - 1),
        Some(last_tier)
    );
    assert_eq!(
        Design::full_schedule_build_count() - before,
        0,
        "the plane ranges are counted from the tiers' angles, masts and indices alone"
    );

    let (SolidStatus::Closed(mesh), Some(metrics)) = build_solid_mesh_and_measure(&planes) else {
        panic!("the brilliant closes");
    };
    let before = Design::full_schedule_build_count();
    let reused = design
        .girdle_level_in(&solved, &planes, &mesh, &metrics)
        .expect("the brilliant has a girdle line");
    assert_eq!(
        Design::full_schedule_build_count() - before,
        0,
        "a girdle read of a built stone builds no planes"
    );

    let before = Design::full_schedule_build_count();
    let direct = design
        .girdle_level(&solved)
        .expect("the brilliant has a girdle line");
    assert_eq!(
        Design::full_schedule_build_count() - before,
        per_planes,
        "a girdle read from the solve alone builds the planes once"
    );
    assert_eq!(reused, direct, "both ways read the same stone");
}

/// The geometry paths (planes, partial arrangements, visible tiers) never look up the
/// design's material for the `I` line of the schedule they build, and their planes are bit for bit
/// the planes of the full schedule, which does look it up. The lookup counter sees the full
/// schedule's, so the zero of the geometry paths is no blind spot.
#[test]
fn the_geometry_paths_look_up_no_material_and_give_the_planes_of_the_full_schedule() {
    use crate::material::MaterialSelection;

    let mut design = brilliant();
    design.material = MaterialSelection {
        name: Some("Diamond".to_owned()),
        ..MaterialSelection::none()
    };
    let solved = design.solve().expect("every tier is pinned");

    let before = Design::index_lookup_count();
    let full = design.to_asc_schedule_from_solved(&solved);
    assert_eq!(
        Design::index_lookup_count() - before,
        1,
        "the full schedule looks the material up for its `I` line"
    );
    assert_ne!(
        full.refractive_index.to_bits(),
        design.meta.refractive_index.to_bits(),
        "the material, not the legacy field, decides the full schedule's index"
    );
    let want = design.planes_from_schedule(&full);

    let before = Design::index_lookup_count();
    let planes = design.planes_from_solved(&solved);
    let through = design
        .try_planes_through_tier(&solved, design.tiers.len())
        .expect("aligned");
    let visible = design
        .try_planes_for_visible_tiers(&solved, &vec![true; design.tiers.len()])
        .expect("aligned");
    assert_eq!(
        Design::index_lookup_count() - before,
        0,
        "no geometry path looks a material up"
    );

    let bits = |planes: &[(glam::DVec3, f64)]| -> Vec<([u64; 3], u64)> {
        planes
            .iter()
            .map(|(normal, offset)| (normal.to_array().map(f64::to_bits), offset.to_bits()))
            .collect()
    };
    assert_eq!(bits(&planes), bits(&want));
    assert_eq!(bits(&through), bits(&want));
    assert_eq!(bits(&visible), bits(&want));
}

/// Every trial of a girdle thickness target builds the planes of its stone once
/// and reads the girdle from them, so a resolution builds at most one schedule per trial solve
/// (it built three per trial).
#[test]
fn a_girdle_target_builds_at_most_one_schedule_per_trial_solve() {
    let mut design = brilliant();
    let id = design.tier_id_at(GIRDLE).expect("tier must exist");
    design
        .tier_targets
        .insert(id, TierTarget::GirdleThicknessMm(0.3));

    let builds = Design::full_schedule_build_count();
    let solves = Design::solve_call_count();
    design
        .resolved_meet_tier_inputs()
        .expect("the target resolves");
    let trials = Design::solve_call_count() - solves;
    let schedules = Design::full_schedule_build_count() - builds;
    assert!(trials >= 4, "a bracket search ran {trials} trials");
    assert!(
        schedules <= trials,
        "{schedules} schedules for {trials} trial solves"
    );
}

/// The caller's cancellation reaches the solve inside every trial of a target resolution,
/// not only the gaps between trials. A control that never stops is polled at least twice per
/// trial (once before it, once or more inside its solve), and a stop at any one of those polls,
/// the ones inside a solve included, ends the resolution with `Cancelled`.
#[test]
fn a_cancel_stops_a_target_resolution_inside_a_running_trial() {
    let mut design = brilliant();
    let id = design.tier_id_at(GIRDLE).expect("tier must exist");
    design
        .tier_targets
        .insert(id, TierTarget::GirdleThicknessMm(0.3));

    let polls = std::cell::Cell::new(0_usize);
    let never = || {
        polls.set(polls.get() + 1);
        false
    };
    let solves = Design::solve_call_count();
    design
        .resolved_meet_tier_inputs_with(&SolveControl::with_stop(&never))
        .expect("the target resolves");
    let trials = Design::solve_call_count() - solves;
    let total = polls.get();
    assert!(
        total >= 2 * trials,
        "{total} polls for {trials} trial solves: the solves do not poll the control"
    );

    for stop_at in [1, total / 3, 2 * total / 3, total] {
        polls.set(0);
        let stop = || {
            polls.set(polls.get() + 1);
            polls.get() >= stop_at
        };
        assert_eq!(
            design
                .resolved_meet_tier_inputs_with(&SolveControl::with_stop(&stop))
                .expect_err("the stop is reached"),
            TargetResolveError::Cancelled,
            "a stop at poll {stop_at} of {total}"
        );
    }
}

/// A tier of a design without a girdle tier, pinned at `mast`.
fn pinned(name: &str, angle_deg: f64, indices: &[f64], mast: f64) -> ConstraintTier {
    ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: indices.to_vec(),
        constraint: MeetConstraint::ScaleReference(mast),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    }
}

/// `design`'s tier `tier` in millimeters, through the width of the solved stone.
fn depth_mm(design: &Design, tier: usize) -> f64 {
    let solved = design.solve().expect("the resolved design solves");
    let metrics =
        measure_solid(&design.planes_from_solved(&solved)).expect("must measure as a solid");
    let scale = mm_per_unit(
        design.girdle_diameter_mm.expect("the fixture sets a width"),
        pleochroma::render_setup::anchor_width_of(&metrics).expect("a real width to scale from"),
    )
    .expect("a real width to scale from");
    solved[tier].mast * scale
}

/// A depth target is never answered with a guess that was still moving. On a design with no
/// girdle tier the stone's width follows the tier's own mast, so the fixed point converges slowly
/// (by a factor of depth over width per pass), and for a deep enough target not at all. Whatever
/// the depth, the resolution either holds the depth within a millionth of a millimeter or says
/// that it does not settle; it never returns a mast that reads a few percent short.
#[test]
fn a_depth_that_has_not_settled_is_an_error_never_a_short_answer() {
    const MAINS: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    let mut resolved_depths = Vec::new();
    for depth in [1.0, 1.6, 2.2, 2.8, 3.4, 4.0, 4.8, 6.0, 9.0] {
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
        let id = design.tier_id_at(2).expect("tier must exist");
        design.tiers[2].constraint = MeetConstraint::ScaleReference(0.0);
        design.tier_targets.insert(id, TierTarget::DepthMm(depth));

        match design.resolved_meet_tier_inputs() {
            Ok(_) => {
                let measured = depth_mm(&design, 2);
                assert!(
                    (measured - depth).abs() <= 1e-6,
                    "a {depth} mm depth target resolved to {measured:.7} mm"
                );
                resolved_depths.push(depth);
            }
            Err(error) => assert!(
                matches!(
                    error,
                    TargetResolveError::Unsettled { .. } | TargetResolveError::CannotMeasure { .. }
                ),
                "a {depth} mm depth target failed with {error:?}"
            ),
        }
    }
    assert!(
        resolved_depths.contains(&2.2),
        "the depth the design is known to reach resolved: {resolved_depths:?}"
    );
}

/// The passes of a depth turn are a turn size, not a precision. On a girdle-less design
/// the depth tier sets the measured width, so the fixed point needs many passes. Driven in turns
/// as `settle_turns` drives it (each turn writes its mast into the tier and goes on from it), the
/// settled mast and the number of solves are bit for bit and count for count the same for 1, 3
/// and 8 passes per turn. A loop that answered `settled` after its last pass, or restarted from
/// the seed each turn, would differ.
#[test]
fn a_depth_answer_does_not_depend_on_how_the_passes_are_grouped() {
    use crate::design::targets::search::depth_tier_mast;

    const MAINS: [f64; 8] = [0.0, 12.0, 24.0, 36.0, 48.0, 60.0, 72.0, 84.0];
    // (settled mast, turns taken, whether the first turn settled, solves run)
    let drive = |passes: usize| -> (f64, usize, bool, usize) {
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
                pinned("Pavilion Main", -41.0, &MAINS, 0.0),
            ],
        );
        design.girdle_diameter_mm = Some(6.5);
        let solves = Design::solve_call_count();
        let mut mast = 0.0;
        let mut first_settled = None;
        for turn in 1..=200 {
            let (next, settled) =
                depth_tier_mast(&design, 2, 6.5, 2.2, mast, passes, &SolveControl::default())
                    .expect("the depth turn measures the stone");
            first_settled.get_or_insert(settled);
            mast = next;
            design.tiers[2].constraint = MeetConstraint::ScaleReference(mast);
            if settled {
                let used = Design::solve_call_count() - solves;
                return (mast, turn, first_settled == Some(true), used);
            }
        }
        panic!("{passes} passes per turn never settled in 200 turns");
    };

    let one = drive(1);
    let three = drive(3);
    let eight = drive(8);
    assert!(
        one.1 > 3,
        "the fixture settles in {} one-pass turns: it needs more than 3 passes to prove anything",
        one.1
    );
    assert!(!three.2, "the first 3-pass turn has not settled yet");
    assert_eq!(one.0.to_bits(), three.0.to_bits(), "1 pass against 3");
    assert_eq!(three.0.to_bits(), eight.0.to_bits(), "3 passes against 8");
    assert_eq!(one.3, three.3, "solves for 1 pass against 3");
    assert_eq!(three.3, eight.3, "solves for 3 passes against 8");
}

/// An edit that clears the last tier target gives the authored masts back, whether it comes
/// alone or inside a batch: the map is empty after the edit, but the tier's mast source changed.
#[test]
fn clearing_the_last_target_alone_or_in_a_batch_restores_the_authored_masts() {
    let mut design = brilliant();
    let authored = design.solve().expect("every tier is pinned");
    let id = design.tier_id_at(PAVILION_MAIN).expect("tier must exist");
    design.tier_targets.insert(id, TierTarget::DepthMm(2.8));
    let with_target = design.solve().expect("the target resolves");
    assert!(
        (with_target[PAVILION_MAIN].mast - authored[PAVILION_MAIN].mast).abs() > 1e-3,
        "the depth target moved Pavilion Main"
    );
    design.tier_targets.clear();

    let clear = Edit::SetTierTarget {
        index: PAVILION_MAIN,
        target: None,
    };
    for edit in [clear.clone(), Edit::Batch(vec![clear])] {
        let resolved =
            crate::resolve_after_edit(&design, &with_target, &edit).expect("the design solves");
        assert_eq!(resolved.len(), authored.len());
        for (tier, (now, then)) in resolved.iter().zip(&authored).enumerate() {
            assert_eq!(
                now.mast.to_bits(),
                then.mast.to_bits(),
                "tier {tier} after {edit:?}"
            );
        }
    }
}
