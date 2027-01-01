//! The material editor rules: templates, optics validity, save resolution, prefill, baseline
//! and the color picker's host material. The Save blockers and toasts are in `save_rules`.

use super::*;
use pleochroma::optics::{
    dispersion::DispersionModel,
    materials::{CrystalSystem, GemMaterial, OpticalCharacter},
};
use pleochroma_cut_core::{
    material::{
        RayBandRows, absorption_bands_from_json, absorption_bands_to_json,
        absorption_ray_bands_from_json,
    },
    native::dispersion_model_to_json,
};

mod dialog_contract;
mod host;
mod record;
mod save_rules;
mod structure_form;
mod support;
use support::{EXPECTED_TEMPLATES, stored_record};

#[test]
fn the_keep_hints_name_their_color() {
    assert_eq!(
        KeptFrom::Saved.hint(),
        "Use the color this material was saved with. It matches none of the swatches."
    );
    assert_eq!(
        KeptFrom::Picked.hint(),
        "Use the color you picked in the color editor."
    );
    assert_eq!(
        KeptFrom::Recipe.hint(),
        "Use the color of this material's physics recipe as a fixed color."
    );
}

#[test]
fn the_birefringence_is_named_after_the_rays_the_stone_has() {
    let biaxial = [
        OpticalCharacter::BiaxialPositive,
        OpticalCharacter::BiaxialNegative,
    ]
    .map(optical_character_to_index);
    let other = [
        OpticalCharacter::Isotropic,
        OpticalCharacter::UniaxialPositive,
        OpticalCharacter::UniaxialNegative,
    ]
    .map(optical_character_to_index);
    assert_eq!(biaxial, [3, 4]);
    assert_eq!(other, [0, 1, 2]);
    for index in biaxial {
        assert_eq!(
            birefringence_label(index),
            "Birefringence (\u{394}n = n\u{3b3} \u{2212} n\u{3b1}):"
        );
        assert_eq!(
            birefringence_hint(index),
            "Double refraction: the difference between the highest and the lowest of the \
             three refractive indices of a two-axis stone. Typically up to 0.05. See the \
             glossary."
        );
    }
    for index in other.into_iter().chain([-1, 5]) {
        assert_eq!(
            birefringence_label(index),
            "Birefringence (\u{394}n = ne \u{2212} no):",
            "{index}"
        );
        assert!(
            birefringence_hint(index).starts_with(
                "Double refraction: the difference between the two refractive indices"
            ),
            "{index}"
        );
    }
}

#[test]
fn every_template_matches_the_desktop_values() {
    assert_eq!(TEMPLATES.len(), 12, "the combo lists twelve entries");
    for (index, (template, expected)) in TEMPLATES.iter().zip(&EXPECTED_TEMPLATES).enumerate() {
        assert_eq!(template.label, expected.label, "label at {index}");
        assert_eq!(template.name, expected.name, "name at {index}");
        assert_eq!(
            template.refractive_index, expected.refractive_index,
            "refractive index at {index}"
        );
        assert_eq!(
            template.dispersion, expected.dispersion,
            "dispersion at {index}"
        );
        assert_eq!(
            template.birefringence, expected.birefringence,
            "birefringence at {index}"
        );
        assert_eq!(
            template.color_index, expected.color_index,
            "color at {index}"
        );
        assert_eq!(
            template.crystal_system_index, expected.crystal_system_index,
            "crystal system at {index}"
        );
        assert_eq!(
            template.optical_character_index, expected.optical_character_index,
            "optical character at {index}"
        );
        assert_eq!(
            template.biaxial_delta, expected.biaxial_delta,
            "biaxial delta at {index}"
        );
    }
    let sapphire = &TEMPLATES[6];
    assert_eq!(sapphire.name, "Custom Sapphire");
    assert_eq!(sapphire.refractive_index, 1.768);
    assert_eq!(sapphire.dispersion, 0.0106);
    assert_eq!(sapphire.birefringence, -0.008);
    assert_eq!(TEMPLATES[9].biaxial_delta, Some(0.0070));
    let moissanite = &TEMPLATES[8];
    assert_eq!(moissanite.label, "Synthetic Moissanite");
    assert_eq!(moissanite.name, "Custom Moissanite");
    assert_eq!(moissanite.refractive_index, 2.650);
    assert_eq!(moissanite.dispersion, 0.0635);
    assert_eq!(moissanite.birefringence, 0.043);
}

#[test]
fn the_dialog_lists_the_editor_crate_templates() {
    let labels = template_labels();
    assert_eq!(labels.len(), TEMPLATES.len());
    let expected: Vec<&str> = EXPECTED_TEMPLATES.iter().map(|row| row.label).collect();
    assert_eq!(labels, expected);
}

#[test]
fn apply_template_writes_the_picked_template_into_the_form() {
    let mut form = prefill(None).form;
    form.name = "Mine".to_string();
    assert!(!apply_template(0, &mut form), "Custom changes nothing");
    assert_eq!(form.name, "Mine");
    assert!(!apply_template(TEMPLATES.len(), &mut form));
    assert_eq!(form.name, "Mine");

    assert!(apply_template(9, &mut form), "Tanzanite applies");
    assert_eq!(form.name, "Custom Tanzanite");
    assert_eq!(form.refractive_index, 1.691);
    assert_eq!(form.dispersion, 0.0174);
    assert_eq!(form.birefringence, 0.013);
    assert_eq!(form.color_index, 4);
    assert_eq!(form.crystal_system_index, 4);
    assert_eq!(form.optical_character_index, 3);
    assert_eq!(form.biaxial_delta_beta_alpha, 0.0070);

    assert!(apply_template(6, &mut form), "Sapphire applies");
    assert_eq!(form.name, "Custom Sapphire");
    assert_eq!(form.crystal_system_index, 3);
    assert_eq!(form.optical_character_index, 2);
    assert_eq!(
        form.biaxial_delta_beta_alpha, 0.0,
        "a non-biaxial template clears the biaxial delta"
    );
}

/// The sentence for a biaxial difference that no biaxial stone has.
const DELTA_SENTENCE: &str = "n\u{3b2} \u{2212} n\u{3b1} must be above 0 and at most the \
                              birefringence. If it is 0, the stone has one optic axis: choose \
                              Uniaxial (+).";

/// The editor and the reader of a stored row judge the biaxial difference by one rule.
#[test]
fn a_biaxial_difference_of_zero_is_refused_where_the_reader_refuses_it() {
    let pairs = [
        (0.0_f32, 0.013_f32),
        (0.0005, 0.013),
        (0.013, 0.013),
        (0.014, 0.013),
        (-0.001, 0.013),
        (f32::NAN, 0.013),
    ];
    for character in [3, 4] {
        for (difference, birefringence) in pairs {
            let problem = optics_problem(character, birefringence, difference);
            let reader = pleochroma_cut_core::material::biaxial_character_from_deltas(
                f64::from(difference),
                f64::from(birefringence),
            );
            assert_eq!(
                problem.is_none(),
                reader.is_some(),
                "{character} {difference} {birefringence}"
            );
            let usable = [0.0005_f32, 0.013]
                .iter()
                .any(|fine| fine.to_bits() == difference.to_bits());
            assert_eq!(
                problem,
                (!usable).then_some(DELTA_SENTENCE),
                "{character} {difference} {birefringence}"
            );
        }
    }
}

#[test]
fn the_optics_problems_read_as_the_dialog_did() {
    assert_eq!(
        optics_problem(0, 0.01, 0.0),
        Some("Isotropic requires zero birefringence (\u{394}n = 0).")
    );
    assert_eq!(optics_problem(0, 0.0, 0.0), None);
    assert_eq!(
        optics_problem(1, -0.008, 0.0),
        Some("Uniaxial (+) requires positive birefringence (\u{394}n > 0).")
    );
    assert_eq!(optics_problem(1, 0.008, 0.0), None);
    assert_eq!(
        optics_problem(2, 0.008, 0.0),
        Some("Uniaxial (\u{2212}) requires negative birefringence (\u{394}n < 0).")
    );
    assert_eq!(optics_problem(2, -0.008, 0.0), None);
    assert_eq!(
        optics_problem(3, 0.0, 0.0),
        Some("Biaxial requires positive birefringence (\u{394}n > 0).")
    );
    assert_eq!(optics_problem(3, 0.013, 0.014), Some(DELTA_SENTENCE));
    assert_eq!(optics_problem(4, 0.013, -0.001), Some(DELTA_SENTENCE));
    assert_eq!(optics_problem(3, 0.013, 0.0070), None);
    assert_eq!(optics_problem(4, 0.013, 0.0), Some(DELTA_SENTENCE));
    assert_eq!(optics_problem(4, 0.013, 0.013), None);
    assert_eq!(
        optics_problem(4, -0.008, 0.0),
        Some("Biaxial requires positive birefringence (\u{394}n > 0).")
    );
}

#[test]
fn advanced_in_use_follows_the_birefringence_and_classification() {
    let mut form = prefill(None).form;
    assert!(!advanced_in_use(&form));
    form.birefringence = 0.00005;
    assert!(
        !advanced_in_use(&form),
        "within the tolerance is the default"
    );
    form.birefringence = -0.008;
    assert!(advanced_in_use(&form));
    form.birefringence = 0.0;
    form.crystal_system_index = 3;
    assert!(advanced_in_use(&form));
    form.crystal_system_index = 0;
    assert!(advanced_in_use(&form));
    form.crystal_system_index = 7;
    form.optical_character_index = 1;
    assert!(advanced_in_use(&form));
}

#[test]
fn a_save_keeps_what_the_form_does_not_show() {
    let stored = stored_record();
    let mut form = prefill(Some(&stored)).form;
    form.default_axis = Keep::Stored;
    let kept = resolve_material_save(&form, Some(&stored)).expect("the stored record resolves");
    assert_eq!(kept.record.structure_json, stored.structure_json);
    assert_eq!(
        kept.record.inclusion_families_json,
        stored.inclusion_families_json
    );
    assert_eq!(kept.record.gem_data_json, stored.gem_data_json);
    assert_eq!(
        kept.record.per_axis_dispersion_json,
        stored.per_axis_dispersion_json
    );
    assert_eq!(kept.record.c_axis_tilt_deg, stored.c_axis_tilt_deg);
    assert_eq!(kept.record.c_axis_azimuth_deg, stored.c_axis_azimuth_deg);
    assert_eq!(
        kept.record.c_axis_second_azimuth_deg,
        stored.c_axis_second_azimuth_deg
    );

    let mut cleared = prefill(Some(&stored)).form;
    cleared.curves = Keep::Set(CurvesForm::default());
    cleared.families = Keep::Set(None);
    cleared.structure = Keep::Set(None);
    cleared.gem_data = Keep::Set(None);
    cleared.default_axis = Keep::Set(DefaultAxisForm::default());
    let cleared =
        resolve_material_save(&cleared, Some(&stored)).expect("the cleared form resolves");
    assert_eq!(cleared.record.structure_json, None);
    assert_eq!(cleared.record.inclusion_families_json, None);
    assert_eq!(cleared.record.gem_data_json, None);
    assert_eq!(cleared.record.per_axis_dispersion_json, None);
    assert_eq!(cleared.record.c_axis_tilt_deg, None);
    assert_eq!(cleared.record.c_axis_azimuth_deg, None);
    assert_eq!(cleared.record.c_axis_second_azimuth_deg, None);
}

#[test]
fn keep_stored_without_a_stored_record_means_none() {
    let mut form = prefill(None).form;
    form.name = "Fresh".to_string();
    let resolved = resolve_material_save(&form, None).expect("a new material resolves");
    assert_eq!(resolved.record.structure_json, None);
    assert_eq!(resolved.record.inclusion_families_json, None);
    assert_eq!(resolved.record.gem_data_json, None);
    assert_eq!(resolved.record.per_axis_dispersion_json, None);
    assert_eq!(resolved.record.c_axis_tilt_deg, None);
    assert_eq!(resolved.record.c_axis_azimuth_deg, None);
    assert_eq!(resolved.record.c_axis_second_azimuth_deg, None);
}

#[test]
fn a_keep_color_save_keeps_the_stored_colors() {
    let bands = vec![[460.0, 45.0, 0.25], [540.0, 45.0, 0.1]];
    let stored = LibraryMaterialRecord {
        name: "Custom Stone".to_string(),
        refractive_index: 1.768,
        dispersion: 0.018,
        birefringence: -0.008,
        absorption_rgb: [0.4, 0.5, 0.6],
        crystal_system: Some("Trigonal".to_string()),
        optical_character: Some("UniaxialNegative".to_string()),
        absorption_bands_json: absorption_bands_to_json(&bands),
        ..LibraryMaterialRecord::default()
    };
    let form = prefill(Some(&stored)).form;
    assert_eq!(form.color_index, CUSTOM_KEEP_COLOR_INDEX);
    assert_eq!(form.body_bands, Some(bands));
    let resolved = resolve_material_save(&form, Some(&stored)).expect("the keep save resolves");
    assert_eq!(resolved.record.absorption_rgb, stored.absorption_rgb);
    assert_eq!(
        resolved.record.absorption_bands_json,
        stored.absorption_bands_json
    );
    assert_eq!(resolved.record.color_recipe_json, None);

    // The keep swatch alone keeps the stored rows when the form carries none.
    let mut without_bands = form.clone();
    without_bands.body_bands = None;
    let resolved = resolve_material_save(&without_bands, Some(&stored))
        .expect("the keep save without rows resolves");
    assert_eq!(resolved.record.absorption_rgb, stored.absorption_rgb);
    assert_eq!(
        resolved.record.absorption_bands_json,
        stored.absorption_bands_json
    );
    assert!(
        resolved.material.absorption_path_scale > 1.0,
        "the kept rows color the live material"
    );

    // A preset swatch clears the stored rows.
    let mut preset = form;
    preset.color_index = 1;
    preset.body_bands = None;
    let resolved = resolve_material_save(&preset, Some(&stored)).expect("the preset save resolves");
    assert_eq!(resolved.record.absorption_bands_json, None);
    assert_eq!(
        resolved.record.absorption_rgb,
        absorption_rgb_for_color_index(1)
    );

    let mut orphan = prefill(None).form;
    orphan.name = "Orphan".to_string();
    orphan.color_index = CUSTOM_KEEP_COLOR_INDEX;
    assert_eq!(
        resolve_material_save(&orphan, None).err(),
        Some("The original custom color is unavailable. Reopen the material editor.".to_string())
    );
}

#[test]
fn a_changed_optical_character_keeps_the_applied_color() {
    let row = |center: f32, peak: f32| [center, 2500.0, peak];
    let mut form = prefill(None).form;
    assert!(apply_template(6, &mut form));
    form.body_rays = Some(RayBandRows {
        o: vec![row(460.0, 0.25)],
        e: vec![row(460.0, 0.75)],
        beta: None,
    });

    let mut biaxial = form.clone();
    biaxial.optical_character_index = 3;
    biaxial.birefringence = 0.008;
    biaxial.biaxial_delta_beta_alpha = 0.004;
    let resolved = resolve_material_save(&biaxial, None).expect("the biaxial save");
    let column = resolved.record.absorption_bands_json.expect("a column");
    let rays = absorption_ray_bands_from_json(&column).expect("per-ray rows");
    assert_eq!(rays.beta.as_ref(), Some(&rays.o));
    assert!(resolved.material.absorption.is_pleochroic);

    let mut isotropic = form.clone();
    isotropic.optical_character_index = 0;
    isotropic.birefringence = 0.0;
    let joined = vec![row(460.0, 0.5)];
    let saved_as_one = |form: &MaterialForm| {
        let resolved = resolve_material_save(form, None).expect("the isotropic save");
        let column = resolved.record.absorption_bands_json.expect("a column");
        assert_eq!(absorption_bands_from_json(&column), Some(joined.clone()));
        assert_eq!(resolved.zone_bands, Some(joined.clone()));
        assert!(!resolved.material.absorption.is_pleochroic);
    };
    saved_as_one(&isotropic);

    let mut nine = isotropic.clone();
    let spread = |steps: std::ops::Range<u16>| {
        steps
            .map(|step| row(10.0f32.mul_add(f32::from(step), 400.0), 0.5))
            .collect::<Vec<_>>()
    };
    nine.body_rays = Some(RayBandRows {
        o: spread(0..5),
        e: spread(5..9),
        beta: None,
    });
    assert_eq!(
        resolve_material_save(&nine, None).err(),
        Some(
            "The colors of the directions cannot be joined into one. Pick a color for this \
             material."
                .to_string()
        )
    );

    let clear = vec![pleochroma::optics::absorption::CLEAR_RAY_ROW];
    let mut colorless = isotropic.clone();
    colorless.body_rays = Some(RayBandRows {
        o: clear.clone(),
        e: clear,
        beta: None,
    });
    let resolved = resolve_material_save(&colorless, None).expect("a colorless stone saves");
    assert_eq!(resolved.record.absorption_bands_json, None);

    let mut beside = isotropic;
    beside.body_bands = Some(vec![[620.0, 2500.0, 0.1]]);
    saved_as_one(&beside);

    let stored = LibraryMaterialRecord {
        name: "Custom Stone".to_string(),
        refractive_index: 1.768,
        dispersion: 0.018,
        absorption_rgb: [0.4, 0.5, 0.6],
        absorption_bands_json: absorption_bands_to_json(&[[460.0, 45.0, 0.25]]),
        ..LibraryMaterialRecord::default()
    };
    colorless.color_index = CUSTOM_KEEP_COLOR_INDEX;
    let resolved =
        resolve_material_save(&colorless, Some(&stored)).expect("the keep save resolves");
    assert_eq!(
        resolved.record.absorption_bands_json, None,
        "the stored bands stay gone"
    );
}

#[test]
fn prefill_without_a_record_is_the_custom_template_defaults() {
    let opened = prefill(None);
    assert_eq!(TEMPLATES[0].label, "Custom");
    assert_eq!(opened.form.name, "Custom Diamond");
    assert_eq!(opened.form.refractive_index, 2.417);
    assert_eq!(opened.form.dispersion, 0.0256);
    assert_eq!(opened.form.birefringence, 0.0);
    assert_eq!(opened.form.color_index, 0);
    assert_eq!(opened.form.crystal_system_index, 7);
    assert_eq!(opened.form.optical_character_index, 0);
    assert_eq!(opened.form.biaxial_delta_beta_alpha, 0.0);
    assert_eq!(opened.form.specific_gravity_text, "");
    assert_eq!(opened.form.color_recipe_json, "");
    assert_eq!(opened.form.dispersion_model_json, "");
    assert_eq!(opened.form.body_bands, None);
    assert_eq!(opened.form.body_rays, None);
    assert_eq!(
        opened.form.default_axis,
        Keep::Set(DefaultAxisForm::default())
    );
    assert_eq!(opened.form.curves, Keep::Stored);
    assert_eq!(opened.form.families, Keep::Stored);
    assert_eq!(opened.form.structure, Keep::Stored);
    assert_eq!(opened.form.gem_data, Keep::Stored);
    assert_eq!(opened.refractive_index_text, "2.417");
    assert_eq!(opened.dispersion_text, "0.0256");
    assert_eq!(opened.birefringence_text, "0");
    assert_eq!(opened.biaxial_delta_text, "0");
}

#[test]
fn prefill_of_a_record_fills_the_dialog_from_the_stored_row() {
    let model = DispersionModel::Cauchy {
        a: 1.7,
        b: 0.006,
        c: 0.0,
    };
    let model_json = dispersion_model_to_json(&model);
    let stored = LibraryMaterialRecord {
        name: "Custom Sapphire".to_string(),
        refractive_index: 1.768,
        dispersion: 0.0106,
        birefringence: -0.008,
        absorption_rgb: absorption_rgb_for_color_index(1),
        crystal_system: Some("Trigonal".to_string()),
        optical_character: Some("UniaxialNegative".to_string()),
        specific_gravity: Some(3.98),
        dispersion_model_json: Some(model_json.clone()),
        c_axis_tilt_deg: Some(30.0),
        c_axis_azimuth_deg: Some(45.5),
        c_axis_second_azimuth_deg: Some(10.0),
        ..LibraryMaterialRecord::default()
    };
    let opened = prefill(Some(&stored));
    assert_eq!(opened.form.name, "Custom Sapphire");
    assert_eq!(opened.form.refractive_index, 1.768);
    assert_eq!(opened.form.dispersion, 0.0106);
    assert_eq!(opened.form.birefringence, -0.008);
    assert_eq!(opened.form.color_index, 1);
    assert_eq!(opened.form.crystal_system_index, 3);
    assert_eq!(opened.form.optical_character_index, 2);
    assert_eq!(opened.form.biaxial_delta_beta_alpha, 0.0);
    assert_eq!(opened.form.specific_gravity_text, "3.98");
    assert_eq!(opened.form.dispersion_model_json, model_json);
    assert_eq!(
        opened.form.default_axis,
        Keep::Set(DefaultAxisForm {
            tilt: Some(30.0),
            azimuth: Some(45.5),
            second: Some(10.0),
        })
    );
    assert_eq!(opened.form.curves, Keep::Stored);
    assert_eq!(opened.form.families, Keep::Stored);
    assert_eq!(opened.form.structure, Keep::Stored);
    assert_eq!(opened.form.gem_data, Keep::Stored);
    assert_eq!(opened.refractive_index_text, "1.768");
    assert_eq!(opened.dispersion_text, "0.0106");
    assert_eq!(opened.birefringence_text, "-0.008");

    let inferred = LibraryMaterialRecord {
        name: "Legacy".to_string(),
        refractive_index: 1.768,
        dispersion: 0.018,
        birefringence: -0.008,
        ..LibraryMaterialRecord::default()
    };
    let opened = prefill(Some(&inferred));
    assert_eq!(opened.form.crystal_system_index, 7);
    assert_eq!(opened.form.optical_character_index, 2);
    assert_eq!(opened.form.color_index, 0);
    assert_eq!(opened.form.specific_gravity_text, "");
}

#[test]
fn the_editor_round_trips_only_a_recorded_crystal_system() {
    let mut record = LibraryMaterialRecord {
        name: "System Probe".to_owned(),
        refractive_index: 1.62,
        dispersion: 0.01,
        birefringence: 0.01,
        gem_data_json: Some(r#"{"care":"Keep dry","future_key":"kept"}"#.to_owned()),
        ..LibraryMaterialRecord::default()
    };
    for column in [None, Some("Unrecognized".to_owned())] {
        record.crystal_system = column;
        let form = prefill(Some(&record)).form;
        assert_eq!(form.crystal_system_index, 7);
        let saved = resolve_material_save(&form, Some(&record)).expect("save");
        assert_eq!(saved.material.crystal_system, CrystalSystem::Trigonal);
        assert_eq!(saved.record.crystal_system, None);
        assert_eq!(saved.record.gem_data_json, record.gem_data_json);
    }
    for (index, expected) in [(4, Some("Orthorhombic")), (3, Some("Trigonal")), (7, None)] {
        let mut form = prefill(Some(&record)).form;
        form.crystal_system_index = index;
        let saved = resolve_material_save(&form, Some(&record)).expect("save");
        assert_eq!(saved.record.crystal_system.as_deref(), expected);
        assert_eq!(saved.record.gem_data_json, record.gem_data_json);
        assert_eq!(saved.material, saved.record.as_library().gem_material());
        record = saved.record;
        assert_eq!(prefill(Some(&record)).form.crystal_system_index, index);
    }
    let mut form = prefill(Some(&record)).form;
    form.crystal_system_index = -1;
    assert!(resolve_material_save(&form, Some(&record)).is_err());
}

#[test]
fn the_baseline_is_clean_until_a_field_changes() {
    let form = prefill(None).form;
    let baseline = EditorBaseline::of(&form);
    assert!(!baseline.is_dirty(&form));

    let mut close = form.clone();
    close.refractive_index += 0.00005;
    assert!(
        !baseline.is_dirty(&close),
        "a change within the tolerance is not dirty"
    );
    close.refractive_index += 0.001;
    assert!(
        baseline.is_dirty(&close),
        "a change above the tolerance is dirty"
    );

    let mut renamed = form.clone();
    renamed.name = "Custom Topaz".to_string();
    assert!(baseline.is_dirty(&renamed));
    let mut delta = form.clone();
    delta.biaxial_delta_beta_alpha = 0.002;
    assert!(baseline.is_dirty(&delta));
    let mut recolored = form.clone();
    recolored.color_index = 2;
    assert!(baseline.is_dirty(&recolored));
    let mut axis = form.clone();
    axis.default_axis = Keep::Set(DefaultAxisForm {
        tilt: Some(10.0),
        azimuth: Some(0.0),
        second: None,
    });
    assert!(baseline.is_dirty(&axis));
    let mut kept = form.clone();
    kept.structure = Keep::Set(None);
    assert!(baseline.is_dirty(&kept));
    let mut model = form.clone();
    model.dispersion_model_json = "{}".to_string();
    assert!(baseline.is_dirty(&model));

    let mut gravities = form.clone();
    gravities.specific_gravity_text = "3.5".to_string();
    let baseline = EditorBaseline::of(&gravities);
    let mut reformatted = gravities.clone();
    reformatted.specific_gravity_text = "3.50".to_string();
    assert!(!baseline.is_dirty(&reformatted));
    let mut other = gravities;
    other.specific_gravity_text = "3.6".to_string();
    assert!(baseline.is_dirty(&other));
    assert!(
        baseline.is_dirty(&form),
        "a cleared gravity differs from a recorded one"
    );
}

#[test]
fn a_sapphire_template_saves_as_the_desktop_dialog_did() {
    let mut form = prefill(None).form;
    assert!(apply_template(6, &mut form));
    let resolved = resolve_material_save(&form, None).expect("the template saves");
    let record = &resolved.record;
    assert_eq!(record.name, "Custom Sapphire");
    assert_eq!(record.refractive_index, 1.768);
    assert_eq!(record.dispersion, 0.0106);
    assert_eq!(record.birefringence, -0.008);
    assert_eq!(record.absorption_rgb, absorption_rgb_for_color_index(1));
    assert_eq!(record.crystal_system.as_deref(), Some("Trigonal"));
    assert_eq!(
        record.optical_character.as_deref(),
        Some("UniaxialNegative")
    );
    assert_eq!(record.biaxial_delta_beta_alpha, None);
    assert_eq!(record.specific_gravity, None);
    assert_eq!(record.color_recipe_json, None);
    assert_eq!(record.dispersion_model_json, None);
    assert_eq!(record.absorption_bands_json, None);
    assert!(!resolved.typed_coefficients);
    let expected = GemMaterial::new_custom(
        "Custom Sapphire",
        1.768,
        0.0106,
        -0.008,
        absorption_rgb_for_color_index(1),
    );
    assert_eq!(resolved.material, expected);
    assert_eq!(resolved.material, record.as_library().gem_material());
}

#[test]
fn a_typed_dispersion_model_becomes_the_curve_and_marks_typed_coefficients() {
    let model = DispersionModel::Cauchy {
        a: 1.7,
        b: 0.006,
        c: 0.0,
    };
    let json = dispersion_model_to_json(&model);
    let mut form = prefill(None).form;
    form.name = "Coefficients".to_string();
    form.dispersion_model_json = json.clone();
    let resolved = resolve_material_save(&form, None).expect("the model saves");
    assert!(resolved.typed_coefficients);
    assert_eq!(
        resolved.record.dispersion_model_json.as_deref(),
        Some(json.as_str())
    );
    assert_eq!(
        resolved.record.refractive_index.to_bits(),
        model.n_d().to_bits()
    );
    assert_eq!(
        resolved.record.dispersion.to_bits(),
        model.delta_f_c().to_bits()
    );
    assert_eq!(resolved.material.dispersion, model);

    let mut plain = prefill(None).form;
    plain.name = "Plain".to_string();
    plain.refractive_index = 1.768;
    plain.dispersion = 0.018;
    plain.birefringence = -0.008;
    plain.crystal_system_index = 3;
    plain.optical_character_index = 2;
    let resolved = resolve_material_save(&plain, None).expect("the plain path saves");
    assert!(!resolved.typed_coefficients);
    assert_eq!(resolved.record.dispersion_model_json, None);
    assert_eq!(resolved.record.refractive_index, 1.768);
    assert_eq!(resolved.record.dispersion, 0.018);

    plain.dispersion_model_json = "not json at all".to_string();
    let refused = resolve_material_save(&plain, None).expect_err("an unusable model is refused");
    assert!(refused.contains("cannot be used"), "{refused}");
}

#[test]
fn the_save_refuses_a_blank_or_built_in_name_and_a_bad_specific_gravity() {
    let mut form = prefill(None).form;
    form.name = "  ".to_string();
    assert_eq!(
        resolve_material_save(&form, None).err(),
        Some("A material name is required.".to_string())
    );
    form.name = "Quartz".to_string();
    assert_eq!(
        resolve_material_save(&form, None).err(),
        Some("'Quartz' is a built-in material name. Pick another name.".to_string())
    );

    form.name = "My Stone".to_string();
    form.specific_gravity_text = "0".to_string();
    assert_eq!(
        resolve_material_save(&form, None).err(),
        Some("The specific gravity must be a number above 0 and up to 30.".to_string())
    );
    form.specific_gravity_text = " 3.52 ".to_string();
    let resolved = resolve_material_save(&form, None).expect("a valid gravity saves");
    assert_eq!(resolved.specific_gravity, Some(3.52));
    assert_eq!(resolved.record.specific_gravity, Some(3.52));
    form.specific_gravity_text = "0.00005".to_string();
    let resolved = resolve_material_save(&form, None).expect("a tiny gravity is not recorded");
    assert_eq!(resolved.specific_gravity, None);
}

