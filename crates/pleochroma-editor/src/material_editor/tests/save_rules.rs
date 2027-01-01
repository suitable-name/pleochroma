//! What a save refuses or keeps beyond the field checks, and the sentences around it: the
//! reasons Save is unavailable, the toasts, the index the curve can have, the rays of the
//! finished material and the color of a save as rows for a base zone.

use pleochroma::optics::dispersion::DispersionModel;
use pleochroma_cut_core::{material::RayBandRows, native::dispersion_model_to_json};

use super::super::{
    DELETE_TITLE, DISCARD_TEXT, DISCARD_TITLE, LibraryMaterialRecord, OVERWRITE_TITLE,
    PICK_APPLY_HINT, SaveBlocker, SaveBlockers, TEMPLATES, TEMPLATES_NOTE, apply_template,
    delete_text, deleted_toast, index_problem, optics_message, overwrite_text, prefill,
    resolve_material_save, save_blocked_reason, saved_toast, zone_colors::swatch_rows,
};
use crate::material::{
    custom_material_name_problem, design_material_name_from_index, design_material_options,
};

const NOT_NUMBERS: &str =
    "The refractive index and the dispersion must be numbers, the dispersion not below 0.";
const ABOVE_ONE: &str = "The refractive index must be above 1.";
const TOO_LOW: &str = "This refractive index is too low for this dispersion. Raise the \
                       refractive index or lower the dispersion.";
const RAY_TOO_LOW: &str = "One ray of this material would have a refractive index of 1 or less. \
                           Raise the refractive index or use a smaller birefringence.";
const ISOTROPIC: &str = "Isotropic requires zero birefringence (\u{394}n = 0).";
const RESERVED: &str = "This name is reserved. Pick another name.";
const BUILT_IN: &str = "This is the name of a built-in material. Pick another name.";

#[test]
fn the_save_block_reasons_come_in_the_dialog_order() {
    let mut blockers = SaveBlockers::default();
    blockers.set(SaveBlocker::PatternWindowOpen, true);
    assert_eq!(
        save_blocked_reason(&blockers),
        Some("Close the Color Pattern window first."),
        "the pattern window comes before the blank name"
    );
    blockers.name = "Custom Sapphire".to_string();
    assert_eq!(
        save_blocked_reason(&blockers),
        Some("Close the Color Pattern window first.")
    );
    blockers.set(SaveBlocker::PatternWindowOpen, false);
    assert!(!blockers.has(SaveBlocker::PatternWindowOpen));
    assert_eq!(save_blocked_reason(&blockers), None);

    blockers.name = String::new();
    assert_eq!(
        save_blocked_reason(&blockers),
        Some("Give the material a name first.")
    );
    for (name, expected) in [
        ("(none)", Some(RESERVED)),
        (" (NONE) ", Some(RESERVED)),
        ("custom ri\u{2026}", Some(RESERVED)),
        ("Quartz", Some(BUILT_IN)),
        ("Custom Quartz", None),
    ] {
        blockers.name = name.to_owned();
        assert_eq!(save_blocked_reason(&blockers), expected, "{name:?}");
    }

    blockers.name = "(none)".to_owned();
    blockers.set(SaveBlocker::CurvesUnusable, true);
    assert_eq!(save_blocked_reason(&blockers), Some(RESERVED));
    blockers.set(SaveBlocker::CurvesUnusable, false);
    blockers.set(SaveBlocker::PatternWindowOpen, true);
    assert_eq!(
        save_blocked_reason(&blockers),
        Some("Close the Color Pattern window first.")
    );
    blockers.set(SaveBlocker::PatternWindowOpen, false);

    blockers.name = "Custom Quartz".to_string();
    blockers.set(SaveBlocker::CoefficientsUnusable, true);
    blockers.set(SaveBlocker::StructureRangeInverted, true);
    blockers.set(SaveBlocker::CurvesUnusable, true);
    assert_eq!(
        save_blocked_reason(&blockers),
        Some("The per-axis curves cannot be used yet. The Per-Axis Curves section says why.")
    );
    blockers.set(SaveBlocker::CurvesUnusable, false);
    assert_eq!(
        save_blocked_reason(&blockers),
        Some("The Play-of-Color section needs its longest color to be at least its shortest.")
    );
    blockers.set(SaveBlocker::StructureRangeInverted, false);
    assert_eq!(
        save_blocked_reason(&blockers),
        Some("The refractive-index coefficients cannot be used yet. The section above says why.")
    );
    blockers.set(SaveBlocker::CoefficientsUnusable, false);
    assert_eq!(save_blocked_reason(&blockers), None);
}

#[test]
fn both_name_rules_tell_the_same_cases_apart() {
    let full = |name: &str| {
        custom_material_name_problem(name).map(|sentence| {
            ["is required", "is a built-in", "is a reserved"]
                .iter()
                .position(|part| sentence.contains(part))
                .expect("a known case")
        })
    };
    let short = |name: &str| {
        let mut blockers = SaveBlockers::default();
        blockers.name.push_str(name);
        save_blocked_reason(&blockers).map(|sentence| {
            [
                "Give the material a name",
                "of a built-in",
                "name is reserved",
            ]
            .iter()
            .position(|part| sentence.contains(part))
            .expect("a known case")
        })
    };
    for name in ["", "Diamond", "(none)", "Custom RI\u{2026}", "Mine"] {
        assert_eq!(full(name), short(name), "{name:?}");
    }
    assert_eq!(full("Mine"), None);
    assert_eq!(short("Mine"), None);
}

#[test]
fn both_spellings_of_a_reserved_name_are_refused() {
    for name in ["Custom RI...", " cUsToM rI... ", "Custom RI\u{2026}", " CUSTOM RI\u{2026} "] {
        let mut blockers = SaveBlockers::default();
        blockers.name.push_str(name);
        assert_eq!(save_blocked_reason(&blockers), Some(RESERVED), "{name:?}");
        assert_eq!(
            custom_material_name_problem(name),
            Some(format!("'{}' is a reserved name. Pick another name.", name.trim()))
        );
    }
    let names = design_material_options(&[]);
    let trailing = i32::try_from(names.len() - 1).expect("a material row index");
    assert_eq!(names.last().map(String::as_str), Some("Custom RI..."));
    assert_eq!(design_material_name_from_index(trailing, &names), None);
}

#[test]
fn the_toasts_read_as_before() {
    assert_eq!(
        saved_toast("Custom Sapphire", false, false, None),
        "Saved custom material 'Custom Sapphire'"
    );
    assert_eq!(
        saved_toast("Custom Sapphire", true, false, None),
        "Overwrote custom material 'Custom Sapphire'"
    );
    assert_eq!(
        saved_toast("Custom Sapphire", false, true, None),
        "Saved and applied custom material 'Custom Sapphire'"
    );
    assert_eq!(
        saved_toast("Custom Sapphire", true, true, Some(3.5)),
        "Overwrote and applied custom material 'Custom Sapphire' (SG 3.50)"
    );
    assert_eq!(
        saved_toast("Custom Sapphire", false, false, Some(2.65)),
        "Saved custom material 'Custom Sapphire' (SG 2.65)"
    );
    assert_eq!(
        deleted_toast("Custom Sapphire"),
        "Deleted material 'Custom Sapphire'"
    );
    assert_eq!(DELETE_TITLE, "Delete Material");
    assert_eq!(
        delete_text("Custom Diamond"),
        "Permanently delete the custom material \"Custom Diamond\"? This cannot be undone. If \
         the open design uses it, the traced picture stops until you pick another material \
         in the Stone tab."
    );
    assert_eq!(OVERWRITE_TITLE, "Overwrite Material");
    assert_eq!(
        overwrite_text("Custom Diamond"),
        "A custom material named \"Custom Diamond\" already exists. Overwrite it with these \
         values? A color pattern and saved color variants it has of its own stay. Any design \
         currently using it will pick up the change."
    );
    assert_eq!(DISCARD_TITLE, "Discard Changes?");
    assert_eq!(
        DISCARD_TEXT,
        "This custom material has unsaved edits. Discard them?"
    );
    assert_eq!(
        TEMPLATES_NOTE,
        "Templates fill the optics only. Other gem data stays as entered."
    );
    assert_eq!(PICK_APPLY_HINT, "Pick a gem to start from.");
}

#[test]
fn an_index_the_curve_cannot_have_is_named() {
    for (index, dispersion, expected) in [
        (f32::NAN, 0.0, Some(NOT_NUMBERS)),
        (1.5, f32::INFINITY, Some(NOT_NUMBERS)),
        (1.5, -0.01, Some(NOT_NUMBERS)),
        (0.9, 0.0, Some(ABOVE_ONE)),
        (1.0, 0.0, Some(ABOVE_ONE)),
        (1.30, 0.21, Some(TOO_LOW)),
        (1.0005, 0.0, None),
        (1.30, 0.0, None),
        (2.417, 0.0256, None),
        (3.20, 0.210, None),
    ] {
        assert_eq!(
            index_problem(index, dispersion),
            expected,
            "{index} {dispersion}"
        );
    }
    for template in TEMPLATES {
        assert_eq!(
            index_problem(template.refractive_index, template.dispersion),
            None,
            "{}",
            template.label
        );
    }
}

#[test]
fn the_stored_index_is_the_traced_index() {
    let (mut saved, mut refused) = (0, 0);
    for step in 0_u8..=43 {
        for spread in 0_u8..=7 {
            let mut form = prefill(None).form;
            form.name = "Grid".to_owned();
            form.refractive_index = 0.05_f32.mul_add(f32::from(step), 1.05);
            form.dispersion = 0.03 * f32::from(spread);
            let case = format!("{} {}", form.refractive_index, form.dispersion);
            match index_problem(form.refractive_index, form.dispersion) {
                None => {
                    let resolved = resolve_material_save(&form, None).expect(&case);
                    let traced = resolved.material.dispersion.n_d();
                    assert!(
                        (traced - resolved.record.refractive_index).abs() < 1e-4,
                        "{case}: {traced}"
                    );
                    saved += 1;
                }
                Some(sentence) => {
                    assert_eq!(
                        resolve_material_save(&form, None).err().as_deref(),
                        Some(sentence),
                        "{case}"
                    );
                    refused += 1;
                }
            }
        }
    }
    assert!(saved > 0 && refused > 0, "{saved} saved, {refused} refused");
}

#[test]
fn a_birefringence_that_takes_a_ray_to_one_is_refused() {
    let mut form = prefill(None).form;
    form.name = "Thin".to_owned();
    form.refractive_index = 1.3;
    form.crystal_system_index = 3;
    form.optical_character_index = 2;
    form.birefringence = -0.4;
    assert_eq!(
        resolve_material_save(&form, None).err().as_deref(),
        Some(RAY_TOO_LOW)
    );
    form.birefringence = -0.2;
    resolve_material_save(&form, None).expect("both rays are above 1");
    form.dispersion_model_json = dispersion_model_to_json(&DispersionModel::Cauchy {
        a: 1.3,
        b: 0.0,
        c: 0.0,
    });
    form.birefringence = -0.4;
    assert_eq!(
        resolve_material_save(&form, None).err().as_deref(),
        Some(RAY_TOO_LOW)
    );
}

/// A stored curve that was already unused stays in the record and off the traced material,
/// so an edit that moves the main index further from it saves. Fails when the last check of
/// the rays reads the unused curve.
#[test]
fn an_edit_beside_an_unused_curve_saves_and_keeps_it() {
    // Above the main curve at the D line, which a Uniaxial (-) material cannot use.
    let curves = r#"{"e":{"kind":"cauchy","a":1.75,"b":0.004,"c":0.0}}"#;
    let record = LibraryMaterialRecord {
        name: "Rich".to_owned(),
        refractive_index: 1.76,
        dispersion: 0.014,
        birefringence: -0.008,
        optical_character: Some("UniaxialNegative".to_owned()),
        per_axis_dispersion_json: Some(curves.to_owned()),
        ..LibraryMaterialRecord::default()
    };
    let mut form = prefill(Some(&record)).form;
    form.refractive_index = 1.303;
    let resolved =
        resolve_material_save(&form, Some(&record)).expect("the curve was unused before");
    assert_eq!(
        resolved.record.refractive_index.to_bits(),
        1.303_f32.to_bits()
    );
    assert_eq!(
        resolved.record.per_axis_dispersion_json.as_deref(),
        Some(curves)
    );
    assert_eq!(resolved.material.uniaxial_extraordinary_dispersion, None);
}

#[test]
fn the_dialogs_show_the_index_problem_first() {
    assert_eq!(
        optics_message(true, 0.9, 0.0, 0, 0.01, 0.0),
        Some(ABOVE_ONE)
    );
    assert_eq!(
        optics_message(false, 0.9, 0.0, 0, 0.01, 0.0),
        Some(ISOTROPIC)
    );
    assert_eq!(
        optics_message(true, 1.5, 0.01, 0, 0.01, 0.0),
        Some(ISOTROPIC)
    );
    assert_eq!(optics_message(true, 1.5, 0.01, 0, 0.0, 0.0), None);
    assert_eq!(optics_message(false, 0.9, 0.0, 0, 0.0, 0.0), None);
}

#[test]
fn the_color_of_a_save_as_base_rows() {
    let rows = vec![[460.0, 45.0, 0.25]];
    let mut banded = prefill(None).form;
    banded.name = "Banded".to_owned();
    banded.body_bands = Some(rows.clone());
    let resolved = resolve_material_save(&banded, None).expect("the bands save");
    assert_eq!(resolved.base_rows(), Some(rows));

    let mut swatch = prefill(None).form;
    swatch.name = "Swatch".to_owned();
    swatch.color_index = 2;
    let resolved = resolve_material_save(&swatch, None).expect("the swatch saves");
    assert_eq!(
        resolved.base_rows(),
        Some(swatch_rows(resolved.record.absorption_rgb))
    );

    let mut rays = prefill(None).form;
    assert!(apply_template(6, &mut rays));
    rays.body_rays = Some(RayBandRows {
        o: vec![[460.0, 2500.0, 0.25]],
        e: vec![[540.0, 2500.0, 0.1]],
        beta: None,
    });
    let resolved = resolve_material_save(&rays, None).expect("the rays save");
    assert_eq!(resolved.base_rows(), None);
}
