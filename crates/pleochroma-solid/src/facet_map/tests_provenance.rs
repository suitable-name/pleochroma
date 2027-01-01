//! The facet map against the planes it numbers: per-facet agreement with the design's own
//! plane provenance, the ownership of a face a cut shares with a preform wall, the exact
//! index, the drawn normal, and the hover and label texts.

use super::{
    tests::{map_of, masts, standard_round_brilliant_design},
    *,
};
use pleochroma::geometry::{
    meet_solver::{MeetConstraint, SolvedTier},
    stone_metrics::{SolidStatus, build_solid_mesh, build_solid_mesh_owned},
};
use pleochroma_cut_core::{ConstraintTier, Design, PreformSpec, ScheduleMeta};
use pleochroma_vault::test_designs::{self, TestDesign};
use std::collections::BTreeSet;

const DIAMOND: f64 = 2.42;

/// A library design as a full `Design`; `None` with a reported skip (the test skips that
/// design) when the library or the design is missing. A design that is there and does not
/// parse fails the test.
fn library_design(which: TestDesign) -> Option<Design> {
    let text = test_designs::asc(which)?;
    let schedule =
        pleochroma_formats::asc::parse_asc(&text).expect("a design of the library parses");
    Some(Design::from_asc_schedule_with_meets(
        PreformSpec::block(2.0, 1.0, 2.0),
        &schedule,
    ))
}

/// How many fixture variants [`designs_under_test`] starts with; a test that walks the
/// designs checks it ran at least this many, so skipping every design cannot pass.
const FIXTURE_VARIANTS: usize = 4;

/// `design` solved; a design under test that does not solve fails the test and names it.
fn solved_or_fail(name: &str, design: &Design) -> Vec<SolvedTier> {
    design
        .solve()
        .unwrap_or_else(|error| panic!("{name} does not solve: {error:?}"))
}

/// The designs the per-facet test runs over: the fixture as it is, with an index offset,
/// with a negative gear and with a cheater offset, then the library designs that exist.
fn designs_under_test() -> Vec<(String, Design)> {
    let plain = standard_round_brilliant_design();
    let mut reference = plain.clone();
    reference.meta.gear_index_offset = 2.5;
    let mut negative = plain.clone();
    negative.meta.gear_teeth = -96;
    let mut cheatered = plain.clone();
    cheatered.cheater_offsets_deg.insert(2, 0.5);
    let mut all = vec![
        ("plain".to_string(), plain),
        ("index offset".to_string(), reference),
        ("negative gear".to_string(), negative),
        ("cheater offset".to_string(), cheatered),
    ];
    for (name, which) in [
        ("RBC 445", TestDesign::Rbc445),
        ("CrackOtto-Step", TestDesign::CrackOttoStep),
        ("Round Trichecker", TestDesign::RoundTrichecker12),
        ("For Fun", TestDesign::ForFun),
    ] {
        if let Some(design) = library_design(which) {
            let mut with_reference = design.clone();
            with_reference.meta.gear_index_offset = 1.25;
            all.push((format!("{name} (index offset)"), with_reference));
            all.push((name.to_string(), design));
        }
    }
    all
}

/// Every facet of the map names the tier `Design::tier_for_plane_index` names, and the
/// map is as long as the plane list.
#[test]
fn every_facet_agrees_with_the_designs_own_plane_provenance() {
    let mut checked = 0;
    for (name, design) in designs_under_test() {
        let solved = solved_or_fail(&name, &design);
        checked += 1;
        let map = map_of(&design, &solved);
        let planes = design.planes_from_solved(&solved);
        assert_eq!(map.facet_count(), planes.len(), "{name}");
        for id in 0..planes.len() {
            assert_eq!(
                map.tier_of(id),
                design.tier_for_plane_index(&solved, id),
                "{name}: facet {id}"
            );
        }
        let in_orbits: usize = (0..design.tiers.len())
            .map(|tier| map.facets_of_tier(tier).len())
            .sum();
        assert_eq!(
            in_orbits,
            planes.len() - design.preform.plane_count(),
            "{name}: every cut plane is in exactly one orbit"
        );
    }
    assert!(checked >= FIXTURE_VARIANTS, "only {checked} designs ran");
}

/// `planes_from_solved` is exactly the planes of `planes_with_provenance`, in
/// the same order, bit for bit, and `tier_plane_ranges` is the same planes' per-tier counts,
/// on the fixture variants (index offset, negative gear, cheater) and the library designs.
#[test]
fn planes_from_solved_is_the_provenance_planes_bit_for_bit_on_every_design() {
    let mut checked = 0;
    for (name, design) in designs_under_test() {
        let solved = solved_or_fail(&name, &design);
        checked += 1;
        let aligned = masts(&design, &solved);
        let with_provenance = design.planes_with_provenance(&aligned).halfspaces();
        let plain = design.planes_from_solved(&solved);
        assert_eq!(with_provenance.len(), plain.len(), "{name}");
        for (i, (a, b)) in with_provenance.iter().zip(&plain).enumerate() {
            let same = a.0.x.to_bits() == b.0.x.to_bits()
                && a.0.y.to_bits() == b.0.y.to_bits()
                && a.0.z.to_bits() == b.0.z.to_bits()
                && a.1.to_bits() == b.1.to_bits();
            assert!(same, "{name}: plane {i} differs: {a:?} vs {b:?}");
        }
        let ranges = pleochroma_cut_core::design::hinge::tier_plane_ranges(&design, &solved);
        let preform = design.preform.plane_count();
        let map = FacetMap::from_design(&design, &aligned);
        for (tier, range) in ranges.iter().enumerate() {
            assert_eq!(
                range.len(),
                map.facets_of_tier(tier).len(),
                "{name}: tier {tier}"
            );
            assert!(range.start >= preform, "{name}: tier {tier}");
        }
    }
    assert!(checked >= FIXTURE_VARIANTS, "only {checked} designs ran");
}

/// A girdle facet that lies in a preform wall is the facet's, not the wall's.
///
/// `PreformSpec::block(1.0, 1.0, 2.0)` bounds the stone at `x = 1` among others; the girdle
/// tier at 90 degrees with index 0 and mast 1.0 has the same plane. The plane list has the
/// wall first, so a mesh that keeps the first of two coincident planes files the face under
/// the preform wall.
#[test]
fn a_cut_facet_in_a_preform_wall_is_hovered_picked_and_tinted_as_the_cut() {
    let design = Design::new(
        PreformSpec::block(1.0, 1.0, 2.0),
        ScheduleMeta {
            gemcad_version: "GemCad 5.0".to_string(),
            gear_teeth: 96,
            gear_index_offset: 0.0,
            symmetry_order: 1,
            mirror: false,
            refractive_index: 1.54,
            headers: Vec::new(),
            footnotes: Vec::new(),
        },
        vec![ConstraintTier {
            angle_deg: 90.0,
            name: "Wall".to_string(),
            indices: vec![0.0],
            constraint: MeetConstraint::ScaleReference(1.0),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        }],
    );
    let solved = design.solve().expect("the tier is pinned");
    let map = map_of(&design, &solved);
    let planes = design.planes_from_solved(&solved);
    let preform = map.preform_plane_count();
    let cut = preform; // the only cut plane, right after the preform's
    let wall = (0..preform)
        .find(|&i| {
            (planes[i].0 - planes[cut].0).length() < 1e-6
                && (planes[i].1 - planes[cut].1).abs() < 1e-9
        })
        .expect("the cut plane lies in a preform wall");

    // The plain mesh keeps the first plane of the two: the face is filed under the wall.
    let SolidStatus::Closed(plain) = build_solid_mesh(&planes) else {
        panic!("the block closes");
    };
    assert!(plain.rings.iter().any(|(id, _)| *id == wall));
    assert!(plain.rings.iter().all(|(id, _)| *id != cut));

    // The owned mesh files it under the cut plane, and the map reads it as the tier's.
    let SolidStatus::Closed(owned) = build_solid_mesh_owned(&planes, preform) else {
        panic!("the block closes");
    };
    assert!(
        owned.rings.iter().any(|(id, _)| *id == cut),
        "drawn as the cut"
    );
    assert!(owned.rings.iter().all(|(id, _)| *id != wall));
    assert_eq!(owned.rings.len(), plain.rings.len(), "the same faces");
    assert_eq!(
        owned.positions.len(),
        plain.positions.len(),
        "the same geometry"
    );

    assert_eq!(map.tier_of(cut), Some(0), "selectable");
    assert!(!map.is_preform_facet(cut));
    assert!(map.is_preform_facet(wall));
    assert_ne!(map.hover_text(cut, 1.54), "Preform");
    assert!(
        map.hover_text(cut, 1.54).contains("Wall"),
        "hover names the tier"
    );
    assert!(
        cut >= map.preform_plane_count(),
        "an id the raster tints as preform is below the count; the cut is not"
    );
}

/// A fractional index is exact and labelled with two decimals; a negative one is
/// brought onto the gear; the table, the culet and a preform plane have none; tooth 0 reads
/// as the tooth count.
#[test]
fn the_index_of_a_facet_is_exact_optional_and_spelled_like_the_wheel() {
    let mut design = standard_round_brilliant_design();
    design.tiers[2].indices = vec![11.5, -3.0, 0.0, 36.0];
    let solved = design.solve().expect("every tier is pinned");
    let map = map_of(&design, &solved);
    let code = design.tier_codes().flat[2].code.clone();
    let facets: Vec<usize> = map
        .facets_of_tier(2)
        .iter()
        .map(|&id| id as usize)
        .collect();
    assert_eq!(facets.len(), 4);

    assert_eq!(map.index_on_gear(facets[0]), Some(11.5));
    assert_eq!(map.facet_label(facets[0]), format!("{code} 11.50"));
    assert_eq!(map.index_on_gear(facets[1]), Some(93.0), "-3 on a 96 gear");
    assert_eq!(map.facet_label(facets[1]), format!("{code} 93"));
    assert_eq!(map.index_on_gear(facets[2]), Some(0.0));
    assert_eq!(
        map.facet_label(facets[2]),
        format!("{code} 96"),
        "tooth 0 is 96"
    );
    assert!(map.hover_text(facets[0], DIAMOND).contains("index 11.50"));
    assert!(map.hover_text(facets[2], DIAMOND).contains("index 96"));

    // No index: the table, the culet, the preform planes, an id past the end.
    let table = map.facets_of_tier(0)[0] as usize;
    let culet = map.facets_of_tier(7)[0] as usize;
    for id in [table, culet, 0, map.facet_count() + 5] {
        assert_eq!(map.index_on_gear(id), None, "facet {id}");
        assert!(
            !map.is_on_tooth(id, 0),
            "a facet without an index is on no tooth: {id}"
        );
    }
    // A tooth lookup compares whole teeth: 11.5 is on neither 11 nor 12.
    assert!(map.is_on_tooth(facets[2], 0));
    assert!(map.is_on_tooth(facets[3], 36));
    assert!(!map.is_on_tooth(facets[0], 11) && !map.is_on_tooth(facets[0], 12));
    assert!(map.is_on_tooth(facets[1], 93));
}

/// The normal the map reports for a facet is the drawn plane's, the cheater offset
/// applied, so it is the mesh's facet normal, and it is not the one the index alone gives.
#[test]
fn the_facet_normal_is_the_drawn_planes_normal() {
    let plain = standard_round_brilliant_design();
    let mut design = plain.clone();
    design.cheater_offsets_deg.insert(2, 0.75);
    let solved = design.solve().expect("every tier is pinned");
    let map = map_of(&design, &solved);
    let planes = design.planes_from_solved(&solved);
    let plain_planes = plain.planes_from_solved(&solved);

    let SolidStatus::Closed(mesh) = build_solid_mesh_owned(&planes, map.preform_plane_count())
    else {
        panic!("the fixture closes");
    };
    for &id in map.facets_of_tier(2) {
        let id = id as usize;
        let normal = map.facet_normal(id).expect("a cut facet has a normal");
        assert_eq!(normal, planes[id].0, "facet {id}: the drawn plane");
        assert_ne!(
            normal, plain_planes[id].0,
            "facet {id}: not the unrotated one"
        );
        assert_eq!(map.cheater_offset_deg(id), 0.75);
        // The mesh's own normal for that facet. The design's plane normal is an
        // `f32`-normalized one widened to `f64`, so its length is off one by up to `6e-8`; the
        // mesh publishes unit normals (`arrangement.deduped[i].0.normalize()`), so it is the
        // plane's direction exactly: the same normalization of the same normal.
        let at = mesh
            .facet_id
            .iter()
            .position(|&f| f == id)
            .expect("a drawn facet");
        assert_eq!(
            mesh.normals[at],
            normal.normalize(),
            "facet {id}: the mesh normal"
        );
    }
    let other = map.facets_of_tier(1)[0] as usize;
    assert_eq!(map.cheater_offset_deg(other), 0.0);
    assert_eq!(map.facet_normal(0), None, "a preform plane has none");
}

/// Texts. The table and the culet say nothing about a margin; a facet below the
/// critical angle is flagged and its text says so; an invalid index prints no margin; a
/// cheatered facet shows its offset; the wording is the new one.
#[test]
fn hover_texts_follow_the_one_margin_predicate_and_show_the_offset() {
    let mut design = standard_round_brilliant_design();
    // A pavilion tier steeper than nothing: 20 degrees is below diamond's 24.4.
    design.tiers[5].angle_deg = -20.0;
    design.cheater_offsets_deg.insert(2, 0.5);
    let solved = design.solve().expect("every tier is pinned");
    let map = map_of(&design, &solved);
    let flags = map.overlay_flags(&design, DIAMOND, None);

    let table = map.facets_of_tier(0)[0] as usize;
    let culet = map.facets_of_tier(7)[0] as usize;
    for id in [table, culet] {
        let text = map.hover_text(id, DIAMOND);
        assert!(
            !text.contains("critical") && !text.contains("margin"),
            "{text}"
        );
        assert!(
            !flags.flagged[id],
            "the table and the culet are never flagged: {id}"
        );
    }
    assert!(!map.hover_text(culet, DIAMOND).contains("NaN"));

    let windowing = map.facets_of_tier(5)[0] as usize;
    assert!(flags.flagged[windowing], "20 degrees windows in diamond");
    let text = map.hover_text(windowing, DIAMOND);
    assert!(
        text.contains("below the critical angle (windows)"),
        "{text}"
    );
    assert!(!text.contains("over critical"), "{text}");

    // A pavilion facet above the critical angle says so, in the same words.
    let safe = map.facets_of_tier(6)[0] as usize;
    assert!(!flags.flagged[safe]);
    assert!(
        map.hover_text(safe, DIAMOND)
            .contains("above the critical angle")
    );

    // An invalid refractive index prints no margin and never `NaN`.
    for n in [f64::NAN, 1.0, 0.5, f64::INFINITY] {
        let text = map.hover_text(windowing, n);
        assert!(
            !text.contains("critical") && !text.contains("NaN"),
            "n = {n}: {text}"
        );
    }

    // The cheatered facet shows its offset; an unrotated one does not.
    let rotated = map.facets_of_tier(2)[0] as usize;
    assert!(map.hover_text(rotated, DIAMOND).contains("cheater +0.50°"));
    assert!(!map.hover_text(table, DIAMOND).contains("cheater"));
    // Two decimals on the angle, as the sheet prints them.
    assert!(map.hover_text(windowing, DIAMOND).contains("20.00°"));
}

/// The guard of the facet map's cheaper build: `meeting_facet_pairs` is what the
/// per-tier `facet_meets` loop gave, and `all_facet_meets` is that loop's lists.
#[test]
fn meeting_facet_pairs_match_the_per_tier_loop_on_the_library_designs() {
    let mut checked = 0;
    for which in [
        TestDesign::Rbc445,
        TestDesign::CrackOttoStep,
        TestDesign::ForFun,
    ] {
        let Some(design) = library_design(which) else {
            continue;
        };
        let solved = solved_or_fail(&format!("{which:?}"), &design);
        let map = FacetMap::from_design(&design, &masts(&design, &solved));
        let every = design.all_facet_meets();
        let mut reference: BTreeSet<(u32, u32)> = BTreeSet::new();
        assert_eq!(every.len(), design.tiers.len());
        for (tier, listed) in every.iter().enumerate() {
            let partners = design.facet_meets(tier).unwrap_or_default();
            assert_eq!(listed, &partners, "tier {tier}");
            for partner in partners {
                if partner == tier {
                    continue;
                }
                for &a in map.facets_of_tier(tier) {
                    for &b in map.facets_of_tier(partner) {
                        reference.insert((a.min(b), a.max(b)));
                    }
                }
            }
        }
        assert_eq!(
            map.meeting_facet_pairs(&design),
            reference.into_iter().collect::<Vec<_>>(),
            "{which:?}"
        );
        checked += 1;
    }
    if checked == 0 {
        test_designs::report_skip(
            "meeting_facet_pairs_match_the_per_tier_loop_on_the_library_designs: no design of \
             the library is available",
        );
    }
}

/// The aligned-masts proof is what the map takes: a short list gives no map.
#[test]
fn a_map_needs_aligned_masts() {
    let design = standard_round_brilliant_design();
    let solved: Vec<SolvedTier> = design.solve().expect("every tier is pinned");
    assert!(pleochroma_cut_core::AlignedMasts::new(&design, &solved[..3]).is_none());
    assert!(pleochroma_cut_core::AlignedMasts::new(&design, &[]).is_none());
}
