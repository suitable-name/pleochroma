use super::*;
use pleochroma::{
    cast::f64_to_f32,
    geometry::GpuFacetPlane,
    optics::{
        absorption::{AbsorptionTensor, legacy_rgb_bands},
        dispersion::DispersionModel,
    },
    render_setup,
};
use pleochroma_cut_core::{StoneRenderEffects, material::MaterialSelection};

fn resolved(selection: &MaterialSelection, lookup: &dyn MaterialLookup) -> StoneMaterial {
    resolve_stone_material(selection, 1.90, lookup).expect("a valid explicit selection")
}

fn named(name: &str) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        ..MaterialSelection::none()
    }
}

// --- EditorMaterialLookup::specific_gravity ---

#[test]
fn specific_gravity_is_none_when_not_opted_in_and_the_name_is_not_a_builtin() {
    let custom_list: [GemMaterial; 0] = [];
    let lookup = EditorMaterialLookup::new(&custom_list);
    assert_eq!(lookup.specific_gravity("My Garnet"), None);
}

#[test]
fn specific_gravity_resolves_a_builtin_name_even_without_opting_in() {
    let custom_list: [GemMaterial; 0] = [];
    let lookup = EditorMaterialLookup::new(&custom_list);
    assert_eq!(lookup.specific_gravity("Diamond"), Some(3.52));
}

#[test]
fn specific_gravity_resolves_a_custom_material_once_opted_in() {
    let custom_list: [GemMaterial; 0] = [];
    let sg_entries = [("My Garnet".to_string(), 3.90)];
    let lookup = EditorMaterialLookup::new(&custom_list).with_specific_gravity(&sg_entries);
    assert_eq!(lookup.specific_gravity("my garnet"), Some(3.90));
}

/// A custom material's own recorded SG wins over a same-named built-in's table
/// figure -- the same custom-over-built-in precedence [`EditorMaterialLookup::
/// lookup`] already applies for the material itself.
#[test]
fn specific_gravity_prefers_a_custom_entry_over_a_same_named_builtin() {
    let custom_list: [GemMaterial; 0] = [];
    let sg_entries = [("Diamond".to_string(), 3.515)];
    let lookup = EditorMaterialLookup::new(&custom_list).with_specific_gravity(&sg_entries);
    assert_eq!(lookup.specific_gravity("Diamond"), Some(3.515));
}

#[test]
fn specific_gravity_falls_back_to_a_builtin_when_opted_in_but_the_name_is_not_custom() {
    let custom_list: [GemMaterial; 0] = [];
    let sg_entries = [("My Garnet".to_string(), 3.90)];
    let lookup = EditorMaterialLookup::new(&custom_list).with_specific_gravity(&sg_entries);
    assert_eq!(lookup.specific_gravity("Quartz"), Some(2.65));
    assert_eq!(lookup.specific_gravity("Not A Real Material"), None);
}

#[test]
fn lookup_prefers_a_custom_material_over_a_same_named_built_in() {
    let mut custom = GemMaterial::diamond();
    custom.name = "Diamond".to_string();
    custom.dispersion = DispersionModel::Cauchy {
        a: 9.0,
        b: 0.0,
        c: 0.0,
    };
    let custom_list = [custom];
    let lookup = EditorMaterialLookup::new(&custom_list);
    let found = lookup.lookup("Diamond").unwrap();
    assert!((f64::from(found.dispersion.evaluate(589.3)) - 9.0).abs() < 1e-6);
}

#[test]
fn lookup_falls_back_to_a_built_in_when_no_custom_material_matches() {
    let custom_list: [GemMaterial; 0] = [];
    let lookup = EditorMaterialLookup::new(&custom_list);
    assert!(lookup.lookup("Quartz").is_some());
    assert!(lookup.lookup("Not A Real Material").is_none());
}

/// A name that merely contains a built-in's name is not that built-in: the material, the
/// specific gravity and the refractive index all answer "unknown" for it.
#[test]
fn lookup_matches_a_name_exactly_and_never_by_substring() {
    let custom_list: [GemMaterial; 0] = [];
    let lookup = EditorMaterialLookup::new(&custom_list);
    assert!(lookup.lookup("Sapphire Glass").is_none());
    assert!(lookup.lookup("sapphire").is_some());
    assert_eq!(lookup.specific_gravity("Sapphire Glass"), None);
}

/// A library row records a refractive index and no species, so these values must name their
/// stones. They are the most common species in the library, so a regression would mis-render
/// most of it.
#[test]
fn material_for_refractive_index_names_the_catalogues_common_stones() {
    for (n_d, expected) in [
        (1.54, "Quartz"),
        (1.76, "Sapphire"),
        (1.72, "Spinel"),
        (2.16, "Cubic Zirconia"),
    ] {
        let (name, gem) = material_for_refractive_index(n_d)
            .unwrap_or_else(|| panic!("{n_d} must resolve to a built-in"));
        assert_eq!(name, expected, "n_d {n_d}");
        assert_eq!(gem.name, expected, "n_d {n_d}: the resolved material too");
    }
}

/// Refuses rather than rounding to the nearest preset. 1.90 sits between
/// Cubic Zirconia (2.16) and Tanzanite/Zircon, further than
/// `MATERIAL_MATCH_TOLERANCE` from any.
#[test]
fn material_for_refractive_index_refuses_when_nothing_is_close() {
    assert!(material_for_refractive_index(1.90).is_none());
}

/// A legacy schedule matches a real sapphire. A same-named custom material can
/// only win an explicit lookup.
#[test]
fn guessed_sapphire_uses_the_builtin_and_rates_at_the_actual_width() {
    let mut design = fresh_design();
    design.girdle_diameter_mm = Some(12.0);
    design.meta.refractive_index = 1.76;
    design.material = named("  ");
    let mut shadow = GemMaterial::diamond();
    shadow.name = "Sapphire".to_owned();
    let stone = design_stone_material(&design, &[shadow]).expect("legacy sapphire");
    assert_eq!(
        stone.source(),
        &MaterialSource::Guessed {
            name: "Sapphire".to_owned(),
            index: 1.76,
        }
    );
    assert_eq!(
        stone.source_note().as_deref(),
        Some("Rated as Sapphire, guessed from the refractive index 1.7600.")
    );
    let gem = stone.rendered(12.0);
    let expected = GemMaterial::by_name("Sapphire").expect("Sapphire is a built-in");
    assert_eq!(gem.name, expected.name);
    assert_eq!(gem.absorption, expected.absorption);
    assert!(
        !gem.absorption.o_ray.is_empty(),
        "test premise: Sapphire must carry real absorption bands, or this test cannot tell it apart from diamond"
    );
    let planes = pleochroma::geometry::cuts::StandardGemCuts::standard_round_brilliant();
    let rated = render_setup::material_for_stone(expected, 12.0, &planes);
    assert_ne!(rated, gem);
    assert_eq!(stone.rated(&design, &planes), rated);
    assert_eq!(stone.n_d(), f64::from(gem.dispersion.n_d()));
    assert_eq!(
        stone.critical_angle_deg(),
        pleochroma_cut_core::critical_angle_deg(stone.n_d())
    );
    assert_eq!(material_guess(&design, 1.76).expect("guess").1, "Sapphire");
}

/// Both the renderer and the rating path see the selected color and host.
#[test]
fn a_body_color_override_reaches_both_resolution_paths() {
    let yellow = [0.2f32, 0.4, 2.8];
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    }
    .with_body_color(Some(yellow));
    let custom_list: [GemMaterial; 0] = [];
    let lookup = EditorMaterialLookup::new(&custom_list);
    let expected_absorption = AbsorptionTensor::isotropic(legacy_rgb_bands(yellow));
    let base = GemMaterial::sapphire();

    let stone = resolved(&selection, &lookup);
    let design = fresh_design();
    let resolved = stone.rated(&design, &[]);
    let traced = stone.rendered(0.0);
    for gem in [&resolved, &traced] {
        assert_eq!(gem.name, "Sapphire");
        assert_eq!(gem.dispersion, base.dispersion);
        assert_eq!(gem.absorption, expected_absorption);
    }
    assert_eq!(resolved, render_setup::material_for_stone(traced, 0.0, &[]));
}

#[test]
fn resolving_an_unknown_name_is_refused_as_not_in_catalog() {
    assert_eq!(
        resolve_stone_material(&named("Kryptonite"), 1.76, &BuiltinMaterials),
        Err(MaterialProblem::NotInCatalog("Kryptonite".to_owned()))
    );
}

#[test]
fn a_named_stone_material_renders_with_the_real_dispersion_curve_with_no_override() {
    let selection = MaterialSelection {
        name: Some("Quartz".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let custom_list: [GemMaterial; 0] = [];
    let lookup = EditorMaterialLookup::new(&custom_list);
    let gem = resolved(&selection, &lookup).rendered(7.0);
    let expected = GemMaterial::by_name("Quartz").unwrap();
    assert_eq!(gem.dispersion, expected.dispersion);
}

/// At sapphire's own RI, the nearest-first list must start with Sapphire
/// itself (distance 0) -- the guess badge's own headline candidate.
#[test]
fn material_guess_candidates_starts_with_the_exact_match() {
    let sapphire_n_d = pleochroma_cut_core::built_in_refractive_index("Sapphire").unwrap();
    let candidates = material_guess_candidates(sapphire_n_d, MATERIAL_MATCH_TOLERANCE);
    assert_eq!(
        candidates.first().map(|(name, _)| name.as_str()),
        Some("Sapphire")
    );
}

/// An RI with nothing close enough returns an empty list, not a forced
/// match -- same refusal-over-substitution rule as
/// [`material_for_refractive_index_refuses_when_nothing_is_close`].
#[test]
fn material_guess_candidates_is_empty_when_nothing_is_close() {
    assert_eq!(
        material_guess_candidates(1.90, MATERIAL_MATCH_TOLERANCE),
        Vec::<(String, f64)>::new()
    );
}

#[test]
fn nearest_built_in_material_finds_quartz_for_its_own_ri() {
    let quartz_n_d = pleochroma_cut_core::built_in_refractive_index("Quartz").unwrap();
    let (name, ri) = nearest_built_in_material(quartz_n_d, 0.01).unwrap();
    assert_eq!(name, "Quartz");
    assert!((ri - quartz_n_d).abs() < 1e-9);
}

#[test]
fn nearest_built_in_material_returns_none_outside_tolerance() {
    let zircon = pleochroma_cut_core::built_in_refractive_index("Zircon").unwrap();
    let cz = pleochroma_cut_core::built_in_refractive_index("Cubic Zirconia").unwrap();
    assert!(zircon < 1.9999 && 1.9999 < cz, "1.9999 lies between them");
    assert_eq!(nearest_built_in_material(1.9999, 0.001), None);
}

#[test]
fn nearest_built_in_material_picks_the_closest_when_two_are_within_tolerance() {
    // Quartz comes after Emerald in the candidate list and lies closer to this sample.
    let emerald = pleochroma_cut_core::built_in_refractive_index("Emerald").unwrap();
    let quartz = pleochroma_cut_core::built_in_refractive_index("Quartz").unwrap();
    let sample = 0.25_f64.mul_add(emerald - quartz, quartz);
    let (name, _) = nearest_built_in_material(sample, emerald - quartz).unwrap();
    assert_eq!(name, "Quartz");
}

// --- Selection round trip: every `MaterialCatalogue` entry must resolve to
// a `GemMaterial` of the SAME name and RI on the render side ---

/// `EditorMaterialLookup::lookup` and the render's `find_material` share one precedence: a
/// custom material by case-insensitive name first, then the built-ins. This is the round trip a
/// design's `MaterialSelection::name` takes from a picker to the traced render.
#[test]
fn every_catalogue_entry_resolves_to_a_gem_material_of_its_own_name_and_ri() {
    let mut custom = GemMaterial::diamond();
    custom.name = "My Custom Garnet".to_string();
    custom.dispersion = DispersionModel::Cauchy {
        a: 1.74,
        b: 0.0,
        c: 0.0,
    };
    let custom_list = [custom];
    let catalogue = pleochroma_cut_core::MaterialCatalogue::build(&custom_list);
    assert!(
        catalogue.len() > 30,
        "premise: the catalog must cover every built-in, not just thirteen \
         common ones -- {} entries found",
        catalogue.len()
    );
    let lookup = EditorMaterialLookup::new(&custom_list);

    for entry in catalogue.entries() {
        let selection = MaterialSelection {
            name: Some(entry.name.clone()),
            specific_gravity_override: None,
            refractive_index_override: None,
            body_color_override: None,
            body_color_bands_override: None,
            absorption_path_scale_override: None,
            color_pattern_override: None,
            color_variant_override: None,
        };
        let resolved = resolved(&selection, &lookup).rendered(7.0);
        assert_eq!(
            resolved.name, entry.name,
            "catalog entry {:?} resolved to the wrong material",
            entry.name
        );
        let resolved_ri = f64::from(resolved.dispersion.evaluate(589.3));
        assert!(
            (resolved_ri - entry.ri_d).abs() < 1e-6,
            "{}: catalog said RI {}, resolved material's own dispersion says {}",
            entry.name,
            entry.ri_d,
            resolved_ri
        );
    }
}

/// The same catalog round trip through the design's rendering path.
#[test]
fn every_catalogue_entry_traces_as_a_gem_material_of_its_own_name() {
    let catalogue = pleochroma_cut_core::MaterialCatalogue::build(&[]);
    let mut design = fresh_design();
    for entry in catalogue.entries() {
        design.material = named(&entry.name);
        let gem = design_stone_material(&design, &[])
            .unwrap_or_else(|error| panic!("{}: {error}", entry.name))
            .rendered(7.0);
        assert_eq!(gem.name, entry.name);
    }
}

fn fresh_design() -> Design {
    crate::EditorSession::fresh().design
}

#[test]
fn design_stone_material_names_a_resolvable_built_in_selection() {
    let mut design = fresh_design();
    design.material.name = Some("Sapphire".to_string());
    let stone = design_stone_material(&design, &[]).expect("Sapphire");
    assert_eq!(stone.name(), "Sapphire");
    assert_eq!(
        stone.source(),
        &MaterialSource::Named("Sapphire".to_owned())
    );
    assert_eq!(stone.source_note(), None);
}

#[test]
fn design_stone_material_names_a_resolvable_custom_selection() {
    let mut design = fresh_design();
    design.material.name = Some("My Garnet".to_string());
    let mut custom = GemMaterial::diamond();
    custom.name = "My Garnet".to_string();
    let stone = design_stone_material(&design, &[custom]).expect("My Garnet");
    assert_eq!(stone.name(), "My Garnet");
    assert_eq!(
        stone.source(),
        &MaterialSource::Named("My Garnet".to_owned())
    );
    assert_eq!(stone.source_note(), None);
}

/// A name that resolves through neither the built-in table nor the custom materials (a deleted
/// custom material, or a hand-edited name) must refuse, not report itself resolved.
#[test]
fn design_stone_material_refuses_a_name_no_catalogue_resolves() {
    let mut design = fresh_design();
    design.material.name = Some("Deleted Custom Garnet".to_string());
    design.meta.refractive_index = f64::from(GemMaterial::diamond().dispersion.n_d());
    for typed in [None, Some(design.meta.refractive_index)] {
        design.material.refractive_index_override = typed;
        let problem = design_stone_material(&design, &[]).expect_err("deleted name");
        assert_eq!(
            problem,
            MaterialProblem::NotInCatalog("Deleted Custom Garnet".to_owned())
        );
        assert_eq!(
            problem.sentence(),
            "Material Deleted Custom Garnet is not in the library. Pick a material in \
             the Stone tab, or save the custom material again."
        );
        assert_eq!(material_guess(&design, 1.76), None);
    }
}

// --- applied_material_guess ---

#[test]
fn the_applied_guess_badge_shows_only_while_the_material_is_the_applied_one() {
    let mut design = fresh_design();
    design.material.name = Some("Sapphire".to_string());
    let (text, name, _) =
        applied_material_guess(&design, 1.76, Some("sapphire")).expect("badge shows");
    assert_eq!(name, "Sapphire");
    assert!(text.starts_with("Sapphire?"), "{text}");
    // A different pick retires it; nothing applied shows none.
    design.material.name = Some("Ruby".to_string());
    assert_eq!(
        applied_material_guess(&design, 1.76, Some("Sapphire")),
        None
    );
    assert_eq!(applied_material_guess(&design, 1.76, None), None);
}

// --- a color pattern that cannot apply ---

#[test]
fn an_unsupported_pattern_version_renders_the_plain_material_and_is_named() {
    use pleochroma_cut_core::material::pattern::{
        PATTERN_FORMAT_VERSION, PatternAxis, TemplateId, template,
    };
    let mut design = fresh_design();
    design.material.name = Some("Sapphire".to_string());
    // No pattern: nothing to report.
    assert_eq!(design_pattern_problem(&design), None);

    let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
    pattern.version = PATTERN_FORMAT_VERSION + 1;
    design.material.color_pattern_override = Some(pattern);

    let plain = GemMaterial::sapphire();
    let stone = design_stone_material(&design, &[]).expect("Sapphire");
    let rendered = stone.rendered(9.0);
    assert_eq!(stone.pattern_problem(9.0), design_pattern_problem(&design));
    assert_eq!(rendered.absorption, plain.absorption);
    assert_eq!(rendered.absorption_unit, plain.absorption_unit);
    assert!(rendered.zoning.is_none());

    let problem = design_pattern_problem(&design).expect("the version is refused");
    assert!(
        problem.contains("color pattern cannot be applied"),
        "{problem}"
    );
    assert!(
        problem.contains(&format!("Pattern format {}", PATTERN_FORMAT_VERSION + 1)),
        "{problem}"
    );
    assert!(problem.contains("material's own color"), "{problem}");
}

#[test]
fn named_and_inferred_diamond_are_distinct_from_an_unmatched_schedule() {
    let mut design = fresh_design();
    let diamond = GemMaterial::diamond();
    let index = f64::from(diamond.dispersion.n_d());
    design.meta.refractive_index = index;
    design.material = named("Diamond");
    let explicit = design_stone_material(&design, &[]).expect("named");
    assert_eq!(explicit.source(), &MaterialSource::Named("Diamond".into()));
    assert_eq!(explicit.rendered(9.0), diamond);
    design.material = MaterialSelection::none();
    let inferred = design_stone_material(&design, &[]).expect("matched");
    assert_eq!(
        inferred.source(),
        &MaterialSource::Guessed {
            name: "Diamond".into(),
            index,
        }
    );
    assert_eq!(inferred.rendered(9.0), diamond);
    design.meta.refractive_index = 1.90;
    let problem = design_stone_material(&design, &[]).expect_err("no match");
    assert_eq!(problem, MaterialProblem::NoMaterial(1.90));
    assert_eq!(
        problem.sentence(),
        "Pick a target material in the Stone tab: this design names none, and its \
         refractive index 1.9000 matches no listed material within 0.02."
    );
}

#[derive(Default)]
struct CountedLookup(std::cell::Cell<usize>);

impl MaterialLookup for CountedLookup {
    fn lookup(&self, name: &str) -> Option<GemMaterial> {
        self.0.set(self.0.get() + 1);
        let mut custom = GemMaterial::sapphire();
        custom.name = "Diamond".to_owned();
        EditorMaterialLookup::new(&[custom]).lookup(name)
    }

    fn specific_gravity(&self, _: &str) -> Option<f64> {
        panic!("resolving optics should not ask for specific gravity")
    }
}

#[test]
fn a_named_target_uses_its_custom_host_once_and_keeps_the_override() {
    let lookup = CountedLookup::default();
    let mut selection = named("diamond");
    selection.refractive_index_override = Some(1.612_345);
    let stone = resolved(&selection, &lookup);
    let expected = GemMaterial::sapphire();
    assert_eq!(stone.name(), "Diamond");
    assert_eq!(stone.source_note(), None);
    assert_eq!(stone.n_d(), 1.612_345);
    let before = stone.clone();
    for mm in [8.0, 0.0, 8.0] {
        let gem = stone.rendered(mm);
        assert_eq!(gem.absorption, expected.absorption);
        assert_eq!(gem.optical_character, expected.optical_character);
        assert_eq!(gem.dispersion.n_d(), 1.612_345);
        let effects = StoneRenderEffects::default();
        assert_eq!(stone.rated_at(mm, &effects, &[]).dispersion, gem.dispersion);
    }
    assert_eq!(stone, before);
    assert_eq!(lookup.0.get(), 1);
}

#[test]
fn invalid_index_never_reaches_a_lookup_or_guess() {
    let lookup = CountedLookup::default();
    let mut design = fresh_design();
    for index in invalid_index::INVALID_INDICES {
        for selection in [named("Diamond"), MaterialSelection::none()] {
            design.material = selection;
            design.material.refractive_index_override = Some(index);
            let error = resolve_stone_material(&design.material, 1.76, &lookup)
                .expect_err("invalid explicit index");
            invalid_index::assert_index_problem(&error, index);
            assert_eq!(material_guess(&design, 1.76), None);
        }
    }
    assert_eq!(lookup.0.get(), 0);
}

#[test]
fn typed_indices_are_flat_isotropic_and_accept_color_without_a_species() {
    use pleochroma::optics::materials::OpticalCharacter;

    let lookup = CountedLookup::default();
    let mut design = fresh_design();
    let sapphire = f64::from(GemMaterial::sapphire().dispersion.n_d());
    for index in [sapphire, 1.90] {
        design.material = MaterialSelection {
            refractive_index_override: Some(index),
            ..MaterialSelection::none()
        };
        let plain = resolved(&design.material, &lookup);
        assert_eq!(plain.source(), &MaterialSource::Typed(index));
        assert_eq!(plain.name(), format!("Custom RI {index:.4}"));
        assert_eq!(material_guess(&design, 1.76), None);
        let gem = plain.rendered(7.0);
        assert_eq!(gem.optical_character, OpticalCharacter::Isotropic);
        assert_eq!(gem.birefringence_delta, 0.0);
        assert_eq!(gem.absorption, AbsorptionTensor::isotropic(Vec::new()));
        for wavelength in [400.0, 589.3, 700.0] {
            assert_eq!(gem.dispersion.evaluate(wavelength), f64_to_f32(index));
        }
        let yellow = [0.2, 0.4, 2.8];
        let colored = design.material.clone().with_body_color(Some(yellow));
        let stone = resolved(&colored, &lookup);
        assert_eq!(
            stone.source_note(),
            Some(format!(
                "Rated using the typed refractive index {index:.4}."
            ))
        );
        assert_eq!(stone.rendered(7.0), gem.with_body_color(yellow));
    }
    assert_eq!(lookup.0.get(), 0);
}

fn cube(half_width: f32) -> Vec<GpuFacetPlane> {
    use glam::Vec3;
    [Vec3::X, Vec3::Y, Vec3::Z]
        .into_iter()
        .flat_map(|axis| [axis, -axis])
        .map(|normal| GpuFacetPlane::try_new(normal, -half_width).expect("a valid cube face"))
        .collect()
}

#[test]
fn typed_bands_are_sized_from_each_model_with_no_cumulative_correction() {
    let mut design = fresh_design();
    let bands = [[560.0, 80.0, 0.4]];
    design.material = MaterialSelection {
        refractive_index_override: Some(1.76),
        ..MaterialSelection::none()
    }
    .with_body_color_bands(None, Some(bands.to_vec()), Some(24.5));
    let stone = design_stone_material(&design, &[]).expect("typed index");
    let original = stone.rendered(7.0);
    assert_eq!(original.absorption_path_scale, 24.5);
    assert_eq!(
        original.absorption,
        GemMaterial::sapphire()
            .with_body_color_bands(&bands, 1.0)
            .absorption
    );
    assert_ne!(
        render_setup::measure_model_width(&cube(1.0)),
        render_setup::measure_model_width(&cube(2.0))
    );
    for width in [None, Some(11.0), Some(f64::MAX), Some(f64::NAN), Some(-2.0)] {
        design.girdle_diameter_mm = width;
        let mm = if width == Some(11.0) { 11.0 } else { 7.0 };
        for half in [1.0, 2.0, 1.0] {
            let planes = cube(half);
            let measured = render_setup::measure_model_width(&planes).expect("closed cube");
            let gem = stone.rated(&design, &planes);
            assert_eq!(gem.absorption, original.absorption);
            assert_eq!(gem.absorption_path_scale, f64_to_f32(mm / measured));
        }
    }
    assert_eq!(stone.rendered(7.0), original);
}

#[test]
fn only_the_target_pattern_is_sized_and_oriented_for_each_geometry() {
    use pleochroma_cut_core::{
        CrystalAxis,
        material::pattern::{PatternAxis, TemplateId, follow_noted_pattern, template},
    };

    let mut design = fresh_design();
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = 90.0;
    design.render_effects.c_axis_azimuth_deg = 0.0;
    let patterned = |axis, wavelength| {
        let mut pattern = template(TemplateId::Bicolor, axis);
        for at in pattern.unsolved_colors() {
            pattern.set_color_bands(at, vec![[wavelength, 40.0, 0.3]]);
        }
        let mut selection = named("Sapphire");
        selection.color_pattern_override = Some(pattern);
        selection
    };
    design.material = patterned(PatternAxis::ACROSS, 420.0);
    let target = patterned(PatternAxis::FollowsCrystalAxis, 520.0);
    let stone = resolved(&target, &BuiltinMaterials);
    let original = stone.clone();
    let gamma = CrystalAxis::slider_direction(90.0, 0.0);
    for mm in [12.0, 5.0, 12.0] {
        design.girdle_diameter_mm = Some(mm);
        let base = target.apply_overrides_at_width(GemMaterial::sapphire(), mm);
        let other = design
            .material
            .apply_overrides_at_width(GemMaterial::sapphire(), mm);
        assert!(base.zoning.is_some());
        assert_ne!(base.zoning, other.zoning);
        assert_eq!(stone.rendered(mm), base);
        for planes in [cube(1.0), cube(2.0)] {
            let mut expected = render_setup::material_for_stone_oriented(
                base.clone(),
                f64_to_f32(mm),
                &planes,
                Some((gamma, None)),
            );
            follow_noted_pattern(&mut expected);
            let rated = stone.rated(&design, &planes);
            assert_eq!(rated.c_axis, gamma);
            assert_eq!(rated, expected);
        }
    }
    assert_eq!(stone, original);

    // Refusing a malformed target must never resurrect the valid original pattern.
    let mut broken = target;
    let pattern = broken
        .color_pattern_override
        .as_mut()
        .expect("target pattern");
    pattern.version = pleochroma_cut_core::material::pattern::PATTERN_FORMAT_VERSION + 1;
    let invalid = resolved(&broken, &BuiltinMaterials);
    assert_eq!(design_pattern_problem(&design), None);
    assert!(invalid.pattern_problem(12.0).is_some());
    assert!(invalid.rated(&design, &cube(1.0)).zoning.is_none());
}

// An index override keeps the species' dispersion.
mod index_override;
mod inference;
mod invalid_index;
mod notice;
mod width;
