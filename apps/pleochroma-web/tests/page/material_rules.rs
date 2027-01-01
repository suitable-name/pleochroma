//! The browser dialog against the rules it shares with the desktop: templates and refusals,
//! hidden columns, typed glass coefficients and the per-axis curves by ray.

use pleochroma::optics::dispersion::DispersionModel;
use pleochroma_cut_core::material::{PerAxisDispersion, per_axis_dispersion_from_json};
use pleochroma_editor::{
    material_editor::dispersion::cauchy_seed_texts, material_reference::text::SEARCH_PLACEHOLDER,
};
use pleochroma_web::{
    AppModel, MaterialEditorModel, MaterialReferenceModel, PerAxisCurvesModel, PreferencesModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold},
    },
};
use pleochroma_web_core::custom_material_store::{StoredCustomMaterial, encode};
use slint::{ComponentHandle, Model};

use crate::{
    designs::center_points,
    material_editor::{
        MATERIALS, editor_open, material, open_editor, open_stage, pick_material, press_button,
        put_raw, raw, rename, said, stored, undo_steps,
    },
    material_editor_curves::{label_starting, pick_template},
    material_editor_zones::patterned,
};

/// The sentence for a biaxial difference that no biaxial stone has.
const DELTA: &str = "n\u{3b2} \u{2212} n\u{3b1} must be above 0 and at most the birefringence. \
                     If it is 0, the stone has one optic axis: choose Uniaxial (+).";

/// The template list's entries of the gems the tests pick.
const QUARTZ: usize = 4;
const RUBY: usize = 5;
const TANZANITE: usize = 9;
const TOPAZ: usize = 10;

/// Opens the center-point design in the Advanced interface with a window for the dialog.
fn advanced_stage(page: &Page) {
    page.ui()
        .global::<PreferencesModel>()
        .set_simple_mode(false);
    open_stage(page, &center_points(41.0));
}

fn editor(page: &Page) -> MaterialEditorModel<'_> {
    page.ui().global::<MaterialEditorModel>()
}

/// Focuses the slider whose label starts with `label`, puts it on its minimum and steps it
/// up `steps` times.
fn step_slider(page: &Page, label: &str, steps: usize) {
    page.click_control(&label_starting(page, label));
    page.press("Home");
    for _ in 0..steps {
        page.press("Right");
    }
}

/// Saves over the material of the same name and confirms.
fn overwrite(page: &Page) {
    press_button(page, "save-button");
    page.press("Return");
}

/// The templates come in the shared order, and a template saved
/// unchanged holds the gem's figures and reopens identically. Fails when the browser fills
/// the form with other values or a reopen drops a column.
#[test]
fn ordered_templates_save_and_reopen_identically() {
    Browser::new().page(|page| {
        advanced_stage(page);
        open_editor(page);
        let labels: Vec<String> = editor(page)
            .get_template_options()
            .iter()
            .map(String::from)
            .collect();
        assert_eq!(
            labels,
            [
                "Custom",
                "Cubic Zirconia",
                "Diamond",
                "Emerald",
                "Quartz",
                "Ruby",
                "Sapphire",
                "Spinel",
                "Synthetic Moissanite",
                "Tanzanite",
                "Topaz",
                "Zircon",
            ]
        );
        pick_template(page, TANZANITE);
        rename(page, "New Tanzanite");
        press_button(page, "save-button");
        let first = stored(page, "New Tanzanite").expect("stored").record;
        assert!((first.refractive_index - 1.691).abs() < 1e-6);
        assert!((first.birefringence - 0.013).abs() < 1e-6);
        assert!((first.biaxial_delta_beta_alpha.expect("biaxial") - 0.007).abs() < 1e-6);
        assert_eq!(first.optical_character.as_deref(), Some("BiaxialPositive"));

        pick_material(page, "New Tanzanite");
        open_editor(page);
        overwrite(page);
        assert!(!editor_open(page));
        assert_eq!(stored(page, "New Tanzanite").expect("kept").record, first);
    });
}

/// An impossible biaxial delta disables both save buttons with
/// the shared sentence, a refused name comes first, and nothing is written or applied; a
/// valid delta then saves. Fails when the browser orders the reasons otherwise or a refused
/// press writes.
#[test]
fn refusals_come_in_order_and_write_nothing() {
    const BIREFRINGENCE: &str = "Birefringence (\u{394}n = n\u{3b3} \u{2212} n\u{3b1}): ";
    Browser::new().page(|page| {
        advanced_stage(page);
        open_editor(page);
        pick_template(page, TANZANITE);
        rename(page, "Bad Delta");
        // -0.05 plus 55 steps of 0.001: 0.005, below the delta of 0.007.
        step_slider(page, BIREFRINGENCE, 55);
        assert_eq!(editor(page).get_block_reason().as_str(), DELTA);
        assert!(page.has(DELTA), "the sentence is on screen");

        rename(page, "Diamond");
        assert_eq!(
            editor(page).get_block_reason().as_str(),
            "This is the name of a built-in material. Pick another name."
        );
        page.click_control("Material Name");
        page.press("Ctrl+A");
        page.press("Backspace");
        assert_eq!(
            editor(page).get_block_reason().as_str(),
            "Give the material a name first."
        );
        rename(page, "Bad Delta");
        assert_eq!(editor(page).get_block_reason().as_str(), DELTA);

        assert!(!editor(page).get_can_save());
        press_button(page, "save-button");
        press_button(page, "apply-button");
        page.press("Return");
        editor(page).invoke_save_apply();
        page.settle();
        assert_eq!(raw(page, "Bad Delta"), None);
        assert_eq!(page.app().custom_records.len(), 0);
        assert_eq!(undo_steps(page), 0);
        assert!(editor_open(page));

        // Control: 0.010 is above the delta.
        step_slider(page, BIREFRINGENCE, 60);
        assert_eq!(editor(page).get_block_reason().as_str(), "");
        press_button(page, "save-button");
        let saved = stored(page, "Bad Delta").expect("stored").record;
        assert!((saved.birefringence - 0.010).abs() < 1e-5);
        assert!((saved.biaxial_delta_beta_alpha.expect("biaxial") - 0.007).abs() < 1e-6);
    });
}

/// A stored material's columns the browser dialog does not draw
/// (families, structure, gem data, gravity, default axis, untouched curves) survive an edit
/// of what it does draw. Fails when a hidden column is cleared or rewritten.
#[test]
fn hidden_columns_survive_an_edit() {
    let mut held = material("Rich", 1.76);
    held.record.birefringence = -0.008;
    held.record.optical_character = Some("UniaxialNegative".to_owned());
    held.record.crystal_system = Some("Trigonal".to_owned());
    held.record.specific_gravity = Some(4.0);
    held.record.c_axis_tilt_deg = Some(30.0);
    held.record.c_axis_azimuth_deg = Some(40.0);
    held.record.inclusion_families_json = Some(r#"{"kept":"families"}"#.to_owned());
    held.record.structure_json = Some(r#"{"kept":"structure"}"#.to_owned());
    held.record.gem_data_json = Some(r#"{"kept":"gem data"}"#.to_owned());
    held.record.per_axis_dispersion_json =
        Some(r#"{"e":{"kind":"cauchy","a":1.75,"b":0.004,"c":0.0}}"#.to_owned());
    let mut browser = Browser::new();
    browser.page(|_| put_raw("Rich", &encode(&held)));
    browser.page(|page| {
        advanced_stage(page);
        pick_material(page, "Rich");
        open_editor(page);
        page.click_control("Blue body color");
        // The slider's minimum 1.30 plus three steps of 0.001.
        step_slider(page, "Refractive Index (nd): ", 3);
        overwrite(page);

        let saved = stored(page, "Rich").expect("stored").record;
        assert!(
            (saved.refractive_index - 1.303).abs() < 1e-5,
            "stored index {}, messages {:?}",
            saved.refractive_index,
            page.toasts()
        );
        assert_ne!(saved.absorption_rgb, held.record.absorption_rgb);
        let before = &held.record;
        assert_eq!(
            saved.inclusion_families_json,
            before.inclusion_families_json
        );
        assert_eq!(saved.structure_json, before.structure_json);
        assert_eq!(saved.gem_data_json, before.gem_data_json);
        assert_eq!(
            saved.per_axis_dispersion_json,
            before.per_axis_dispersion_json
        );
        assert_eq!(saved.crystal_system, before.crystal_system);
        assert_eq!(saved.specific_gravity, Some(4.0));
        assert_eq!(saved.c_axis_tilt_deg, Some(30.0));
        assert_eq!(saved.c_axis_azimuth_deg, Some(40.0));
    });
}

/// A database that refuses the commit is reported in the save
/// sentence of both dialogs, nothing is stored and the dialog stays; the next press saves.
/// Fails when the browser shows the bare reason.
#[test]
fn a_failed_commit_reads_as_the_shared_sentence() {
    Browser::new().page(|page| {
        advanced_stage(page);
        open_editor(page);
        rename(page, "Mine");
        page.storage().fail_next(
            Fault::Commit(MATERIALS.to_owned()),
            "QuotaExceededError: the storage is full",
        );
        press_button(page, "save-button");
        let toasts = page.toasts();
        assert!(
            toasts.iter().any(|toast| toast.kind == "error"
                && toast.message.starts_with("Could not save 'Mine': ")
                && toast.message.contains("QuotaExceededError")),
            "{:?}",
            toasts
                .iter()
                .map(|toast| toast.message.as_str())
                .collect::<Vec<_>>()
        );
        assert_eq!(raw(page, "Mine"), None);
        assert!(editor_open(page));

        press_button(page, "save-button");
        assert!(stored(page, "Mine").is_some(), "control");
    });
}

/// A uniaxial material with a Color Pattern and every column the browser dialog does not
/// draw, of the specific gravity `gravity`.
fn rich(name: &str, gravity: f32) -> StoredCustomMaterial {
    let mut held = patterned(name, 550.0);
    held.record.birefringence = -0.008;
    held.record.optical_character = Some("UniaxialNegative".to_owned());
    held.record.crystal_system = Some("Trigonal".to_owned());
    held.record.specific_gravity = Some(gravity);
    held.record.c_axis_tilt_deg = Some(30.0);
    held.record.c_axis_azimuth_deg = Some(40.0);
    held.record.inclusion_families_json = Some(r#"{"kept":"families"}"#.to_owned());
    held.record.structure_json = Some(r#"{"kept":"structure"}"#.to_owned());
    held.record.gem_data_json = Some(r#"{"kept":"gem data"}"#.to_owned());
    held
}

/// A stored specific gravity above 30, for which the browser
/// dialog has no field, is announced before the press and does not block it; the save removes
/// it and keeps everything else, and the note goes once it is gone. Fails when Save is
/// refused or disabled, or the save drops anything else.
#[test]
fn an_unusable_stored_gravity_is_announced_and_removed() {
    const NOTE: &str =
        "This material's stored specific gravity (40) is not usable. Saving removes it.";
    let held = rich("Heavy", 40.0);
    let mut browser = Browser::new();
    browser.page(|_| put_raw("Heavy", &encode(&held)));
    browser.page(|page| {
        advanced_stage(page);
        pick_material(page, "Heavy");
        open_editor(page);
        assert_eq!(editor(page).get_save_note().as_str(), NOTE);
        assert!(page.has(NOTE), "the note is on screen");
        assert_eq!(editor(page).get_block_reason().as_str(), "");
        assert!(editor(page).get_can_save());

        // An edit made while the write is held keeps the dialog open on the saved record.
        page.storage().hold(Hold::Commits(MATERIALS.to_owned()));
        press_button(page, "save-button");
        page.press("Return");
        page.click_control("Blue body color");
        page.storage().release_all();

        let saved = stored(page, "Heavy").expect("stored");
        let mut expected = held.record.clone();
        expected.specific_gravity = None;
        assert_eq!(saved.record, expected);
        assert_eq!(saved.pattern_json, held.pattern_json);
        assert_eq!(saved.zoning_json, held.zoning_json);
        assert!(editor_open(page));
        assert_eq!(editor(page).get_save_note().as_str(), "", "it is gone");
    });
}

/// The specific gravity and default axis another tab stored are
/// what a second, confirmed save writes; the dialog draws neither. Fails when the save
/// writes the values the dialog opened with.
#[test]
fn undrawn_values_follow_the_library() {
    let mine = rich("Shared", 3.5);
    let mut theirs = mine.clone();
    theirs.record.specific_gravity = Some(4.0);
    theirs.record.c_axis_tilt_deg = Some(50.0);
    theirs.record.c_axis_azimuth_deg = Some(60.0);
    let mut browser = Browser::new();
    browser.page(|_| put_raw("Shared", &encode(&mine)));
    browser.page(|page| {
        advanced_stage(page);
        pick_material(page, "Shared");
        open_editor(page);
        put_raw("Shared", &encode(&theirs));
        overwrite(page);
        assert_eq!(raw(page, "Shared"), Some(encode(&theirs)), "refused");

        overwrite(page);
        let saved = stored(page, "Shared").expect("stored").record;
        assert_eq!(saved.specific_gravity, Some(4.0));
        assert_eq!(saved.c_axis_tilt_deg, Some(50.0));
        assert_eq!(saved.c_axis_azimuth_deg, Some(60.0));
    });
}

/// A stored biaxial stone without the spread of its two lower indices has no details page: the
/// table stays, or the page of the material shown before, and a warning says why.
#[test]
fn a_biaxial_stone_without_a_spread_keeps_the_table() {
    const WHY: &str = "'Flat Biaxial' has no details: it is recorded as biaxial, but n\u{3b2} \
                       \u{2212} n\u{3b1} is missing. Set it in the Material Editor.";
    let mut held = material("Flat Biaxial", 1.66);
    held.record.birefringence = 0.013;
    held.record.optical_character = Some("BiaxialPositive".to_owned());
    held.record.crystal_system = Some("Orthorhombic".to_owned());
    held.record.biaxial_delta_beta_alpha = None;
    let mut browser = Browser::new();
    browser.page(|_| put_raw("Flat Biaxial", &encode(&held)));
    browser.page(|page| {
        advanced_stage(page);
        let reference = page.ui().global::<MaterialReferenceModel>();
        reference.invoke_open();
        page.settle();
        let row_of = |name: &str| {
            let row = reference
                .get_rows()
                .iter()
                .position(|row| row.name == name)
                .unwrap_or_else(|| panic!("the table has no {name:?}"));
            i32::try_from(row).expect("a row")
        };

        reference.invoke_row_opened(row_of("Flat Biaxial"));
        page.settle();
        assert_eq!(reference.get_page(), 0);
        assert!(said(page, "warning", WHY));

        reference.invoke_row_opened(row_of("Topaz"));
        page.settle();
        assert_eq!(reference.get_page(), 1);
        assert_eq!(reference.get_detail_name(), "Topaz");
        reference.invoke_variant_selected(1);
        page.settle();
        assert_eq!(reference.get_page(), 1);

        // The harness records a repeated message only once, so the toast is read itself.
        let app = page.ui().global::<AppModel>();
        app.set_toast_visible(false);
        app.set_message("".into());
        reference.invoke_open_for("Flat Biaxial".into());
        page.settle();
        assert_eq!(reference.get_detail_name(), "Topaz");
        assert_eq!(reference.get_selected(), row_of("Topaz"));
        assert!(app.get_toast_visible(), "it says why again");
        assert_eq!(app.get_message(), WHY);
        assert_eq!(app.get_message_kind(), "warning");
    });
}

/// The search field of the Material Reference shows the placeholder the desktop shows.
#[test]
fn the_material_search_shows_the_shared_placeholder() {
    Browser::new().page(|page| {
        let reference = page.ui().global::<MaterialReferenceModel>();
        assert_eq!(
            reference.get_search_placeholder().as_str(),
            SEARCH_PLACEHOLDER
        );
    });
}

/// Types `text` over the field labelled `field`.
fn type_over(page: &Page, field: &str, text: &str) {
    page.click_control(field);
    page.press("Ctrl+A");
    if text.is_empty() {
        page.press("Backspace");
    } else {
        page.type_text(text);
    }
}

/// Steps the combo labelled `combo` with the arrow key `key`, `steps` times.
pub fn step_combo(page: &Page, combo: &str, key: &str, steps: usize) {
    page.click_control(combo);
    for _ in 0..steps {
        page.press(key);
    }
    page.press("Escape");
}

/// The published N-BK7 Sellmeier coefficients, by the field each is typed into.
const BK7: [(&str, &str); 6] = [
    ("Coefficient B1", "1.03961212"),
    ("Coefficient B2", "0.231792344"),
    ("Coefficient B3", "1.01046945"),
    ("Coefficient C1 (\u{b5}m\u{b2})", "0.00600069867"),
    ("Coefficient C2 (\u{b5}m\u{b2})", "0.0200179144"),
    ("Coefficient C3 (\u{b5}m\u{b2})", "103.560653"),
];

/// `n` of N-BK7 at `wavelength_um`, computed here from the Sellmeier equation.
fn bk7_index(wavelength_um: f64) -> f64 {
    let squared = wavelength_um * wavelength_um;
    let terms = [
        (1.039_612_12, 0.006_000_698_67),
        (0.231_792_344, 0.020_017_914_4),
        (1.010_469_45, 103.560_653),
    ];
    let sum: f64 = terms.iter().map(|(b, c)| b * squared / (squared - c)).sum();
    (1.0 + sum).sqrt()
}

/// Published coefficients typed into the browser fields give the
/// reference index and spread under the exact labels; a trailing character, blank fields and
/// a model switch leave no value behind; a Cauchy glass still works. Fails when the
/// coefficient order changes on the way to the model or a readout survives its fields.
#[test]
fn typed_glass_coefficients_give_the_reference_readout() {
    const NO_VALUE: &str = "\u{2014}";
    Browser::new().page(|page| {
        advanced_stage(page);
        open_editor(page);
        rename(page, "My BK7");
        page.click_control("Coefficients");
        step_combo(page, "Dispersion Model", "Up", 1);
        let model = editor(page);
        let kinds: Vec<String> = model
            .get_disp_kind_options()
            .iter()
            .map(String::from)
            .collect();
        assert_eq!(kinds, ["Sellmeier, 1 Term", "Sellmeier, 3 Terms", "Cauchy"]);
        assert!(page.has(
            "n\u{b2} = 1 + B1\u{b7}\u{3bb}\u{b2}/(\u{3bb}\u{b2} \u{2212} C1) + \
             B2\u{b7}\u{3bb}\u{b2}/(\u{3bb}\u{b2} \u{2212} C2) + \
             B3\u{b7}\u{3bb}\u{b2}/(\u{3bb}\u{b2} \u{2212} C3), with the wavelength \u{3bb} \
             in \u{b5}m."
        ));
        for (field, value) in BK7 {
            type_over(page, field, value);
        }
        // The editor's lines: D 589.3 nm, F 486.1 nm, C 656.3 nm.
        let index = bk7_index(0.5893);
        let spread = bk7_index(0.4861) - bk7_index(0.6563);
        assert_eq!(model.get_disp_n_d().as_str(), "1.5167");
        assert_eq!(model.get_disp_n_d().as_str(), format!("{index:.4}"));
        assert_eq!(model.get_disp_delta().as_str(), "0.0081");
        assert_eq!(model.get_disp_delta().as_str(), format!("{spread:.4}"));

        let (c1, c1_value) = BK7[3];
        type_over(page, c1, "0.006x");
        assert_eq!(
            model
                .get_disp_field_errors()
                .row_data(3)
                .expect("C1")
                .as_str(),
            "'0.006x' is not a number. Use digits and a decimal point, for example 0.0042."
        );
        assert_eq!(model.get_disp_n_d().as_str(), NO_VALUE);
        assert_eq!(model.get_disp_delta().as_str(), NO_VALUE);
        assert_eq!(model.get_disp_curve().as_str(), "");
        assert_eq!(
            model.get_block_reason().as_str(),
            "The refractive-index coefficients cannot be used yet. The section above says why."
        );
        press_button(page, "save-button");
        assert_eq!(raw(page, "My BK7"), None);
        type_over(page, c1, c1_value);

        press_button(page, "save-button");
        let saved = stored(page, "My BK7").expect("stored").record;
        assert!(saved.dispersion_model_json.is_some());
        assert!((f64::from(saved.refractive_index) - index).abs() < 1e-5);
        assert!((f64::from(saved.dispersion) - spread).abs() < 1e-5);

        open_editor(page);
        rename(page, "My Cauchy");
        page.click_control("Coefficients");
        let seeded = page.value_of("Coefficient A");
        assert_ne!(seeded, "");
        step_combo(page, "Dispersion Model", "Up", 1);
        assert_eq!(editor(page).get_disp_t0().as_str(), "");
        step_combo(page, "Dispersion Model", "Down", 1);
        assert_eq!(page.value_of("Coefficient A"), seeded);
        a_blank_cauchy_model_takes_a_typed_glass(page);
    });
}

/// The labels of the three Cauchy fields.
const CAUCHY_FIELDS: [&str; 3] = [
    "Coefficient A",
    "Coefficient B (\u{b5}m\u{b2})",
    "Coefficient C (\u{b5}m\u{2074})",
];

/// Blanks the three Cauchy fields.
fn blank_cauchy_fields(page: &Page) {
    for field in CAUCHY_FIELDS {
        type_over(page, field, "");
    }
}

/// Each model of the browser keeps its own numbers, a new seed forgets what the other models
/// kept, and the list of a ray curve keeps its numbers too.
#[test]
fn the_browser_keeps_and_forgets_the_numbers_as_the_desktop_does() {
    Browser::new().page(|page| {
        advanced_stage(page);
        open_editor(page);
        page.click_control("Coefficients");
        step_combo(page, "Dispersion Model", "Up", 1);
        type_over(page, "Coefficient B1", "1");
        step_combo(page, "Dispersion Model", "Down", 1);
        blank_cauchy_fields(page);
        page.click_control("Simple");
        page.click_control("Coefficients");
        assert!(!page.value_of("Coefficient A").is_empty(), "the seed");
        step_combo(page, "Dispersion Model", "Up", 1);
        assert_eq!(editor(page).get_disp_t0().as_str(), "");
    });
    Browser::new().page(|page| {
        advanced_stage(page);
        open_editor(page);
        pick_template(page, TOPAZ);
        page.click_control("Curves");
        type_over(page, "Coefficient A", "1.6000");
        step_combo(page, "Axis Curve Model", "Up", 1);
        assert_eq!(page.value_of("Coefficient B1"), "");
        step_combo(page, "Axis Curve Model", "Down", 1);
        assert_eq!(page.value_of("Coefficient A"), "1.6000");
    });
}

/// Old coefficients come back only while the Simple numbers are unchanged, and the Custom
/// template resets neither section.
#[test]
fn a_template_replaces_typed_coefficients_in_the_browser() {
    Browser::new().page(|page| {
        advanced_stage(page);
        open_editor(page);
        page.click_control("Coefficients");
        let seeded = editor(page).get_disp_t0();
        page.click_control("Simple");
        page.click_control("Coefficients");
        assert_eq!(editor(page).get_disp_t0(), seeded);

        page.click_control("Simple");
        pick_template(page, RUBY);
        page.click_control("Coefficients");
        assert_eq!(editor(page).get_disp_n_d().as_str(), "1.7680");

        type_over(page, "Coefficient A", "1.9");
        editor(page).invoke_template_chosen(0);
        page.settle();
        assert_eq!(editor(page).get_disp_mode(), 1);
        assert_eq!(editor(page).get_disp_t0().as_str(), "1.9");

        // The main curve keeps its fields, so the ray's controls are the second of each name.
        page.click_control("Curves");
        page.click_nth_control("Coefficient A", 1);
        page.press("Ctrl+A");
        page.type_text("1.8");
        page.click_nth_control("Simple", 1);
        page.click_control("Curves");
        assert_eq!(ray_constant(page), "1.8");

        page.click_nth_control("Simple", 1);
        pick_template(page, QUARTZ);
        page.click_control("Curves");
        let model = editor(page);
        let seed = cauchy_seed_texts(
            model.get_refractive_index() + model.get_birefringence(),
            model.get_dispersion(),
        );
        assert_eq!(ray_constant(page), seed[0]);
    });
}

/// Both sections keep unchanged drafts, and both reseed after a Simple edit or a preset.
#[test]
fn the_browser_reseeds_both_curves_after_a_simple_edit_or_template() {
    const RUBY_NUMBERS: [f32; 3] = [1.768, 0.0106, -0.008];
    for (mode, simple) in [("Coefficients", 0), ("Curves", 1)] {
        Browser::new().page(|page| {
            advanced_stage(page);
            open_editor(page);
            pick_template(page, RUBY);
            let model = editor(page);
            assert_eq!(model.get_template_index(), i32::try_from(RUBY).unwrap());

            page.click_control(mode);
            type_over(page, "Coefficient A", "1.7x");
            page.click_nth_control("Simple", simple);
            page.click_control(mode);
            assert_eq!(page.value_of("Coefficient A"), "1.7x", "{mode}: same numbers");

            page.click_nth_control("Simple", simple);
            let before = model.get_refractive_index().to_bits();
            step_slider(page, "Refractive Index (nd): ", 8);
            let index = model.get_refractive_index();
            assert_ne!(index.to_bits(), before, "{mode}: the Simple index moved");
            let offset = if simple == 1 { model.get_birefringence() } else { 0.0 };
            let seed = cauchy_seed_texts(index + offset, model.get_dispersion());
            page.click_control(mode);
            assert_eq!(page.value_of("Coefficient A"), seed[0], "{mode}: changed index");

            page.click_nth_control("Simple", simple);
            model.invoke_template_chosen(0);
            page.settle();
            pick_template(page, RUBY);
            let numbers = || {
                [model.get_refractive_index(), model.get_dispersion(), model.get_birefringence()]
                    .map(f32::to_bits)
            };
            let ruby = RUBY_NUMBERS.map(f32::to_bits);
            assert_eq!(numbers(), ruby, "{mode}: Ruby's preset numbers");
            page.click_control(mode);
            let seed = page.value_of("Coefficient A");
            assert!(seed.parse::<f32>().is_ok_and(f32::is_finite), "{mode}: {seed}");
            type_over(page, "Coefficient A", "x");
            assert_eq!(page.value_of("Coefficient A"), "x", "{mode}: invalid draft");
            // Entering Coefficients already rounds the Simple inputs through the valid seed's
            // readout. Restore the exact preset inputs while the draft is invalid.
            model.set_refractive_index(RUBY_NUMBERS[0]);
            model.set_dispersion(RUBY_NUMBERS[1]);
            assert_eq!(page.value_of("Coefficient A"), "x", "{mode}: draft still invalid");
            page.click_nth_control("Simple", simple);
            assert_eq!(numbers(), ruby, "{mode}: leaving the invalid draft");

            // Custom keeps the draft. Pick the same preset again from there.
            model.invoke_template_chosen(0);
            page.settle();
            assert_eq!(numbers(), ruby, "{mode}: Custom kept the numbers");
            pick_template(page, RUBY);
            assert_eq!(numbers(), ruby, "{mode}: equal preset");
            page.click_control(mode);
            assert_eq!(page.value_of("Coefficient A"), seed, "{mode}: preset");
        });
    }
}

/// The first field of the first ray's curve.
fn ray_constant(page: &Page) -> String {
    page.ui()
        .global::<PerAxisCurvesModel>()
        .get_texts()
        .row_data(0)
        .expect("the first field")
        .to_string()
}

/// The blank Cauchy fields show the hint and no value; a typed glass is usable.
fn a_blank_cauchy_model_takes_a_typed_glass(page: &Page) {
    blank_cauchy_fields(page);
    let model = editor(page);
    assert_eq!(model.get_disp_n_d().as_str(), "\u{2014}", "no stale value");
    assert_eq!(model.get_disp_model_error().as_str(), "");
    assert_eq!(
        model.get_disp_hint().as_str(),
        "Type the coefficients from a published fit, or copy them from a built-in material \
         to start."
    );
    assert!(!model.get_can_save());
    for (field, value) in [
        ("Coefficient A", "1.5046"),
        ("Coefficient B (\u{b5}m\u{b2})", "0.0042"),
        ("Coefficient C (\u{b5}m\u{2074})", "0"),
    ] {
        type_over(page, field, value);
    }
    // 1.5046 + 0.0042 / 0.5893^2, and 0.0042 * (1/0.4861^2 - 1/0.6563^2).
    assert_eq!(model.get_disp_n_d().as_str(), "1.5167");
    assert_eq!(model.get_disp_delta().as_str(), "0.0080");
    assert!(model.get_can_save());
}

/// The constant terms of the stored curves of `name`, by ray, as bits.
fn stored_constants(page: &Page, name: &str) -> Vec<u32> {
    let text = stored(page, name)
        .expect("stored")
        .record
        .per_axis_dispersion_json
        .expect("curves");
    let constant = |model: &DispersionModel| match model {
        DispersionModel::Cauchy { a, .. } => a.to_bits(),
        other => panic!("not a Cauchy curve: {other:?}"),
    };
    match per_axis_dispersion_from_json(&text).expect("readable curves") {
        PerAxisDispersion::Uniaxial(e) => vec![constant(&e)],
        PerAxisDispersion::Biaxial([alpha, gamma]) => vec![constant(&alpha), constant(&gamma)],
    }
}

/// The constant term the shown curve's first field holds.
fn shown_constant(page: &Page) -> f32 {
    page.value_of("Coefficient A").parse().expect("a number")
}

/// Unequal alpha and gamma curves typed in the browser survive a
/// change to uniaxial and back, are stored by ray and reopen; saving as uniaxial keeps the
/// first curve. Fails when the rays are swapped or a curve is dropped on the way.
#[test]
fn per_axis_curves_keep_their_rays() {
    Browser::new().page(|page| {
        advanced_stage(page);
        open_editor(page);
        pick_template(page, TOPAZ);
        rename(page, "Two Curves");
        page.click_control("Curves");
        type_over(page, "Coefficient A", "1.6000");
        step_combo(page, "Curve For", "Down", 1);
        type_over(page, "Coefficient A", "1.6200");

        // Biaxial (+) to Uniaxial (+) and back.
        step_combo(page, "Optical Character", "Up", 2);
        assert!((shown_constant(page) - 1.6).abs() < 1e-6, "the first curve");
        step_combo(page, "Optical Character", "Down", 2);
        assert!((shown_constant(page) - 1.62).abs() < 1e-6, "gamma is kept");
        press_button(page, "save-button");
        let both = [1.6_f32, 1.62].map(f32::to_bits);
        assert_eq!(stored_constants(page, "Two Curves"), both);

        pick_material(page, "Two Curves");
        open_editor(page);
        assert!((shown_constant(page) - 1.6).abs() < 1e-6, "alpha");
        step_combo(page, "Curve For", "Down", 1);
        assert!((shown_constant(page) - 1.62).abs() < 1e-6, "gamma");

        step_combo(page, "Optical Character", "Up", 2);
        // A uniaxial positive stone needs its extraordinary ray above the main curve: the
        // lowest index of the slider puts the main curve below the kept curve.
        step_slider(page, "Refractive Index (nd): ", 0);
        overwrite(page);
        assert_eq!(stored_constants(page, "Two Curves"), [1.6_f32.to_bits()]);
    });
}

/// A biaxial material whose second curve is empty cannot be saved
/// and says which section is at fault. Fails when the browser saves one curve for two rays.
#[test]
fn an_incomplete_second_curve_is_refused() {
    const REASON: &str =
        "The per-axis curves cannot be used yet. The Per-Axis Curves section says why.";
    Browser::new().page(|page| {
        advanced_stage(page);
        open_editor(page);
        pick_template(page, QUARTZ);
        rename(page, "Half");
        page.click_control("Curves");
        assert!(editor(page).get_can_save(), "control: the uniaxial curve");
        // Uniaxial (+) to Biaxial (+): nothing seeds the gamma ray.
        step_combo(page, "Optical Character", "Down", 2);
        assert_eq!(editor(page).get_block_reason().as_str(), REASON);
        press_button(page, "save-button");
        editor(page).invoke_save();
        page.settle();
        assert_eq!(raw(page, "Half"), None);
        assert!(editor_open(page));
    });
}
