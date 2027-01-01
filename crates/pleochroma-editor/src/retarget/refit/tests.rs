//! Tests of the flat refit: the bisection, the clipped probes against the mesh probes and the
//! patched plane lists.

mod plane_identity;

use super::*;
use crate::retarget::{
    test_fixtures::{brilliant, template_fixture, tier_named},
    validity::analyze,
};
use pleochroma::geometry::meet_solver::{MeetConstraint, SolveStrategy};
use pleochroma_cut_core::{ConstraintTier, PreformSpec, ScheduleMeta};

#[test]
fn a_short_mast_list_refits_nothing() {
    let design = brilliant();
    let original = analyze(&design, false).unwrap();
    let mut short = original.clone();
    short.solved.pop();
    assert_eq!(refit_flats(&design, &short, &original, &|| false).len(), 0);
}

#[test]
fn an_unchanged_stone_needs_no_refit() {
    let design = brilliant();
    let original = analyze(&design, false).unwrap();
    let refits = refit_flats(&design, &original, &original, &|| false);
    assert_eq!(refits, Vec::new());
}

#[test]
fn a_table_that_grew_is_raised_back_to_its_original_size() {
    let design = brilliant();
    let original = analyze(&design, false).unwrap();
    let table = tier_named(&design, "Table");
    let original_area = original
        .flats
        .iter()
        .find(|flat| flat.tier_index == table)
        .unwrap()
        .area;

    // A lower table is a bigger table.
    let mut lowered = design;
    lowered.tiers[table].constraint = MeetConstraint::ScaleReference(0.2);
    let candidate = analyze(&lowered, false).unwrap();
    let grown = candidate
        .flats
        .iter()
        .find(|flat| flat.tier_index == table)
        .unwrap()
        .area;
    assert!(grown > original_area * 1.05, "{grown} vs {original_area}");

    let refits = refit_flats(&lowered, &candidate, &original, &|| false);
    let refit = refits
        .iter()
        .find(|refit| refit.tier_index == table)
        .expect("the table must be refitted");
    // Back to the original table height (0.32 in the template).
    assert!((refit.new_mast - 0.32).abs() < 1e-3, "{}", refit.new_mast);

    // And refitting really gives the size back.
    lowered.tiers[table].constraint = MeetConstraint::ScaleReference(refit.new_mast);
    let fitted = analyze(&lowered, false).unwrap();
    let area = fitted
        .flats
        .iter()
        .find(|flat| flat.tier_index == table)
        .unwrap()
        .area;
    assert!(
        (area / original_area - 1.0).abs() < 1e-3,
        "{area} vs {original_area}"
    );
}

/// The brilliant authored at another size: every `ScaleReference` mast multiplied by
/// `scale`, in a preform block big enough to hold it.
fn scaled_brilliant(scale: f64) -> Design {
    let mut tiers = ConstraintTier::standard_round_brilliant();
    for tier in &mut tiers {
        if let MeetConstraint::ScaleReference(mast) = &mut tier.constraint {
            *mast *= scale;
        }
    }
    Design::new(
        PreformSpec::block(2.0 * scale, 1.0, 4.0 * scale),
        ScheduleMeta::standard_round_brilliant(),
        tiers,
    )
}

#[test]
fn a_stone_authored_at_a_larger_scale_still_gets_its_culet_refitted() {
    // The culet's own mast is 0.88 * 4 = 3.52 here, beyond the fixed 3.0 an absolute
    // bracket would stop at, so the bracket must scale with the stone.
    let scale = 4.0;
    let design = scaled_brilliant(scale);
    let original = analyze(&design, false).unwrap();
    let culet = tier_named(&design, "Culet");
    let original_area = original
        .flats
        .iter()
        .find(|flat| flat.tier_index == culet)
        .unwrap()
        .area;

    // A culet nearer the girdle is a bigger culet.
    let mut shallow = design;
    shallow.tiers[culet].constraint = MeetConstraint::ScaleReference(0.75 * scale);
    let candidate = analyze(&shallow, false).unwrap();
    let grown = candidate
        .flats
        .iter()
        .find(|flat| flat.tier_index == culet)
        .unwrap()
        .area;
    assert!(grown > original_area * 1.05, "{grown} vs {original_area}");

    let refits = refit_flats(&shallow, &candidate, &original, &|| false);
    let refit = refits
        .iter()
        .find(|refit| refit.tier_index == culet)
        .expect("the culet of a large-scale stone must be refitted");
    let original_culet_mast = 0.88 * scale;
    assert!(
        (refit.new_mast - original_culet_mast).abs() < 1e-3 * scale,
        "{}",
        refit.new_mast
    );
}

#[test]
fn the_stone_scale_is_the_largest_mast_or_one() {
    let tier = |mast: f64| SolvedTier {
        mast,
        strategy: SolveStrategy::ScaleReference,
        detail: String::new(),
    };
    assert!((stone_scale(&[tier(0.3), tier(-4.0), tier(1.0)]) - 4.0).abs() < 1e-12);
    assert!((stone_scale(&[tier(f64::NAN), tier(0.5)]) - 0.5).abs() < 1e-12);
    assert!((stone_scale(&[]) - 1.0).abs() < 1e-12);
    assert!((stone_scale(&[tier(0.0)]) - 1.0).abs() < 1e-12);
}

/// The stop flag is read before every probe, so a cancelled bisection pays for at most one
/// probe after the bracket.
#[test]
fn a_stop_request_costs_at_most_one_probe_after_the_bracket() {
    let design = brilliant();
    let original = analyze(&design, false).unwrap();
    let table = tier_named(&design, "Table");
    let target = original
        .flats
        .iter()
        .find(|flat| flat.tier_index == table)
        .unwrap()
        .area;
    let mut lowered = design;
    lowered.tiers[table].constraint = MeetConstraint::ScaleReference(0.2);
    let candidate = analyze(&lowered, false).unwrap();

    for method in [AreaMethod::Clipped, AreaMethod::FullMesh] {
        let mut work = candidate.solved.clone();
        let looks = std::cell::Cell::new(0_usize);
        let stop_from_the_second_look = || {
            looks.set(looks.get() + 1);
            looks.get() >= 2
        };
        AREA_PROBES.with(|probes| probes.set(0));
        let found = bisect_mast(
            Probes::new(&lowered, table, method),
            &mut work,
            target,
            stone_scale(&candidate.solved),
            &[],
            &stop_from_the_second_look,
        );
        assert_eq!(found, None);
        assert_eq!(looks.get(), 2);
        assert_eq!(AREA_PROBES.with(std::cell::Cell::get), 1, "{method:?}");

        // Cancel immediately after the first halving, irrespective of how
        // many times the stop flag was polled during the bracket.
        AREA_PROBES.with(|probes| probes.set(0));
        let found = bisect_mast(
            Probes::new(&lowered, table, method),
            &mut work,
            target,
            stone_scale(&candidate.solved),
            &[],
            &|| AREA_PROBES.with(std::cell::Cell::get) >= 3,
        );
        assert_eq!(found, None);
        assert_eq!(AREA_PROBES.with(std::cell::Cell::get), 3, "{method:?}");
    }
}

#[test]
fn a_stop_request_ends_the_refit_early() {
    let design = brilliant();
    let original = analyze(&design, false).unwrap();
    let table = tier_named(&design, "Table");
    let mut lowered = design;
    lowered.tiers[table].constraint = MeetConstraint::ScaleReference(0.2);
    let candidate = analyze(&lowered, false).unwrap();
    let refits = refit_flats(&lowered, &candidate, &original, &|| true);
    assert_eq!(refits, Vec::new());
}

// The clipped probe against the mesh probe. The clipper is a different algorithm, so the
// figures agree to rounding (the mesh merges vertices closer than 1e-6 of the stone's scale
// and gathers those within 2e-5 of the plane; a facet that is not an ordinary polygon is
// given back to the mesh and agrees exactly), not bit for bit.

const ROUND: &str = "Standard Round Brilliant";
const OVAL: &str = "Oval Brilliant";
const CUSHION: &str = "Cushion Brilliant";
const EMERALD: &str = "Emerald Step Cut";
const FIXTURES: [&str; 4] = [ROUND, OVAL, CUSHION, EMERALD];

/// The slack is the mesh's own rounding: the templates are meet-point designs, so many probes
/// put the flat through the stone's corners, where the mesh's vertex merge (1e-6 of the
/// scale) moves the area in the seventh digit.
fn assert_same_area(clipped: f64, mesh: f64, scale: f64, what: &str) {
    let slack = 1e-8_f64.mul_add(mesh, 1e-6 * scale * scale);
    assert!(
        (clipped - mesh).abs() <= slack,
        "{what}: clipped {clipped} vs mesh {mesh}"
    );
}

/// Every flat of every fixture, probed at masts from the bracket's low end to its high end
/// (and the authored one): the clipped route against the mesh. Returns
/// `(probes, clipped answers)`.
fn scan(name: &str) -> (usize, usize) {
    let (design, analysis) = template_fixture(name);
    let scale = stone_scale(&analysis.solved);
    let mut probes = 0;
    let mut clipped_answers = 0;
    for ring in &analysis.flats {
        let flat = ring.tier_index;
        let authored = analysis.solved[flat].mast;
        let masts: Vec<f64> = std::iter::once(BRACKET_LOW_FRACTION * scale)
            .chain((1..=40).map(|step| 0.04 * scale * f64::from(step)))
            .chain([BRACKET_HIGH_FRACTION * scale, authored])
            .collect();
        let mut work = analysis.solved.clone();
        let mut clipped = Probes::new(&design, flat, AreaMethod::Clipped);
        let mut mesh = Probes::new(&design, flat, AreaMethod::FullMesh);
        for mast in masts {
            let before = CLIPPED_ANSWERS.with(std::cell::Cell::get);
            let by_clip = clipped.area(&mut work, mast).unwrap();
            let answered = CLIPPED_ANSWERS.with(std::cell::Cell::get) - before;
            let by_mesh = mesh.area(&mut work, mast).unwrap();
            assert_same_area(
                by_clip,
                by_mesh,
                scale,
                &format!("{name} tier {flat} at mast {mast}"),
            );
            if answered > 0 {
                // A vanished flat is exactly the mesh's zero, never a rounding of it.
                if by_mesh == 0.0 {
                    assert_eq!(by_clip, 0.0, "{name} tier {flat} at {mast}");
                }
                clipped_answers += 1;
            }
            probes += 1;
        }
    }
    (probes, clipped_answers)
}

#[test]
fn clipped_probes_equal_mesh_probes_on_the_four_bench_designs() {
    let (mut probes, mut clipped) = (0, 0);
    for name in FIXTURES {
        let (design_probes, design_clipped) = scan(name);
        // The clipper must actually carry the bisection, not hand every probe back.
        assert!(
            design_clipped * 4 >= design_probes * 3,
            "{name}: the clipper answered {design_clipped} of {design_probes} probes"
        );
        probes += design_probes;
        clipped += design_clipped;
    }
    assert!(clipped * 4 >= probes * 3, "{clipped} of {probes}");
}

#[test]
fn a_flat_that_vanishes_is_exactly_zero_and_one_that_spans_the_stone_matches_the_mesh() {
    let design = brilliant();
    let analysis = analyze(&design, false).unwrap();
    let scale = stone_scale(&analysis.solved);
    for name in ["Table", "Culet"] {
        let tier = tier_named(&design, name);
        let mut work = analysis.solved.clone();
        let mut prober = Probes::new(&design, tier, AreaMethod::Clipped);
        let mut mesh = Probes::new(&design, tier, AreaMethod::FullMesh);
        // The low end of the bracket: the flat covers the whole outline (and builds the
        // mesh the other probes lean on).
        let low = BRACKET_LOW_FRACTION * scale;
        let spanning = prober.area(&mut work, low).unwrap();
        let spanning_mesh = mesh.area(&mut work, low).unwrap();
        assert!(spanning > 1.0, "{name}: {spanning}");
        assert_eq!(spanning, spanning_mesh);
        // Far beyond the apex: gone, and gone without a mesh.
        MESH_BUILDS.with(|builds| builds.set(0));
        let gone = prober
            .area(&mut work, BRACKET_HIGH_FRACTION * scale)
            .unwrap();
        assert_eq!(gone, 0.0, "{name}");
        assert_eq!(MESH_BUILDS.with(std::cell::Cell::get), 0, "{name}");
        // Just beyond the authored flat's neighbourhood, up to a hair above it: sliver to
        // nothing, always the mesh's figure.
        let authored = analysis.solved[tier].mast;
        for factor in [0.9, 0.99, 1.0, 1.01, 1.05, 1.1, 1.2, 1.5] {
            let mast = authored * factor;
            let by_clip = prober.area(&mut work, mast).unwrap();
            let by_mesh = mesh.area(&mut work, mast).unwrap();
            assert_same_area(by_clip, by_mesh, scale, &format!("{name} at {mast}"));
        }
    }
}

#[test]
fn a_solid_that_does_not_close_has_no_measurement_or_clipped_answer() {
    // The box `[-1, 1]^3` without its top: the mesh calls it unbounded, so its floor has no
    // area, and with no closed solid to lean on the clipper stays out of it.
    let open = vec![
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::NEG_Y, 1.0),
        (DVec3::Z, 1.0),
        (DVec3::NEG_Z, 1.0),
    ];
    for method in [AreaMethod::Clipped, AreaMethod::FullMesh] {
        let mut reference = None;
        for plane in 0..open.len() {
            assert_eq!(
                area_of_planes(&open, plane, method, &mut reference, None),
                None
            );
        }
        assert!(reference.is_none());
    }
    // Closed again, the same reference slot gets its solid and the floor its area.
    let mut closed = open;
    closed.push((DVec3::Y, 1.0));
    let mut reference = None;
    let floor = area_of_planes(&closed, 2, AreaMethod::Clipped, &mut reference, None).unwrap();
    assert!((floor - 4.0).abs() < 1e-12);
    assert!(reference.is_some());
    // And the clipped probe of a plane that stops closing it gives no measurement.
    let mut opened = closed.clone();
    opened.pop();
    assert_eq!(
        area_of_planes(&opened, 2, AreaMethod::Clipped, &mut reference, None),
        None
    );
}

/// A probe's patched plane list is the list `planes_from_solved` builds, bit for bit.
#[test]
fn patched_planes_are_the_rebuilt_planes_on_the_four_bench_designs() {
    for name in FIXTURES {
        let (design, analysis) = template_fixture(name);
        let scale = stone_scale(&analysis.solved);
        for ring in &analysis.flats {
            let flat = ring.tier_index;
            let mut work = analysis.solved.clone();
            let mut probes = Probes::new(&design, flat, AreaMethod::Clipped);
            for step in 1..=12 {
                let mast = 0.13 * scale * f64::from(step);
                probes.area(&mut work, mast).unwrap();
                let mut at_mast = analysis.solved.clone();
                at_mast[flat].mast = mast;
                assert!(
                    same_planes(&probes.planes, &design.planes_from_solved(&at_mast)),
                    "{name} tier {flat} at mast {mast} ({:?})",
                    probes.patch
                );
                // Two rebuilds (the first and the check) and then patches, for a design with
                // one flat per side.
                if step >= 2 && name == ROUND {
                    assert_eq!(probes.patch, Patch::Verified, "{name} at step {step}");
                }
            }
        }
    }
}

/// Another tier that is flat on the same side can share the flat's normal, so the plane
/// builder may drop or keep a plane as the mast moves: the list is rebuilt at every probe.
#[test]
fn a_second_flat_on_the_same_side_turns_patching_off() {
    let design = brilliant();
    let analysis = analyze(&design, false).unwrap();
    let table = tier_named(&design, "Table");
    let mut work = analysis.solved.clone();
    let mut alone = Probes::new(&design, table, AreaMethod::Clipped);
    let area = alone.area(&mut work, 0.3).unwrap();
    let (_, expected) = plane_identity::direct_mesh_area(&design, &work, table, 0.3).unwrap();
    assert!(expected > 0.0);
    assert_same_area(area, expected, stone_scale(&work), "one table");
    assert_eq!(alone.patch, Patch::Unverified);

    let mut crowded = design.clone();
    let mut second = crowded.tiers[table].clone();
    second.name = "Second table".to_string();
    second.angle_deg = 0.2;
    crowded.tiers.push(second);
    crowded.ensure_tier_ids();
    let mut crowded_solved = analysis.solved;
    crowded_solved.push(crowded_solved[table].clone());
    let mut probes = Probes::new(&crowded, table, AreaMethod::Clipped);
    for mast in [0.3, 0.2, 0.4] {
        let area = probes.area(&mut crowded_solved, mast).unwrap();
        let (_, expected) =
            plane_identity::direct_mesh_area(&crowded, &crowded_solved, table, mast).unwrap();
        assert_same_area(
            area,
            expected,
            stone_scale(&crowded_solved),
            "near-flat tier",
        );
        assert_eq!(probes.patch, Patch::Off);
    }
}

#[test]
fn a_clipped_bisection_builds_a_reference_and_confirms_the_final_mesh() {
    let design = brilliant();
    let original = analyze(&design, false).unwrap();
    let table = tier_named(&design, "Table");
    let target = original
        .flats
        .iter()
        .find(|flat| flat.tier_index == table)
        .unwrap()
        .area;
    let mut lowered = design;
    lowered.tiers[table].constraint = MeetConstraint::ScaleReference(0.2);
    let candidate = analyze(&lowered, false).unwrap();
    let run = |method: AreaMethod| {
        let mut work = candidate.solved.clone();
        AREA_PROBES.with(|probes| probes.set(0));
        MESH_BUILDS.with(|builds| builds.set(0));
        let mast = bisect_mast(
            Probes::new(&lowered, table, method),
            &mut work,
            target,
            stone_scale(&candidate.solved),
            &[],
            &|| false,
        )
        .expect("the table brackets");
        (
            mast,
            AREA_PROBES.with(std::cell::Cell::get),
            MESH_BUILDS.with(std::cell::Cell::get),
        )
    };
    let (by_mesh, mesh_probes, mesh_builds) = run(AreaMethod::FullMesh);
    let (by_clip, clip_probes, clip_builds) = run(AreaMethod::Clipped);
    assert_eq!(mesh_probes, mesh_builds);
    // The same bracket and the same decisions, bar a probe that lands a rounding from the
    // target.
    assert!(
        clip_probes.abs_diff(mesh_probes) <= 1,
        "{clip_probes} vs {mesh_probes}"
    );
    assert!(clip_probes >= 20, "{clip_probes}");
    // Initial reference, final confirmation and at most one fallback build.
    assert!(
        (2..=3).contains(&clip_builds),
        "{clip_builds} meshes for {clip_probes} probes"
    );
    assert!((by_clip - by_mesh).abs() < 1e-8, "{by_clip} vs {by_mesh}");
}

#[test]
fn the_clipped_refit_gives_the_refits_of_the_mesh_on_the_four_bench_designs() {
    let mut compared = 0;
    for name in FIXTURES {
        let (design, original) = template_fixture(name);
        let scale = stone_scale(&original.solved);
        // Every pinned flat lower (bigger), and every one higher (smaller, a culet may go).
        for factor in [0.7, 1.3] {
            let mut candidate_design = design.clone();
            for flat in &original.flats {
                if let Some(mast) = scale_reference_mast(&design, flat.tier_index) {
                    candidate_design.tiers[flat.tier_index].constraint =
                        MeetConstraint::ScaleReference(mast * factor);
                }
            }
            let Ok(candidate) = analyze(&candidate_design, false) else {
                continue;
            };
            let run = |method| {
                refit_flats_by(method, &candidate_design, &candidate, &original, &|| false)
            };
            let by_mesh = run(AreaMethod::FullMesh);
            let by_clip = run(AreaMethod::Clipped);
            assert_eq!(by_clip.len(), by_mesh.len(), "{name} x{factor}");
            for (clipped, mesh) in by_clip.iter().zip(&by_mesh) {
                assert_eq!(clipped.tier_index, mesh.tier_index, "{name} x{factor}");
                // The areas agree to the mesh's rounding (`assert_same_area`), which moves
                // the mast the bisection settles on by about 1e-6 of the scale.
                assert!(
                    (clipped.new_mast - mesh.new_mast).abs() < 1e-5 * scale,
                    "{name} x{factor}: {} vs {}",
                    clipped.new_mast,
                    mesh.new_mast
                );
                compared += 1;
            }
        }
    }
    assert!(compared > 0, "no design needed a refit to compare");
}

#[test]
fn a_bisection_stops_at_one_f32_step_of_the_plane_offset() {
    let design = brilliant();
    let original = analyze(&design, false).unwrap();
    let table = tier_named(&design, "Table");
    let target = original
        .flats
        .iter()
        .find(|flat| flat.tier_index == table)
        .unwrap()
        .area;
    let mut lowered = design;
    lowered.tiers[table].constraint = MeetConstraint::ScaleReference(0.2);
    let candidate = analyze(&lowered, false).unwrap();
    let mut work = candidate.solved.clone();
    AREA_PROBES.with(|probes| probes.set(0));
    super::clip::CONTEXT_BUILDS.with(|builds| builds.set(0));
    let mast = bisect_mast(
        Probes::new(&lowered, table, AreaMethod::Clipped),
        &mut work,
        target,
        stone_scale(&candidate.solved),
        &[],
        &|| false,
    )
    .expect("the table brackets");
    let probes = AREA_PROBES.with(std::cell::Cell::get);
    assert!(probes <= 31, "{probes} probes");
    assert_eq!(
        mast.to_bits(),
        flat_offset(mast).to_bits(),
        "the mast {mast} is a plane offset the builder can express"
    );
    assert_eq!(
        super::clip::CONTEXT_BUILDS.with(std::cell::Cell::get),
        1,
        "one clip context per bisection"
    );
}

#[test]
fn a_clip_context_gives_the_areas_of_the_plain_clipper_bit_for_bit() {
    let mut verified_flats = 0_usize;
    let mut compared = 0_usize;
    for name in FIXTURES {
        let (design, analysis) = template_fixture(name);
        let scale = stone_scale(&analysis.solved);
        for ring in &analysis.flats {
            let flat = ring.tier_index;
            let authored = analysis.solved[flat].mast;
            let masts: Vec<f64> = std::iter::once(BRACKET_LOW_FRACTION * scale)
                .chain((1..=40).map(|step| 0.04 * scale * f64::from(step)))
                .chain([BRACKET_HIGH_FRACTION * scale, authored])
                .collect();
            let mut work = analysis.solved.clone();
            super::clip::CONTEXT_BUILDS.with(|builds| builds.set(0));
            let mut probes = Probes::new(&design, flat, AreaMethod::Clipped);
            for mast in masts {
                probes.area(&mut work, mast).unwrap();
                if probes.patch != Patch::Verified {
                    continue;
                }
                let context = probes
                    .context
                    .as_mut()
                    .expect("a verified clipped list has its context");
                let reference = probes
                    .reference
                    .as_ref()
                    .expect("a clipped answer built the reference");
                let index = analysis.ranges[flat].start;
                assert_eq!(probes.plane_index, index);
                let plain = super::clip::facet_area(&probes.planes, index, reference);
                let through = super::clip::facet_area_in(context, &probes.planes, reference);
                assert_eq!(
                    through.map(f64::to_bits),
                    plain.map(f64::to_bits),
                    "{name} tier {flat} at mast {mast}: {through:?} vs {plain:?}"
                );
                compared += usize::from(plain.is_some());
            }
            let built = super::clip::CONTEXT_BUILDS.with(std::cell::Cell::get);
            if probes.patch == Patch::Verified {
                verified_flats += 1;
                assert_eq!(
                    built, 1,
                    "{name} tier {flat}: {built} contexts for one bisection"
                );
            } else {
                assert_eq!(
                    built, 0,
                    "{name} tier {flat}: {built} contexts without a verified patch"
                );
            }
        }
    }
    assert!(verified_flats > 0, "no flat reached a verified patch");
    assert!(compared > 0, "no clipped probe gave an area to compare");
}

#[test]
fn flat_area_at_is_the_area_the_refit_measures() {
    let (design, analysis) = template_fixture(ROUND);
    let table = tier_named(&design, "Table");
    let ring = analysis
        .flats
        .iter()
        .find(|flat| flat.tier_index == table)
        .expect("the round template has a table ring");
    let mast = analysis.solved[table].mast;
    let area = flat_area_at(AreaMethod::FullMesh, &design, &analysis, table, mast);
    assert!(
        (area - ring.area).abs() < 1e-12 * ring.area,
        "{area} vs {}",
        ring.area
    );
}
