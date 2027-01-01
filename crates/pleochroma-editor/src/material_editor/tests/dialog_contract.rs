//! What both dialogs rely on from the one save and prefill contract: the refusal of
//! contradictory optics, the band rows a change of character drops, the exact specific
//! gravity and the combo indices.

use pleochroma::optics::materials::{CrystalSystem, OpticalCharacter};
use pleochroma_cut_core::material::{RayBandRows, absorption_ray_bands_to_json};

use super::{
    super::{
        CUSTOM_KEEP_COLOR_INDEX, crystal_system_from_index, crystal_system_to_index, is_biaxial,
        optical_character_from_index, optical_character_to_index, prefill, removed_gravity_note,
        resolve_material_save, save_failed_text, specific_gravity_problem, specific_gravity_value,
        without_unusable_gravity, EditorBaseline,
    },
    stored_record,
};

/// The refusal is the save's own, so a caller that never drew the message cannot store a
/// contradictory material.
#[test]
fn contradictory_optics_are_refused_by_the_save() {
    let record = stored_record();
    let mut form = prefill(Some(&record)).form;
    for difference in [0.02, 0.0] {
        form.biaxial_delta_beta_alpha = difference;
        assert_eq!(
            resolve_material_save(&form, Some(&record)).err().as_deref(),
            Some(
                "n\u{3b2} \u{2212} n\u{3b1} must be above 0 and at most the birefringence. \
                 If it is 0, the stone has one optic axis: choose Uniaxial (+)."
            ),
            "{difference}"
        );
    }
    form.biaxial_delta_beta_alpha = 0.007;
    resolve_material_save(&form, Some(&record)).expect("a delta inside the birefringence");
}

/// Kept per-ray rows that do not fit the new optical character are not stored again.
#[test]
fn kept_ray_rows_must_fit_the_new_character() {
    let rows = RayBandRows {
        o: vec![[450.0, 40.0, 0.2]],
        e: vec![[560.0, 40.0, 0.3]],
        beta: Some(vec![[620.0, 40.0, 0.1]]),
    };
    let mut record = stored_record();
    record.absorption_bands_json = absorption_ray_bands_to_json(&rows);
    assert!(record.absorption_bands_json.is_some());
    let mut form = prefill(Some(&record)).form;
    form.color_index = CUSTOM_KEEP_COLOR_INDEX;
    form.body_rays = None;
    form.body_bands = None;

    let biaxial = resolve_material_save(&form, Some(&record)).expect("saves");
    assert_eq!(
        biaxial.record.absorption_bands_json,
        record.absorption_bands_json
    );

    form.optical_character_index = 1;
    let uniaxial = resolve_material_save(&form, Some(&record)).expect("saves");
    assert_eq!(uniaxial.record.absorption_bands_json, None);
}

/// A reopened specific gravity is the stored number, not a rounded one.
#[test]
fn the_specific_gravity_is_shown_exactly() {
    let mut record = stored_record();
    record.specific_gravity = Some(3.5234);
    let form = prefill(Some(&record)).form;
    assert_eq!(form.specific_gravity_text, "3.5234");
    let saved = resolve_material_save(&form, Some(&record)).expect("saves");
    assert_eq!(saved.record.specific_gravity, Some(3.5234));

    record.specific_gravity = None;
    assert_eq!(prefill(Some(&record)).form.specific_gravity_text, "");
}

#[test]
fn a_specific_gravity_reads_a_decimal_comma() {
    const FIELD: &str = "The specific gravity must be a number above 0 and up to 30.";
    for text in ["3,53", "3.53", " 3,53 ", "7,06/2"] {
        let value = specific_gravity_value(text).expect(text);
        assert!((value - 3.53).abs() < 1e-6, "{text}: {value}");
        assert_eq!(specific_gravity_problem(text), None, "{text}");
    }
    assert_eq!(specific_gravity_value("30"), Some(30.0));
    assert_eq!(specific_gravity_problem("30"), None);
    for text in ["", "  ", "0,00005"] {
        assert_eq!(specific_gravity_value(text), None, "{text:?}");
        assert_eq!(specific_gravity_problem(text), None, "{text:?}");
    }
    for text in [
        "0", "-1", "30,01", "40", "NaN", "inf", "heavy", "3,", ",53", "1,2,3",
    ] {
        assert_eq!(specific_gravity_value(text), None, "{text}");
        assert_eq!(
            specific_gravity_problem(text).as_deref(),
            Some(FIELD),
            "{text}"
        );
    }
    assert_eq!(specific_gravity_value("3,5 + 0.03"), None);
    assert_eq!(
        specific_gravity_problem("3,5 + 0.03").as_deref(),
        Some(
            "Specific gravity '3,5 + 0.03' uses a comma as the decimal mark: type 3.5 + 0.03."
        )
    );
}

#[test]
fn a_specific_gravity_typed_with_a_comma_survives_a_round_trip() {
    let mut form = prefill(Some(&stored_record())).form;
    form.specific_gravity_text = "3,53".to_owned();
    let first = resolve_material_save(&form, Some(&stored_record())).expect("saves");
    assert_eq!(
        first.record.specific_gravity.map(f32::to_bits),
        Some(3.53_f32.to_bits())
    );
    let reopened = prefill(Some(&first.record)).form;
    assert_eq!(reopened.specific_gravity_text, "3.53");
    let second = resolve_material_save(&reopened, Some(&first.record)).expect("saves again");
    assert_eq!(
        second.record.specific_gravity.map(f32::to_bits),
        Some(3.53_f32.to_bits())
    );

    let mut typed = form;
    typed.specific_gravity_text = "3.53".to_owned();
    let baseline = EditorBaseline::of(&typed);
    for (text, dirty) in [("3,53", false), ("3,54", true), ("", true)] {
        let mut now = typed.clone();
        now.specific_gravity_text = text.to_owned();
        assert_eq!(baseline.is_dirty(&now), dirty, "{text:?}");
    }
}

/// A specific gravity no dialog can save is refused with one
/// sentence by the field check and by the save; a dialog without the field announces that the
/// save removes it and saves everything else unchanged. Fails when the note is missing or the
/// stripped form still carries the number.
#[test]
fn an_unusable_specific_gravity_is_named_before_the_press() {
    const FIELD: &str = "The specific gravity must be a number above 0 and up to 30.";
    for text in ["40", "0", "-1", "heavy"] {
        assert_eq!(
            specific_gravity_problem(text).as_deref(),
            Some(FIELD),
            "{text}"
        );
    }
    for text in ["", "30", " 3.52 "] {
        assert_eq!(specific_gravity_problem(text), None, "{text:?}");
    }

    let mut record = stored_record();
    record.specific_gravity = Some(40.0);
    let form = prefill(Some(&record)).form;
    assert_eq!(
        resolve_material_save(&form, Some(&record)).err().as_deref(),
        Some(FIELD)
    );

    assert_eq!(
        removed_gravity_note(&form.specific_gravity_text).as_deref(),
        Some("This material's stored specific gravity (40) is not usable. Saving removes it.")
    );
    let saved = resolve_material_save(&without_unusable_gravity(&form), Some(&record))
        .expect("saves")
        .record;
    record.specific_gravity = None;
    let plain = resolve_material_save(&prefill(Some(&record)).form, Some(&record))
        .expect("saves")
        .record;
    assert_eq!(saved, plain);
    assert_eq!(saved.specific_gravity, None);

    // Control: a usable number stays and is not announced.
    let mut usable = form;
    usable.specific_gravity_text = "3.52".to_owned();
    assert_eq!(removed_gravity_note("3.52"), None);
    assert_eq!(without_unusable_gravity(&usable), usable);
}

/// The save sentence names the material, except for the name
/// rule's own refusal, which stays as it is.
#[test]
fn a_failed_save_names_the_material_once() {
    assert_eq!(
        save_failed_text("Mine", "disk full"),
        "Could not save 'Mine': disk full"
    );
    assert_eq!(
        save_failed_text(
            "Diamond",
            "'Diamond' is a built-in material name. Pick another name."
        ),
        "'Diamond' is a built-in material name. Pick another name."
    );
}

#[test]
fn the_combo_indices_round_trip() {
    let systems = [
        CrystalSystem::Cubic,
        CrystalSystem::Tetragonal,
        CrystalSystem::Hexagonal,
        CrystalSystem::Trigonal,
        CrystalSystem::Orthorhombic,
        CrystalSystem::Monoclinic,
        CrystalSystem::Triclinic,
    ];
    for (index, system) in (0..).zip(systems) {
        assert_eq!(crystal_system_from_index(index), Some(system));
        assert_eq!(crystal_system_to_index(system), index);
    }
    assert_eq!(crystal_system_from_index(7), None);
    assert_eq!(crystal_system_from_index(-1), None);

    let characters = [
        (OpticalCharacter::Isotropic, false),
        (OpticalCharacter::UniaxialPositive, false),
        (OpticalCharacter::UniaxialNegative, false),
        (OpticalCharacter::BiaxialPositive, true),
        (OpticalCharacter::BiaxialNegative, true),
    ];
    for (index, (character, biaxial)) in (0..).zip(characters) {
        assert_eq!(optical_character_from_index(index), Some(character));
        assert_eq!(optical_character_to_index(character), index);
        assert_eq!(is_biaxial(character), biaxial);
    }
    assert_eq!(optical_character_from_index(5), None);
}
