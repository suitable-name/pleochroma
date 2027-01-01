//! The Gem Material Editor's writes: Save and Apply against the draft and design they were
//! pressed for, and the library's records against what another tab or a newer build stored.

use pleochroma_cut_core::{
    material::{
        ColorMode, absorption_bands_to_json,
        pattern::{PatternAxis, TemplateId, encode_pattern, template},
    },
    native::{CustomMaterialSnapshot, DesignExtras, design_to_string},
};
use pleochroma_editor::{
    color_pattern::colors::lch_to_rgb,
    material_editor::{KeptFrom, LibraryMaterialRecord},
};
use pleochroma_web::{
    MaterialEditorModel, StoneModel,
    harness::{
        Browser, Page,
        database::{Hold, Key, Value, hold, seed},
    },
};
use pleochroma_web_core::custom_material_store::{
    StoredCustomMaterial, commit::stored_for_save, decode, encode, store_key,
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, center_points_design, design_text, open};

/// The store of the custom-material library.
pub const MATERIALS: &str = "custom_materials";
/// The inspector's Stone tab.
const STONE: i32 = 5;

/// Opens `design` in a window tall enough for the whole material editor.
pub fn open_stage(page: &Page, design: &str) {
    page.resize(1600, 2400);
    open(page, design);
}

/// Stone tab, Material Menu, "New/Edit Material...".
pub fn open_editor(page: &Page) {
    page.show_inspector_tab(STONE);
    page.settle();
    page.click_control("Material Menu");
    page.click_control("New/Edit Material...");
    assert!(editor_open(page), "the editor opens");
}

/// Whether the material editor is open.
pub fn editor_open(page: &Page) -> bool {
    page.ui().global::<MaterialEditorModel>().get_open()
}

/// Types `name` over the Material Name field.
pub fn rename(page: &Page, name: &str) {
    page.click_control("Material Name");
    page.press("Ctrl+A");
    page.type_text(name);
}

/// Clicks the editor's button with the id `button`.
pub fn press_button(page: &Page, button: &str) {
    page.click_id(&format!("MaterialEditorDialog::{button}"));
}

/// Makes `name` the design's material through the Material list's callback.
pub fn pick_material(page: &Page, name: &str) {
    page.show_inspector_tab(STONE);
    page.settle();
    let stone = page.ui().global::<StoneModel>();
    let row = stone
        .get_material_options()
        .iter()
        .position(|option| option == name)
        .unwrap_or_else(|| panic!("the Material list has no {name:?}"));
    stone.invoke_material_picked(i32::try_from(row).expect("a row"));
    page.settle();
}

/// The text the library holds under `name`.
pub fn raw(page: &Page, name: &str) -> Option<String> {
    let key = Key::Text(store_key(name));
    page.storage()
        .records(MATERIALS)
        .into_iter()
        .find(|(held, _)| *held == key)
        .map(|(_, value)| value.as_text().expect("a record is text").to_owned())
}

/// The record the library holds under `name`.
pub fn stored(page: &Page, name: &str) -> Option<StoredCustomMaterial> {
    raw(page, name).map(|text| decode(&text).expect("a readable record"))
}

/// Puts `text` under `name`, as another tab or build would.
pub fn put_raw(name: &str, text: &str) {
    seed(
        MATERIALS,
        &Key::Text(store_key(name)),
        Value::Text(text.to_owned()),
    )
    .expect("a key");
}

/// A plain stored material.
pub fn material(name: &str, refractive_index: f32) -> StoredCustomMaterial {
    stored_for_save(
        LibraryMaterialRecord {
            name: name.to_owned(),
            refractive_index,
            dispersion: 0.014,
            ..LibraryMaterialRecord::default()
        },
        None,
        None,
    )
}

/// Whether a message of `kind` containing `part` was shown.
pub fn said(page: &Page, kind: &str, part: &str) -> bool {
    page.toasts()
        .iter()
        .any(|toast| toast.kind == kind && toast.message.contains(part))
}

/// The design's undo steps.
pub fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.history().len_undo()
}

fn design_material(page: &Page) -> Option<String> {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.material.name.clone()
}

/// The name a design file's own material states.
const FILE_MATERIAL: &str = "Patterned Probe";

/// A design of girdle width 9 mm that carries [`FILE_MATERIAL`] with the color pattern `text`.
fn carried_design(text: String) -> String {
    let mut design = center_points_design(41.0);
    design.girdle_diameter_mm = Some(9.0);
    design.material.name = Some(FILE_MATERIAL.to_owned());
    let mut snapshot =
        CustomMaterialSnapshot::new(1.62, 0.017, -0.006, None, "Trigonal", "UniaxialNegative");
    snapshot.pattern = Some(text);
    let extras = DesignExtras {
        custom_material: Some(&snapshot),
        ..DesignExtras::default()
    };
    design_to_string(&design, None, &extras).expect("the design saves")
}

/// The library copy of a file's patterned material has its zones; a pattern this version
/// cannot read is named and nothing is copied in part.
#[test]
fn a_files_patterned_material_is_copied_with_its_zones() {
    let mut pattern = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[520.0, 40.0, 0.2]]));
    }
    let design = carried_design(encode_pattern(&pattern).expect("the pattern encodes"));
    Browser::new().page(|page| {
        open_stage(page, &design);
        open_editor(page);
        press_button(page, "save-button");

        let copy = stored(page, FILE_MATERIAL).expect("the copy is stored");
        assert!(copy.zoning_json.is_some());
        assert!(copy.pattern_json.is_some());
        assert_eq!(copy.zoning_relative, pattern.relative_to_stone);
    });

    let unreadable = carried_design(r#"{"version":99}"#.to_owned());
    Browser::new().page(|page| {
        open_stage(page, &unreadable);
        open_editor(page);
        assert!(said(page, "warning", "cannot be copied by this version"));
    });
}

/// A current Save & Apply stores the record, applies it as one
/// undo step and closes.
#[test]
fn a_current_save_and_apply_is_one_undo_step() {
    Browser::new().page(|page| {
        open_stage(page, &center_points(41.0));
        let original = design_text(page);
        open_editor(page);
        rename(page, "My Garnet");
        press_button(page, "apply-button");

        assert!(stored(page, "My Garnet").is_some());
        assert_eq!(design_material(page).as_deref(), Some("My Garnet"));
        assert_eq!(undo_steps(page), 1);
        assert!(!editor_open(page));
        page.click("Undo");
        assert_eq!(design_text(page), original);
    });
}

/// A write that finishes after its dialog was discarded and
/// another opened changes no design, closes nothing and says it was not applied; a second
/// press meanwhile writes nothing more. Fails when the completion acts on whatever is current.
#[test]
fn a_late_save_does_not_apply_to_a_reopened_draft() {
    Browser::new().page(|page| {
        open_stage(page, &center_points(41.0));
        let original = design_text(page);
        open_editor(page);
        rename(page, "My Garnet");
        page.storage().hold(Hold::Commits(MATERIALS.to_owned()));
        press_button(page, "apply-button");
        press_button(page, "apply-button");
        assert_eq!(raw(page, "My Garnet"), None, "the commit is held");

        press_button(page, "cancel-button");
        page.click_control("Discard");
        open_editor(page);
        page.storage().release_all();

        assert!(stored(page, "My Garnet").is_some(), "the library has it");
        assert_eq!(design_text(page), original);
        assert_eq!(undo_steps(page), 0);
        assert!(editor_open(page), "the new dialog stays open");
        assert!(said(page, "warning", "It was not applied."));
        assert!(!said(page, "success", "Saved and applied"));
    });
}

/// Editing the draft, or replacing the design, while the write is
/// held refuses the apply and keeps the dialog open.
#[test]
fn an_edited_draft_or_a_replaced_design_refuses_the_late_apply() {
    for replace in [false, true] {
        Browser::new().page(|page| {
            open_stage(page, &center_points(41.0));
            open_editor(page);
            rename(page, "My Garnet");
            page.storage().hold(Hold::Commits(MATERIALS.to_owned()));
            press_button(page, "apply-button");
            if replace {
                page.drop_file("other.psdd", center_points(44.0).into_bytes());
                page.wait_ms(300);
                page.workers().finish_solves();
            } else {
                rename(page, "My Garnet 2");
            }
            let before = design_text(page);
            page.storage().release_all();

            assert_eq!(design_text(page), before, "replace: {replace}");
            assert_eq!(undo_steps(page), 0, "replace: {replace}");
            assert!(editor_open(page), "replace: {replace}");
            assert!(said(page, "warning", "It was not applied."));
        });
    }
}

/// A New Design made while the write is held is left untouched.
/// The browser has no way to end up without a design once one is open, so this is its
/// removal of a document. Fails when the late apply reaches the new design.
#[test]
fn a_new_design_made_during_a_held_save_is_untouched() {
    Browser::new().page(|page| {
        open_stage(page, &center_points(41.0));
        open_editor(page);
        rename(page, "My Garnet");
        page.storage().hold(Hold::Commits(MATERIALS.to_owned()));
        press_button(page, "apply-button");
        press_button(page, "cancel-button");
        page.click_control("Discard");
        page.open_template("Simple Teaching Design");
        page.wait_ms(300);
        page.workers().finish_solves();
        let before = design_text(page);
        page.storage().release_all();

        assert!(stored(page, "My Garnet").is_some(), "the library has it");
        assert_eq!(design_text(page), before);
        assert_eq!(undo_steps(page), 0);
        assert!(said(page, "warning", "It was not applied."));
    });
}

/// A newer build's and a damaged record are reported, survive a
/// same-name save in another letter case byte for byte, and do not stop an unrelated save or
/// an overwrite of an older-shaped neighbor.
#[test]
fn unreadable_records_are_never_overwritten() {
    let mut newer = material("My Garnet", 1.9);
    newer.version = 99;
    let newer = encode(&newer);
    // The record of an older build: no pattern or zone fields.
    let old_shape = r#"{"version":1,"record":{"name":"Neighbor","refractive_index":1.6,"dispersion":0.01,"birefringence":0.0,"absorption_rgb":[0.0,0.0,0.0]},"updated_ms":5.0}"#;
    let mut browser = Browser::new();
    browser.page(|_| {
        put_raw("My Garnet", &newer);
        put_raw("broken", "{not json");
        put_raw("Neighbor", old_shape);
    });
    browser.page(|page| {
        assert!(said(page, "info", "'my garnet' could not be read"));
        open_stage(page, &center_points(41.0));
        open_editor(page);
        rename(page, "MY GARNET");
        press_button(page, "save-button");

        assert!(said(page, "error", "cannot be read by this version"));
        assert_eq!(raw(page, "My Garnet").as_deref(), Some(newer.as_str()));
        assert!(editor_open(page), "nothing was saved");

        rename(page, "BROKEN");
        press_button(page, "save-button");
        assert_eq!(raw(page, "broken").as_deref(), Some("{not json"));
        assert!(editor_open(page), "nothing was saved");

        rename(page, "Neighbor");
        press_button(page, "save-button");
        page.press("Return");
        let neighbor = stored(page, "Neighbor").expect("overwritten");
        assert!(neighbor.updated_ms > 5.0);
        assert_eq!(raw(page, "My Garnet").as_deref(), Some(newer.as_str()));
        assert_eq!(raw(page, "broken").as_deref(), Some("{not json"));
    });
}

/// The start-up rename of a reserved name passes over a name an
/// unreadable record holds, and refuses a name another tab took after the load read. Fails
/// when the rename puts blindly.
#[test]
fn a_start_up_rename_never_takes_a_held_name() {
    let reserved = encode(&material("Quartz", 1.6));
    let mut browser = Browser::new();
    browser.page(|_| {
        put_raw("Quartz", &reserved);
        put_raw("Quartz 2", "{not json");
    });
    browser.page(|page| {
        assert_eq!(raw(page, "Quartz 2").as_deref(), Some("{not json"));
        assert!(stored(page, "Quartz 3").is_some());
        assert_eq!(raw(page, "Quartz"), None);
    });

    let mut browser = Browser::new();
    browser.page(|_| put_raw("Quartz", &reserved));
    browser.before_next_load(|| hold(Hold::Everything));
    browser.page(|page| {
        // Release until the library is read; its rename then waits.
        while page.app().custom_records.is_empty() {
            assert!(page.storage().release_one(), "the load is waiting");
        }
        put_raw("Quartz 2", "{not json");
        page.storage().release_all();
        assert_eq!(raw(page, "Quartz 2").as_deref(), Some("{not json"));
        assert_eq!(raw(page, "Quartz").as_deref(), Some(reserved.as_str()));
        assert!(said(page, "info", "could not be saved under its new name"));
    });
}

/// A save pressed while the library is still loading does not
/// replace the stored material of that name, and the late library keeps it. Fails when a
/// save writes without reading the key, or the loaded list replaces the page's blindly.
#[test]
fn a_save_before_the_library_arrived_does_not_overwrite_it() {
    let theirs = encode(&material("My Garnet", 1.9));
    let mut browser = Browser::new();
    browser.page(|_| put_raw("My Garnet", &theirs));
    browser.before_next_load(|| hold(Hold::Everything));
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        open_editor(page);
        rename(page, "My Garnet");
        press_button(page, "save-button");
        page.storage().release_all();

        assert_eq!(raw(page, "My Garnet").as_deref(), Some(theirs.as_str()));
        assert!(said(page, "error", "changed in this browser"));
        let app = page.app();
        let held = app.custom_record("My Garnet").expect("loaded");
        assert_eq!(held.record.refractive_index.to_bits(), 1.9_f32.to_bits());
    });
}

/// The browser draws "Keep" only while the dialog holds a color that no swatch stands for.
#[test]
fn the_browser_offers_keep_only_for_a_color_of_its_own() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        open_editor(page);
        assert!(!page.has("Keep body color"));

        page.click_control("Pick...");
        // The picker opens on the form's color, here none: a color with no band rows is the
        // Clear swatch's, and only one the cutter chose is "Keep"'s.
        page.ui()
            .global::<MaterialEditorModel>()
            .invoke_pick_edited(45.0, 40.0, 265.0);
        page.workers().finish_solves();
        page.settle();
        page.scroll_into_view("Apply Color");
        page.click_control("Apply Color");
        page.settle();
        assert_eq!(
            page.description_of("Keep body color"),
            KeptFrom::Picked.hint()
        );
    });
}

/// Opens the picker on the typed color, reads what it shows and uses it at once.
fn use_the_opened_color(page: &Page) {
    let [r, g, b] = lch_to_rgb([45.0, 40.0, 265.0]);
    let hsva = slint::Color::from_rgb_u8(r, g, b).to_hsva();
    page.settle();
    page.scroll_into_view("Use picker...");
    page.click_control("Use picker...");
    assert_eq!(
        page.value_of("Saturation and Brightness"),
        format!(
            "saturation {} percent, brightness {} percent",
            (hsva.saturation * 100.0).round(),
            (hsva.value * 100.0).round()
        )
    );
    page.scroll_into_view("Use");
    page.click_control("Use");
    page.settle();
}

/// The sliders after the picker's answer: the color the picker opened on.
fn assert_the_typed_color(tone: f32, chroma: f32, hue: f32) {
    assert!((tone - 45.0).abs() <= 1.5, "{tone}");
    assert!((chroma - 40.0).abs() <= 1.5, "{chroma}");
    assert!((hue - 265.0).abs() <= 2.0, "{hue}");
}

#[test]
fn the_browsers_picker_opens_on_the_edited_color() {
    let mut browser = Browser::new();
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        open_editor(page);
        page.click_control("Pick...");
        let model = page.ui().global::<MaterialEditorModel>();
        model.invoke_pick_edited(45.0, 40.0, 265.0);
        use_the_opened_color(page);
        assert_the_typed_color(
            model.get_lch_tone(),
            model.get_lch_chroma(),
            model.get_lch_hue(),
        );
    });
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        page.show_inspector_tab(STONE);
        page.settle();
        let stone = page.ui().global::<StoneModel>();
        stone.set_color_picker_open(true);
        stone.invoke_lch_open();
        stone.invoke_lch_edited(45.0, 40.0, 265.0);
        use_the_opened_color(page);
        assert_the_typed_color(
            stone.get_lch_tone(),
            stone.get_lch_chroma(),
            stone.get_lch_hue(),
        );
    });
}

/// "Keep" after a swatch puts the stored material's whole color back: a save writes the triple,
/// the bands and the recipe as they were.
#[test]
fn keep_after_a_swatch_restores_the_saved_color() {
    let bands = vec![[460.0, 45.0, 0.25], [540.0, 45.0, 0.1]];
    let mut own = material("My Garnet", 1.9);
    own.record.absorption_rgb = [0.4, 0.5, 0.6];
    own.record.absorption_bands_json = absorption_bands_to_json(&bands);
    own.record.color_recipe_json = ColorMode::fantasy([0.4, 0.5, 0.6]).try_to_json().ok();
    let text = encode(&own);
    let mut browser = Browser::new();
    browser.page(|_| put_raw("My Garnet", &text));
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        pick_material(page, "My Garnet");
        open_editor(page);
        page.click_control("Blue body color");
        page.click_control("Keep body color");
        press_button(page, "save-button");
        if editor_open(page) {
            page.press("Return");
        }

        let saved = stored(page, "My Garnet").expect("stored").record;
        assert_eq!(saved.absorption_rgb, own.record.absorption_rgb);
        assert_eq!(saved.absorption_bands_json, own.record.absorption_bands_json);
        assert_eq!(saved.color_recipe_json, own.record.color_recipe_json);
    });
}

/// A row another tab changed after the page approved it is
/// neither overwritten nor deleted; the next, fresh confirmation acts on that row only.
#[test]
fn a_row_changed_elsewhere_is_kept_until_confirmed_again() {
    Browser::new().page(|page| {
        open_stage(page, &center_points(41.0));
        for name in ["Neighbor", "My Garnet"] {
            open_editor(page);
            rename(page, name);
            press_button(page, "save-button");
        }
        let neighbor = raw(page, "Neighbor");
        let theirs = encode(&material("My Garnet", 1.9));
        put_raw("My Garnet", &theirs);

        open_editor(page);
        rename(page, "my garnet");
        press_button(page, "save-button");
        page.press("Return");
        assert!(said(page, "error", "changed in this browser"));
        assert_eq!(raw(page, "My Garnet").as_deref(), Some(theirs.as_str()));

        press_button(page, "save-button");
        page.press("Return");
        let mine = stored(page, "My Garnet").expect("stored");
        assert_eq!(mine.record.name, "my garnet");
        assert_eq!(raw(page, "Neighbor"), neighbor);

        pick_material(page, "my garnet");
        open_editor(page);
        put_raw("My Garnet", &theirs);
        press_button(page, "delete-button");
        page.press("Return");
        assert_eq!(raw(page, "My Garnet").as_deref(), Some(theirs.as_str()));

        press_button(page, "delete-button");
        page.press("Return");
        assert_eq!(raw(page, "My Garnet"), None);
        assert_eq!(raw(page, "Neighbor"), neighbor);
    });
}
