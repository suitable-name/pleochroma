//! Preset lists, the design and render material combos, custom-name rules and the RI source
//! text of [`crate::material`].

use super::super::*;

#[test]
fn material_index_and_name_round_trip_for_every_preset() {
    let names = builtin_preset_names();
    for (index, name) in names.iter().enumerate() {
        let index = i32::try_from(index).expect("a test index fits i32");
        let expected_name = (name != "(none)").then(|| name.clone());
        assert_eq!(material_name_from_index(index), expected_name);
        assert_eq!(material_index_from_name(expected_name.as_deref()), index);
    }
}

/// `builtin_preset_names` must list EVERY built-in
/// `GemMaterial::all_materials()` preset, not a hardcoded subset. This ensures the
/// CAD part supports all materials from the renderer.
#[test]
fn builtin_preset_names_covers_every_renderer_built_in() {
    let names = builtin_preset_names();
    let mut all_material_names: Vec<String> =
        pleochroma::optics::materials::GemMaterial::all_materials()
            .into_iter()
            .map(|m| m.name)
            .collect();
    // The list is alphabetical, not in the renderer table's order (see
    // `built_in_preset_names_are_alphabetical`); it must hold the same set.
    sort_material_names(&mut all_material_names);
    assert_eq!(names[0], "(none)");
    assert_eq!(&names[1..], all_material_names.as_slice());
    for expected in [
        "Aquamarine",
        "Morganite",
        "Chrysoberyl (Yellow)",
        "Amethyst",
        "Citrine",
        "Pyrope Garnet",
        "Almandine Garnet",
        "Spessartine Garnet",
        "Color-Change Garnet (Pyrope-Spessartine)",
        "Grossular Garnet (Tsavorite)",
        "Andradite Garnet (Demantoid)",
        "Peridot",
        "YAG",
        "GGG",
        "Benitoite",
        "Andalusite",
        "Opal",
        "Glass (N-BK7)",
        "Glass (F2)",
        "Rutile",
    ] {
        assert!(
            names.iter().any(|n| n == expected),
            "{expected} must be offered by the material presets"
        );
    }
}

#[test]
fn material_index_from_name_falls_back_to_zero_for_an_unknown_name() {
    assert_eq!(material_index_from_name(Some("Garnet")), 0);
    assert_eq!(material_index_from_name(None), 0);
}

// --- design_material_options / design_material_name_from_index (custom materials are
// listed under their own names; reserved names never collide with a built-in) ---

/// A vault with no custom materials must still yield
/// the built-in list on the FIRST call -- an empty incoming name list must
/// not be mistaken for "cache already built", which would hand back an
/// empty combo model.
#[test]
fn material_combo_options_with_no_custom_materials_lists_the_builtins_on_first_call() {
    let mut cache = MaterialComboCache::default();
    let options = cache.options(&[]);
    assert_eq!(options, design_material_options(&[]));
    assert_eq!(options.first().map(String::as_str), Some("(none)"));
    assert!(
        options.iter().any(|o| o == "Diamond"),
        "options was: {options:?}"
    );
    // Second call with the same (empty) custom list is served from the cache.
    assert_eq!(cache.options(&[]), options);
}

#[test]
fn design_material_options_lists_a_non_colliding_custom_material_plainly() {
    let mut custom = GemMaterial::diamond();
    custom.name = "My Garnet".to_string();
    let options = design_material_options(std::slice::from_ref(&custom));
    assert!(options.iter().any(|o| o == "My Garnet"));
    assert!(!options.iter().any(|o| o.contains("(custom)")));
}

#[test]
fn design_material_options_lists_none_then_one_alphabetical_list_then_the_custom_ri_sentinel() {
    let custom = [{
        let mut m = GemMaterial::diamond();
        m.name = "MyGarnet".to_string();
        m
    }];
    let options = design_material_options(&custom);
    assert_eq!(options[0], "(none)");
    assert_eq!(options[options.len() - 1], "Custom RI...");
    // The custom material sits among the built-ins by its name, not at the end.
    let position = |name: &str| options.iter().position(|o| o == name).expect(name);
    assert!(position("Diamond") < position("MyGarnet"));
    assert!(position("MyGarnet") < position("Peridot"));
    assert_ne!(position("MyGarnet"), options.len() - 2);
}

/// The material lists the user reads are alphabetical (case-insensitive, by the displayed
/// name), apart from the deliberate leading "(none)" and trailing "Custom RI..." entries.
fn assert_alphabetical(names: &[String], what: &str) {
    for pair in names.windows(2) {
        assert!(
            compare_material_names(&pair[0], &pair[1]) != std::cmp::Ordering::Greater,
            "{what}: {:?} is listed before {:?}",
            pair[0],
            pair[1]
        );
    }
}

#[test]
fn built_in_preset_names_are_alphabetical() {
    let names = builtin_preset_names();
    assert_eq!(names[0], "(none)");
    assert_alphabetical(&names[1..], "builtin_preset_names");
}

#[test]
fn design_material_options_are_alphabetical_with_and_without_custom_materials() {
    let named = |name: &str| {
        let mut m = GemMaterial::diamond();
        m.name = name.to_string();
        m
    };
    // Lower-case, upper-case, a name that repeats a built-in (skipped), and one that sorts first.
    let custom = [
        named("zz lower"),
        named("Aardvark Glass"),
        named("diamond"),
        named("MIDDLE"),
    ];
    let empty: [GemMaterial; 0] = [];
    for custom in [&custom[..], &empty[..]] {
        let options = design_material_options(custom);
        assert_eq!(options.first().map(String::as_str), Some("(none)"));
        assert_eq!(
            options.last().map(String::as_str),
            Some("Custom RI...")
        );
        assert_alphabetical(&options[1..options.len() - 1], "design_material_options");
    }
    let options = design_material_options(&custom);
    assert_eq!(options[1], "Aardvark Glass");
    // A custom name that repeats a built-in is skipped: the built-in row is the only one.
    let plain = options.iter().position(|o| o == "Diamond").expect("plain");
    assert_eq!(
        options
            .iter()
            .filter(|o| o.eq_ignore_ascii_case("Diamond"))
            .count(),
        1
    );
    assert_eq!(
        design_material_index_from_name(Some("Diamond"), &options),
        i32::try_from(plain).expect("small")
    );
}

#[test]
fn render_material_options_are_one_alphabetical_list() {
    let named = |name: &str| {
        let mut m = GemMaterial::diamond();
        m.name = name.to_string();
        m
    };
    let custom = [named("Zz custom"), named("amber glass"), named("Quartz")];
    let options = render_material_options(&custom);
    assert_alphabetical(&options, "render_material_options");
    // A custom name equal to a built-in's is not offered twice.
    assert_eq!(
        options
            .iter()
            .filter(|o| o.eq_ignore_ascii_case("Quartz"))
            .count(),
        1
    );
    assert!(options.iter().any(|o| o == "amber glass"));
    assert_eq!(
        render_material_options(&[]).len(),
        GemMaterial::all_materials().len()
    );
    assert_alphabetical(
        &render_material_options(&[]),
        "render_material_options, no custom",
    );
}

#[test]
fn material_names_compare_case_insensitively_by_the_displayed_text() {
    use std::cmp::Ordering::{Equal, Greater, Less};
    assert_eq!(compare_material_names("apple", "Banana"), Less);
    assert_eq!(compare_material_names("Banana", "apple"), Greater);
    assert_eq!(compare_material_names("Quartz", "Quartz"), Equal);
    // Same letters, different case: a deterministic tie-break, never "equal".
    assert_ne!(compare_material_names("quartz", "Quartz"), Equal);
    let mut names = vec![
        "Zircon".to_string(),
        "amethyst".to_string(),
        "Beryl".to_string(),
    ];
    sort_material_names(&mut names);
    assert_eq!(names, ["amethyst", "Beryl", "Zircon"]);
}

/// Custom names are reserved, so a stored library has no built-in collision; a caller that
/// passes one anyway gets the built-in row once and no suffixed duplicate.
#[test]
fn design_material_options_does_not_duplicate_a_custom_material_sharing_a_built_in_name() {
    let custom = [{
        let mut m = GemMaterial::diamond();
        m.name = "Diamond".to_string();
        m
    }];
    let options = design_material_options(&custom);
    assert_eq!(options.iter().filter(|&n| n == "Diamond").count(), 1);
    assert!(
        !options.iter().any(|o| o.contains("(custom)")),
        "options was: {options:?}"
    );
    // A custom entry carrying a sentinel label repeats that sentinel row: it is skipped too.
    let reserved = [{
        let mut m = GemMaterial::diamond();
        m.name = "(none)".to_string();
        m
    }];
    let options = design_material_options(&reserved);
    assert_eq!(options.iter().filter(|&n| n == "(none)").count(), 1);
}

#[test]
fn design_material_index_and_name_round_trip_for_a_built_in_and_a_custom() {
    let custom = [{
        let mut m = GemMaterial::diamond();
        m.name = "MyGarnet".to_string();
        m
    }];
    let options = design_material_options(&custom);
    let diamond_index = design_material_index_from_name(Some("Diamond"), &options);
    assert_eq!(
        design_material_name_from_index(diamond_index, &options).as_deref(),
        Some("Diamond")
    );
    let custom_index = design_material_index_from_name(Some("MyGarnet"), &options);
    assert_eq!(
        design_material_name_from_index(custom_index, &options).as_deref(),
        Some("MyGarnet")
    );
}

#[test]
fn design_material_name_from_index_is_none_for_none_and_the_custom_ri_sentinel() {
    let options = design_material_options(&[]);
    assert_eq!(design_material_name_from_index(0, &options), None);
    let last = i32::try_from(options.len() - 1).expect("a test option count fits i32");
    assert_eq!(design_material_name_from_index(last, &options), None);
}

#[test]
fn an_index_without_a_name_has_its_own_row_and_title() {
    let options = design_material_options(&[]);
    let sapphire = design_material_index_from_name(Some("Sapphire"), &options);
    let last = i32::try_from(options.len() - 1).expect("a test option count fits i32");
    for (name, index, row, title) in [
        (Some("Sapphire"), None, sapphire, "Sapphire"),
        (Some("Sapphire"), Some(1.9), sapphire, "Sapphire"),
        (None, Some(1.66), last, "Custom RI"),
        (None, None, 0, ""),
        (Some("My Stone"), None, 0, "My Stone"),
    ] {
        let selection = MaterialSelection {
            name: name.map(str::to_owned),
            refractive_index_override: index,
            ..MaterialSelection::none()
        };
        assert_eq!(design_material_index(&selection, &options), row, "{name:?} {index:?}");
        assert_eq!(material_title(&selection), title, "{name:?} {index:?}");
        assert_eq!(design_material_index(&selection, &[]), 0, "{name:?} {index:?}");
    }
}

#[test]
fn design_material_index_from_name_falls_back_to_zero_when_absent() {
    let options = design_material_options(&[]);
    assert_eq!(
        design_material_index_from_name(Some("Not A Material"), &options),
        0
    );
    assert_eq!(design_material_index_from_name(None, &options), 0);
}

// --- custom material name reservation ---

/// Built-in names and the two combo sentinel labels are reserved for a custom material.
#[test]
fn reserved_names_are_refused_for_a_custom_material() {
    for refused in ["quartz", "(none)", "Custom RI\u{2026}", "  "] {
        assert!(
            custom_material_name_problem(refused).is_some(),
            "{refused:?} must be refused"
        );
    }
    assert_eq!(custom_material_name_problem("My Quartz"), None);
    assert_eq!(
        custom_material_name_problem("  ").as_deref(),
        Some("A material name is required.")
    );
    assert_eq!(
        custom_material_name_problem("quartz").as_deref(),
        Some("'quartz' is a built-in material name. Pick another name.")
    );
    assert_eq!(
        custom_material_name_problem("(none)").as_deref(),
        Some("'(none)' is a reserved name. Pick another name.")
    );
}

/// A stored name that collides gets the first free number after the names already taken.
#[test]
fn a_colliding_name_gets_the_first_free_number() {
    let taken = ["Quartz 2".to_string()];
    assert_eq!(free_custom_material_name("Quartz", &taken), "Quartz 3");
    assert_eq!(free_custom_material_name("Quartz", &[]), "Quartz 2");
    let case_taken = ["quartz 2".to_string(), "Quartz 3".to_string()];
    assert_eq!(free_custom_material_name("Quartz", &case_taken), "Quartz 4");
}

/// A stored custom name that is a built-in's or a sentinel is renamed once to a free numbered
/// name, and the sentence for the cutter names both materials and how to keep the custom one.
#[test]
fn a_stored_collision_is_renamed_and_said() {
    let stored: Vec<String> = ["Quartz", "Quartz 2", "My Glass"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let renames = reserved_name_renames(&stored);
    assert_eq!(
        renames,
        [MaterialRename {
            old: "Quartz".to_string(),
            new: "Quartz 3".to_string(),
        }]
    );
    assert_eq!(
        renamed_materials_sentence(&renames).as_deref(),
        Some(
            "Your custom material Quartz is now called Quartz 3, because Quartz is a built-in \
             material. Designs that use Quartz now show the built-in Quartz; pick Quartz 3 in \
             the Stone tab to keep yours."
        )
    );
    let sentinel = reserved_name_renames(&["(none)".to_string()]);
    assert_eq!(
        sentinel,
        [MaterialRename {
            old: "(none)".to_string(),
            new: "(none) 2".to_string(),
        }]
    );
    assert_eq!(
        renamed_materials_sentence(&sentinel).as_deref(),
        Some(
            "Your custom material (none) is now called (none) 2, because (none) is a reserved \
             name."
        )
    );
    // An empty name and a free name are left alone; nothing to say gives no sentence.
    let untouched = [String::new(), "  ".to_string(), "My Glass".to_string()];
    assert!(
        reserved_name_renames(&untouched).is_empty(),
        "empty, blank and free names are left alone"
    );
    assert_eq!(renamed_materials_sentence(&[]), None);
}

/// The design material combo lists a custom material under its own name and finds it again;
/// a built-in's name resolves to the built-in's own row.
#[test]
fn the_combo_round_trips_every_custom_name() {
    let custom = [{
        let mut m = GemMaterial::diamond();
        m.name = "My Glass".to_string();
        m
    }];
    let options = design_material_options(&custom);
    let glass = design_material_index_from_name(Some("My Glass"), &options);
    assert!(glass > 0, "options was: {options:?}");
    assert_eq!(
        design_material_name_from_index(glass, &options).as_deref(),
        Some("My Glass")
    );
    let quartz = design_material_index_from_name(Some("Quartz"), &options);
    assert_eq!(
        design_material_name_from_index(quartz, &options).as_deref(),
        Some("Quartz")
    );
    assert_eq!(
        options
            .iter()
            .filter(|o| o.eq_ignore_ascii_case("Quartz"))
            .count(),
        1
    );
}

// --- ri_source_text ---

#[test]
fn ri_source_text_reports_a_typed_override_first_regardless_of_material() {
    let material = MaterialSelection {
        name: Some("Quartz".to_string()),
        refractive_index_override: Some(1.62),
        ..MaterialSelection::none()
    };
    let text = ri_source_text(&material, &[]);
    assert!(text.contains("override"));
    assert!(text.contains("1.6200"));
}

#[test]
fn ri_source_text_names_a_custom_catalogue_material_before_a_same_named_built_in_would_apply() {
    // `Design::effective_refractive_index_with` resolves a custom material by name
    // BEFORE falling back to a built-in -- this must report exactly that source,
    // never silently claim "built-in" for a name a custom entry also matches.
    let mut custom = GemMaterial::diamond();
    custom.name = "My Custom Garnet".to_string();
    let material = MaterialSelection {
        name: Some("My Custom Garnet".to_string()),
        ..MaterialSelection::none()
    };
    let text = ri_source_text(&material, std::slice::from_ref(&custom));
    assert!(text.contains("custom catalog material"));
    assert!(text.contains("My Custom Garnet"));
}

#[test]
fn ri_source_text_names_a_built_in_when_no_custom_entry_matches() {
    let material = MaterialSelection {
        name: Some("Quartz".to_string()),
        ..MaterialSelection::none()
    };
    let text = ri_source_text(&material, &[]);
    assert!(text.contains("built-in material"));
    assert!(text.contains("Quartz"));
}

#[test]
fn ri_source_text_flags_an_unrecognized_name_and_no_selection_as_the_legacy_fallback() {
    let unrecognized = MaterialSelection {
        name: Some("Not A Real Material".to_string()),
        ..MaterialSelection::none()
    };
    assert!(ri_source_text(&unrecognized, &[]).contains("legacy imported value"));
    assert!(ri_source_text(&MaterialSelection::none(), &[]).contains("legacy imported value"));
}
