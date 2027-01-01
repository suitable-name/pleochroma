//! Tests for the Per-Axis Curves section's rules: the form, the save, the seed, the readout
//! line, the Save blocker and the desktop labels.

use pleochroma_cut_core::material::{per_axis_dispersion_of_material, per_axis_dispersion_to_json};

use super::*;
use crate::material_editor::{
    LibraryMaterialRecord, apply_template, dispersion::NONE_TEXT, optics::save_blocked_reason,
    prefill, resolve_material_save,
};

fn cauchy(a: &str, b: &str) -> Vec<String> {
    let mut texts = vec![a.to_owned(), b.to_owned(), "0".to_owned()];
    texts.resize(FIELD_COUNT, String::new());
    texts
}

fn typed(on: bool) -> CurvesForm {
    CurvesForm {
        on,
        kinds: [ModelKind::Cauchy.index(); CURVES],
        // In order on the Sapphire and Tanzanite templates: the first curve lies below their
        // main curves at every traced wavelength, the second above.
        texts: [cauchy("1.65", "0.008"), cauchy("1.78", "0.006")],
    }
}

fn padded(mut texts: Vec<String>) -> Vec<String> {
    texts.resize(FIELD_COUNT, String::new());
    texts
}

#[test]
fn the_simple_mode_and_an_isotropic_material_store_no_curve() {
    assert_eq!(
        typed(false).resolve(OpticalCharacter::UniaxialNegative),
        Ok(None)
    );
    assert_eq!(typed(true).resolve(OpticalCharacter::Isotropic), Ok(None));
}

#[test]
fn a_uniaxial_material_takes_one_curve_and_a_biaxial_one_takes_two() {
    let uniaxial = typed(true)
        .resolve(OpticalCharacter::UniaxialPositive)
        .expect("usable");
    assert!(matches!(uniaxial, Some(PerAxisDispersion::Uniaxial(_))));
    let biaxial = typed(true)
        .resolve(OpticalCharacter::BiaxialNegative)
        .expect("usable");
    let Some(PerAxisDispersion::Biaxial([alpha, gamma])) = biaxial else {
        panic!("a biaxial material takes the alpha and gamma curves");
    };
    assert!(
        gamma.n_d() > alpha.n_d(),
        "the second curve is the gamma ray"
    );
}

#[test]
fn an_unusable_curve_is_refused_with_its_name() {
    let mut form = typed(true);
    form.texts[1] = vec![String::new(); FIELD_COUNT];
    assert!(
        form.resolve(OpticalCharacter::UniaxialPositive).is_ok(),
        "a uniaxial material never reads the second curve"
    );
    let refused = form
        .resolve(OpticalCharacter::BiaxialPositive)
        .expect_err("the gamma curve is empty");
    assert!(refused.contains("gamma-ray"));
}

#[test]
fn a_stored_curve_opens_in_the_curves_mode_and_saves_back_the_same_models() {
    let form = typed(true);
    let curves = form
        .resolve(OpticalCharacter::BiaxialPositive)
        .expect("usable")
        .expect("on");
    let text = per_axis_dispersion_to_json(&curves).expect("serialises");
    let reopened = CurvesForm::from_stored(Some(&text));
    assert!(reopened.on);
    assert_eq!(
        reopened.resolve(OpticalCharacter::BiaxialPositive),
        Ok(Some(curves)),
        "the reopened fields make the same curves"
    );
    assert_eq!(CurvesForm::from_stored(None), CurvesForm::default());
    assert_eq!(
        CurvesForm::from_stored(Some("nonsense")),
        CurvesForm::default()
    );
}

#[test]
fn raw_values_fill_missing_entries_with_blanks() {
    let form = CurvesForm::from_raw(1, &[ModelKind::Sellmeier1.index()], &["1.2".to_owned()]);
    assert!(form.on);
    assert_eq!(form.kinds[0], ModelKind::Sellmeier1.index());
    assert_eq!(form.kinds[1], ModelKind::Cauchy.index());
    assert_eq!(form.texts[0][0], "1.2");
    assert!(form.texts[1].iter().all(String::is_empty));
    assert!(!CurvesForm::from_raw(0, &[], &[]).on);
}

/// `curves` with the constant term of the first curve raised by 0.0005, as a cutter would
/// change one coefficient.
fn nudged(mut curves: CurvesForm) -> CurvesForm {
    let value: f32 = curves.texts[0][0].parse().expect("a number");
    curves.texts[0][0] = format!("{:.7}", value + 0.0005);
    curves
}

/// Fails when a save without a curve, or with the curves it began with, counts as a
/// changed per-axis curve, or when a changed coefficient does not.
#[test]
fn only_a_curve_the_cutter_changed_marks_the_save() {
    let mut sapphire = prefill(None).form;
    assert!(apply_template(6, &mut sapphire), "Sapphire is uniaxial");
    sapphire.name = "Tutorial curves".to_owned();
    let save = |form: &MaterialForm, stored: Option<&LibraryMaterialRecord>| {
        resolve_material_save(form, stored).expect("saves")
    };

    // Sliders only, and a typed main curve only.
    sapphire.curves = Keep::Set(CurvesForm::default());
    assert!(!save(&sapphire, None).axis_curve_changed);
    let mut main_only = sapphire.clone();
    main_only.dispersion_model_json = r#"{"kind":"cauchy","a":1.76,"b":0.004,"c":0.0}"#.to_owned();
    let main_only = save(&main_only, None);
    assert!(main_only.typed_coefficients && !main_only.axis_curve_changed);
    // An isotropic material stores no curve, whatever the fields hold.
    let mut diamond = prefill(None).form;
    assert!(apply_template(2, &mut diamond), "Diamond is isotropic");
    diamond.name = "Tutorial diamond".to_owned();
    diamond.curves = Keep::Set(typed(true));
    assert!(!save(&diamond, None).axis_curve_changed);

    // Curves switched on and saved as it was filled in.
    let seed = seeded(&sapphire);
    sapphire.curves = Keep::Set(seed.clone());
    sapphire.curves_filled = seed.clone();
    let untouched = save(&sapphire, None);
    assert!(untouched.record.per_axis_dispersion_json.is_some());
    assert!(!untouched.axis_curve_changed);

    // One coefficient changed: the save counts, and reopens on the typed number.
    let changed = nudged(seed);
    let typed_value: f32 = changed.texts[0][0].parse().expect("a number");
    sapphire.curves = Keep::Set(changed);
    let first = save(&sapphire, None);
    assert!(first.axis_curve_changed);
    let reopened = CurvesForm::from_stored(first.record.per_axis_dispersion_json.as_deref());
    let read: f32 = reopened.texts[0][0].parse().expect("a number");
    assert!((read - typed_value).abs() < 1e-6, "{read} {typed_value}");

    // Saving the stored material again changes no curve, kept or written back.
    for curves in [Keep::Stored, Keep::Set(reopened.clone())] {
        sapphire.curves = curves;
        assert!(!save(&sapphire, Some(&first.record)).axis_curve_changed);
    }
    sapphire.curves = Keep::Set(nudged(reopened));
    assert!(save(&sapphire, Some(&first.record)).axis_curve_changed);
}

/// Fails when moved numbers count as a changed curve (the fit is recomputed instead
/// of read from what filled the fields), or a ray the material uses is not compared.
#[test]
fn the_save_compares_each_used_ray_with_what_filled_its_field() {
    let changed = |form: &MaterialForm| {
        resolve_material_save(form, None)
            .expect("saves")
            .axis_curve_changed
    };
    // 6 is Sapphire (uniaxial), 9 is Tanzanite (biaxial).
    for template in [6, 9] {
        let mut form = prefill(None).form;
        assert!(apply_template(template, &mut form));
        form.name = "Tutorial curves".to_owned();
        let seed = seeded(&form);
        form.curves_filled = seed.clone();
        form.curves = Keep::Set(seed.clone());
        // Small moves: the curves that fill the fields stay in order around the main curve.
        form.refractive_index += 0.002;
        form.dispersion += 0.0002;
        form.birefringence += 0.0005;
        assert_ne!(seeded(&form), seed, "the fit of the new numbers differs");
        assert!(!changed(&form), "template {template}: untouched fields");
        form.curves = Keep::Set(nudged(seed.clone()));
        assert!(changed(&form), "template {template}: one coefficient");

        // The second ray counts for a biaxial material only.
        let mut second = seed.clone();
        second.texts[1] = cauchy("1.9", "0.004");
        form.curves = Keep::Set(second);
        assert_eq!(changed(&form), template == 9, "template {template}");

        // Another model for the first ray.
        let mut other_model = seed;
        other_model.kinds[0] = ModelKind::Sellmeier1.index();
        other_model.texts[0] = padded(vec!["1.7".to_owned(), "0.01".to_owned()]);
        form.curves = Keep::Set(other_model);
        assert!(changed(&form), "template {template}: another model");
    }
}

#[test]
fn a_uniaxial_save_stores_the_extraordinary_curve() {
    let mut form = prefill(None).form;
    assert!(apply_template(6, &mut form), "Sapphire is uniaxial");
    form.curves = Keep::Set(typed(true));
    let resolved = resolve_material_save(&form, None).expect("the curve saves");
    let text = resolved
        .record
        .per_axis_dispersion_json
        .clone()
        .expect("the extraordinary curve is stored");
    let parsed = per_axis_dispersion_from_json(&text).expect("the stored text parses");
    assert!(
        matches!(parsed, PerAxisDispersion::Uniaxial(_)),
        "a uniaxial material stores one extraordinary-ray curve: {text}"
    );
    assert!(
        resolved
            .material
            .uniaxial_extraordinary_dispersion
            .is_some(),
        "the saved material traces the extraordinary curve"
    );
    assert_eq!(
        per_axis_dispersion_of_material(&resolved.material),
        Some(parsed),
        "the live material carries exactly the stored curve"
    );
}

#[test]
fn a_biaxial_save_stores_both_curves() {
    let mut form = prefill(None).form;
    assert!(apply_template(9, &mut form), "Tanzanite is biaxial");
    form.curves = Keep::Set(typed(true));
    let resolved = resolve_material_save(&form, None).expect("both curves save");
    let text = resolved
        .record
        .per_axis_dispersion_json
        .as_deref()
        .expect("the curves are stored");
    let parsed = per_axis_dispersion_from_json(text).expect("the stored text parses");
    let PerAxisDispersion::Biaxial([alpha, gamma]) = parsed else {
        panic!("a biaxial material stores the alpha and gamma curves: {text}");
    };
    assert!(alpha.n_d() < gamma.n_d(), "alpha is the lowest ray");
}

#[test]
fn a_hidden_curves_section_keeps_the_stored_curves() {
    // Gamma before alpha: re-serialising the form would rewrite the text in its own key
    // order, so equal bytes prove the stored column was kept as it was.
    let stored_text = r#"{"gamma":{"kind":"cauchy","a":1.703,"b":0.008,"c":0.0},"alpha":{"kind":"cauchy","a":1.689,"b":0.007,"c":0.0}}"#.to_string();
    let stored = LibraryMaterialRecord {
        name: "Custom Tanzanite".to_string(),
        refractive_index: 1.691,
        dispersion: 0.0174,
        birefringence: 0.013,
        crystal_system: Some("Orthorhombic".to_string()),
        optical_character: Some("BiaxialPositive".to_string()),
        biaxial_delta_beta_alpha: Some(0.0070),
        per_axis_dispersion_json: Some(stored_text.clone()),
        ..LibraryMaterialRecord::default()
    };
    let form = prefill(Some(&stored)).form;
    assert_eq!(form.curves, Keep::Stored);
    let resolved = resolve_material_save(&form, Some(&stored)).expect("the stored curves resolve");
    assert_eq!(
        resolved.record.per_axis_dispersion_json,
        Some(stored_text),
        "a section that is not drawn keeps the stored text byte for byte"
    );
}

#[test]
fn a_save_refuses_an_unusable_curve_with_its_sentence() {
    let mut form = prefill(None).form;
    assert!(apply_template(9, &mut form), "Tanzanite is biaxial");
    let mut curves = typed(true);
    curves.texts[1] = vec![String::new(); FIELD_COUNT];
    form.curves = Keep::Set(curves);
    assert_eq!(
        resolve_material_save(&form, None).err(),
        Some(
            "The gamma-ray curve cannot be used. Check the Per-Axis Curves section and try again."
                .to_string()
        )
    );
}

/// Curves that cross or lie in the wrong order are refused with the two rays and a wavelength,
/// instead of being stored and then not traced. Fails when the save accepts them.
#[test]
fn a_save_refuses_curves_in_the_wrong_order() {
    let refusal = |template: usize, texts: [Vec<String>; CURVES]| {
        let mut form = prefill(None).form;
        assert!(apply_template(template, &mut form));
        form.curves = Keep::Set(CurvesForm {
            texts,
            ..typed(true)
        });
        resolve_material_save(&form, None).err()
    };
    // Sapphire is uniaxial negative: its extraordinary ray lies below the ordinary one.
    assert_eq!(
        refusal(6, [cauchy("1.80", "0.006"), cauchy("1.78", "0.006")]),
        Some(
            "At 380 nm the extraordinary-ray index is not below the ordinary-ray index. Check \
             the Per-Axis Curves section and try again."
                .to_string()
        )
    );
    // Tanzanite is biaxial: an alpha curve above the main (beta) curve.
    assert_eq!(
        refusal(9, [cauchy("1.75", "0.008"), cauchy("1.78", "0.006")]),
        Some(
            "At 380 nm the alpha-ray index is not below the beta-ray index. Check the \
             Per-Axis Curves section and try again."
                .to_string()
        )
    );
}

/// Kept curves that an edit of the main index breaks are refused; kept curves that were not
/// usable before the edit do not block it.
#[test]
fn an_edit_that_breaks_the_kept_curves_is_refused() {
    let mut form = prefill(None).form;
    assert!(apply_template(6, &mut form), "Sapphire is uniaxial");
    form.curves = Keep::Set(typed(true));
    let stored = resolve_material_save(&form, None).expect("saves").record;
    let mut edit = prefill(Some(&stored)).form;
    assert_eq!(edit.curves, Keep::Stored);
    edit.refractive_index = 1.5;
    let refused = resolve_material_save(&edit, Some(&stored)).expect_err("the curves break");
    assert!(refused.contains("extraordinary-ray"), "{refused}");
}

#[test]
fn an_unusable_curve_turns_the_curves_blocker_on_and_a_usable_one_turns_it_off() {
    let mut blockers = SaveBlockers::default();
    blockers.name = "Custom Curves".to_string();
    set_save_blocker(&Keep::Set(typed(true)), 3, &mut blockers);
    assert!(!blockers.has(SaveBlocker::CurvesUnusable));
    assert_eq!(save_blocked_reason(&blockers), None);

    let mut broken = typed(true);
    broken.texts[1] = vec![String::new(); FIELD_COUNT];
    set_save_blocker(&Keep::Set(broken.clone()), 3, &mut blockers);
    assert!(blockers.has(SaveBlocker::CurvesUnusable));
    assert_eq!(
        save_blocked_reason(&blockers),
        Some("The per-axis curves cannot be used yet. The Per-Axis Curves section says why.")
    );
    set_save_blocker(&Keep::Set(broken.clone()), 1, &mut blockers);
    assert!(
        !blockers.has(SaveBlocker::CurvesUnusable),
        "a uniaxial material never reads the gamma curve"
    );
    set_save_blocker(&Keep::Set(broken), 0, &mut blockers);
    assert!(
        !blockers.has(SaveBlocker::CurvesUnusable),
        "an isotropic material stores no curve"
    );
    set_save_blocker(&Keep::Set(typed(false)), 3, &mut blockers);
    assert!(
        !blockers.has(SaveBlocker::CurvesUnusable),
        "the Simple mode stores no curve"
    );
    set_save_blocker(&Keep::Stored, 3, &mut blockers);
    assert!(
        !blockers.has(SaveBlocker::CurvesUnusable),
        "kept stored curves never block a save"
    );
}

#[test]
fn an_isotropic_material_hides_the_curves_and_stores_none() {
    let mut form = prefill(None).form;
    form.name = "Curveless".to_string();
    form.curves = Keep::Set(typed(true));
    let Keep::Set(curves) = &form.curves else {
        panic!("the form carries its curves");
    };
    assert_eq!(curves.resolve(OpticalCharacter::Isotropic), Ok(None));
    let resolved = resolve_material_save(&form, None).expect("an isotropic material saves");
    assert_eq!(resolved.record.per_axis_dispersion_json, None);
    let Keep::Set(kept) = &form.curves else {
        panic!("the form still carries its curves");
    };
    assert_eq!(kept, &typed(true), "the typed curves stay in the form");
}

#[test]
fn changing_the_optical_character_keeps_the_typed_curves() {
    let mut form = prefill(None).form;
    assert!(apply_template(6, &mut form), "Sapphire is uniaxial");
    form.curves = Keep::Set(typed(true));
    let uniaxial = resolve_material_save(&form, None).expect("the uniaxial save resolves");
    assert!(matches!(
        uniaxial
            .record
            .per_axis_dispersion_json
            .as_deref()
            .and_then(per_axis_dispersion_from_json),
        Some(PerAxisDispersion::Uniaxial(_))
    ));

    form.crystal_system_index = 4;
    form.optical_character_index = 3;
    form.birefringence = 0.013;
    form.biaxial_delta_beta_alpha = 0.0070;
    let biaxial = resolve_material_save(&form, None).expect("the biaxial save resolves");
    assert!(matches!(
        biaxial
            .record
            .per_axis_dispersion_json
            .as_deref()
            .and_then(per_axis_dispersion_from_json),
        Some(PerAxisDispersion::Biaxial(_))
    ));
    let Keep::Set(kept) = &form.curves else {
        panic!("the form still carries its curves");
    };
    assert_eq!(kept, &typed(true), "a character change erases no curve");
}

#[test]
fn the_seed_starts_each_curve_from_the_dialogs_numbers() {
    let mut uniaxial = prefill(None).form;
    assert!(apply_template(6, &mut uniaxial), "Sapphire");
    let seed = seeded(&uniaxial);
    assert!(seed.on);
    assert_eq!(seed.kinds, [ModelKind::Cauchy.index(); CURVES]);
    assert_eq!(
        seed.texts[0],
        padded(cauchy_seed_texts(1.768_f32 - 0.008_f32, 0.0106_f32)),
        "the extraordinary curve starts at the main index plus the birefringence"
    );
    assert!(
        seed.texts[1].iter().all(String::is_empty),
        "a uniaxial material seeds one curve"
    );

    let mut biaxial = prefill(None).form;
    assert!(apply_template(9, &mut biaxial), "Tanzanite");
    let seed = seeded(&biaxial);
    let alpha = 1.691_f32 - 0.0070_f32;
    assert_eq!(
        seed.texts[0],
        padded(cauchy_seed_texts(alpha, 0.0174_f32)),
        "the alpha curve starts at the main index minus delta"
    );
    assert_eq!(
        seed.texts[1],
        padded(cauchy_seed_texts(alpha + 0.013_f32, 0.0174_f32)),
        "the gamma curve starts at alpha plus the birefringence"
    );

    let isotropic = prefill(None).form;
    let seed = seeded(&isotropic);
    assert_eq!(
        seed.texts[0],
        padded(cauchy_seed_texts(2.417_f32, 0.0256_f32)),
        "with zero birefringence the seed is the main index"
    );
}

#[test]
fn the_readout_line_is_the_drawn_line() {
    let texts = cauchy("1.7", "0.006");
    let model = DispersionModel::Cauchy {
        a: 1.7,
        b: 0.006,
        c: 0.0,
    };
    let abbe = model
        .abbe_number()
        .expect("a Cauchy curve has an Abbe number");
    let line = readout_line(ModelKind::Cauchy.index(), &texts);
    assert_eq!(
        line,
        format!(
            "nd {:.4}   \u{394}nF\u{2212}C {:.4}   Abbe Number {abbe:.1}",
            model.n_d(),
            model.delta_f_c()
        ),
        "the drawn line shows the Dispersion section's readout, to four decimal places"
    );
    let blank = vec![String::new(); FIELD_COUNT];
    assert_eq!(
        readout_line(ModelKind::Cauchy.index(), &blank),
        format!("nd {NONE_TEXT}   \u{394}nF\u{2212}C {NONE_TEXT}   Abbe Number {NONE_TEXT}")
    );
    assert_eq!(
        readout_line(-1, &texts),
        line,
        "a combo index outside the model combo reads as Cauchy"
    );
}

/// Untouched curves, readable or not, are kept as stored; an
/// edited, switched-off or no longer fitting section is written from the controls. Fails when
/// a dialog rewrites a column nobody touched.
#[test]
fn only_a_touched_or_misfit_section_replaces_the_stored_curves() {
    let stored = r#"{ "e": {"kind":"cauchy","a":1.76,"b":0.008,"c":0.0} }"#;
    let shown = CurvesForm::from_stored(Some(stored)).padded();
    let uniaxial = OpticalCharacter::UniaxialPositive;
    assert_eq!(
        curves_keep(shown.clone(), Some(stored), uniaxial),
        Keep::Stored
    );
    let changed = nudged(shown.clone());
    assert_eq!(
        curves_keep(changed.clone(), Some(stored), uniaxial),
        Keep::Set(changed)
    );
    let off = CurvesForm {
        on: false,
        ..shown.clone()
    };
    assert_eq!(
        curves_keep(off.clone(), Some(stored), uniaxial),
        Keep::Set(off)
    );
    assert_eq!(
        curves_keep(shown.clone(), Some(stored), OpticalCharacter::Isotropic),
        Keep::Set(shown)
    );
    let newer = r#"{"e":{"kind":"spline"}}"#;
    assert_eq!(
        curves_keep(CurvesForm::default(), Some(newer), uniaxial),
        Keep::Stored
    );
}

#[test]
fn the_curve_texts_both_dialogs_draw_are_fixed() {
    assert_eq!(
        CURVE_FOR_LABELS,
        ["Alpha Ray (Lowest Index)", "Gamma Ray (Highest Index)"]
    );
    assert_eq!(EXTRAORDINARY_RAY, "Extraordinary Ray");
    assert_eq!(
        BIAXIAL_NOTE,
        "A biaxial stone needs both the alpha and the gamma curve. Pick the other one with Curve For."
    );
}
