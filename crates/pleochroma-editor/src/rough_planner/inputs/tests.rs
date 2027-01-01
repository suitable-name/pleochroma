use super::*;

#[test]
fn millimetre_fields_accept_a_decimal_comma_and_reject_junk() {
    assert_eq!(parse_mm(" 4,5 ", "X"), Ok(4.5));
    assert_eq!(parse_mm("0.30", "Kerf"), Ok(0.3));
    assert!(parse_mm("", "X").is_err());
    assert!(parse_mm("abc", "X").is_err());
    assert!(parse_mm("inf", "X").is_err());
    assert!(parse_mm("NaN", "X").is_err());
}

#[test]
fn more_time_is_twice_the_limit_that_stopped_the_plan() {
    let cases = [
        (120, Some(240)),
        (1, Some(2)),
        (43_200, Some(86_400)),
        (43_201, Some(86_400)),
        (86_399, Some(86_400)),
        (86_400, None),
        (u32::MAX, None),
        (0, None),
    ];
    for (stopped_at, expected) in cases {
        assert_eq!(more_time(stopped_at, 86_400), expected, "{stopped_at}");
    }
}

#[test]
fn the_weighed_carat_is_optional_but_must_be_positive_when_given() {
    assert_eq!(parse_weighed(""), Ok(None));
    assert_eq!(parse_weighed("  "), Ok(None));
    assert_eq!(parse_weighed("9,54"), Ok(Some(9.54)));
    assert!(parse_weighed("0").is_err());
    assert!(parse_weighed("-1").is_err());
    assert!(parse_weighed("heavy").is_err());
    assert!(parse_weighed("inf").is_err());
}

fn materials() -> Vec<MaterialChoice> {
    vec![
        MaterialChoice {
            name: "Corundum".to_string(),
            specific_gravity: 4.0,
        },
        MaterialChoice {
            name: "Quartz".to_string(),
            specific_gravity: 2.65,
        },
    ]
}

fn fields() -> FormFields {
    FormFields {
        kerf_mm: "0.30".to_string(),
        allowance_mm: "0,20".to_string(),
        skin_mm: "0.00".to_string(),
        min_width_mm: "1.00".to_string(),
        weighed_ct: String::new(),
        max_designs: 2,
        max_stones: 0,
        material_index: 1,
    }
}

#[test]
fn a_valid_form_gives_the_settings_the_material_and_the_weighed_carat() {
    let form = PlanForm::parse(
        &FormFields {
            weighed_ct: "9.54".to_string(),
            ..fields()
        },
        &materials(),
    )
    .expect("a valid form");
    assert_eq!(
        form.settings,
        PlanSettings {
            max_designs: 2,
            max_stones: 0,
            kerf_mm: 0.3,
            allowance_mm: 0.2,
            skin_mm: 0.0,
            min_width_mm: 1.0,
            specific_gravity: 2.65,
        }
    );
    assert_eq!(form.material_name, "Quartz");
    assert_eq!(form.weighed_ct, Some(9.54));
}

#[test]
fn the_design_cap_is_clamped_to_the_range_the_planner_takes() {
    for (typed, used) in [(0, 1), (-5, 1), (1, 1), (99, 99), (500, 99)] {
        let form = PlanForm::parse(
            &FormFields {
                max_designs: typed,
                ..fields()
            },
            &materials(),
        )
        .expect("a valid form");
        assert_eq!(form.settings.max_designs, used, "typed {typed}");
        assert_eq!(form.settings.validate(), Ok(()));
    }
}

#[test]
fn the_stone_cap_is_clamped_to_the_range_the_planner_takes() {
    for (typed, used) in [(-5, 0), (0, 0), (1, 1), (7, 7), (99, 99), (500, 99)] {
        let form = PlanForm::parse(
            &FormFields {
                max_stones: typed,
                ..fields()
            },
            &materials(),
        )
        .expect("a valid form");
        assert_eq!(form.settings.max_stones, used, "typed {typed}");
        assert_eq!(form.settings.validate(), Ok(()));
        // 0 is "no limit"; every other value is a cap of that many stones.
        let expected = (used > 0).then_some(usize::from(used));
        assert_eq!(form.settings.stone_cap(), expected, "typed {typed}");
    }
}

#[test]
fn every_invalid_field_is_named_in_the_message() {
    let cases = [
        (
            FormFields {
                kerf_mm: "-0.1".to_string(),
                ..fields()
            },
            "cannot be negative",
        ),
        (
            FormFields {
                skin_mm: "-1".to_string(),
                ..fields()
            },
            "cannot be negative",
        ),
        (
            FormFields {
                min_width_mm: "0".to_string(),
                ..fields()
            },
            "Minimum width must be greater than 0",
        ),
        (
            FormFields {
                allowance_mm: "x".to_string(),
                ..fields()
            },
            "Allowance must be a number",
        ),
        (
            FormFields {
                weighed_ct: "-3".to_string(),
                ..fields()
            },
            "Weighed carat",
        ),
        (
            FormFields {
                material_index: 7,
                ..fields()
            },
            "Pick a material",
        ),
        (
            FormFields {
                material_index: -1,
                ..fields()
            },
            "Pick a material",
        ),
    ];
    for (fields, expected) in cases {
        let message = PlanForm::parse(&fields, &materials()).unwrap_err().message;
        assert!(message.contains(expected), "{message} vs {expected}");
    }
}

#[test]
fn the_built_in_materials_need_no_database_and_carry_a_positive_gravity() {
    let choices = built_in_choices();
    assert!(
        choices.iter().any(|c| c.name == "Quartz"),
        "the default material is offered"
    );
    assert!(
        choices
            .iter()
            .all(|c| c.specific_gravity.is_finite() && c.specific_gravity > 0.0)
    );
    for (i, a) in choices.iter().enumerate() {
        assert!(
            choices[i + 1..]
                .iter()
                .all(|b| !b.name.eq_ignore_ascii_case(&a.name)),
            "{} is listed once",
            a.name
        );
    }
}

/// The material list is alphabetical (case-insensitive), the catalogue materials among the
/// built-ins and not after them.
#[test]
fn the_material_list_is_alphabetical_with_catalogue_materials_among_the_built_ins() {
    let sorted = |choices: &[MaterialChoice]| {
        choices
            .windows(2)
            .all(|pair| pair[0].name.to_lowercase() <= pair[1].name.to_lowercase())
    };
    let mut choices = built_in_choices();
    assert!(sorted(&choices), "built-ins");
    append_custom_materials(
        &mut choices,
        [
            ("zz last".to_string(), Some(4.0_f64)),
            ("Aaa first".to_string(), Some(3.0)),
            ("mid catalog".to_string(), Some(2.7)),
        ],
    );
    sort_choices(&mut choices);
    assert!(sorted(&choices), "with catalog materials");
    assert_eq!(choices[0].name, "Aaa first");
    let at = choices
        .iter()
        .position(|c| c.name == "mid catalog")
        .expect("listed");
    assert!(at > 0 && at + 1 < choices.len());
}

#[test]
fn catalogue_materials_skip_missing_gravity_and_rename_clashes() {
    let mut choices = materials();
    append_custom_materials(
        &mut choices,
        [
            ("Ruby glass".to_string(), Some(3.9_f32)),
            ("no gravity".to_string(), None),
            ("zero".to_string(), Some(0.0)),
            ("negative".to_string(), Some(-2.0)),
            ("not a number".to_string(), Some(f32::NAN)),
            ("quartz".to_string(), Some(2.7)),
        ],
    );
    let names: Vec<&str> = choices.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(
        names,
        ["Corundum", "Quartz", "Ruby glass", "quartz (catalog)"]
    );
    assert!((choices[2].specific_gravity - 3.9).abs() < 1e-6);
}

/// A list name stands for exactly the material the list shows under it;
/// fails when a missing catalogue material is read as the built-in its name contains, when a
/// built-in name gives the catalogue material listed with the suffix, or when a suffixed name
/// does not find that catalogue material.
#[test]
fn a_list_name_stands_for_the_material_the_list_shows_under_it() {
    let catalogue = |stored: &str| {
        ["Nebula Sapphire", "quartz"]
            .iter()
            .find(|name| name.eq_ignore_ascii_case(stored))
            .map(|name| (*name).to_string())
    };
    let named = |name: &str| match listed_material(name, catalogue) {
        Some(ListedMaterial::BuiltIn(material)) => format!("built-in {}", material.name),
        Some(ListedMaterial::Catalogue(stored)) => format!("catalogue {stored}"),
        None => "nothing".to_string(),
    };
    assert_eq!(named("Quartz"), "built-in Quartz");
    assert_eq!(named("quartz (catalog)"), "catalogue quartz");
    assert_eq!(named("Nebula Sapphire"), "catalogue Nebula Sapphire");
    assert_eq!(named("Aurora Sapphire"), "nothing");
    assert_eq!(named("Aurora Sapphire (catalog)"), "nothing");
    assert_eq!(named("Sphene"), "built-in Titanite (Sphene)");
}

#[test]
fn a_skin_that_eats_a_whole_side_is_refused() {
    let settings = PlanSettings {
        skin_mm: 2.0,
        ..PlanSettings::default()
    };
    assert!(check_skin(&settings, [10.0, 8.0, 6.0]).is_ok());
    assert!(check_skin(&settings, [10.0, 4.0, 6.0]).is_err());
    assert!(check_skin(&settings, [10.0, 3.0, 6.0]).is_err());
}

#[test]
fn the_skin_and_the_allowance_together_must_leave_some_of_the_smallest_side() {
    // Both sides of the smallest side (6 mm) lose 2 x (skin + allowance).
    let with_allowance = |allowance_mm| PlanSettings {
        allowance_mm,
        ..PlanSettings::default()
    };
    // 2 x 2.9 = 5.8 < 6 leaves 0.2 mm; 2 x 3 = 6 leaves nothing.
    assert!(check_skin(&with_allowance(2.9), [10.0, 8.0, 6.0]).is_ok());
    let message = check_skin(&with_allowance(3.0), [10.0, 8.0, 6.0]).unwrap_err();
    assert!(message.contains("Skin plus allowance"), "{message}");
    assert!(message.contains("6 mm"), "{message}");
    // The skin alone keeps its own message.
    let skin_only = PlanSettings {
        skin_mm: 3.0,
        allowance_mm: 0.0,
        ..PlanSettings::default()
    };
    let message = check_skin(&skin_only, [10.0, 8.0, 6.0]).unwrap_err();
    assert!(message.contains("skin allowance"), "{message}");
}

#[test]
fn a_minimum_width_beyond_the_largest_side_is_refused() {
    let with_width = |min_width_mm| PlanSettings {
        min_width_mm,
        ..PlanSettings::default()
    };
    assert!(check_skin(&with_width(10.0), [10.0, 8.0, 6.0]).is_ok());
    let message = check_skin(&with_width(10.5), [10.0, 8.0, 6.0]).unwrap_err();
    assert!(message.starts_with("Minimum width"), "{message}");
    assert!(message.contains("10 mm"), "{message}");
}

#[test]
fn the_upper_bounds_are_named_and_enforced_at_the_limit() {
    let parse = |fields| PlanForm::parse(&fields, &materials());
    // The limits themselves are valid.
    let at_limits = FormFields {
        kerf_mm: "50".to_string(),
        allowance_mm: "50".to_string(),
        skin_mm: "50".to_string(),
        min_width_mm: "1000".to_string(),
        ..fields()
    };
    assert!(parse(at_limits).is_ok());
    // Just above, and absurdly above ("1e300" is a finite number), each field is
    // refused by name.
    for typed in ["50.01", "1e300"] {
        let cases = [
            (
                FormFields {
                    kerf_mm: typed.to_string(),
                    ..fields()
                },
                "Kerf must be at most 50 mm.",
            ),
            (
                FormFields {
                    allowance_mm: typed.to_string(),
                    ..fields()
                },
                "Allowance must be at most 50 mm.",
            ),
            (
                FormFields {
                    skin_mm: typed.to_string(),
                    ..fields()
                },
                "Skin must be at most 50 mm.",
            ),
        ];
        for (form, expected) in cases {
            assert_eq!(parse(form).unwrap_err().message, expected, "typed {typed}");
        }
    }
    for typed in ["1000.5", "1e300"] {
        let form = FormFields {
            min_width_mm: typed.to_string(),
            ..fields()
        };
        assert_eq!(
            parse(form).unwrap_err().message,
            "Minimum width must be at most 1000 mm.",
            "typed {typed}"
        );
    }
}

/// Each parser says which field it means; the messages are those the window shows.
#[test]
fn a_refused_text_names_its_field() {
    const NEGATIVE: &str = "Kerf, allowance and skin cannot be negative.";
    let kerf = |text: &str| FormFields { kerf_mm: text.to_string(), ..fields() };
    let allowance = |text: &str| FormFields { allowance_mm: text.to_string(), ..fields() };
    let skin = |text: &str| FormFields { skin_mm: text.to_string(), ..fields() };
    let width = |text: &str| FormFields { min_width_mm: text.to_string(), ..fields() };
    let carat = |text: &str| FormFields { weighed_ct: text.to_string(), ..fields() };
    let both = FormFields {
        kerf_mm: "-1".to_string(),
        skin_mm: "-1".to_string(),
        ..fields()
    };
    let no_material = FormFields { material_index: -1, ..fields() };
    for (form, field, message) in [
        (kerf("x"), "kerf", "Kerf must be a number in mm."),
        (allowance("x"), "allowance", "Allowance must be a number in mm."),
        (skin("x"), "skin", "Skin must be a number in mm."),
        (width("x"), "min-width", "Minimum width must be a number in mm."),
        (kerf("-1"), "kerf", NEGATIVE),
        (allowance("-1"), "allowance", NEGATIVE),
        (skin("-1"), "skin", NEGATIVE),
        (both, "kerf", NEGATIVE),
        (width("0"), "min-width", "Minimum width must be greater than 0 mm."),
        (kerf("50.1"), "kerf", "Kerf must be at most 50 mm."),
        (allowance("50.1"), "allowance", "Allowance must be at most 50 mm."),
        (skin("50.1"), "skin", "Skin must be at most 50 mm."),
        (width("1000.1"), "min-width", "Minimum width must be at most 1000 mm."),
        (carat("abc"), "carat", "Weighed carat must be a number in ct."),
        (carat("0"), "carat", "Weighed carat must be greater than 0 ct."),
        (no_material, "material", PICK_MATERIAL_MESSAGE),
    ] {
        let problem = PlanForm::parse(&form, &materials()).unwrap_err();
        assert_eq!((problem.field, problem.message.as_str()), (field, message));
    }
    let good = FormFields {
        kerf_mm: "50".to_string(),
        min_width_mm: "1000".to_string(),
        ..fields()
    };
    assert!(PlanForm::parse(&good, &materials()).is_ok());
}

/// What the size fields say about their own text is out of date with the next input.
#[test]
fn a_message_about_the_size_goes_with_the_next_input() {
    use crate::rough_planner::base::{BaseFields, parse_base};

    let block = |x: &str, y: &str, z: &str| BaseFields {
        kind: 0,
        x: x.into(),
        y: y.into(),
        z: z.into(),
        ..BaseFields::default()
    };
    let cylinder = |diameter: &str, length: &str| BaseFields {
        kind: 1,
        diameter: diameter.into(),
        length: length.into(),
        ..BaseFields::default()
    };
    for fields in [
        block("abc", "10", "10"),
        block("10", "abc", "10"),
        block("10", "10", "abc"),
        cylinder("abc", "10"),
        cylinder("10", "abc"),
    ] {
        let message = parse_base(&fields).unwrap_err().message;
        assert!(is_input_message(&message), "{message}");
    }
    for message in [
        "Could not start the planner: x",
        "The kerf (0.30 mm) and the allowance on both sides of a stone (0.40 mm) need 0.70 mm, more than the rough's smallest side (0.50 mm).",
    ] {
        assert!(!is_input_message(message), "{message}");
    }
}

#[test]
fn input_messages_are_told_from_run_messages() {
    for message in [
        NO_SIZE_MESSAGE,
        BAD_CUT_FIELD_MESSAGE,
        PICK_MATERIAL_MESSAGE,
        "Kerf must be at most 50 mm.",
        "Skin plus allowance (3 mm a side) leaves nothing of the rough: its smallest side is 6 mm.",
        "The skin allowance leaves nothing of the rough.",
        "Minimum width must be greater than 0 mm.",
        "Weighed carat must be a number in ct.",
        "Scan Plan Time Limit must be a whole number of seconds (0 = no limit).",
        "Scan Plan Time Limit must be at most 86400 s (0 = no limit).",
        MODEL_CHANGED_MESSAGE,
        "Fit to weight failed: Dimensions must not exceed 2000 mm.",
    ] {
        assert!(is_input_message(message), "{message}");
    }
    for message in [
        "",
        pleochroma_cut_core::rough_plan::candidates::ALL_EXCLUDED_MESSAGE,
        "Switch to the local library to plan a rough.",
        "Could not show the layouts.",
        "Could not start the planner: out of threads",
    ] {
        assert!(!is_input_message(message), "{message}");
    }
}
