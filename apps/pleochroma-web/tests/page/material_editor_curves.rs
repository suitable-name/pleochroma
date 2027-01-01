//! Stored per-axis curves through real edits, and the two lessons that wait for a saved
//! curve.

use pleochroma_editor::guide::viewing_events::{
    AXIS_CURVE_SAVED, COEFFICIENT_MATERIAL_SAVED, CUSTOM_MATERIAL_SAVED,
};
use pleochroma_web::{
    GuideModel, MaterialEditorModel, PreferencesModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold},
    },
};
use pleochroma_web_core::custom_material_store::encode;
use slint::ComponentHandle;

use crate::{
    designs::center_points,
    material_editor::{
        MATERIALS, editor_open, material, open_editor, open_stage, pick_material, press_button,
        put_raw, raw, rename, said, stored,
    },
};

/// The first label that starts with `start`.
pub fn label_starting(page: &Page, start: &str) -> String {
    page.labels()
        .into_iter()
        .find(|label| label.starts_with(start))
        .unwrap_or_else(|| panic!("no label starts with {start:?}"))
}

/// Types `value` over the first coefficient field on screen and returns its label.
fn type_coefficient(page: &Page, value: &str) -> String {
    let field = label_starting(page, "Coefficient ");
    page.click_control(&field);
    page.press("Ctrl+A");
    page.type_text(value);
    field
}

/// Picks template number `index` of the Preset Template list with the keyboard.
pub fn pick_template(page: &Page, index: usize) {
    page.click_control("Preset Template");
    for _ in 0..index {
        page.press("Down");
    }
    page.press("Escape");
}

fn step_done(page: &Page) -> bool {
    page.ui().global::<GuideModel>().get_step_done()
}

/// Editing another field leaves noncanonical and unreadable curve
/// text byte for byte; changing a coefficient replaces it. Fails when the columns are rebuilt
/// from the controls on every save.
#[test]
fn untouched_curves_keep_their_stored_bytes() {
    let noncanonical = r#"{ "e" : {"c":0.0,"b":0.0080,"a":1.760,"kind":"cauchy"} }"#;
    let unsupported = r#"{"e":{"kind":"spline","points":[1,2]}}"#;
    for text in [noncanonical, unsupported] {
        let mut held = material("Curved", 1.77);
        held.record.birefringence = 0.008;
        held.record.optical_character = Some("UniaxialPositive".to_owned());
        held.record.per_axis_dispersion_json = Some(text.to_owned());
        let mut browser = Browser::new();
        browser.page(|_| put_raw("Curved", &encode(&held)));
        browser.page(|page| {
            open_stage(page, &center_points(41.0));
            pick_material(page, "Curved");
            open_editor(page);
            page.click_control("Blue body color");
            press_button(page, "save-button");
            page.press("Return");
            let saved = stored(page, "Curved").expect("stored").record;
            assert_eq!(saved.per_axis_dispersion_json.as_deref(), Some(text));
            assert_ne!(saved.absorption_rgb, held.record.absorption_rgb);

            if text == noncanonical {
                open_editor(page);
                type_coefficient(page, "1.7512");
                press_button(page, "save-button");
                page.press("Return");
                let saved = stored(page, "Curved").expect("stored").record;
                let written = saved.per_axis_dispersion_json.expect("a curve");
                assert!(written.contains("1.751"), "{written}");

                open_editor(page);
                let field = label_starting(page, "Coefficient ");
                let shown: f32 = page.value_of(&field).parse().expect("a number");
                assert!((shown - 1.7512).abs() < 1e-6, "{shown}");
                // Simple is a deliberate removal. The main curve has a "Simple" pill too; the
                // axis one stands left of "Curves" in the same 170 px row.
                let (x, y) = page.place_of("Curves");
                page.click_at((x - 87.0, y));
                press_button(page, "save-button");
                page.press("Return");
                let saved = stored(page, "Curved").expect("stored").record;
                assert_eq!(saved.per_axis_dispersion_json, None);
            }
        });
    }
}

/// A slider-only save, an isotropic material and an untouched
/// Cauchy fit leave the curve step open; one changed coefficient finishes it, and the reopened
/// material shows the number. Fails when any saved material counts, or the fit the Curves
/// switch filled counts as typed.
#[test]
fn only_a_changed_saved_curve_finishes_the_axis_lesson() {
    let mut browser = Browser::new();
    let field = browser.page(|page| {
        open_stage(page, &center_points(41.0));
        page.enter_lesson_step(
            "materials-axis-curves",
            "Give the extraordinary ray a curve",
        );

        open_editor(page);
        pick_template(page, 6);
        rename(page, "Slider only");
        press_button(page, "save-button");
        assert!(stored(page, "Slider only").is_some());
        assert!(!step_done(page), "a slider material");

        open_editor(page);
        rename(page, "Plain glass");
        press_button(page, "save-button");
        assert!(stored(page, "Plain glass").is_some());
        assert!(!step_done(page), "an isotropic material");

        open_editor(page);
        pick_template(page, 6);
        rename(page, "Untouched fit");
        page.click_control("Curves");
        // The slider's label carries its value; the caption's does not.
        let slider = label_starting(page, "Refractive Index (nd): ");
        page.click_control(&slider);
        press_button(page, "save-button");
        let fit = stored(page, "Untouched fit").expect("stored");
        assert!(fit.record.per_axis_dispersion_json.is_some());
        assert!(!step_done(page), "the fit and a moved slider");
        assert!(!page.lesson_events().contains(&AXIS_CURVE_SAVED.to_owned()));

        open_editor(page);
        pick_template(page, 6);
        rename(page, "Main curve only");
        page.click_control("Coefficients");
        press_button(page, "save-button");
        assert!(stored(page, "Main curve only").is_some());
        assert!(!step_done(page), "the main curve alone");

        open_editor(page);
        pick_template(page, 6);
        rename(page, "Tutorial curves");
        page.click_control("Curves");
        let field = type_coefficient(page, "1.7512");
        page.storage().hold(Hold::Commits(MATERIALS.to_owned()));
        press_button(page, "save-button");
        assert!(!step_done(page), "nothing is committed yet");
        page.storage().release_all();
        assert!(step_done(page), "a changed curve");
        page.wait_ms(3_000);
        field
    });
    browser.page(|page| {
        // A restored lesson would still lock the controls.
        page.ui().global::<GuideModel>().invoke_close();
        page.settle();
        open_stage(page, &center_points(41.0));
        pick_material(page, "Tutorial curves");
        open_editor(page);
        let shown: f32 = page.value_of(&field).parse().expect("a number");
        assert!((shown - 1.7512).abs() < 1e-6, "{shown}");
    });
}

/// In the Simple interface the coefficient step unlocks the
/// switch; a slider save and a refused write leave it open, the committed coefficient save
/// finishes it once, and closing the lesson hides the Advanced controls again. Fails when the
/// event is raised for every save or before the write committed.
#[test]
fn the_coefficient_lesson_follows_the_committed_save() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        page.ui().global::<PreferencesModel>().set_simple_mode(true);
        page.enter_lesson_step("viewing-material-coefficients", "Type a curve");

        open_editor(page);
        assert!(page.has("Crystal System"), "the step allows Advanced");
        rename(page, "Slider glass");
        press_button(page, "save-button");
        assert!(stored(page, "Slider glass").is_some());
        assert!(!step_done(page));

        open_editor(page);
        rename(page, "Typed glass");
        page.click_control("Coefficients");
        // Type the fit's own first number again: a typed, valid curve.
        let field = label_starting(page, "Coefficient ");
        let value = page.value_of(&field);
        type_coefficient(page, &value);
        page.storage().fail_next(
            Fault::Write(MATERIALS.to_owned()),
            "QuotaExceededError: the storage is full",
        );
        press_button(page, "save-button");
        assert!(said(page, "error", "QuotaExceededError"));
        assert_eq!(raw(page, "Typed glass"), None);
        assert!(!step_done(page));
        assert!(editor_open(page));

        page.storage().hold(Hold::Commits(MATERIALS.to_owned()));
        press_button(page, "save-button");
        assert!(!step_done(page), "nothing is committed yet");
        page.storage().release_all();
        let typed = stored(page, "Typed glass").expect("stored").record;
        assert!(typed.dispersion_model_json.is_some());
        assert!(step_done(page));
        let events = page.lesson_events();
        for name in [COEFFICIENT_MATERIAL_SAVED, CUSTOM_MATERIAL_SAVED] {
            assert_eq!(events.iter().filter(|event| *event == name).count(), 1);
        }

        page.ui().global::<GuideModel>().invoke_close();
        page.settle();
        open_editor(page);
        assert!(!page.has("Crystal System"), "Simple again");
        page.wait_ms(3_000);
    });
    browser.page(|page| {
        page.ui().global::<GuideModel>().invoke_close();
        page.settle();
        open_stage(page, &center_points(41.0));
        pick_material(page, "Typed glass");
        open_editor(page);
        let editor = page.ui().global::<MaterialEditorModel>();
        assert_eq!(editor.get_disp_mode(), 1, "the coefficients are back");
    });
}
