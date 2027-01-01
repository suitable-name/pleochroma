//! Tests for the specific-gravity table, [`MaterialSelection`] resolution, and
//! [`MaterialCatalogue`].

use super::*;
use crate::optics_hints::critical_angle_deg;
use pleochroma::optics::materials::GemMaterial;

/// Every built-in material name, in the order of the SG table: the 14 earlier rows first.
const ALL_SG_NAMES: [&str; 40] = [
    "Diamond",
    "Sapphire",
    "Ruby",
    "Emerald",
    "Zircon",
    "Alexandrite",
    "Topaz",
    "Spinel",
    "Quartz",
    "Tourmaline",
    "Tanzanite",
    "Synthetic Moissanite",
    "Cubic Zirconia",
    "Rutile",
    "Chrysoberyl (Yellow)",
    "Amethyst",
    "Citrine",
    "Ametrine",
    "Andradite Garnet (Demantoid)",
    "YAG",
    "GGG",
    "Benitoite",
    "Andalusite",
    "Titanite (Sphene)",
    "Opal",
    "Precious Opal (White)",
    "Precious Opal (Black)",
    "Labradorite",
    "Glass (N-BK7)",
    "Glass (F2)",
    "Moonstone",
    "Pyrope Garnet",
    "Almandine Garnet",
    "Spessartine Garnet",
    "Grossular Garnet (Tsavorite)",
    "Aquamarine",
    "Morganite",
    "Peridot",
    "Color-Change Garnet (Pyrope-Spessartine)",
    "Nanosital",
];

#[test]
fn known_preset_names_resolve() {
    for name in ALL_SG_NAMES {
        let sg = built_in_specific_gravity(name)
            .unwrap_or_else(|| panic!("{name} must have a built-in SG"));
        assert!(sg.representative > 0.0, "{name}: {sg:?}");
        assert!(
            sg.range.0 <= sg.representative && sg.representative <= sg.range.1,
            "{name}: representative {} not inside its own range {:?}",
            sg.representative,
            sg.range
        );
    }
}

/// Every name the table covers is a real optical preset, and every optical preset has a
/// row; the table itself is checked (a private const), so an extra or duplicate row fails.
#[test]
fn sg_table_covers_exactly_the_built_in_materials() {
    use super::specific_gravity::SG_TABLE;
    let optical: Vec<String> = GemMaterial::all_materials()
        .into_iter()
        .map(|m| m.name)
        .collect();
    // The table itself, not the hand-kept list: one row per material, none twice.
    assert_eq!(SG_TABLE.len(), optical.len());
    for (index, (name, ..)) in SG_TABLE.iter().enumerate() {
        assert!(
            optical.iter().any(|n| n.as_str() == *name),
            "{name}: a table row with no optical entry"
        );
        assert!(
            SG_TABLE[index + 1..]
                .iter()
                .all(|(other, ..)| !other.eq_ignore_ascii_case(name)),
            "{name}: twice in the table"
        );
    }
    for name in ALL_SG_NAMES {
        assert!(
            optical.iter().any(|n| n == name),
            "{name} has an SG row but no optical entry"
        );
    }
    for name in &optical {
        assert!(
            ALL_SG_NAMES.contains(&name.as_str()),
            "{name} has an optical entry but no SG row"
        );
    }
}

/// The 14 rows that predate the full table keep their exact figures.
#[test]
fn the_fourteen_earlier_sg_rows_keep_their_values() {
    let expected: [(&str, f64, (f64, f64)); 14] = [
        ("Diamond", 3.52, (3.50, 3.53)),
        ("Sapphire", 4.00, (3.99, 4.10)),
        ("Ruby", 4.00, (3.99, 4.10)),
        ("Emerald", 2.76, (2.67, 2.78)),
        ("Zircon", 4.65, (3.90, 4.73)),
        ("Alexandrite", 3.73, (3.68, 3.78)),
        ("Topaz", 3.53, (3.49, 3.57)),
        ("Spinel", 3.60, (3.58, 3.61)),
        ("Quartz", 2.65, (2.65, 2.66)),
        ("Tourmaline", 3.06, (2.82, 3.32)),
        ("Tanzanite", 3.35, (3.15, 3.36)),
        ("Synthetic Moissanite", 3.22, (3.21, 3.22)),
        ("Cubic Zirconia", 5.80, (5.60, 6.00)),
        ("Rutile", 4.25, (4.25, 4.25)),
    ];
    for (name, representative, range) in expected {
        let sg = built_in_specific_gravity(name).expect(name);
        assert_eq!(sg.representative, representative, "{name}");
        assert_eq!(sg.range, range, "{name}");
    }
}

/// The garnet rows hold gem values, not the pure end-members: almandine is
/// 4.19, and the end-member density 4.318 lies above its range.
#[test]
fn garnet_rows_hold_gem_values() {
    let pyrope = built_in_specific_gravity("Pyrope Garnet").expect("Pyrope Garnet");
    assert_eq!(pyrope.representative, 3.74);
    assert_eq!(pyrope.range, (3.65, 3.87));
    let almandine = built_in_specific_gravity("Almandine Garnet").expect("Almandine Garnet");
    assert_eq!(almandine.representative, 4.19);
    assert_eq!(almandine.range, (3.95, 4.31));
    assert!(
        almandine.range.1 < 4.318,
        "the end-member density is not a gem value"
    );
}

/// The garnet ranges are the union of the two cited gem ranges, and the
/// end-member densities lie outside them.
#[test]
fn the_pyrope_and_almandine_ranges_are_the_union_of_their_two_cited_gem_ranges() {
    fn union(a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
        (a.0.min(b.0), a.1.max(b.1))
    }
    // Webmineral almandine "4.09 - 4.31"; IGS almandine page 3.95-4.30; Handbook of Mineralogy
    // end-member 4.318.
    let almandine_union = union((4.09, 4.31), (3.95, 4.30));
    // Webmineral pyrope 3.65-3.84; IGS pyrope page 3.65-3.87; Handbook of Mineralogy end-member
    // 3.582.
    let pyrope_union = union((3.65, 3.84), (3.65, 3.87));

    let almandine = built_in_specific_gravity("Almandine Garnet").expect("Almandine Garnet");
    let pyrope = built_in_specific_gravity("Pyrope Garnet").expect("Pyrope Garnet");
    assert_eq!(almandine.range, almandine_union);
    assert_eq!(pyrope.range, pyrope_union);
    assert!(
        almandine.range.1 < 4.318,
        "the end-member lies above the range"
    );
    assert!(
        almandine.range.0 <= almandine.representative
            && almandine.representative <= almandine.range.1
    );
    assert!(
        3.582 < pyrope.range.0,
        "the end-member lies below the range"
    );

    let source = include_str!("specific_gravity.rs");
    let start = source
        .find("// Gem value, as the Pyrope row")
        .expect("the almandine row comment");
    let end = source
        .find("(\"Almandine Garnet\"")
        .expect("the almandine row");
    let comment = source[start..end].replace("//", " ");
    let flat = comment.split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(flat.contains("union"), "{flat}");
}

/// Peridot has a single cited value, stored as both ends of its range.
#[test]
fn peridot_stores_its_single_value_as_both_range_ends() {
    let peridot = built_in_specific_gravity("Peridot").expect("Peridot");
    assert_eq!(peridot.representative, 3.34);
    assert_eq!(peridot.range, (3.34, 3.34));
}

/// Only Morganite, the Color-Change Garnet and Nanosital are derived, and they carry their
/// basis note; every other row is cited.
#[test]
fn only_morganite_color_change_garnet_and_nanosital_are_derived() {
    use super::specific_gravity::SgBasis;
    for name in ALL_SG_NAMES {
        let sg = built_in_specific_gravity(name).expect(name);
        match (name, sg.basis) {
            ("Morganite", SgBasis::Derived(note)) => {
                assert_eq!(note, "Derived: midpoint of the cited range 2.80-2.91.");
            }
            ("Color-Change Garnet (Pyrope-Spessartine)", SgBasis::Derived(note)) => {
                assert!(note.starts_with("Derived: range merged from two Gems & Gemology studies"));
            }
            ("Nanosital", SgBasis::Derived(note)) => {
                assert!(note.starts_with("Derived: mean of the three faceted glass-ceramics"));
            }
            (
                "Morganite" | "Color-Change Garnet (Pyrope-Spessartine)" | "Nanosital",
                SgBasis::Cited,
            ) => {
                panic!("{name} must be derived");
            }
            (_, SgBasis::Cited) => {}
            (_, SgBasis::Derived(_)) => panic!("{name} must be cited"),
        }
    }
}

/// Each representative is within 0.05 of the density the app already holds for the
/// material's physics-color host, unless the difference is listed here with its reason.
#[test]
fn sg_rows_agree_with_the_physics_host_density_or_are_explained() {
    use pleochroma::optics::chromophore::ChromophoreCatalogue;
    // Materials whose host is shared with a material of a different density.
    const EXPLAINED: [(&str, &str); 8] = [
        ("Glass (F2)", "shared glass host"),
        ("Moonstone", "shared Feldspar host with Labradorite"),
        ("Emerald", "shared beryl host with Aquamarine"),
        ("Morganite", "shared beryl host with Aquamarine"),
        ("Pyrope Garnet", "shared pyralspite host"),
        ("Almandine Garnet", "shared pyralspite host"),
        ("Spessartine Garnet", "shared pyralspite host"),
        (
            "Color-Change Garnet (Pyrope-Spessartine)",
            "shared pyralspite host",
        ),
    ];
    let catalogue = ChromophoreCatalogue::global();
    for name in ALL_SG_NAMES {
        let sg = built_in_specific_gravity(name).expect(name);
        let Some(host) = catalogue.host_for_material(name) else {
            continue;
        };
        let difference = (sg.representative - host.density_g_cm3).abs();
        if difference > 0.05 {
            assert!(
                EXPLAINED.iter().any(|(explained, _)| *explained == name),
                "{name}: SG {} differs from host density {} by {difference:.3} and is not explained",
                sg.representative,
                host.density_g_cm3
            );
        }
    }
}

/// Names with no built-in preset, such as "Garnet", resolve to none.
#[test]
fn unknown_names_including_garnet_resolve_to_none() {
    assert_eq!(built_in_specific_gravity("Garnet"), None);
    assert_eq!(built_in_specific_gravity("Not A Real Material"), None);
    assert_eq!(built_in_specific_gravity(""), None);
}

#[test]
fn none_selection_has_no_effective_sg() {
    assert_eq!(MaterialSelection::none().effective_specific_gravity(), None);
    assert_eq!(MaterialSelection::default(), MaterialSelection::none());
}

#[test]
fn preset_alone_uses_its_representative_figure() {
    let m = MaterialSelection {
        name: Some("Diamond".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(m.effective_specific_gravity(), Some(3.52));
}

/// An override wins even when the preset name is also known -- the user's own
/// number is always authoritative over the table.
#[test]
fn override_wins_over_a_known_preset() {
    let m = MaterialSelection {
        name: Some("Diamond".to_string()),
        specific_gravity_override: Some(3.515),
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(m.effective_specific_gravity(), Some(3.515));
}

/// An override is exactly what makes a species with no preset (garnet) usable.
#[test]
fn override_alone_works_for_a_species_with_no_preset() {
    let m = MaterialSelection {
        name: Some("Garnet".to_string()),
        specific_gravity_override: Some(3.90),
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(m.effective_specific_gravity(), Some(3.90));
}

// --- MaterialSelection::with_specific_gravity_override ---

/// The one field named in the call must change; `name` and
/// `refractive_index_override` must carry through untouched -- the exact
/// property that makes this safe for a caller (the Yield form parser) that
/// owns only the SG field to use without reconstructing the whole struct.
#[test]
fn with_specific_gravity_override_replaces_only_that_field() {
    let original = MaterialSelection {
        name: Some("Diamond".to_string()),
        specific_gravity_override: Some(3.50),
        refractive_index_override: Some(2.42),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let updated = original.with_specific_gravity_override(Some(3.55));
    assert_eq!(updated.specific_gravity_override, Some(3.55));
    assert_eq!(updated.name, original.name);
    assert_eq!(
        updated.refractive_index_override,
        original.refractive_index_override
    );
}

/// Passing `None` clears the override (back to "use the preset's own figure")
/// while still leaving `name`/`refractive_index_override` alone.
#[test]
fn with_specific_gravity_override_can_clear_the_override() {
    let original = MaterialSelection {
        name: Some("Quartz".to_string()),
        specific_gravity_override: Some(2.70),
        refractive_index_override: Some(1.55),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let updated = original.with_specific_gravity_override(None);
    assert_eq!(updated.specific_gravity_override, None);
    assert_eq!(updated.name, Some("Quartz".to_string()));
    assert_eq!(updated.refractive_index_override, Some(1.55));
}

// --- MaterialSelection::resolve / built_in_refractive_index ---

#[test]
fn resolve_a_known_preset_returns_that_material_and_its_own_n_d() {
    let m = MaterialSelection {
        name: Some("Quartz".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let resolved = m.resolve(&BuiltinMaterials);
    assert_eq!(
        resolved.gem.name,
        GemMaterial::by_name("Quartz").unwrap().name
    );
    let expected_n_d = f64::from(
        GemMaterial::by_name("Quartz")
            .unwrap()
            .dispersion
            .evaluate(589.3),
    );
    assert!((resolved.n_d - expected_n_d).abs() < 1e-9);
    assert!((resolved.critical_angle_deg - critical_angle_deg(expected_n_d)).abs() < 1e-9);
}

/// No selection at all (a brand-new design) resolves to diamond.
#[test]
fn resolve_with_no_name_falls_back_to_diamond() {
    let resolved = MaterialSelection::none().resolve(&BuiltinMaterials);
    assert_eq!(resolved.gem.name, GemMaterial::diamond().name);
}

/// A name `BuiltinMaterials` does not recognize falls back to diamond too,
/// rather than panicking or silently doing nothing.
#[test]
fn resolve_with_an_unrecognized_name_falls_back_to_diamond() {
    let m = MaterialSelection {
        name: Some("Garnet".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let resolved = m.resolve(&BuiltinMaterials);
    assert_eq!(resolved.gem.name, GemMaterial::diamond().name);
}

/// `refractive_index_override` must win over the resolved material's own `n_D`.
#[test]
fn resolve_refractive_index_override_wins_over_the_resolved_material() {
    let m = MaterialSelection {
        name: Some("Diamond".to_string()),
        specific_gravity_override: None,
        refractive_index_override: Some(1.70),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let resolved = m.resolve(&BuiltinMaterials);
    assert!((resolved.n_d - 1.70).abs() < 1e-12);
    assert!((resolved.critical_angle_deg - critical_angle_deg(1.70)).abs() < 1e-9);
}

#[test]
fn built_in_refractive_index_matches_the_material_own_dispersion_curve() {
    let expected = f64::from(GemMaterial::diamond().dispersion.evaluate(589.3));
    assert!((built_in_refractive_index("Diamond").unwrap() - expected).abs() < 1e-9);
    assert_eq!(built_in_refractive_index("Garnet"), None);
    assert_eq!(built_in_refractive_index("Not A Real Material"), None);
}

// --- MaterialLookup::specific_gravity / effective_specific_gravity_with ---

/// [`BuiltinMaterials::specific_gravity`] must agree with
/// [`built_in_specific_gravity`] for every known preset (all of them, not Diamond only).
#[test]
fn builtin_materials_specific_gravity_matches_the_table() {
    for name in ALL_SG_NAMES {
        assert_eq!(
            BuiltinMaterials.specific_gravity(name),
            built_in_specific_gravity(name).map(|sg| sg.representative),
            "{name}"
        );
    }
    assert_eq!(BuiltinMaterials.specific_gravity("Diamond"), Some(3.52));
    assert_eq!(BuiltinMaterials.specific_gravity("Garnet"), None);
}

/// A [`MaterialLookup`] that never overrides [`MaterialLookup::specific_gravity`]
/// keeps compiling and simply reports `None` -- the default-method contract
/// [`MaterialLookup::specific_gravity`]'s own doc comment promises.
#[test]
fn a_lookup_with_no_sg_override_reports_none() {
    struct LookupWithNoSg;
    impl MaterialLookup for LookupWithNoSg {
        fn lookup(&self, name: &str) -> Option<GemMaterial> {
            GemMaterial::by_name(name)
        }
    }
    assert_eq!(LookupWithNoSg.specific_gravity("Diamond"), None);
}

/// [`MaterialSelection::effective_specific_gravity_with`] must match the
/// built-ins-only [`MaterialSelection::effective_specific_gravity`] when the
/// catalogue is [`BuiltinMaterials`].
#[test]
fn effective_specific_gravity_with_matches_built_ins_only_path() {
    let m = MaterialSelection {
        name: Some("Quartz".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(
        m.effective_specific_gravity_with(&BuiltinMaterials),
        m.effective_specific_gravity()
    );
}

/// The per-design override still wins over whatever the catalogue reports.
#[test]
fn effective_specific_gravity_with_override_wins_over_the_catalogue() {
    let m = MaterialSelection {
        name: Some("Diamond".to_string()),
        specific_gravity_override: Some(3.515),
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(
        m.effective_specific_gravity_with(&BuiltinMaterials),
        Some(3.515)
    );
}

/// A catalogue that DOES know a custom material's SG (unlike the built-ins-only
/// path, which has no such entry) must have it reach the effective figure.
#[test]
fn effective_specific_gravity_with_resolves_a_custom_material_the_built_in_table_cannot() {
    struct CustomOnlyLookup;
    impl MaterialLookup for CustomOnlyLookup {
        fn lookup(&self, name: &str) -> Option<GemMaterial> {
            GemMaterial::by_name(name)
        }
        fn specific_gravity(&self, name: &str) -> Option<f64> {
            (name == "My Garnet").then_some(3.90)
        }
    }
    let m = MaterialSelection {
        name: Some("My Garnet".to_string()),
        specific_gravity_override: None,
        refractive_index_override: None,
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(m.effective_specific_gravity(), None);
    assert_eq!(
        m.effective_specific_gravity_with(&CustomOnlyLookup),
        Some(3.90)
    );
}

// --- MaterialCatalogue ---

/// Every one of `GemMaterial::all_materials()`'s built-ins must appear, in that
/// function's own order -- the whole point of this type: a species available on
/// the render side cannot be missing from a picker built off this
/// catalogue.
#[test]
fn catalogue_lists_every_builtin_in_all_materials_order() {
    let catalogue = MaterialCatalogue::build(&[]);
    let expected: Vec<String> = GemMaterial::all_materials()
        .into_iter()
        .map(|m| m.name)
        .collect();
    assert_eq!(catalogue.names(), expected);
    assert!(
        catalogue
            .entries()
            .iter()
            .all(|e| e.kind == MaterialKind::BuiltIn)
    );
}

/// Customs are appended after every built-in, sorted by name case-insensitively
/// -- not in `custom`'s own (arbitrary, load-order) sequence.
#[test]
fn catalogue_appends_customs_sorted_by_name_after_every_builtin() {
    let mut a = GemMaterial::diamond();
    a.name = "Zircon-ish Garnet".to_string();
    let mut b = GemMaterial::diamond();
    b.name = "amber quartz".to_string();
    let catalogue = MaterialCatalogue::build(&[a, b]);
    let names = catalogue.names();
    let builtin_count = GemMaterial::all_materials().len();
    assert_eq!(names.len(), builtin_count + 2);
    // Case-insensitive sort: "amber quartz" sorts before "Zircon-ish Garnet"
    // despite its lowercase leading letter.
    assert_eq!(names[builtin_count], "amber quartz");
    assert_eq!(names[builtin_count + 1], "Zircon-ish Garnet");
    assert_eq!(
        catalogue.entries()[builtin_count].kind,
        MaterialKind::Custom
    );
}

#[test]
fn catalogue_find_is_case_insensitive() {
    let catalogue = MaterialCatalogue::build(&[]);
    let found = catalogue.find("diamond").expect("Diamond must resolve");
    assert_eq!(found.name, "Diamond");
    assert!(catalogue.find("Not A Real Material").is_none());
}

/// Every built-in entry's `ri_d`/`birefringent` must agree with the resolved
/// `GemMaterial` itself -- the catalogue must describe the real material, not an
/// approximation of it (every built-in entry is checked, not two against literals).
#[test]
fn catalogue_entries_carry_the_real_material_ri_and_birefringence() {
    let catalogue = MaterialCatalogue::build(&[]);
    // Every built-in entry, against the material it describes.
    for gem in GemMaterial::all_materials() {
        let entry = catalogue.find(&gem.name).expect(&gem.name);
        assert!(
            (entry.ri_d - f64::from(gem.dispersion.evaluate(589.3))).abs() < 1e-9,
            "{}",
            gem.name
        );
        assert_eq!(
            entry.birefringent,
            gem.optical_character != pleochroma::optics::materials::OpticalCharacter::Isotropic,
            "{}",
            gem.name
        );
        let absorbs = |bands: &[pleochroma::optics::absorption::AbsorptionBand]| {
            bands.iter().any(|band| band.peak > 0.0)
        };
        assert_eq!(
            entry.has_absorption,
            absorbs(&gem.absorption.o_ray)
                || absorbs(&gem.absorption.e_ray)
                || gem.absorption.beta_ray.as_deref().is_some_and(absorbs),
            "{}",
            gem.name
        );
    }
    let diamond = catalogue.find("Diamond").unwrap();
    assert!((diamond.ri_d - 2.417).abs() < 0.01);
    assert!(!diamond.birefringent, "Diamond is isotropic");
    assert!(!diamond.has_absorption, "Diamond has no absorption bands");

    let sapphire = catalogue.find("Sapphire").unwrap();
    assert!(sapphire.birefringent, "Sapphire is uniaxial");
    assert!(
        sapphire.has_absorption,
        "Sapphire carries real absorption bands"
    );
}

/// A built-in the SG table covers reports it; a custom material with no SG side
/// channel reports `None` rather than a fabricated figure.
#[test]
fn catalogue_sg_is_populated_for_known_builtins_and_none_for_an_unrecorded_custom() {
    let mut custom = GemMaterial::diamond();
    custom.name = "My Garnet".to_string();
    let catalogue = MaterialCatalogue::build(&[custom]);
    assert_eq!(catalogue.find("Diamond").unwrap().sg, Some(3.52));
    assert_eq!(catalogue.find("My Garnet").unwrap().sg, None);
}

/// [`MaterialCatalogue::build_with_sg`] resolves a custom entry's SG from the
/// caller-supplied side channel, case-insensitively.
#[test]
fn catalogue_build_with_sg_resolves_a_custom_materials_specific_gravity() {
    let mut custom = GemMaterial::diamond();
    custom.name = "My Garnet".to_string();
    let sg_entries = [("my garnet".to_string(), 3.90)];
    let catalogue = MaterialCatalogue::build_with_sg(&[custom], &sg_entries);
    assert_eq!(catalogue.find("My Garnet").unwrap().sg, Some(3.90));
}

/// The hand-written `Debug` prints exactly the pre-color field list when no color
/// is set (the desktop's identity pins hash these dumps), and names the color when
/// one is.
#[test]
fn debug_omits_an_unset_body_color_and_prints_a_set_one() {
    let plain = MaterialSelection {
        name: Some("Quartz".to_string()),
        specific_gravity_override: None,
        refractive_index_override: Some(1.55),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    assert_eq!(
        format!("{plain:?}"),
        "MaterialSelection { name: Some(\"Quartz\"), specific_gravity_override: None, \
         refractive_index_override: Some(1.55) }"
    );
    let colored = plain.with_body_color(Some([0.2, 0.4, 2.8]));
    assert!(format!("{colored:?}").contains("body_color_override: [0.2, 0.4, 2.8]"));
}

mod overrides;
