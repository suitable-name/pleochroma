use super::{fit::worst_halfspace_violation, *};
use crate::{
    design::{ConstraintTier, Design},
    material::MaterialSelection,
    preform::PreformSpec,
};
use glam::DVec3;
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_vault::test_designs::{self, TestDesign};

/// A design that closes with a real, known volume, whose girdle is anchored to a
/// known real-world diameter -- built once and reused by several tests below so
/// each one's "hand calculation" is checked against the same, simple numbers.
///
/// A block preform `2x2x2` model units (`half_width=1.0`, `length_over_width=1.0`,
/// `depth=2.0`, so `x`/`z` in `[-1,1]` and `y` in `[-1,1]`), with a single flat
/// table tier at mast 0.5 (crown side, angle 0, no indices). An angle-0, index-less,
/// crown tier produces the plane `+Y <= mast` (`StandardGemCuts::from_asc_schedule`),
/// i.e. `y <= 0.5`, which is tighter than the preform's `y <= 1.0`. The table therefore
/// caps the top, and the preform's floor (`y >= -1.0`) is untouched. The finished solid
/// is `2 (x) * 2 (z) * 1.5 (y, from -1.0 to 0.5)`, volume 6.0, and `width_axis` is 2.0
/// (the table cuts height only, never `x`/`z`).
fn box_design(girdle_diameter_mm: Option<f64>, material: MaterialSelection) -> Design {
    let mut design = Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 0.0,
        name: "T".to_string(),
        indices: vec![],
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design.girdle_diameter_mm = girdle_diameter_mm;
    design.material = material;
    design
}

/// Yield and finished carat weight match a hand calculation of a known design.
#[test]
fn gate_1_yield_and_carat_weight_match_a_hand_calculation() {
    // Girdle width 2.0 model-units wide anchored to 8.0mm real width ->
    // mm_per_unit = 8.0 / 2.0 = 4.0.
    let design = box_design(
        Some(8.0),
        MaterialSelection {
            name: Some("Diamond".to_string()),
            specific_gravity_override: None,
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        },
    );
    let solved = design.solve().expect("single anchored tier must solve");
    let report = design.yield_report(&solved);

    // Hand calculation (see `box_design`'s own doc comment for the geometry this
    // is derived from):
    // finished volume = 2 (x) * 2 (z) * 1.5 (y, from -1.0 to +0.5) = 6.0
    // model-units^3; preform volume = 2*2*2 = 8.0 model-units^3.
    // volumetric_yield = 6.0 / 8.0 = 0.75 exactly.
    assert!((report.volumetric_yield.unwrap() - 0.75).abs() < 1e-9);

    // mm_per_unit = girdle_diameter_mm / width_axis = 8.0 / 2.0 = 4.0 (the table
    // facet only cuts height, so width_axis is still exactly the preform's own
    // 2.0).
    assert!((report.mm_per_unit.unwrap() - 4.0).abs() < 1e-9);
    // finished_volume_mm3 = 6.0 model-units^3 * 4.0^3 = 6.0 * 64.0 = 384.0 mm^3.
    assert!((report.finished_volume_mm3.unwrap() - 384.0).abs() < 1e-9);

    // Diamond SG = 3.52 (crate::material). carat = 384.0 * 3.52 / 200 = 6.7584.
    assert!((report.specific_gravity_used.unwrap() - 3.52).abs() < 1e-9);
    let expected_carat: f64 = 384.0 * 3.52 / 200.0;
    assert!((expected_carat - 6.7584).abs() < 1e-9, "{expected_carat}");
    assert!((report.carat_weight.unwrap() - expected_carat).abs() < 1e-9);
}

/// Volumetric yield is unaffected by the specific gravity: material (and so SG) varies across
/// three very different values with the geometry fixed, and `volumetric_yield` never moves.
#[test]
fn gate_2_volumetric_yield_is_independent_of_specific_gravity() {
    let none = box_design(Some(8.0), MaterialSelection::none());
    let diamond = box_design(
        Some(8.0),
        MaterialSelection {
            name: Some("Diamond".to_string()),
            specific_gravity_override: None,
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        },
    );
    let heavy_override = box_design(
        Some(8.0),
        MaterialSelection {
            name: None,
            specific_gravity_override: Some(19.3), // arbitrary, e.g. gold-like
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        },
    );

    let yields: Vec<f64> = [&none, &diamond, &heavy_override]
        .iter()
        .map(|d| {
            let solved = d.solve().expect("must solve");
            d.yield_report(&solved).volumetric_yield.expect("closed")
        })
        .collect();

    assert!((yields[0] - 0.75).abs() < 1e-9);
    assert_eq!(yields[0].to_bits(), yields[1].to_bits());
    assert_eq!(yields[0].to_bits(), yields[2].to_bits());

    // Meanwhile the carat weight DOES change with SG, confirming this isn't
    // trivially true because carat weight never varies either.
    let solved_diamond = diamond.solve().unwrap();
    let solved_heavy = heavy_override.solve().unwrap();
    let carat_diamond = diamond.yield_report(&solved_diamond).carat_weight.unwrap();
    let carat_heavy = heavy_override
        .yield_report(&solved_heavy)
        .carat_weight
        .unwrap();
    assert!(carat_diamond < carat_heavy);
}

/// Changing the girdle width scales the finished volume by the CUBE of the ratio, checked
/// against a hand-computed expectation.
#[test]
fn gate_3_changing_girdle_diameter_scales_volume_by_the_cube_of_the_ratio() {
    let base = box_design(Some(8.0), MaterialSelection::none());
    let doubled = box_design(Some(16.0), MaterialSelection::none()); // 2x the diameter

    let solved_base = base.solve().unwrap();
    let solved_doubled = doubled.solve().unwrap();
    let v_base = base.yield_report(&solved_base).finished_volume_mm3.unwrap();
    let v_doubled = doubled
        .yield_report(&solved_doubled)
        .finished_volume_mm3
        .unwrap();

    // Doubling the linear scale must multiply volume by 2^3 = 8.
    let expected_doubled = v_base * 8.0;
    assert!(
        v_base.mul_add(-8.0, v_doubled).abs() < 1e-6,
        "base {v_base}, doubled {v_doubled}, expected {expected_doubled}"
    );

    // Volumetric yield itself (mast-unit ratio) must NOT move with the mm scale --
    // ties gates 2 and 3 together: neither material nor mm anchor touches it.
    assert_eq!(
        base.yield_report(&solved_base)
            .volumetric_yield
            .unwrap()
            .to_bits(),
        doubled
            .yield_report(&solved_doubled)
            .volumetric_yield
            .unwrap()
            .to_bits()
    );
}

/// A design larger than its preform is flagged. Uses the "Octahedron" design (`GemCad`
/// header `PC 11.020`, from the design library, `pleochroma_vault::test_designs`): two tiers
/// (one crown cone, one pavilion cone, 4-fold symmetric) that close into a bipyramid on their own, with no preform involvement. That
/// self-closing case is the precondition for [`exceeds_preform`] to report anything.
#[test]
fn gate_4_a_design_larger_than_its_preform_is_flagged() {
    let Some(text) = test_designs::asc(TestDesign::Octahedron) else {
        return;
    };
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture must parse");

    // A preform deliberately far too small to contain the octahedron the
    // schedule's own facets imply (half-width 0.05, tiny) -- the facets-alone
    // solid measures far bigger than this in every axis.
    let tiny_preform = PreformSpec::block(0.05, 1.0, 0.05);
    let too_small = Design::from_asc_schedule(tiny_preform, &schedule);
    let solved = too_small.solve().expect("every tier is pinned, must solve");
    let fit = exceeds_preform(&too_small, &solved)
        .expect("the octahedron's own facets close to a solid far bigger than this tiny preform");
    assert!(fit.exceeds_any(), "{fit:?}");
    assert!(fit.exceeds_width() || fit.exceeds_length() || fit.exceeds_height());

    // And the mirror case: a preform generously bigger than the octahedron's own
    // facets need must report no fit problem at all. The octahedron's own
    // facets-alone extents (mast 0.68041 at the tetrahedral half-angle
    // 54.7356deg, i.e. acos(1/sqrt(3))) are width/length =
    // 2 * 0.68041 / sin(54.7356deg) ~= 1.6666 and total height =
    // 2 * 0.68041 / cos(54.7356deg) ~= 2.357 -- this preform (half-width 2.0,
    // i.e. width/length axis 4.0; depth 4.0) comfortably exceeds both.
    let roomy_preform = PreformSpec::block(2.0, 1.0, 4.0);
    let fits = Design::from_asc_schedule(roomy_preform, &schedule);
    let solved_fits = fits.solve().expect("must solve");
    assert_eq!(exceeds_preform(&fits, &solved_fits), None);

    // The full report surfaces the same finding for the too-small case.
    let report = too_small.yield_report(&solved);
    assert!(report.preform_fit.is_some());
    let report_fits = fits.yield_report(&solved_fits);
    assert!(report_fits.preform_fit.is_none());
}

/// `exceeds_preform` must measure against the preform
/// SHIFTED by `Design::preform_y_offset`, not always the centred arrangement
/// -- a pure vertical shift never changes the preform's own width/length/
/// total-height (top and bottom move together), so this specifically drives
/// `PreformFit::exceeds_halfspace`, the one figure that genuinely depends on
/// WHERE the preform sits, not just how big it is.
#[test]
fn exceeds_preform_honours_the_preforms_y_offset() {
    let Some(text) = test_designs::asc(TestDesign::Octahedron) else {
        return;
    };
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture must parse");

    // Same "roomy" preform gate_4 confirms fits with no offset: half-width 2.0,
    // depth 4.0, so before any offset the floor sits at y = -2.0, comfortably
    // below the octahedron's own lower vertex (y ~= -1.1785).
    let roomy_preform = PreformSpec::block(2.0, 1.0, 4.0);
    let mut design = Design::from_asc_schedule(roomy_preform, &schedule);
    let solved = design.solve().expect("every tier is pinned, must solve");
    assert_eq!(
        exceeds_preform(&design, &solved),
        None,
        "must fit with no offset, matching gate_4's own roomy case"
    );

    // Shift the preform up by 1.0: the floor rises from y = -2.0 to y = -1.0,
    // now ABOVE the octahedron's own lower vertex, while total height (and so
    // every extents comparison) is unchanged -- top and bottom moved together.
    design.preform_y_offset = 1.0;
    let fit = exceeds_preform(&design, &solved)
        .expect("the shifted floor must now clip the octahedron's own lower vertex");
    assert!(fit.exceeds_halfspace(), "{fit:?}");
    assert!(
        !fit.exceeds_width() && !fit.exceeds_length() && !fit.exceeds_height(),
        "a pure vertical shift must not change any extents comparison: {fit:?}"
    );
}

/// The facet planes `exceeds_preform` measures carry the cheater offsets, as the
/// production arrangement has them. A bipyramid of four crown and four pavilion facets at 45
/// degrees (mast 0.5) has its girdle corners at `(+-a, +-a)` with `a = 0.5 / sin 45 = 0.7071`;
/// turned by a cheater offset of 45 degrees on both tiers its corners sit on the axes at
/// `a * sqrt 2 = 1.0`. A rough 0.75 wide holds the first and not the second.
#[test]
fn exceeds_preform_measures_the_cheater_turned_facets() {
    let tier = |name: &str, angle_deg: f64| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut design = Design::fresh(PreformSpec::block(0.75, 1.0, 4.0), 96, 4, 1.62);
    design.tiers.push(tier("Crown", 45.0));
    design.tiers.push(tier("Pavilion", -45.0));
    let solved = design.solve().expect("both tiers are pinned, must solve");
    assert_eq!(
        exceeds_preform(&design, &solved),
        None,
        "without an offset the corners (0.7071) sit inside the rough (0.75)"
    );

    design.cheater_offsets_deg.insert(0, 45.0);
    design.cheater_offsets_deg.insert(1, 45.0);
    let fit = exceeds_preform(&design, &solved)
        .expect("the turned bipyramid reaches 1.0 on the axes, past the rough's 0.75");
    assert!(fit.exceeds_halfspace(), "{fit:?}");
}

/// The rough-fit check arranges the facets once for the mesh and the metrics together (a
/// bipyramid of four crown and four pavilion facets at 45 degrees closes on its own), and
/// measures the rough once unless the caller hands it in. Before the shared walk the facets
/// were arranged twice (mesh, then measure).
#[test]
fn the_rough_fit_check_walks_the_facets_once() {
    use pleochroma::geometry::stone_metrics::arrangement_walk_count;
    let tier = |name: &str, angle_deg: f64| ConstraintTier {
        angle_deg,
        name: name.to_string(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::ScaleReference(0.5),
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    };
    let mut design = Design::fresh(PreformSpec::block(0.5, 1.0, 4.0), 96, 4, 1.62);
    design.tiers.push(tier("Crown", 45.0));
    design.tiers.push(tier("Pavilion", -45.0));
    let solved = design.solve().expect("both tiers are pinned, must solve");

    // The cost of measuring the rough alone, so the test needs no assumption about it.
    let rough_planes = design.preform.planes_offset(design.preform_y_offset);
    let before = arrangement_walk_count();
    let rough = pleochroma::geometry::stone_metrics::measure_solid(&rough_planes)
        .expect("the block measures");
    let rough_walks = arrangement_walk_count() - before;

    let before = arrangement_walk_count();
    let fit = exceeds_preform(&design, &solved);
    assert!(fit.is_some(), "the facets close and pass the narrow rough");
    assert_eq!(
        arrangement_walk_count() - before,
        1 + rough_walks,
        "one facet walk, then the rough's own"
    );

    let before = arrangement_walk_count();
    let given = fit::exceeds_preform_with(&design, &solved, Some(&rough));
    assert_eq!(given, fit, "the caller's rough gives the same finding");
    assert_eq!(
        arrangement_walk_count() - before,
        1,
        "the facets are arranged once, the rough is not measured again"
    );
}

/// A design whose facets-alone width, computed from the tetrahedral half-angle's trig
/// (not by re-measuring the design), exactly matches the preform's must not be reported
/// as exceeding it. The `f32` narrowing of the facet planes is noise at this scale
/// (~1.67 mast units), so the comparison needs the relative slack of `FIT_EPS_REL`.
#[test]
fn a_design_whose_own_width_exactly_matches_the_preform_is_not_reported_as_exceeding() {
    let Some(text) = test_designs::asc(TestDesign::Octahedron) else {
        return;
    };
    let schedule = pleochroma_formats::asc::parse_asc(&text).expect("fixture must parse");

    // Same trig `gate_4_a_design_larger_than_its_preform_is_flagged`'s own doc
    // comment works out by hand: at the tetrahedral half-angle 54.74deg, mast
    // 0.68041's own width/length axis is `2 * mast / sin(angle)`. A generous
    // depth (4.0) keeps height comfortably inside its own preform, so only the
    // width/length boundary is under test.
    let mast = 0.68041_f64;
    let half_angle_deg = 54.74_f64;
    let width = 2.0 * mast / half_angle_deg.to_radians().sin();

    let exact_preform = PreformSpec::block(width / 2.0, 1.0, 4.0);
    let design = Design::from_asc_schedule(exact_preform, &schedule);
    let solved = design.solve().expect("every tier is pinned, must solve");
    assert_eq!(
        exceeds_preform(&design, &solved),
        None,
        "a design's own facets-alone width, computed independently from its mast/angle, must \
         not read as exceeding a preform sized to exactly match it"
    );
}

#[test]
fn mm_per_unit_rejects_nonsense_inputs() {
    assert_eq!(mm_per_unit(0.0, 2.0), None);
    assert_eq!(mm_per_unit(-1.0, 2.0), None);
    assert_eq!(mm_per_unit(f64::NAN, 2.0), None);
    assert_eq!(mm_per_unit(f64::INFINITY, 2.0), None);
    assert_eq!(mm_per_unit(8.0, 0.0), None);
    assert_eq!(mm_per_unit(8.0, 2.0), Some(4.0));
}

/// The design file only checks `girdle_diameter_mm` for finiteness, so a zero or
/// negative width can reach the report; it is treated as unset there (no scale, no mm figure),
/// while the mast-unit yield is still reported.
#[test]
fn a_zero_or_negative_girdle_diameter_reports_no_mm_figures() {
    for width in [0.0, -3.0] {
        let design = box_design(Some(width), MaterialSelection::none());
        let solved = design.solve().unwrap();
        let report = design.yield_report(&solved);
        assert_eq!(report.mm_per_unit, None, "{width}");
        assert_eq!(design.mm_per_unit_from_solved(&solved), None, "{width}");
        assert_eq!(report.finished_volume_mm3, None, "{width}");
        assert_eq!(report.carat_weight, None, "{width}");
        assert!((report.volumetric_yield.unwrap() - 0.75).abs() < 1e-9);
    }
}

#[test]
fn volumetric_yield_rejects_a_nonpositive_preform_volume() {
    assert_eq!(volumetric_yield(4.0, 0.0), None);
    assert_eq!(volumetric_yield(4.0, -1.0), None);
    assert_eq!(volumetric_yield(4.0, 8.0), Some(0.5));
}

/// A design with no `girdle_diameter_mm` set must report every mm-dependent
/// figure as `None` while still reporting the exact (mast-unit) volumetric yield
/// -- the two numbers' independence cuts both ways.
#[test]
fn no_girdle_diameter_set_reports_no_mm_figures_but_still_reports_yield() {
    let design = box_design(None, MaterialSelection::none());
    let solved = design.solve().unwrap();
    let report = design.yield_report(&solved);
    assert_eq!(report.mm_per_unit, None);
    assert_eq!(report.finished_volume_mm3, None);
    assert_eq!(report.carat_weight, None);
    assert!((report.volumetric_yield.unwrap() - 0.75).abs() < 1e-9);
}

/// The scale alone is the report's scale, bit for bit, with and without a girdle width and
/// for a design with concave tiers (whose finished width is the carved mesh's).
#[test]
fn the_mm_scale_alone_is_the_reports_mm_scale() {
    for girdle_diameter_mm in [Some(8.0), None] {
        let design = box_design(girdle_diameter_mm, MaterialSelection::none());
        let solved = design.solve().unwrap();
        assert_eq!(
            design.mm_per_unit_from_solved(&solved).map(f64::to_bits),
            design.yield_report(&solved).mm_per_unit.map(f64::to_bits)
        );
    }
    let mut concave = Design::concave_fixture();
    concave.girdle_diameter_mm = Some(8.0);
    let solved = concave.solve().unwrap();
    let alone = concave.mm_per_unit_from_solved(&solved);
    assert!(alone.is_some());
    assert_eq!(
        alone.map(f64::to_bits),
        concave.yield_report(&solved).mm_per_unit.map(f64::to_bits)
    );
}

/// The scale alone runs no rough-fit check (a schedule build, a mesh walk and a measure
/// walk of the facets), while the full report runs exactly one.
#[test]
fn the_mm_scale_alone_runs_no_rough_fit_check() {
    let design = box_design(Some(8.0), MaterialSelection::none());
    let solved = design.solve().unwrap();
    let before = fit::fit_checks_run();
    assert!(design.mm_per_unit_from_solved(&solved).is_some());
    assert_eq!(fit::fit_checks_run(), before, "the scale alone");
    let _ = design.yield_report(&solved);
    assert_eq!(fit::fit_checks_run(), before + 1, "the report checks once");
}

/// The finished volume alone (what the Material Reference reads) runs no rough-fit check and
/// is the report's `finished_volume_mm3` bit for bit; a design without a girdle width has none.
#[test]
fn the_finished_volume_alone_runs_no_rough_fit_check_and_equals_the_report() {
    let design = box_design(Some(8.0), MaterialSelection::none());
    let solved = design.solve().unwrap();
    let before = fit::fit_checks_run();
    let alone = design.finished_volume_mm3_from_solved(&solved);
    assert_eq!(fit::fit_checks_run(), before, "the volume alone");
    assert!(alone.is_some_and(|volume| volume > 0.0));
    assert_eq!(
        alone.map(f64::to_bits),
        design
            .yield_report(&solved)
            .finished_volume_mm3
            .map(f64::to_bits)
    );
    assert_eq!(fit::fit_checks_run(), before + 1, "only the report checks");
    let unscaled = box_design(None, MaterialSelection::none());
    let unscaled_solved = unscaled.solve().unwrap();
    assert_eq!(
        unscaled.finished_volume_mm3_from_solved(&unscaled_solved),
        None
    );
}

/// The fit-check counter is test scaffolding and is compiled only under the test gate (this
/// crate's tests or the `test-fixtures` feature): every mention of `FIT_CHECKS` and of the
/// accessor sits right under a `cfg(any(test, feature = "test-fixtures"))` attribute (or, for the
/// increment, in the statement under one), so a build without the gate has no counter and no
/// per-check cost. Fails if the gate is dropped or narrowed to a bare `cfg(test)` accessor.
#[test]
fn the_fit_check_counter_is_not_compiled_without_the_test_gate() {
    const GATE: &str = "#[cfg(any(test, feature = \"test-fixtures\"))]";
    let text = include_str!("fit.rs");
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let mut seen = 0;
    for (at, line) in lines.iter().enumerate() {
        let item = line.starts_with("thread_local!")
            || line.starts_with("pub fn fit_checks_run")
            || line.starts_with("FIT_CHECKS.with(|count|");
        if !item {
            continue;
        }
        seen += 1;
        let above: Vec<&&str> = lines[..at]
            .iter()
            .rev()
            .take_while(|above| above.starts_with("#[") || above.starts_with("///"))
            .collect();
        assert!(
            above.iter().any(|above| **above == GATE),
            "line {} (`{line}`) is not under {GATE}",
            at + 1
        );
    }
    assert_eq!(seen, 3, "the counter, its accessor and its increment");
    assert!(
        !text.contains("#[cfg(test)]\npub fn fit_checks_run"),
        "the accessor is no bare cfg(test) item"
    );
    let module = include_str!("mod.rs");
    assert!(
        module.contains(&format!("{GATE}\npub use fit::fit_checks_run;")),
        "the re-export of the accessor is gated"
    );
}

/// A catalogue that knows the specific gravity of one custom material only.
struct GarnetCatalogue;

impl crate::material::MaterialLookup for GarnetCatalogue {
    fn lookup(&self, name: &str) -> Option<pleochroma::optics::materials::GemMaterial> {
        pleochroma::optics::materials::GemMaterial::by_name(name)
    }

    fn specific_gravity(&self, name: &str) -> Option<f64> {
        (name == "My Garnet").then_some(3.90)
    }
}

/// The scale and the carat estimate alone
/// are the report's, bit for bit, for a planar design and for the concave fixture, through a
/// catalogue that knows a custom specific gravity, and they run no rough-fit check while the
/// report runs one.
#[test]
fn the_scale_and_carat_alone_are_the_reports_and_run_no_rough_fit_check() {
    let mut material = MaterialSelection::none();
    material.name = Some("My Garnet".to_string());
    let planar = box_design(Some(8.0), material.clone());
    let mut concave = Design::concave_fixture();
    concave.girdle_diameter_mm = Some(8.0);
    concave.material = material;
    for design in [planar, concave] {
        let solved = design.solve().unwrap();
        let before = fit::fit_checks_run();
        let (scale, carat) = design.scale_and_carat_from_solved(&solved, &GarnetCatalogue);
        assert_eq!(fit::fit_checks_run(), before, "no fit check for the pair");
        let report = design.yield_report_with(&solved, &GarnetCatalogue);
        assert_eq!(fit::fit_checks_run(), before + 1, "the report checks once");
        assert!(scale.is_some() && carat.is_some(), "{scale:?} {carat:?}");
        assert_eq!(
            scale.map(f64::to_bits),
            report.mm_per_unit.map(f64::to_bits)
        );
        assert_eq!(
            carat.map(f64::to_bits),
            report.carat_weight.map(f64::to_bits)
        );
    }
    // No girdle width: neither figure, as in the report.
    let design = box_design(None, MaterialSelection::none());
    let solved = design.solve().unwrap();
    assert_eq!(
        design.scale_and_carat_from_solved(&solved, &crate::material::BuiltinMaterials),
        (None, None)
    );
}

/// The fit text carries units and counts the rough's faces from 1.
#[test]
fn the_fit_text_names_its_unit_and_a_one_based_face() {
    let fit = PreformFit {
        design_width: 1.5,
        design_length: 1.0,
        design_height: 1.0,
        preform_width: 1.0,
        preform_length: 1.0,
        preform_height: 1.0,
        outside_halfspace: Some((0, 0.5)),
    };
    let text = fit.to_mm(4.0).describe("mm");
    assert_eq!(
        text,
        "design exceeds its stated rough: width 6.0000 mm > rough 4.0000 mm, \
         a vertex is outside face 1 of the rough by 2.0000 mm"
    );
    assert!(fit.to_string().contains("model units"));
}

/// A stone entirely inside the preform's own half-spaces must
/// report no violation.
#[test]
fn a_stone_entirely_inside_the_preform_reports_no_halfspace_violation() {
    let preform = PreformSpec::block(1.0, 1.0, 2.0);
    let planes = preform.planes();
    let vertices = [DVec3::new(0.5, 0.5, 0.5), DVec3::new(-0.5, -0.5, -0.5)];
    assert_eq!(worst_halfspace_violation(&vertices, &planes), None);
}

/// For a [`crate::preform::PreformShape::Block`] preform, the
/// exact half-space check must agree with the coarser extents comparison --
/// a vertex sticking `0.05` past a wall on both `+x` and `-x` is exactly the
/// symmetric `0.1`-too-wide case [`PreformFit::exceeds_width`] would also
/// catch.
#[test]
fn box_preform_halfspace_check_agrees_with_the_extents_comparison() {
    let preform = PreformSpec::block(1.0, 1.0, 2.0);
    let planes = preform.planes();
    let vertices = [DVec3::new(1.05, 0.0, 0.0), DVec3::new(-1.05, 0.0, 0.0)];
    let (plane, violation) = worst_halfspace_violation(&vertices, &planes)
        .expect("a vertex 0.05 past the wall must be reported");
    assert!(plane < planes.len());
    assert!((violation - 0.05).abs() < 1e-9, "{violation}");
}

/// The case an extents-only check misses. A box whose AABB
/// exactly matches an octagonal (`Cylinder { sides: 8 }`) preform's own AABB
/// -- both span `[-1, 1]` on `x` and `z`, since the octagon's `phi = 0/90/
/// 180/270` walls sit at exactly `half_width`/`half_length` -- still has
/// corners that poke past the octagon's diagonal (`phi = 45/135/...`) walls,
/// which only a per-vertex half-space test (not the extents alone) catches.
#[test]
fn fits_the_box_extents_but_pokes_out_of_an_octagonal_preform() {
    let preform = PreformSpec::cylinder(8, 1.0, 1.0, 10.0);
    let planes = preform.planes();
    let corners = [
        DVec3::new(1.0, 0.0, 1.0),
        DVec3::new(1.0, 0.0, -1.0),
        DVec3::new(-1.0, 0.0, 1.0),
        DVec3::new(-1.0, 0.0, -1.0),
    ];
    let (plane, violation) = worst_halfspace_violation(&corners, &planes)
        .expect("a box corner must poke past the octagon's diagonal wall");
    assert!(plane < planes.len());
    // The diagonal wall's normal is (1/sqrt(2), 0, 1/sqrt(2)) at offset
    // half_width (1.0); a corner at (+-1, 0, +-1) violates it by exactly
    // sqrt(2) - 1.
    assert!(
        (violation - (2.0_f64.sqrt() - 1.0)).abs() < 1e-9,
        "{violation}"
    );
}

/// A tiny `CIR` pit plunged well inside the 2x2x1.5 box of [`box_design`] removes
/// exactly its own volume, so the yield must drop by that volume over the
/// preform's (8.0), whatever the planar figures. Pit geometry (W = 2,
/// contact corner (1, -1, -1), phi = -45, index 0): centre
/// (0.010, -0.576, 0.000), radius 0.1, length 0.02, entirely interior.
#[test]
fn yield_volume_drops_by_the_groove_volume_for_the_concave_fixture() {
    use crate::design::{ConcaveTier, ConcaveTool, ToolMotion};
    use pleochroma::geometry::stone_metrics::{
        TOOL_SEGMENTS, measure_solid, measure_solid_with_vertices, tessellate_tool,
    };

    let flat = box_design(Some(8.0), MaterialSelection::none());
    let mut carved = flat.clone();
    carved.concave_tiers.push(ConcaveTier {
        name: "Pit".to_owned(),
        angle_deg: -45.0,
        indices: vec![0.0],
        instructions: String::new(),
        tool: ConcaveTool::Circle,
        tool_azimuth_deg: 0.0,
        displacement: [-0.2, 0.5, 0.5],
        diameter_ratio: 0.1,
        tool_angle_deg: None,
        motion: ToolMotion::Plunge,
    });
    carved.ensure_concave_tier_ids();

    let solved = flat.solve().expect("the box design solves");
    let (planes, tools, _) = carved.geometry_from_solved(&solved).expect("resolves");
    assert_eq!(tools.len(), 1);
    let pit = tessellate_tool(&tools[0], TOOL_SEGMENTS);
    let (_, pit_vertices) = measure_solid_with_vertices(&pit).expect("a tool is a solid");
    for v in &pit_vertices {
        assert!(
            planes.iter().all(|&(n, m)| n.dot(*v) - m < -1e-6),
            "the pit must lie strictly inside the stone for a closed form: {v:?}"
        );
    }
    let removed = measure_solid(&pit).expect("a tool is a solid").volume;

    let flat_yield = flat.yield_report(&solved).volumetric_yield.expect("closes");
    let carved_yield = carved
        .yield_report(&solved)
        .volumetric_yield
        .expect("closes");
    let preform_volume = 8.0;
    assert!((flat_yield - 0.75).abs() < 1e-12, "{flat_yield}");
    let dropped = (flat_yield - carved_yield) * preform_volume;
    assert!(
        ((dropped - removed) / removed).abs() < 1e-6,
        "yield fell by {dropped}, the pit is {removed}"
    );
    // mm^3 and carat follow the same volume.
    let mm = carved
        .yield_report(&solved)
        .finished_volume_mm3
        .expect("scaled");
    let mm_flat = flat
        .yield_report(&solved)
        .finished_volume_mm3
        .expect("scaled");
    assert!(mm < mm_flat);
}

/// A 1.0 by 1.6 rectangular stone on a 96 gear whose four vertical tiers sit on indices
/// `first` (the x tier) and `second` (the z tier), 8 mm wide, in Diamond.
fn rectangle_design(first: &[f64], second: &[f64]) -> Design {
    let mut design = box_design(
        Some(8.0),
        MaterialSelection {
            name: Some("Diamond".to_string()),
            ..MaterialSelection::none()
        },
    );
    design.preform = PreformSpec::block(2.0, 1.0, 2.0);
    design.tiers.clear();
    for (name, indices, mast) in [("X", first, 0.5), ("Z", second, 0.8)] {
        design.tiers.push(ConstraintTier {
            angle_deg: 90.0,
            name: name.to_string(),
            indices: indices.to_vec(),
            constraint: MeetConstraint::ScaleReference(mast),
            imported_meet: None,
            original_notes: None,
            detached: Vec::new(),
        });
    }
    design
}

/// A design turned by an eighth of the gear (12 of 96 indices) about its vertical axis is
/// the same stone: the same millimetres per unit, finished volume and carat weight, and the
/// scale times the anchor width is the typed girdle width.
#[test]
fn a_design_turned_about_its_vertical_axis_keeps_its_width_scale_and_weight() {
    // The facet planes are the renderer's `f32` planes (`GpuFacetPlane`): cos 90 degrees is
    // -4.4e-8 there, not 0, and a vertex at height 1 moves the outline by that much, so the
    // width of each design is off by about 2 x 4.4e-8 (measured 1.6e-7 straight, 1.3e-7
    // turned). A linear figure agrees to 1e-6, five times that; a volume, the cube of the
    // scale, to 3e-6. A width read from the axis-aligned extents is off by a factor of 1.84.
    const LINEAR: f64 = 1e-6;
    let straight = rectangle_design(&[0.0, 48.0], &[24.0, 72.0]);
    let turned = rectangle_design(&[12.0, 60.0], &[36.0, 84.0]);
    let solved_straight = straight.solve().expect("the rectangle solves");
    let solved_turned = turned.solve().expect("the turned rectangle solves");
    let close = |name: &str, a: Option<f64>, b: Option<f64>, tolerance: f64| {
        let (a, b) = (a.expect(name), b.expect(name));
        assert!(
            (a - b).abs() <= tolerance * a.abs(),
            "{name}: {a} against {b}"
        );
    };
    close(
        "mm_per_unit_from_solved",
        straight.mm_per_unit_from_solved(&solved_straight),
        turned.mm_per_unit_from_solved(&solved_turned),
        LINEAR,
    );
    let (report_straight, report_turned) = (
        straight.yield_report(&solved_straight),
        turned.yield_report(&solved_turned),
    );
    close(
        "report.mm_per_unit",
        report_straight.mm_per_unit,
        report_turned.mm_per_unit,
        LINEAR,
    );
    close(
        "finished_volume_mm3",
        report_straight.finished_volume_mm3,
        report_turned.finished_volume_mm3,
        3.0 * LINEAR,
    );
    close(
        "carat_weight",
        report_straight.carat_weight,
        report_turned.carat_weight,
        3.0 * LINEAR,
    );
    for (design, solved) in [(&straight, &solved_straight), (&turned, &solved_turned)] {
        let width = pleochroma::render_setup::anchor_width(&design.planes_from_solved(solved))
            .expect("the stone has a width");
        let scale = design.mm_per_unit_from_solved(solved).expect("a scale");
        assert!(
            f64::mul_add(scale, width, -8.0).abs() < 1e-9,
            "{}",
            scale * width
        );
    }
}
