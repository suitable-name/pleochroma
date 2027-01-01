//! The Color Pattern window of a saved material: what a save stores, what its late success may
//! still say, the Watermelon lesson and the saved presets.

use pleochroma_cut_core::material::{
    absorption_bands_to_json,
    pattern::{TemplateId, decode_pattern},
};
use pleochroma_editor::guide::viewing_events::{PATTERN_SAVED, PATTERN_WATERMELON_SAVED};
use pleochroma_web::{
    ColorPatternModel, GuideModel,
    harness::{
        Browser, Page,
        database::{Fault, Hold, Key, Value, seed},
    },
};
use pleochroma_web_core::custom_material_store::encode;
use slint::ComponentHandle;

use crate::{
    color_pattern::pick_template,
    designs::center_points,
    material_editor::{
        MATERIALS, material, open_editor, open_stage, pick_material, put_raw, said, stored,
    },
};

/// The store of the saved presets.
const PRESETS: &str = "pattern_presets";
const LESSON: &str = "viewing-color-pattern";
const PATTERN_STEP: &str = "Add the Watermelon pattern";

/// The name and control action for one way to exit the gallery's preset name field.
type PresetNameExit = (&'static str, fn(&Page));

/// A browser whose library holds "Gamma", a material with a color and no pattern.
pub fn with_gamma() -> Browser {
    let mut browser = Browser::new();
    browser.page(|_| {
        let mut held = material("Gamma", 1.7);
        held.record.absorption_bands_json = absorption_bands_to_json(&[[450.0, 40.0, 0.2]]);
        put_raw("Gamma", &encode(&held));
    });
    browser
}

/// The Material Editor on Gamma.
pub fn gamma_editor(page: &Page) {
    open_stage(page, &center_points(41.0));
    pick_material(page, "Gamma");
    open_editor(page);
}

fn window_open(page: &Page) -> bool {
    page.ui().global::<ColorPatternModel>().get_open()
}

fn open_window(page: &Page, button: &str) {
    page.click_control(button);
    assert!(window_open(page), "{button}");
}

fn watermelon(page: &Page) {
    pick_template(page, "Gamma", TemplateId::Watermelon);
    // Every job: the color solve waits its turn behind the view card's figures, and Save
    // stays off while a color is unsolved.
    page.workers().finish_solves();
}

fn discard(page: &Page) {
    let window = page.ui().global::<ColorPatternModel>();
    window.invoke_cancel();
    window.invoke_discard_confirmed();
    page.settle();
}

fn save(page: &Page) {
    page.click_control("Save to Material");
}

fn saw(page: &Page, event: &str) -> bool {
    page.lesson_events().iter().any(|seen| seen == event)
}

fn stored_template(page: &Page) -> Option<TemplateId> {
    let text = stored(page, "Gamma").expect("stored").pattern_json?;
    decode_pattern(&text).expect("a readable pattern").template
}

/// A Watermelon that was canceled or replaced is not credited by a
/// later save; the saved Watermelon is. Fails when the lesson adds up events of different
/// patterns.
#[test]
fn only_the_saved_watermelon_finishes_the_lesson_step() {
    with_gamma().page(|page| {
        gamma_editor(page);
        page.enter_lesson_step(LESSON, PATTERN_STEP);
        let guide = page.ui().global::<GuideModel>();
        let step = guide.get_step_index();
        let unmet = || {
            page.wait_ms(3_000);
            !guide.get_step_done() && guide.get_step_index() == step
        };

        // Canceled, then a save of the plain pattern.
        open_window(page, "Add Pattern...");
        watermelon(page);
        discard(page);
        open_window(page, "Add Pattern...");
        save(page);
        assert_eq!(stored_template(page), Some(TemplateId::Uniform));
        assert!(saw(page, PATTERN_SAVED));
        assert!(!saw(page, PATTERN_WATERMELON_SAVED));
        assert!(unmet());

        // Replaced by another template before the save.
        open_window(page, "Edit Pattern...");
        watermelon(page);
        pick_template(page, "Gamma", TemplateId::Bicolor);
        page.workers().finish_solves();
        save(page);
        assert_eq!(stored_template(page), Some(TemplateId::Bicolor));
        assert!(!saw(page, PATTERN_WATERMELON_SAVED));
        assert!(unmet());

        open_window(page, "Edit Pattern...");
        watermelon(page);
        save(page);
        assert!(!window_open(page));
        assert_eq!(stored_template(page), Some(TemplateId::Watermelon));
        assert!(!unmet(), "the Watermelon finishes the step");
    });
}

/// An edit or a reopened window while the write is held keeps the
/// window, its edits and the lesson untouched, and the store holds the pattern as it was
/// saved. A second Save meanwhile writes nothing. Fails when the completion looks at the
/// window only.
#[test]
fn a_late_save_leaves_a_newer_draft_alone() {
    for reopen in [false, true] {
        with_gamma().page(|page| {
            gamma_editor(page);
            page.enter_lesson_step(LESSON, PATTERN_STEP);
            open_window(page, "Add Pattern...");
            watermelon(page);
            page.storage().hold(Hold::Commits(MATERIALS.to_owned()));
            save(page);
            save(page);
            assert!(
                said(page, "info", "still being written"),
                "reopen: {reopen}"
            );
            if reopen {
                discard(page);
                open_window(page, "Add Pattern...");
            } else {
                pick_template(page, "Gamma", TemplateId::Bicolor);
            }
            page.storage().release_all();

            assert_eq!(stored_template(page), Some(TemplateId::Watermelon));
            assert!(window_open(page), "reopen: {reopen}");
            assert_eq!(page.ui().global::<ColorPatternModel>().get_dirty(), !reopen);
            assert!(!said(page, "success", "Saved the color pattern"));
            assert!(!saw(page, PATTERN_SAVED));
            assert!(!saw(page, PATTERN_WATERMELON_SAVED));
        });
    }
}

/// A save that lands after the lesson moved on closes the window
/// and says so, but credits no step. Fails when the events go to whatever step is open.
#[test]
fn a_late_save_credits_no_later_step() {
    with_gamma().page(|page| {
        gamma_editor(page);
        page.enter_lesson_step(LESSON, PATTERN_STEP);
        open_window(page, "Add Pattern...");
        watermelon(page);
        page.storage().hold(Hold::Commits(MATERIALS.to_owned()));
        save(page);
        page.enter_lesson_step(LESSON, "Look at it in Path-Traced");
        page.storage().release_all();

        assert!(!window_open(page));
        assert!(said(page, "success", "Saved the color pattern"));
        assert!(!saw(page, PATTERN_SAVED));
        assert!(!saw(page, PATTERN_WATERMELON_SAVED));
    });
}

/// Control: a failed write leaves the window dirty with nothing
/// credited; the next one closes it once.
#[test]
fn a_failed_save_keeps_the_edits_and_the_next_one_closes() {
    with_gamma().page(|page| {
        gamma_editor(page);
        page.enter_lesson_step(LESSON, PATTERN_STEP);
        open_window(page, "Add Pattern...");
        watermelon(page);
        page.storage().fail_next(
            Fault::Commit(MATERIALS.to_owned()),
            "QuotaExceededError: full",
        );
        save(page);
        assert!(window_open(page));
        assert!(page.ui().global::<ColorPatternModel>().get_dirty());
        assert_eq!(stored_template(page), None);
        assert!(!saw(page, PATTERN_SAVED));

        save(page);
        assert!(!window_open(page));
        assert_eq!(stored_template(page), Some(TemplateId::Watermelon));
    });
}

/// The stored presets as `(name, text)`.
fn presets(page: &Page) -> Vec<(String, String)> {
    page.storage()
        .records(PRESETS)
        .into_iter()
        .map(|(key, value)| {
            let Key::Text(name) = key else {
                panic!("a preset is keyed by its name");
            };
            (name, value.as_text().expect("a preset is text").to_owned())
        })
        .collect()
}

fn names(page: &Page) -> Vec<String> {
    presets(page).into_iter().map(|(name, _)| name).collect()
}

/// "Save Current..." and the name. A taken name leaves the field open and asks for the same
/// again: the next call then presses its Replace button and does not open the field anew,
/// which would forget the question.
fn save_preset(page: &Page, name: &str) {
    let window = page.ui().global::<ColorPatternModel>();
    if !window.get_preset_naming() {
        window.invoke_save_preset();
    }
    window.invoke_preset_name_committed(name.into());
    page.settle();
}

/// Every real exit from the name field restores the gallery's Escape key.
#[test]
fn the_preset_name_field_returns_escape_to_the_gallery() {
    with_gamma().page(|page| {
        gamma_editor(page);
        open_window(page, "Add Pattern...");
        watermelon(page);
        let window = page.ui().global::<ColorPatternModel>();

        let exits: [PresetNameExit; 4] = [
            ("Enter", |page| page.press("Return")),
            ("Save", |page| page.click_id("PatternGallery::preset-name-save")),
            ("Cancel", |page| page.click_id("PatternGallery::preset-name-cancel")),
            ("Escape", |page| page.press("Escape")),
        ];
        for (number, (exit, close_name)) in exits.into_iter().enumerate() {
            page.click_control("Start From...");
            assert!(window.get_gallery_open(), "{exit}");
            page.click_control("Save Current");
            assert!(window.get_preset_naming(), "{exit}");
            let name = format!("Keyboard preset {number}");
            page.type_text(&name);
            assert_eq!(window.get_preset_name(), name.as_str(), "{exit}");

            close_name(page);
            page.settle();
            assert!(!window.get_preset_naming(), "{exit}");
            assert!(window.get_gallery_open(), "{exit}");
            page.press("Escape");
            assert!(!window.get_gallery_open(), "{exit}");
            assert!(window.get_open(), "{exit}");
        }
    });
}

/// Replacing "Moss" with "MOSS" is one transaction: a failed
/// delete after the put leaves the old record alone, a newer or unreadable record from another
/// tab is kept, and the replacement leaves one preset. Fails when the write and the delete are
/// separate, or the cache decides what may be replaced.
#[test]
fn a_preset_is_replaced_in_one_transaction() {
    let mut browser = with_gamma();
    let original = browser.page(|page| {
        gamma_editor(page);
        open_window(page, "Add Pattern...");
        save_preset(page, "Moss");
        let original = presets(page);
        assert_eq!(names(page), ["Moss"]);

        save_preset(page, "MOSS");
        page.storage()
            .fail_next(Fault::Delete(PRESETS.to_owned()), "UnknownError: the disk");
        save_preset(page, "MOSS");
        assert_eq!(presets(page), original);
        assert!(said(page, "error", "the disk"));
        original
    });
    browser.page(|page| {
        assert_eq!(presets(page), original, "after a reload");
        gamma_editor(page);
        open_window(page, "Add Pattern...");

        // Another tab added a second spelling after this page listed the presets.
        let text = original[0].1.clone();
        seed(PRESETS, &Key::Text("moss".to_owned()), Value::Text(text)).expect("a key");
        save_preset(page, "MOSS");
        save_preset(page, "MOSS");
        assert_eq!(names(page), ["Moss", "moss"]);
        assert!(said(page, "error", "changed in another tab"));

        // The list was read again; both spellings are now replaced by one.
        save_preset(page, "MOSS");
        save_preset(page, "MOSS");
        assert_eq!(names(page), ["MOSS"]);

        // A record this build cannot read is never replaced.
        seed(
            PRESETS,
            &Key::Text("MOSS".to_owned()),
            Value::Text("{\"not\":\"a pattern\"}".to_owned()),
        )
        .expect("a key");
        let held = presets(page);
        save_preset(page, "Moss");
        save_preset(page, "Moss");
        assert_eq!(presets(page), held);
        assert!(said(page, "error", "so it is kept"));
    });
}
