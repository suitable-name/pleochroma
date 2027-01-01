//! Color zones and patterns in the material editor: a copy of Ametrine keeps both halves, and
//! the pattern buttons act on the saved material the dialog shows, never on a typed name.

use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::GemMaterial,
    zoning::{ZoneAbsorption, ZonedAbsorption},
};
use pleochroma_cut_core::{
    MaterialSelection,
    material::absorption_bands_to_json,
    rough_plan::zoned_plan::{base_zone_bands, decode_zoned, encode_zoned},
};
use pleochroma_editor::{
    color_pattern::records::{pattern_save_records, uniform_pattern_from_bands},
    material_lookup::design_host_material,
};
use pleochroma_web::{
    ColorPatternModel, ColorPatternSectionModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::custom_material_store::{
    StoredCustomMaterial, encode, stored_with_pattern,
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, center_points_design, file_text},
    material_editor::{
        editor_open, material, open_editor, open_stage, pick_material, press_button, put_raw, raw,
        rename, said, stored,
    },
};

fn design_of(material: &str) -> String {
    let mut design = center_points_design(41.0);
    design.material = MaterialSelection {
        name: Some(material.to_owned()),
        ..MaterialSelection::default()
    };
    file_text(&design)
}

/// A stored material with a one-color pattern of `center_nm`.
pub fn patterned(name: &str, center_nm: f32) -> StoredCustomMaterial {
    let base = material(name, 1.76);
    let pattern = uniform_pattern_from_bands(vec![[center_nm, 40.0, 0.2]], 7.0);
    let records = pattern_save_records(&base.record, &pattern, 7.0).expect("the pattern saves");
    stored_with_pattern(&base, records)
}

/// A stored material with band colors and no pattern.
fn banded(name: &str) -> StoredCustomMaterial {
    let mut held = material(name, 1.7);
    held.record.absorption_bands_json = absorption_bands_to_json(&[[450.0, 40.0, 0.2]]);
    held
}

/// Save As on the built-in Ametrine stores both zones and its
/// quartz optics under the new name; one zone's color edited in the pattern window stays with
/// the copy on a design and after a reload, the other zone and the built-in as before. Fails
/// when only the destination is read for zones.
#[test]
fn a_copy_of_ametrine_keeps_both_zones() {
    let built_in = GemMaterial::by_name("Ametrine").expect("a built-in");
    let zones = built_in.zoning.clone().expect("zoned");
    let mut browser = Browser::new();
    browser.page(|page| {
        open_stage(page, &design_of("Ametrine"));
        open_editor(page);
        rename(page, "My Ametrine");
        press_button(page, "save-button");

        let copy = stored(page, "My Ametrine").expect("stored");
        let held = decode_zoned(copy.zoning_json.as_deref().expect("zones")).expect("zones");
        assert_eq!(held, zones);
        assert_eq!(copy.record.birefringence.to_bits(), 0.0091_f32.to_bits());
        assert_eq!(copy.record.crystal_system.as_deref(), Some("Trigonal"));
        assert!((copy.record.refractive_index - built_in.dispersion.n_d()).abs() < 1e-4);
        assert!((copy.record.dispersion - built_in.dispersion.delta_f_c()).abs() < 1e-4);
        assert_eq!(
            copy.record.optical_character.as_deref(),
            Some("UniaxialPositive")
        );
        page.wait_ms(3_000);
    });
    let edited = browser.page(|page| {
        open_over(page, &design_of("Ametrine"));
        {
            let app = page.app();
            let copy = app
                .custom_materials
                .iter()
                .find(|held| held.name == "My Ametrine")
                .expect("the reloaded library builds it");
            assert_eq!(copy.zoning.as_ref(), Some(&zones));
        }
        pick_material(page, "My Ametrine");
        open_editor(page);
        page.click_control("Edit Pattern...");
        let window = page.ui().global::<ColorPatternModel>();
        assert!(window.get_open());
        // The first card's first color tile, to a green no half of Ametrine has.
        window.invoke_select_layer(crate::color_pattern_edit::layer_id(page, 0));
        page.settle();
        let tile = window.get_color_tiles().row_data(0).expect("a color tile");
        window.invoke_open_picker(tile.slot);
        window.invoke_picker_lch_changed(60.0, 50.0, 140.0);
        window.invoke_picker_applied();
        finish_color(page);
        window.invoke_save();
        finish_color(page);

        let held = stored(page, "My Ametrine").expect("stored");
        let held = decode_zoned(held.zoning_json.as_deref().expect("zones")).expect("zones");
        assert_eq!(held.zones.len(), zones.zones.len());
        let base_changed = held.base != zones.base;
        let zone_changed = held.zones != zones.zones;
        assert!(
            base_changed != zone_changed,
            "exactly one of the two halves"
        );
        held
    });
    browser.page(|page| {
        // The design that was open at the pattern's Save comes back with the library's
        // material, not with a copy of the colors from before.
        assert_follows_library(page, &edited);

        // Applied to another design: its stone carries the edited zones.
        open_over(page, &design_of("Sapphire"));
        assert_eq!(material_name(page).as_deref(), Some("Sapphire"));
        pick_material(page, "My Ametrine");
        page.wait_ms(3_000);
    });
    browser.page(|page| {
        assert_follows_library(page, &edited);
        assert_eq!(
            GemMaterial::by_name("Ametrine").expect("a built-in").zoning,
            Some(zones.clone())
        );
    });
}

/// Opens `design` over the autosaved one, discarding its unsaved changes when the app asks.
fn open_over(page: &Page, design: &str) {
    open_stage(page, design);
    if page.has("Discard") {
        page.click_control("Discard");
        page.wait_ms(300);
        page.workers().finish_solves();
    }
}

/// The open design's material name.
fn material_name(page: &Page) -> Option<String> {
    let app = page.app();
    let open = app.design.as_ref().expect("a design is open");
    open.session.design.material.name.clone()
}

/// The restored design names the library's "My Ametrine" and its stone carries `zones`.
fn assert_follows_library(page: &Page, zones: &ZonedAbsorption) {
    page.wait_ms(300);
    assert_eq!(material_name(page).as_deref(), Some("My Ametrine"));
    let app = page.app();
    let design = &app
        .design
        .as_ref()
        .expect("the design is back")
        .session
        .design;
    let stone = design_host_material(design, &app.custom_materials).expect("resolves");
    assert_eq!(stone.zoning.as_ref(), Some(zones));
}

/// Lets the pattern window's color solve and its writes finish.
fn finish_color(page: &Page) {
    for _ in 0..3 {
        page.wait_ms(500);
        page.workers().finish_solves();
    }
    page.settle();
}

/// A new swatch on a zoned custom material reaches its base
/// zone's stored color and leaves the shaped zone alone. Fails when the zones keep the old
/// color.
#[test]
fn a_new_swatch_reaches_the_base_zone() {
    let mut zoned = GemMaterial::by_name("Ametrine")
        .expect("a built-in")
        .zoning
        .expect("zoned");
    let violet = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(545.0, 40.0, 0.2)]);
    zoned.base = ZoneAbsorption::per_mm(violet);
    let mut held = material("Zoned", 1.55);
    held.zoning_json = Some(encode_zoned(&zoned).expect("encodes"));
    let mut browser = Browser::new();
    browser.page(|_| put_raw("Zoned", &encode(&held)));
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        pick_material(page, "Zoned");
        open_editor(page);
        page.click_control("Blue body color");
        press_button(page, "save-button");
        page.press("Return");

        let saved = stored(page, "Zoned").expect("stored");
        let after = decode_zoned(saved.zoning_json.as_deref().expect("zones")).expect("zones");
        assert_ne!(after.base, zoned.base);
        assert_eq!(after.zones, zoned.zones);
        let centres: Vec<f32> = base_zone_bands(&after.base)
            .iter()
            .map(|row| row[0])
            .collect();
        assert_ne!(centres.len(), 0);
        assert!(
            centres
                .iter()
                .all(|centre| [620.0, 540.0, 450.0].contains(centre)),
            "{centres:?}"
        );
    });
}

/// Zones kept from a replaced material that the dialog was not opened on take the dialog's
/// color in their base zone and keep their shaped zones.
#[test]
fn an_overwritten_material_keeps_its_zones_in_the_new_color() {
    let mut zoned = GemMaterial::by_name("Ametrine")
        .expect("a built-in")
        .zoning
        .expect("zoned");
    let violet = AbsorptionTensor::isotropic(vec![AbsorptionBand::new(545.0, 40.0, 0.2)]);
    zoned.base = ZoneAbsorption::per_mm(violet);
    let mut held = material("Zoned", 1.55);
    held.zoning_json = Some(encode_zoned(&zoned).expect("encodes"));
    let other = material("Other", 1.55);
    let mut browser = Browser::new();
    browser.page(|_| {
        put_raw("Zoned", &encode(&held));
        put_raw("Other", &encode(&other));
    });
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        pick_material(page, "Other");
        open_editor(page);
        rename(page, "Zoned");
        page.click_control("Blue body color");
        press_button(page, "save-button");
        page.press("Return");

        let saved = stored(page, "Zoned").expect("stored");
        let after = decode_zoned(saved.zoning_json.as_deref().expect("zones")).expect("zones");
        assert_ne!(after.base, zoned.base);
        assert_eq!(after.zones, zoned.zones);
        let centres: Vec<f32> = base_zone_bands(&after.base)
            .iter()
            .map(|row| row[0])
            .collect();
        assert_ne!(centres.len(), 0);
        assert!(
            centres
                .iter()
                .all(|centre| [620.0, 540.0, 450.0].contains(centre)),
            "{centres:?}"
        );
    });
}

/// The control: a new material opened on a plain built-in is not
/// zoned.
#[test]
fn a_copy_of_a_plain_material_is_unzoned() {
    Browser::new().page(|page| {
        open_stage(page, &design_of("Sapphire"));
        open_editor(page);
        rename(page, "My Sapphire");
        press_button(page, "save-button");
        let copy = stored(page, "My Sapphire").expect("stored");
        assert_eq!((copy.zoning_json, copy.pattern_json), (None, None));
    });
}

/// With another material's name typed, Remove, Edit and Add
/// change and open nothing; opening that material itself removes its pattern alone. Fails
/// when the buttons resolve their target from the name field.
#[test]
fn pattern_actions_never_reach_a_merely_typed_name() {
    let mut browser = Browser::new();
    browser.page(|_| {
        for held in [
            patterned("First", 500.0),
            patterned("Second", 620.0),
            banded("Third"),
        ] {
            put_raw(&held.record.name, &encode(&held));
        }
    });
    browser.page(|page| {
        open_stage(page, &center_points(41.0));
        let before = (stored(page, "First"), stored(page, "Second"));

        pick_material(page, "First");
        open_editor(page);
        rename(page, "Second");
        let section = page.ui().global::<ColorPatternSectionModel>();
        assert!(section.get_renamed());
        page.click_control("Remove Pattern");
        page.click_control("Edit Pattern...");
        // The handlers refuse too, not only the disabled buttons.
        section.invoke_remove_pattern();
        section.invoke_edit_pattern();
        page.settle();
        assert!(!page.ui().global::<ColorPatternModel>().get_open());
        assert_eq!((stored(page, "First"), stored(page, "Second")), before);
        assert!(said(page, "warning", "Save the material first"));
        press_button(page, "cancel-button");
        page.click_control("Discard");

        pick_material(page, "Third");
        open_editor(page);
        rename(page, "Second");
        page.click_control("Add Pattern...");
        section.invoke_add_pattern();
        page.settle();
        assert!(!page.ui().global::<ColorPatternModel>().get_open());
        press_button(page, "cancel-button");
        page.click_control("Discard");
        assert!(!editor_open(page));

        pick_material(page, "Second");
        open_editor(page);
        // Another tab changes the row first: the removal is refused and keeps its bytes.
        let theirs = encode(&patterned("Second", 450.0));
        put_raw("Second", &theirs);
        page.click_control("Remove Pattern");
        assert_eq!(raw(page, "Second").as_deref(), Some(theirs.as_str()));
        assert!(said(page, "error", "changed in this browser"));
        page.click_control("Remove Pattern");
        let second = stored(page, "Second").expect("stored");
        assert_eq!((second.pattern_json, second.zoning_json), (None, None));
        assert_eq!(stored(page, "First"), before.0);
    });
}
