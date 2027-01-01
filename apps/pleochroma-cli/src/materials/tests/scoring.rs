//! The scoring-material resolution tests.

use super::*;

#[test]
fn the_design_material_is_the_default() {
    let design = testing::template();
    let scoring = resolve_scoring(&design, &Catalogue::default(), None).expect("resolves");
    assert_eq!(scoring.label, "Diamond");
    assert!(scoring.note.is_none());
    assert!((scoring.n_d() - 2.417).abs() < 0.01, "{}", scoring.n_d());
}

#[test]
fn a_named_material_replaces_the_design_material() {
    let design = testing::template();
    let arg = MaterialArg::Named("sapphire".to_string());
    let scoring = resolve_scoring(&design, &Catalogue::default(), Some(&arg)).expect("resolves");
    assert_eq!(scoring.selection.name.as_deref(), Some("Sapphire"));
    assert_eq!(scoring.selection.refractive_index_override, None);
    assert_eq!(scoring.label, "Sapphire");
    assert!((scoring.n_d() - 1.77).abs() < 0.02, "{}", scoring.n_d());
}

#[test]
fn a_bare_index_is_a_nameless_override() {
    let design = testing::template();
    let scoring = resolve_scoring(&design, &Catalogue::default(), Some(&MaterialArg::Ri(1.76)))
        .expect("resolves");
    assert_eq!(scoring.selection.name, None);
    assert_eq!(scoring.selection.refractive_index_override, Some(1.76));
    assert_eq!(scoring.label, "refractive index 1.7600");
    assert_eq!(scoring.n_d(), 1.76);
}

#[test]
fn an_unknown_name_is_a_usage_error_that_lists_the_choices() {
    let design = testing::template();
    let arg = MaterialArg::Named("Unobtainium".to_string());
    let error = resolve_scoring(&design, &Catalogue::default(), Some(&arg)).expect_err("unknown");
    assert_eq!(error.code, crate::outcome::EXIT_USAGE);
    assert!(
        error.message.contains("\"Unobtainium\""),
        "{}",
        error.message
    );
    assert!(error.message.contains("Diamond"), "{}", error.message);
    assert!(error.message.contains("--db"), "{}", error.message);
}

/// A design that names no material is rated as the built-in its schedule index matches, says so,
/// and does not write a flat index into the selection nobody chose.
#[test]
fn a_design_with_no_material_is_scored_as_the_material_its_index_matches() {
    let mut design = testing::template();
    design.material = MaterialSelection::none();
    design.meta.refractive_index = 2.417;
    let scoring = resolve_scoring(&design, &Catalogue::default(), None).expect("resolves");
    let note = scoring.note.as_deref().expect("the guess is said aloud");
    assert!(note.contains("guessed from the refractive index"), "{note}");
    assert_eq!(scoring.label, "Diamond");
    assert_eq!(scoring.selection, MaterialSelection::none());
    assert!((scoring.n_d() - 2.417).abs() < 0.01, "{}", scoring.n_d());
}

/// A design with no material whose schedule index matches no listed material is refused with
/// the way out, not scored at an index nobody chose. A flat material is not scored in its place.
#[test]
fn a_design_with_no_material_and_no_matching_index_is_refused() {
    let mut design = testing::template();
    design.material = MaterialSelection::none();
    design.meta.refractive_index = 1.2;
    let error = resolve_scoring(&design, &Catalogue::default(), None).expect_err("refused");
    assert_eq!(error.code, crate::outcome::EXIT_DESIGN);
    assert!(
        error.message.contains("matches no listed material"),
        "{}",
        error.message
    );
    assert!(
        error.message.contains("--material NAME or --ri N"),
        "{}",
        error.message
    );
    // Naming a material answers it.
    let arg = MaterialArg::Named("Quartz".to_string());
    assert!(resolve_scoring(&design, &Catalogue::default(), Some(&arg)).is_ok());
}

#[test]
fn a_nonfinite_schedule_index_is_refused_with_scoring_advice() {
    let catalogue = Catalogue::default();
    let mut design = testing::template();
    design.material = MaterialSelection::none();
    for index in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
        design.meta.refractive_index = index;
        let error = resolve_scoring(&design, &catalogue, None).expect_err("refused");
        assert_eq!(error.code, crate::outcome::EXIT_DESIGN);
        assert!(
            error
                .message
                .contains("The refractive index cannot be traced"),
            "{}",
            error.message
        );
        assert!(
            error.message.contains("--material NAME or --ri N"),
            "{}",
            error.message
        );
        assert!(
            !error.message.contains(&index.to_string()),
            "{}",
            error.message
        );
    }

    design.meta.refractive_index = 2.417;
    let scoring = resolve_scoring(&design, &catalogue, None).expect("resolves");
    assert_eq!(scoring.label, "Diamond");
}

/// A typed index that cannot be traced is a usage error from `--ri`, not a flat material.
#[test]
fn an_untraceable_ri_argument_is_a_usage_error() {
    let design = testing::template();
    let error = resolve_scoring(&design, &Catalogue::default(), Some(&MaterialArg::Ri(0.5)))
        .expect_err("refused");
    assert_eq!(error.code, crate::outcome::EXIT_USAGE);
    assert!(error.message.contains("0.5"), "{}", error.message);
}

#[test]
fn a_design_naming_a_missing_custom_material_is_refused() {
    let mut design = testing::template();
    design.material = MaterialSelection {
        name: Some("Vanished Custom".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let error = resolve_scoring(&design, &Catalogue::default(), None).expect_err("refused");
    assert_eq!(error.code, crate::outcome::EXIT_DESIGN);
    assert!(
        error.message.contains("Vanished Custom"),
        "{}",
        error.message
    );
    // The library that has it resolves it.
    let found = resolve_scoring(&design, &catalogue_with("Vanished Custom"), None).expect("found");
    assert_eq!(found.label, "Vanished Custom");
}

/// A figure typed for one species does not follow the design into another (the editor's Retarget
/// drops it too). Fails while a sapphire keeps the specific gravity typed for the diamond.
#[test]
fn a_material_change_drops_the_specific_gravity_and_the_colour_of_the_old_one() {
    let base = MaterialSelection {
        name: Some("Diamond".to_string()),
        specific_gravity_override: Some(3.5),
        refractive_index_override: None,
        body_color_override: Some([0.1, 0.2, 0.3]),
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let same = named_selection(&base, "diamond");
    assert_eq!(same.body_color_override, Some([0.1, 0.2, 0.3]));
    assert_eq!(same.specific_gravity_override, Some(3.5));
    let other = named_selection(&base, "Sapphire");
    assert_eq!(other.specific_gravity_override, None);
    assert_eq!(other.body_color_override, None);
    let flat = ri_selection(&base, 1.7);
    assert_eq!(flat.specific_gravity_override, None);
    assert_eq!(flat.body_color_override, None);
    // A nameless stone stays nameless: both figures are still its own.
    let nameless = MaterialSelection { name: None, ..base };
    let flat = ri_selection(&nameless, 1.7);
    assert_eq!(flat.specific_gravity_override, Some(3.5));
    assert_eq!(flat.body_color_override, Some([0.1, 0.2, 0.3]));
}

#[test]
fn labels_read_naturally() {
    let mut selection = MaterialSelection::none();
    assert_eq!(label_of(&selection, 1.5), "none");
    selection.name = Some("Quartz".to_string());
    assert_eq!(label_of(&selection, 1.5442), "Quartz");
    selection.refractive_index_override = Some(1.7);
    assert_eq!(label_of(&selection, 1.7), "Quartz, refractive index 1.7000");
}

/// A design's own index override is scored on the species' curve moved to the typed index;
/// one the material cannot take is a design error that names it.
#[test]
fn a_design_index_override_is_scored_with_the_species_dispersion() {
    let catalogue = Catalogue::default();
    let mut design = testing::template();
    design.material = MaterialSelection {
        name: Some("Quartz".to_string()),
        refractive_index_override: Some(1.66),
        ..MaterialSelection::none()
    };
    let scoring = resolve_scoring(&design, &catalogue, None).expect("resolves");
    let curve = scoring.resolved.rendered(7.0).dispersion;
    let own = pleochroma::optics::materials::GemMaterial::by_name("Quartz")
        .expect("Quartz")
        .dispersion;
    let shift = 1.66 - f64::from(own.evaluate(589.3));
    for nm in [420.0_f32, 589.3, 620.0] {
        let error = f64::from(curve.evaluate(nm)) - (f64::from(own.evaluate(nm)) + shift);
        assert!(error.abs() < 2e-6, "{nm} nm: {error:e}");
    }

    design.material.name = Some("Tourmaline".to_string());
    design.material.refractive_index_override = Some(1.01);
    let error = resolve_scoring(&design, &catalogue, None).expect_err("refused");
    assert_eq!(error.code, crate::outcome::EXIT_DESIGN);
    assert!(error.message.contains("Tourmaline"), "{}", error.message);
    assert!(
        error.message.contains("--material NAME or --ri N"),
        "{}",
        error.message
    );
}

/// The current column exists for a resolvable material and is absent for one the catalogue
/// lacks or a nameless design whose index matches nothing.
#[test]
fn the_current_gem_exists_only_for_a_resolvable_material() {
    let catalogue = Catalogue::default();
    let mut design = testing::template();
    assert!(current_gem(&design, &catalogue).is_some());
    design.material = MaterialSelection::none();
    design.meta.refractive_index = 1.2;
    assert!(current_gem(&design, &catalogue).is_none());
    design.material.name = Some("Vanished Custom".to_string());
    assert!(current_gem(&design, &catalogue).is_none());
}
