//! The model <-> spec conversions of the render-physics sections and the notes under the family
//! list.

use super::*;
use crate::MaterialRulesModel;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::material_editor::{
    prefill, resolve_material_save,
    structure::{KIND_OPAL, KIND_UNAPPLIED},
};
use slint::private_unstable_api::re_exports::PropertyTracker;
use std::collections::BTreeSet;

fn row(kind: i32, dir: i32) -> FamilyRow {
    FamilyRow {
        kind,
        dir,
        turn: 60.0,
        tilt: 30.0,
        strength: 0.2,
        color: 1,
        cone: 0.1,
        forward: 0.3,
    }
}

/// The nine ends and steps of the sliders, as their bits.
fn range_bits(ranges: &StructureRanges) -> [u32; 9] {
    [
        ranges.size_min,
        ranges.size_max,
        ranges.color_min,
        ranges.color_max,
        ranges.color_step,
        ranges.purity_min,
        ranges.purity_max,
        ranges.coverage_min,
        ranges.coverage_max,
    ]
    .map(f32::to_bits)
}

#[test]
fn the_sliders_have_the_shared_ranges() {
    let ranges = structure_ranges();
    let shared = [
        SIZE_RANGE.0,
        SIZE_RANGE.1,
        COLOR_RANGE_NM.0,
        COLOR_RANGE_NM.1,
        COLOR_RANGE_STEP_NM,
        PURITY_RANGE.0,
        PURITY_RANGE.1,
        COVERAGE_RANGE.0,
        COVERAGE_RANGE.1,
    ];
    assert_eq!(range_bits(&ranges), shared.map(f32::to_bits));
    for (low, high) in [
        (ranges.size_min, ranges.size_max),
        (ranges.color_min, ranges.color_max),
        (ranges.purity_min, ranges.purity_max),
        (ranges.coverage_min, ranges.coverage_max),
    ] {
        assert!(high > low, "{low} {high}");
    }
    on_ui_thread(move || {
        let ui = MainWindow::new().expect("the window is built");
        setup_callbacks(&ui);
        let pushed = ui.global::<StructureParamsModel>().get_ranges();
        assert_eq!(range_bits(&pushed), shared.map(f32::to_bits));
    });
}

#[test]
fn every_direction_and_kind_survives_the_trip_through_a_row() {
    let dirs = [
        CrystalDir::AlongC,
        CrystalDir::Basal { turn_deg: 60.0 },
        CrystalDir::AlphaAxis,
        CrystalDir::Tilted {
            tilt_deg: 30.0,
            turn_deg: 45.0,
        },
    ];
    for kind in [FamilyKind::Needle, FamilyKind::Platelet] {
        for dir in dirs {
            for p in [0, 1, 2, 4] {
                let family = Family {
                    kind,
                    dir,
                    sigma: 0.3,
                    p,
                    lobe: 0.2,
                    rho: 0.4,
                };
                assert_eq!(row_to_family(&family_to_row(&family)), family);
            }
        }
    }
    // Random needles have no direction: whatever the row held, the family has none.
    let random = row_to_family(&row(2, 3));
    assert_eq!(random.kind, FamilyKind::RandomNeedle);
    assert_eq!(random.dir, CrystalDir::AlongC);
}

#[test]
fn an_edit_is_limited_to_its_range_and_unknown_input_is_refused() {
    let mut r = row(0, 0);
    assert!(apply_edit(&mut r, FIELD_KIND, 1.0));
    assert_eq!(r.kind, 1);
    assert!(apply_edit(&mut r, FIELD_DIR, 9.0));
    assert_eq!(r.dir, 3, "a choice stays inside its combo");
    assert!(apply_edit(&mut r, FIELD_TURN, 400.0));
    assert!((r.turn - 360.0).abs() < f32::EPSILON);
    assert!(apply_edit(&mut r, FIELD_TILT, -5.0));
    assert!(r.tilt.abs() < f32::EPSILON);
    assert!(apply_edit(&mut r, FIELD_FORWARD, 2.0));
    assert!((r.forward - 0.95).abs() < f32::EPSILON);
    let before = r.clone();
    assert!(!apply_edit(&mut r, FIELD_STRENGTH, f32::NAN));
    assert!(!apply_edit(&mut r, 99, 1.0));
    assert_eq!(r, before, "a refused edit leaves the row alone");
}

#[test]
fn rows_become_families_within_the_limit_and_need_a_density() {
    assert_eq!(families_of(&[]), Ok(None));
    let one = families_of(&[row(0, 0)]).expect("usable").expect("one");
    assert_eq!(one.len(), 1);
    let five = vec![row(0, 0); MAX_FAMILIES + 1];
    assert!(families_of(&five).is_err());
    let mut silent = row(0, 0);
    silent.strength = 0.0;
    assert!(families_of(&[row(0, 0), silent]).is_err());
}

#[test]
fn the_notes_name_only_what_is_wrong() {
    assert_eq!(family_notes(&[row(0, 0)], 1), "");
    let alpha = family_notes(&[row(0, 2)], 1);
    assert!(alpha.contains("Alpha Axis"));
    assert_eq!(
        family_notes(&[row(0, 2)], 3),
        "",
        "a biaxial stone fixes it"
    );
    assert_eq!(
        family_notes(&[row(2, 2)], 1),
        "",
        "random needles have no direction to note"
    );
    let isotropic = family_notes(&[row(0, 1)], 0);
    assert!(isotropic.contains("isotropic"));
    let full = family_notes(&vec![row(0, 0); MAX_FAMILIES], 1);
    assert_eq!(
        full,
        format!("A stone holds at most {MAX_FAMILIES} families.")
    );
    assert_eq!(family_notes(&vec![row(0, 0); MAX_FAMILIES - 1], 1), "");
    let both = family_notes(&[row(0, 2), row(0, 2), row(0, 2), row(0, 2)], 1);
    assert_eq!(both.lines().count(), 2);
}

#[test]
fn the_section_gets_the_limits_from_rust() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        setup_callbacks(&ui);
        super::super::rules::setup(&ui);
        let families = ui.global::<InclusionFamiliesModel>();
        assert_eq!(
            usize::try_from(families.get_max_families()),
            Ok(MAX_FAMILIES)
        );
        assert_eq!(
            families.get_add_hint(),
            format!(
                "Add a family of needles, plates or random needles. A stone holds up to \
                 {MAX_FAMILIES}."
            )
        );
        let rules = ui.global::<MaterialRulesModel>();
        assert_eq!(
            rules.get_care_tooltip(),
            "A short care note, at most 200 characters."
        );
        assert_eq!(rules.invoke_care_problem("".into()), "");
        assert_eq!(
            rules.invoke_care_problem("x".repeat(201).into()),
            "The care note can be at most 200 characters."
        );
        assert_eq!(rules.invoke_mohs_problem("7".into()), "");
        assert_eq!(
            rules.invoke_mohs_problem("11".into()),
            "The Mohs hardness must be a number from 1 to 10."
        );
    });
}

#[test]
fn the_signature_changes_with_any_row() {
    let a = rows_signature(&[row(0, 0)]);
    assert_ne!(a, rows_signature(&[row(1, 0)]));
    assert_ne!(a, rows_signature(&[row(0, 0), row(0, 0)]));
    assert_eq!(a, rows_signature(&[row(0, 0)]));
    assert_eq!(rows_signature(&[]), "");

    let base = row(0, 0);
    let changed = [
        FamilyRow { kind: 1, ..base.clone() },
        FamilyRow { dir: 1, ..base.clone() },
        FamilyRow { turn: 61.0, ..base.clone() },
        FamilyRow { tilt: 31.0, ..base.clone() },
        FamilyRow { strength: 0.3, ..base.clone() },
        FamilyRow { color: 2, ..base.clone() },
        FamilyRow { cone: 0.2, ..base.clone() },
        FamilyRow { forward: 0.4, ..base },
    ];
    let mut texts: BTreeSet<String> = changed
        .into_iter()
        .map(|row| rows_signature(&[row]))
        .collect();
    texts.insert(a);
    assert_eq!(texts.len(), 9);
}

/// The two pure callbacks register the rows they read, so a binding that uses them runs again
/// after a change inside a row.
#[test]
fn the_family_texts_follow_an_edit_in_place() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        setup_callbacks(&ui);
        let model = ui.global::<InclusionFamiliesModel>();
        model.set_rows(ModelRc::new(VecModel::from(vec![row(0, 0)])));
        let texts = || {
            (
                model.invoke_signature(model.get_rows()),
                model.invoke_notes(model.get_rows(), 0),
            )
        };
        let binding = Box::pin(PropertyTracker::<false, ()>::default());
        let opened = binding.as_ref().evaluate(texts);
        assert_eq!(opened.0, "0|0|60|30|0.2|1|0.1|0.3");
        assert_eq!(opened.1, "");

        model.invoke_edit_family(0, FIELD_DIR, 3.0);
        assert!(binding.is_dirty());
        let tilted = binding.as_ref().evaluate(texts);
        assert_eq!(tilted.0, "0|3|60|30|0.2|1|0.1|0.3");
        assert_eq!(
            tilted.1,
            "An isotropic material has no crystal axis. Set its optical character to uniaxial \
             or biaxial so the directions mean something."
        );

        model.invoke_edit_family(0, FIELD_DIR, 0.0);
        assert_eq!(binding.as_ref().evaluate(texts), opened);

        let before = model.get_rows().row_data(0);
        model.invoke_edit_family(0, 99, 1.0);
        model.invoke_edit_family(0, FIELD_STRENGTH, f32::NAN);
        model.invoke_edit_family(-1, FIELD_DIR, 1.0);
        model.invoke_edit_family(7, FIELD_DIR, 1.0);
        assert!(!binding.is_dirty());
        assert_eq!(model.get_rows().row_data(0), before);

        model.invoke_add_family();
        assert!(binding.is_dirty());
    });
}

#[test]
fn adding_and_removing_a_family_keeps_the_row_model() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        setup_callbacks(&ui);
        let model = ui.global::<InclusionFamiliesModel>();
        model.invoke_add_family();
        let rows = model.get_rows();
        let count = |expected: usize| {
            assert!(model.get_rows() == rows, "the list keeps its model");
            assert_eq!(rows.row_count(), expected);
        };

        for _ in 0..3 {
            model.invoke_add_family();
        }
        for (index, strength) in [(0, 0.1), (1, 0.2), (2, 0.3), (3, 0.4)] {
            model.invoke_edit_family(index, FIELD_STRENGTH, strength);
        }
        count(4);
        model.invoke_add_family();
        count(4);
        model.invoke_remove_family(-1);
        count(4);
        model.invoke_remove_family(9);
        count(4);
        model.invoke_remove_family(0);
        count(3);
        let left: Vec<f32> = rows.iter().map(|row| row.strength).collect();
        for (found, expected) in left.iter().zip([0.2_f32, 0.3, 0.4]) {
            assert!((found - expected).abs() < 1e-6, "{left:?}");
        }
        for _ in 0..3 {
            model.invoke_remove_family(0);
        }
        count(0);
    });
}

/// A material without a readable structure holds the opal's defaults while the section is off,
/// so ticking it needs no defaults.
#[test]
fn a_material_without_a_structure_opens_on_the_opal_defaults() {
    let unreadable = CustomMaterialRow {
        name: "Probe".to_owned(),
        refractive_index: 1.5,
        dispersion: 0.01,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: Some("not json".to_owned()),
        gem_data_json: None,
    };
    let defaults = StructureForm::with_defaults(KIND_OPAL, false);
    for row in [None, Some(&unreadable)] {
        let structure = PhysicsForm::from_row(row).structure;
        assert_eq!(structure, defaults);
        assert!(!structure.controls.on);
        assert_eq!(structure.controls.pattern, 1);
    }
}

#[test]
fn an_unreadable_structure_refuses_editing() {
    assert!(!super::super::validation::usable_structure("not json"));
}

#[test]
fn the_seed_keeps_its_bits_through_the_whole_number_slint_holds() {
    assert_eq!(seed_from_int(seed_to_int("3735928559")), "3735928559");
    assert_eq!(seed_to_int("not a seed"), 12345);
}

/// The dialog opens a stored Broad Flash without a custom size on that pattern's own cell
/// size, and stores a purity from outside the range inside it, through the section rules the
/// Stone tab's card uses. Fails on a copy that shows 0.2 or keeps 0.5.
#[test]
fn the_sections_structure_follows_the_cards_rules() {
    let mut form = PhysicsForm::from_row(None);
    form.structure = StructureForm::from_stored(Some(
        r#"{"kind":"opal","pattern":"BroadFlash","seed":7,"color_low_nm":440.0,"color_high_nm":680.0,"purity":0.5,"coverage":0.8}"#,
    ));
    assert!(form.structure.controls.on, "the text reads");
    assert!((form.structure.controls.size - 0.5).abs() < f32::EPSILON);
    let texts = section_texts(&form).expect("usable");
    let Keep::Set(Some(text)) = texts.structure else {
        panic!("a structure is stored: {:?}", texts.structure);
    };
    let stored = StructureForm::from_stored(Some(&text));
    assert!((stored.controls.purity - 0.3).abs() < f32::EPSILON);
    assert!(stored.controls.size_auto);
}

/// The material the shared save builds from the desktop's section texts.
fn saved_material(form: &PhysicsForm) -> pleochroma::optics::materials::GemMaterial {
    let texts = section_texts(form).expect("usable");
    let mut shared = prefill(None).form;
    shared.name = "Probe".to_owned();
    shared.families = texts.families;
    shared.structure = texts.structure;
    resolve_material_save(&shared, None)
        .expect("saves")
        .material
}

#[test]
fn the_section_texts_build_the_material_the_rows_describe() {
    let form = PhysicsForm {
        curves: CurvesForm::default(),
        curves_filled: CurvesForm::default(),
        families: vec![row(0, 0)],
        structure: StructureForm::with_defaults(0, true),
    };
    let texts = section_texts(&form).expect("usable");
    assert!(matches!(&texts.families, Keep::Set(Some(text)) if text.contains("Needle")));
    assert!(matches!(&texts.structure, Keep::Set(Some(text)) if text.contains("opal")));
    let material = saved_material(&form);
    let set = material.oriented_inclusions().expect("silk is on");
    assert_eq!(set.families().len(), 1);
    assert!(set.structure().is_some(), "a named kind is applied");

    let mut kindless = form;
    kindless.structure.kind = KIND_UNAPPLIED;
    assert!(
        saved_material(&kindless)
            .oriented_inclusions()
            .is_some_and(|s| s.structure().is_none()),
        "a structure without a kind is stored but never applied"
    );
}

#[test]
fn an_empty_form_clears_every_column() {
    let empty = section_texts(&PhysicsForm::from_row(None)).expect("usable");
    assert_eq!(empty.families, Keep::Set(None));
    assert_eq!(empty.structure, Keep::Set(None));
}
