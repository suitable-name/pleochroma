//! The custom material of a design, from the Material list to every file and back: what a
//! save carries, whose data a design file's material is traced and written with, and when the
//! file's material leaves the page again.
//!
//! The native page has a database double and no real `IndexedDB`; downloads are kept as bytes.

use pleochroma::optics::{materials::GemMaterial, zoning::ZonedAbsorption};
use pleochroma_cut_core::{
    design::Design,
    native::{
        CustomMaterialSnapshot, DesignExtras, LoadedDesign, design_from_str, design_to_string,
    },
    rough_plan::zoned_plan::encode_zoned,
};
use pleochroma_editor::color_pattern::records::{pattern_save_records, stored_zones_pattern};
use pleochroma_web::{
    AppModel, CompareModel, InspectorModel, LibraryModel, MaterialEditorModel, RawTextModel,
    StoneModel, VariantsModel,
    harness::{Browser, Download, Page, database::Value},
};
use pleochroma_web_core::{
    custom_material_store::{StoredCustomMaterial, encode, stored_with_pattern},
    design_state::DesignState,
    document_material::specific_gravities,
};
use slint::{ComponentHandle, Model};

use crate::{
    autosave::autosaved,
    designs::{center_points, center_points_design, design_text, file_text, type_pavilion_angle},
    material_editor::{
        material, open_editor, open_stage, pick_material, press_button, put_raw, raw, rename, said,
        stored,
    },
    stones::{CUSTOM_NAME, rich},
};

/// The library's material of these tests.
const GARNET: &str = "My Garnet";
/// The name a file's [`CUSTOM_NAME`] is selected under.
const CARRIED: &str = "Tilted Test Stone (from design file)";
/// Past the autosave's quiet time (2 s).
const AUTOSAVED_MS: u64 = 2_500;

/// [`GARNET`] with index 1.76 and specific gravity 3.9.
fn garnet() -> StoredCustomMaterial {
    let mut held = material(GARNET, 1.76);
    held.record.specific_gravity = Some(3.9);
    held
}

/// Puts `record` in the library before the next page loads.
fn seed_library(browser: &mut Browser, record: StoredCustomMaterial) {
    browser.before_next_load(move || {
        let name = record.record.name.clone();
        put_raw(&name, &encode(&record));
    });
}

/// A stone 8 mm wide in the template's material.
fn wide_stone() -> String {
    let mut design: Design = center_points_design(41.0);
    design.girdle_diameter_mm = Some(8.0);
    file_text(&design)
}

/// Runs `press` and returns the file it downloaded.
pub fn download(page: &Page, press: impl FnOnce()) -> Download {
    let before = page.downloads().len();
    press();
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
    let downloads = page.downloads();
    assert_eq!(downloads.len(), before + 1, "{:?}", page.toasts());
    downloads[before].clone()
}

pub fn text_of(file: &Download) -> String {
    String::from_utf8(file.bytes.clone()).expect("a text file")
}

fn save_design(page: &Page) -> String {
    text_of(&download(page, || {
        page.ui().global::<AppModel>().invoke_save_design();
        page.settle();
    }))
}

fn parsed(text: &str) -> LoadedDesign {
    design_from_str(text).expect("a readable design file")
}

/// The name the design file states and the index of the data it carries.
fn carried_by(text: &str) -> (Option<String>, Option<f64>) {
    let loaded = parsed(text);
    let index = loaded
        .restorable_custom_material
        .map(|snapshot| snapshot.mean_ri);
    (loaded.design.material.name, index)
}

fn close_to(found: Option<f64>, expected: f64) -> bool {
    found.is_some_and(|found| (found - expected).abs() < 1e-3)
}

fn design_material(page: &Page) -> Option<String> {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.material.name.clone()
}

/// The index the open design is traced with.
fn traced_index(page: &Page) -> f64 {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state
        .session
        .design
        .effective_refractive_index_with(&app.custom_materials)
}

fn options(page: &Page) -> Vec<String> {
    page.ui()
        .global::<StoneModel>()
        .get_material_options()
        .iter()
        .map(String::from)
        .collect()
}

/// Every design file text in `value`.
fn design_texts(value: &Value, found: &mut Vec<String>) {
    match value {
        Value::Bytes(bytes) => found.extend(String::from_utf8(bytes.clone()).ok()),
        Value::Text(text) => found.push(text.clone()),
        Value::List(items) => items.iter().for_each(|item| design_texts(item, found)),
        Value::Record(fields) => fields
            .iter()
            .for_each(|(_, field)| design_texts(field, found)),
        Value::Number(_) | Value::Bool(_) | Value::Nothing => {}
    }
}

/// Fails if a material picked from the list is saved without its data: the file would open as
/// an unknown material, with no index and no carat weight.
#[test]
fn a_picked_library_material_travels_with_the_saved_file() {
    let mut browser = Browser::new();
    seed_library(&mut browser, garnet());
    let file = browser.page(|page| {
        open_stage(page, &wide_stone());
        pick_material(page, GARNET);
        save_design(page)
    });
    let (name, index) = carried_by(&file);
    assert_eq!(name.as_deref(), Some(GARNET));
    assert!(close_to(index, 1.76), "{index:?}");

    Browser::new().page(|page| {
        open_stage(page, &file);
        assert!((traced_index(page) - 1.76).abs() < 1e-3);
        let app = page.app();
        let state = app.design.as_ref().expect("a design is open");
        let selected = state.session.design.material.name.clone();
        let gravity = specific_gravities(DesignState::embedded(state), &app.custom_records)
            .into_iter()
            .find(|(name, _)| Some(name) == selected.as_ref())
            .map(|(_, gravity)| gravity);
        assert!(close_to(gravity, 3.9), "{gravity:?}");
    });
}

/// Fails if Save to Library or the autosave drops the data, or a reload moves a design whose
/// material the library holds with equal data onto a "(from design file)" copy.
#[test]
fn the_library_copy_and_the_autosave_carry_the_data_and_a_reload_keeps_the_name() {
    let mut browser = Browser::new();
    seed_library(&mut browser, garnet());
    browser.page(|page| {
        open_stage(page, &wide_stone());
        pick_material(page, GARNET);
        page.ui().global::<LibraryModel>().invoke_save_current();
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(AUTOSAVED_MS);

        let mut texts = Vec::new();
        for (_, value) in page.storage().records("files") {
            design_texts(&value, &mut texts);
        }
        assert!(
            texts.iter().any(|text| {
                design_from_str(text).is_ok() && close_to(carried_by(text).1, 1.76)
            }),
            "the library copy carries the data"
        );
        let autosave = autosaved(page).expect("an autosave");
        assert!(close_to(carried_by(&autosave).1, 1.76), "{autosave}");
    });
    for new_tab in [false, true] {
        if new_tab {
            browser.close_tab();
        }
        browser.page(|page| {
            page.wait_ms(300);
            page.workers().finish_solves();
            assert_eq!(design_material(page).as_deref(), Some(GARNET), "{new_tab}");
            let app = page.app();
            let state = app.design.as_ref().expect("a design is open");
            assert!(state.embedded().is_none(), "new tab: {new_tab}");
        });
    }
}

/// Fails if a save writes the data a material had when it was applied instead of the data it
/// has now.
#[test]
fn an_edited_library_material_is_saved_with_its_new_data() {
    Browser::new().page(|page| {
        open_stage(page, &center_points(41.0));
        open_editor(page);
        rename(page, GARNET);
        press_button(page, "apply-button");
        let first = carried_by(&save_design(page)).1;

        open_editor(page);
        page.ui()
            .global::<MaterialEditorModel>()
            .set_refractive_index(1.9);
        press_button(page, "save-button");
        page.press("Return");
        let held = stored(page, GARNET).expect("kept").record.refractive_index;
        assert!((held - 1.9).abs() < 1e-3, "the library has the edit");

        let second = carried_by(&save_design(page)).1;
        assert!(close_to(second, 1.9), "{first:?} then {second:?}");
    });
}

/// A file cut in [`CUSTOM_NAME`] with data of its own: index 1.768, specific gravity 3.9 and
/// a default Crystal Axis.
fn own_data_file() -> String {
    let snapshot = CustomMaterialSnapshot::new(
        1.768,
        0.008,
        // Negative, as Uniaxial (-) says: the Material Editor saves nothing that contradicts.
        -0.018,
        Some(3.9),
        "Trigonal",
        "UniaxialNegative",
    )
    .with_default_orientation(Some(30.0), Some(120.0), None);
    let mut design = rich(CUSTOM_NAME);
    design.girdle_diameter_mm = Some(8.0);
    let extras = DesignExtras {
        custom_material: Some(&snapshot),
        ..DesignExtras::default()
    };
    design_to_string(&design, None, &extras).expect("the design saves")
}

/// The Edit as Text text, `.asc`, `.gcs` and HTML cutting sheet of the open design.
fn written_files(page: &Page) -> [String; 4] {
    let model = page.ui().global::<RawTextModel>();
    model.invoke_open();
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
    let text = model.get_text().to_string();
    model.set_is_open(false);
    page.settle();
    let app = page.ui().global::<AppModel>();
    let asc = text_of(&download(page, || app.invoke_save_asc()));
    let gcs = text_of(&download(page, || app.invoke_save_gcs()));
    let sheet = text_of(&download(page, || app.invoke_download_cutting_sheet()));
    [text, asc, gcs, sheet]
}

/// Fails if a file's material is traced or written with a library material of the same name:
/// every text must be the one an empty library gives, the library's record must stay, and the
/// file's material must leave with its design.
#[test]
fn a_files_material_wins_over_a_library_material_of_its_name_and_leaves_with_it() {
    let file = own_data_file();
    let alone = Browser::new().page(|page| {
        open_stage(page, &file);
        written_files(page)
    });
    let mut other = material(CUSTOM_NAME, 1.60);
    other.record.specific_gravity = Some(2.5);
    let seeded = encode(&other);
    let mut browser = Browser::new();
    seed_library(&mut browser, other);
    browser.page(|page| {
        open_stage(page, &file);
        assert_eq!(design_material(page).as_deref(), Some(CARRIED));
        assert!((traced_index(page) - 1.768).abs() < 1e-3);
        assert!(options(page).iter().any(|option| option == CUSTOM_NAME));
        assert!(options(page).iter().any(|option| option == CARRIED));

        let written = written_files(page);
        for (kind, (with, without)) in ["text", "asc", "gcs", "sheet"]
            .iter()
            .zip(written.iter().zip(&alone))
        {
            assert_eq!(with, without, "{kind}");
            assert!(!with.contains("from design file"), "{kind}");
        }
        let line = written[1]
            .lines()
            .find(|line| line.starts_with("I "))
            .expect("an index line");
        let index = line.split_whitespace().nth(1).and_then(|v| v.parse().ok());
        assert!(close_to(index, 1.768), "{line}");
        assert!(written[3].contains("ct at 8.00 mm"), "a carat weight");
        assert!(written[3].contains("Orientation"), "the default axis");

        let saved = save_design(page);
        let (name, index) = carried_by(&saved);
        assert_eq!(name.as_deref(), Some(CUSTOM_NAME));
        assert!(close_to(index, 1.768), "{index:?}");
        assert_eq!(raw(page, CUSTOM_NAME).as_deref(), Some(seeded.as_str()));

        pick_material(page, CUSTOM_NAME);
        assert!((traced_index(page) - 1.60).abs() < 1e-3);
        page.click("Undo");
        assert_eq!(design_material(page).as_deref(), Some(CARRIED));
        assert!((traced_index(page) - 1.768).abs() < 1e-3, "after Undo");

        page.drop_file("other.psdd", center_points(44.0).into_bytes());
        if page.has("Discard") {
            page.click_control("Discard");
        }
        page.wait_ms(300);
        page.workers().finish_solves();
        assert_ne!(design_material(page).as_deref(), Some(CARRIED));
        let app = page.app();
        assert!(app.custom_materials.iter().all(|gem| gem.name != CARRIED));
        let library = app
            .custom_materials
            .iter()
            .find(|gem| gem.name == CUSTOM_NAME)
            .expect("the library's material stays");
        assert!((f64::from(library.dispersion.n_d()) - 1.60).abs() < 1e-3);
    });
}

/// The color zones the page traces the open design's material with.
fn traced_zones(page: &Page) -> Option<ZonedAbsorption> {
    let name = design_material(page)?;
    let app = page.app();
    app.custom_materials
        .iter()
        .find(|gem| gem.name == name)?
        .zoning
        .clone()
}

/// Fails if a material's Color Pattern, or zones stored without one, do not reach the saved
/// file: opened with an empty library, the stone would be one color.
#[test]
fn a_color_pattern_and_stored_zones_travel_with_the_saved_file() {
    let ametrine = GemMaterial::by_name("Ametrine")
        .expect("a built-in")
        .zoning
        .expect("zoned");
    let zones = encode_zoned(&ametrine).expect("encodes");
    let mut two_colors = material("Zoned", 1.55);
    two_colors.zoning_json = Some(zones.clone());
    // The same zones saved as a Color Pattern (a one-color pattern stores no zones).
    let base = material("Melon", 1.76);
    let pattern = stored_zones_pattern("Melon", &zones, false).expect("a pattern");
    let records = pattern_save_records(&base.record, &pattern, 8.0).expect("saves");
    for held in [stored_with_pattern(&base, records), two_colors] {
        let name = held.record.name.clone();
        let mut browser = Browser::new();
        seed_library(&mut browser, held);
        let (file, before) = browser.page(|page| {
            open_stage(page, &wide_stone());
            pick_material(page, &name);
            (save_design(page), traced_zones(page))
        });
        let before = before.expect("the library's material has zones");

        Browser::new().page(|page| {
            open_stage(page, &file);
            let found = traced_zones(page).expect("the file's material has zones");
            assert_eq!(found.zones.len(), before.zones.len(), "{name}");
            for (found, held) in found.zones.iter().zip(&before.zones) {
                assert_eq!(found.shape, held.shape, "{name}");
            }
        });
    }
}

/// Fails if the PDF sheet of a file's own material is made from another name, index or
/// specific gravity than the file's, or is not made at all.
#[test]
fn the_pdf_sheet_of_a_files_material_states_the_files_data() {
    Browser::new().page(|page| {
        open_stage(page, &own_data_file());
        {
            let app = page.app();
            let state = app.design.as_ref().expect("a design is open");
            let printed = app.printed_material(state).expect("sheet inputs");
            assert_eq!(printed.design.material.name.as_deref(), Some(CUSTOM_NAME));
            let index = printed
                .design
                .effective_refractive_index_with(&printed.custom);
            assert!((index - 1.768).abs() < 1e-3, "{index}");
            let gravity = printed
                .specific_gravity
                .iter()
                .find(|(name, _)| name == CUSTOM_NAME)
                .map(|(_, gravity)| *gravity);
            assert!(close_to(gravity, 3.9), "{gravity:?}");
        }
        let app = page.ui().global::<AppModel>();
        let pdf = download(page, || app.invoke_download_cutting_sheet_pdf());
        assert!(pdf.bytes.starts_with(b"%PDF"));
    });
}

/// Fails if the Material Editor treats the file's material as a library record, or stores a
/// material under the name the design selects it by.
#[test]
fn the_editor_opens_a_files_material_as_a_copy() {
    let file = own_data_file();
    Browser::new().page(|page| {
        open_stage(page, &file);
        open_editor(page);
        let model = page.ui().global::<MaterialEditorModel>();
        assert_eq!(model.get_name_text().as_str(), CUSTOM_NAME);
        assert!((model.get_refractive_index() - 1.768).abs() < 1e-3);
        rename(page, CARRIED);
        press_button(page, "save-button");
        assert!(
            said(page, "error", "for its embedded material"),
            "{:?}",
            page.toasts()
        );
        assert!(stored(page, CARRIED).is_none());
    });

    let mut browser = Browser::new();
    seed_library(&mut browser, material(CUSTOM_NAME, 1.60));
    browser.page(|page| {
        open_stage(page, &file);
        open_editor(page);
        let name = page.ui().global::<MaterialEditorModel>().get_name_text();
        assert_eq!(name.as_str(), format!("{CUSTOM_NAME} 2"));
    });
}

/// Fails if a saved variant loses its material's data: after the library's material changed,
/// the variant must open on the data it was saved with.
#[test]
fn a_variant_keeps_its_materials_data_when_the_library_changes() {
    let mut browser = Browser::new();
    seed_library(&mut browser, garnet());
    browser.page(|page| {
        page.click("Advanced Interface");
        open_stage(page, &wide_stone());
        pick_material(page, GARNET);
        let variants = page.ui().global::<VariantsModel>();
        variants.invoke_begin_save(-1);
        page.settle();
        variants.invoke_submit_form();
        page.wait_ms(500);

        open_editor(page);
        page.ui()
            .global::<MaterialEditorModel>()
            .set_refractive_index(1.9);
        press_button(page, "save-button");
        page.press("Return");
        type_pavilion_angle(page, "43");
        page.workers().finish_solves();

        let row = variants.get_rows().row_data(0).expect("the saved variant");
        variants.invoke_open_variant(row.key);
        page.wait_ms(500);
        page.workers().finish_solves();
        assert_eq!(
            design_material(page).as_deref(),
            Some("My Garnet (from design file)")
        );
        assert!((traced_index(page) - 1.76).abs() < 1e-3);
    });
}

/// Fails if Compare Pictures gives the open document a material of a compared variant, while
/// the dialog is open or after it closed.
#[test]
fn a_picture_comparison_leaves_the_material_list_alone() {
    let mut browser = Browser::new();
    seed_library(&mut browser, garnet());
    browser.page(|page| {
        page.click("Advanced Interface");
        open_stage(page, &wide_stone());
        pick_material(page, GARNET);
        let variants = page.ui().global::<VariantsModel>();
        variants.invoke_begin_save(-1);
        page.settle();
        variants.invoke_submit_form();
        page.wait_ms(500);

        // The library's material moves on: the variant's data is in no list any more.
        open_editor(page);
        page.ui()
            .global::<MaterialEditorModel>()
            .set_refractive_index(1.9);
        press_button(page, "save-button");
        page.press("Return");
        page.wait_ms(1000);
        page.workers().finish_solves();
        let listed = options(page);
        let text = design_text(page);

        page.show_inspector_tab(4);
        page.ui().global::<InspectorModel>().set_history_view(1);
        page.settle();
        variants.set_compare_first(0);
        variants.set_compare_second(1);
        variants.invoke_compare_pictures();
        page.wait_ms(500);
        page.workers().finish_solves();

        let compare = page.ui().global::<CompareModel>();
        assert!(compare.get_is_open(), "{:?}", page.toasts());
        assert!(!compare.get_before_unavailable());
        let unchanged = |when: &str| {
            let now = options(page);
            assert_eq!(now, listed, "{when}");
            assert!(
                now.iter().all(|name| !name.ends_with("(from design file)")),
                "{when}: {now:?}"
            );
            assert_eq!(design_text(page), text, "{when}");
        };
        unchanged("while the dialog is open");
        compare.invoke_close();
        page.wait_ms(300);
        unchanged("after it closed");
    });
}

/// Fails if a value the loader cannot use is not named when the file is opened or its autosave
/// restored, or a whole file gets a "Notes:".
#[test]
fn load_notes_are_told_on_open_and_on_restore() {
    let whole = wide_stone();
    let damaged =
        format!("{whole}\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n");
    for (text, noted) in [(whole, false), (damaged, true)] {
        let mut browser = Browser::new();
        browser.page(|page| {
            open_stage(page, &text);
            assert_eq!(
                said(page, "warning", "Notes: "),
                noted,
                "{:?}",
                page.toasts()
            );
            assert_eq!(said(page, "warning", "Future Silk"), noted);
            page.wait_ms(AUTOSAVED_MS);
        });
        browser.close_tab();
        browser.page(|page| {
            page.wait_ms(300);
            page.workers().finish_solves();
            let restored = "Restored your last design. Notes: ";
            assert_eq!(
                said(page, "warning", restored),
                noted,
                "{:?}",
                page.toasts()
            );
        });
    }
}

/// [`wide_stone`], and the same with a value the loader cannot use.
fn whole_and_damaged() -> [(String, bool); 2] {
    let whole = wide_stone();
    let damaged =
        format!("{whole}\n[render_effects.inclusions]\npreset = \"Future Silk\"\ndensity = 0.5\n");
    [(whole, false), (damaged, true)]
}

/// Fails if opening a variant drops the loader's notes on it, or a whole one gets a "Notes:".
#[test]
fn a_variants_load_notes_are_told_when_it_is_opened() {
    for (text, noted) in whole_and_damaged() {
        Browser::new().page(|page| {
            page.click("Advanced Interface");
            open_stage(page, &text);
            let variants = page.ui().global::<VariantsModel>();
            variants.invoke_begin_save(-1);
            page.settle();
            variants.invoke_submit_form();
            page.wait_ms(500);
            type_pavilion_angle(page, "43");
            page.workers().finish_solves();

            let row = variants.get_rows().row_data(0).expect("the saved variant");
            variants.invoke_open_variant(row.key);
            page.wait_ms(500);
            page.workers().finish_solves();
            let opened = page
                .toasts()
                .into_iter()
                .find(|toast| toast.message.contains("Undo takes it back"))
                .expect("the variant's message");
            assert_eq!(
                opened.message.contains("Notes: "),
                noted,
                "{}",
                opened.message
            );
            assert_eq!(opened.message.contains("Future Silk"), noted);
            assert_eq!(opened.kind == "warning", noted, "{}", opened.kind);
        });
    }
}

/// Fails if a library download drops the loader's notes on the stored file, or a whole one
/// gets a "Notes:".
#[test]
fn a_library_downloads_load_notes_are_told() {
    for (text, noted) in whole_and_damaged() {
        Browser::new().page(|page| {
            open_stage(page, &text);
            let library = page.ui().global::<LibraryModel>();
            library.invoke_save_current();
            page.wait_ms(300);
            page.workers().finish_solves();
            library.invoke_open_library();
            page.wait_ms(500);
            let row = library.get_rows().row_data(0).expect("the saved design");
            library.invoke_select(row.id);
            page.settle();
            download(page, || library.invoke_export_selected());
            let told = page
                .toasts()
                .into_iter()
                .find(|toast| toast.message.starts_with("Downloaded "))
                .expect("the download's message");
            assert_eq!(told.message.contains("Notes: "), noted, "{}", told.message);
            assert_eq!(told.message.contains("Future Silk"), noted);
            assert_eq!(told.kind == "warning", noted, "{}", told.kind);
        });
    }
}

/// Fails if the sentence on unused per-axis curves, which both the carried material and the
/// loader raise, is shown twice.
#[test]
fn unused_curves_are_said_once_on_open() {
    let mut snapshot =
        CustomMaterialSnapshot::new(1.76, 0.02, -0.008, None, "Trigonal", "UniaxialNegative");
    snapshot.dispersion_model_e = Some(pleochroma_formats::native::DispersionModelDto::Cauchy {
        a: 1.8,
        b: 0.0105,
        c: 0.0,
    });
    let extras = DesignExtras {
        custom_material: Some(&snapshot),
        ..DesignExtras::default()
    };
    let text = design_to_string(&rich(CUSTOM_NAME), None, &extras).expect("the design saves");
    Browser::new().page(|page| {
        open_stage(page, &text);
        let times: usize = page
            .toasts()
            .iter()
            .map(|toast| {
                toast
                    .message
                    .matches("per-axis curves are not used")
                    .count()
            })
            .sum();
        assert_eq!(times, 1, "{:?}", page.toasts());
    });
}

/// Fails if a material nobody here holds is saved without saying that its data is missing, or
/// the file loses the name.
#[test]
fn a_material_without_data_is_saved_with_a_warning() {
    let text = design_to_string(&rich("Nobody Stone"), None, &DesignExtras::default())
        .expect("the design saves");
    Browser::new().page(|page| {
        open_stage(page, &text);
        let (name, index) = carried_by(&save_design(page));
        assert_eq!(name.as_deref(), Some("Nobody Stone"));
        assert_eq!(index, None);
        assert!(
            said(page, "warning", "'Nobody Stone' is not on this device"),
            "{:?}",
            page.toasts()
        );
    });
}
