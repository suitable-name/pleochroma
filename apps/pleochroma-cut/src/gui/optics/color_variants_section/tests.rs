use super::{
    super::color_variant_store::{
        COLOR_VARIANT_FORMAT_VERSION, delete_user_color_variant, load_user_color_variant,
        rename_user_color_variant, user_color_variants,
    },
    *,
};
use crate::{MessageModel, gui::messages};
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::AbsorptionUnit,
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::model::zoning::MaterialColorVariantRow;
use slint::Model;

fn sapphire_host() -> GemMaterial {
    GemMaterial::sapphire()
}

fn host_named(name: &str) -> GemMaterial {
    GemMaterial::new_custom(name, 1.5, 0.01, 0.0, [0.0; 3])
}

/// A saved Sapphire variant.
fn saved(key: &str, label: &str) -> ColorVariant {
    ColorVariant {
        key: key.to_owned(),
        label: label.to_owned(),
        material: "Sapphire".to_owned(),
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::energy(540.0, 3000.0, 0.6)],
            vec![AbsorptionBand::energy(450.0, 3000.0, 0.3)],
        ),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
        provenance: VariantProvenance::User,
    }
}

#[test]
fn the_material_default_leads_and_the_saved_variants_follow_the_built_in_ones() {
    let rows = rows_for(&sapphire_host(), &[saved("user.1", "Mine")]);
    assert_eq!(rows[0].variant.label, "Material Default");
    assert!(!rows[0].saved, "the material's own color is read-only");
    assert_eq!(rows[0].detail, "The material's own color");
    let last = rows.last().expect("rows");
    assert_eq!(last.variant.key, "user.1");
    assert!(last.saved && !last.estimated);
    assert_eq!(last.detail, "Saved by you");
    assert!(
        rows[..rows.len() - 1].iter().all(|row| !row.saved),
        "built-in rows are never offered rename or delete"
    );
}

#[test]
fn a_saved_variant_of_another_material_is_not_listed() {
    let mut other = saved("user.2", "Rubies");
    other.material = "Ruby".to_owned();
    let rows = rows_for(&sapphire_host(), &[other]);
    assert!(rows.iter().all(|row| row.variant.key != "user.2"));
}

#[test]
fn a_saved_variant_that_no_longer_fits_the_material_is_still_listed() {
    // An isotropic color on a pleochroic material would not be offered in the combo, but it
    // must stay reachable here so it can be renamed or deleted.
    let mut flat = saved("user.3", "Flat");
    flat.absorption = AbsorptionTensor::isotropic(flat.absorption.o_ray.clone());
    let rows = rows_for(&sapphire_host(), &[flat]);
    assert!(rows.iter().any(|row| row.variant.key == "user.3"));
}

#[test]
fn a_custom_material_lists_only_its_saved_variants() {
    let mut mine = saved("user.4", "Mine");
    mine.material = "My Own Corundum".to_owned();
    let rows = rows_for(&host_named("My Own Corundum"), &[mine]);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].saved);
}

#[test]
fn every_row_has_a_tooltip_and_a_swatch_and_a_pleochroic_one_names_its_directions() {
    for row in rows_for(&sapphire_host(), &[saved("user.1", "Mine")]) {
        assert!(!row.tip.is_empty(), "{}", row.variant.label);
        assert!(!row.tip.contains("colour"), "{}", row.variant.label);
    }
    let mine = row_of(&sapphire_host(), &saved("user.1", "Mine"));
    assert!(mine.tip.contains("Along the Axis: "), "{}", mine.tip);
    assert!(mine.tip.contains(" / Across the Axis: "));
    let diamond = rows_for(&GemMaterial::diamond(), &[]);
    assert!(diamond[0].tip.starts_with("Face-up color: "));
}

#[test]
fn an_estimated_built_in_is_marked_and_names_its_source() {
    let mut variant = saved("sapphire.estimated", "Estimated One");
    variant.provenance = VariantProvenance::BuiltIn {
        sources: vec!["Fe3+ bands of the corundum host; estimated".to_owned()],
        fit_record: None,
        estimated: true,
    };
    let row = row_of(&sapphire_host(), &variant);
    assert!(row.estimated && !row.saved);
    assert_eq!(row.detail, "Fe3+ bands of the corundum host; estimated");
    assert!(
        row.tip
            .ends_with("Estimated: Fe3+ bands of the corundum host; estimated"),
        "{}",
        row.tip
    );
    // A measured built-in carries its source but no mark.
    variant.provenance = VariantProvenance::BuiltIn {
        sources: vec!["Rossman spectrum".to_owned()],
        fit_record: None,
        estimated: false,
    };
    let measured = row_of(&sapphire_host(), &variant);
    assert!(!measured.estimated);
    assert!(!measured.tip.contains("Estimated"));
}

#[test]
fn duplicating_makes_an_editable_copy_with_a_unique_name() {
    let builtin = rows_for(&sapphire_host(), &[])[0].variant.clone();
    let copy = copy_of(&builtin, &["Material Default".to_owned()]);
    assert_eq!(copy.key, "", "the store gives it a key");
    assert_eq!(copy.label, "Material Default Copy");
    assert_eq!(copy.provenance, VariantProvenance::User);
    assert_eq!(copy.material, builtin.material);
    // Sapphire's own color is per model unit; its saved copy is per millimeter at the 7 mm
    // width, in the same pleochroic form.
    assert_eq!(builtin.unit, AbsorptionUnit::ModelUnit);
    assert_eq!(copy.unit, AbsorptionUnit::PerMm);
    assert!((copy.reference_path_mm - 7.0).abs() < 1e-6);
    assert!(copy.absorption.is_pleochroic);
    assert_eq!(
        tensor_rank(&copy.absorption),
        tensor_rank(&builtin.absorption)
    );
    let again = copy_of(&builtin, &["Material Default Copy".to_owned()]);
    assert_eq!(again.label, "Material Default Copy 2");
    let of_saved = copy_of(&saved("user.1", "Mine"), &[]);
    assert_eq!(of_saved.label, "Mine Copy");
}

/// The copy looks like the original in a 7 mm stone: the conversion keeps the color.
#[test]
fn a_converted_copy_has_the_color_of_the_original() {
    let host = sapphire_host();
    let original = rows_for(&host, &[])[0].variant.clone();
    let copy = copy_of(&original, &[]);
    let before = face_up_swatch(&original.absorption, original.unit, 7.0, &host).srgb;
    let after = face_up_swatch(&copy.absorption, copy.unit, 7.0, &host).srgb;
    for (b, a) in before.iter().zip(after) {
        assert!(b.abs_diff(a) <= 1, "{before:?} vs {after:?}");
    }
    // A per-millimeter source is copied bit for bit, width included.
    let mut mine = saved("user.1", "Mine");
    mine.reference_path_mm = 10.0;
    let again = copy_of(&mine, &[]);
    assert_eq!(again.absorption, mine.absorption);
    assert_eq!(again.unit, AbsorptionUnit::PerMm);
    assert!((again.reference_path_mm - 10.0).abs() < 1e-6);
}

/// A row's chip is the face-up color for the stone width the variant carries.
#[test]
fn a_rows_chip_is_the_face_up_color_at_its_calibrated_width() {
    let host = sapphire_host();
    let mut light = saved("user.1", "Mine");
    light.absorption = AbsorptionTensor::uniaxial(
        vec![AbsorptionBand::energy(540.0, 3000.0, 0.03)],
        vec![AbsorptionBand::energy(450.0, 3000.0, 0.02)],
    );
    for width in [7.0_f32, 12.0] {
        light.reference_path_mm = width;
        let expected = face_up_swatch(&light.absorption, light.unit, f64::from(width), &host);
        assert_eq!(row_of(&host, &light).swatch, expected.srgb, "{width} mm");
    }
}

#[test]
fn a_duplicate_of_a_built_in_is_saved_and_listed_as_a_saved_variant() {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    let original = rows_for(&sapphire_host(), &[])[0].variant.clone();
    let copy = copy_of(&original, &[]);
    let key = save_user_color_variant(&db, &copy).expect("saved");
    let listed = user_color_variants(&db, "Sapphire").expect("read");
    let rows = rows_for(&sapphire_host(), &listed);
    let row = rows.last().expect("rows");
    assert_eq!(row.variant.key, key);
    assert!(row.saved);
    assert_eq!(row.variant.label, "Material Default Copy");
    // Renamed and deleted like any saved variant.
    rename_user_color_variant(&db, &key, "Renamed").expect("renamed");
    assert_eq!(
        user_color_variants(&db, "Sapphire").expect("read")[0].label,
        "Renamed"
    );
    assert!(delete_user_color_variant(&db, &key).expect("deleted"));
    assert_eq!(
        user_color_variants(&db, "Sapphire").expect("read"),
        [] as [ColorVariant; 0]
    );
}

#[test]
fn every_shipped_color_can_be_duplicated_and_saved() {
    let db = Database::new(Some(":memory:")).expect("in-memory vault");
    let mut copies = 0_usize;
    for material in GemMaterial::built_in() {
        for variant in built_in_variants(&material.name) {
            let copy = copy_of(&variant, &[]);
            let key = save_user_color_variant(&db, &copy)
                .unwrap_or_else(|problem| panic!("{}: {problem}", variant.key));
            let loaded = load_user_color_variant(&db, &key)
                .unwrap_or_else(|problem| panic!("{}: {problem}", variant.key))
                .expect("the copy is stored");
            assert_eq!(loaded.absorption, copy.absorption, "{}", variant.key);
            assert_eq!(loaded.unit, AbsorptionUnit::PerMm, "{}", variant.key);
            // Deleted again, so that no material's list holds two equal labels.
            assert!(delete_user_color_variant(&db, &key).expect("deleted"));
            copies += 1;
        }
    }
    assert!(copies > GemMaterial::built_in().len());
}

#[test]
fn the_material_list_has_the_custom_ones_first_and_finds_a_name_ignoring_case() {
    let custom = vec![GemMaterial::new_custom("My Own", 1.5, 0.01, 0.0, [0.0; 3])];
    let names = material_names(&custom);
    assert_eq!(names[0], "My Own");
    assert!(names.iter().any(|name| name == "Sapphire"));
    assert_eq!(index_of(&names, "my own"), 0);
    let sapphire = index_of(&names, " sapphire ");
    assert_eq!(names[sapphire], "Sapphire");
    assert_eq!(index_of(&names, "No Such Material"), 0);
}

const HINT: &str =
    "Set a color for a design in the Stone tab and use Save as Variant to keep it here.";

#[test]
fn the_note_never_contradicts_the_list() {
    let read = Listing::Read { unreadable: 0 };
    let note = |rows: &[Row]| note_for(rows, &read);
    let unmatched = rows_for(&host_named("No Such Material"), &[]);
    assert_eq!(note(&unmatched), format!("This material has no variants yet. {HINT}"));
    let own = [row_of(
        &GemMaterial::diamond(),
        &built_in_variants("Diamond")[0],
    )];
    assert_eq!(
        note(&own),
        format!("No variants besides the material's own color yet. {HINT}")
    );
    let shipped = rows_for(&sapphire_host(), &[]);
    assert!(shipped.len() >= 2);
    assert_eq!(
        note(&shipped),
        format!("You have saved no variants of this material yet. {HINT}")
    );
    let mine = rows_for(&sapphire_host(), &[saved("user.1", "Mine")]);
    assert_eq!(note(&mine), "");
    let mut own_saved = saved("user.4", "Mine");
    own_saved.material = "My Own Corundum".to_owned();
    let custom = rows_for(&host_named("My Own Corundum"), &[own_saved]);
    assert_eq!(note(&custom), "");
}

#[test]
fn a_failed_read_is_never_called_nothing_saved() {
    let shipped = rows_for(&sapphire_host(), &[]);
    let mine = rows_for(&sapphire_host(), &[saved("user.1", "Mine")]);
    let failed = "The saved variants could not be read: disk error.";
    for rows in [&shipped, &mine] {
        assert_eq!(note_for(rows, &Listing::Failed(failed.to_owned())), failed);
    }
    assert_eq!(
        note_for(&shipped, &Listing::Reading),
        "Reading your saved variants..."
    );
    assert_eq!(
        note_for(&shipped, &Listing::Read { unreadable: 1 }),
        "1 saved variant of this material cannot be read by this version and is not listed."
    );
    assert_eq!(
        note_for(&mine, &Listing::Read { unreadable: 2 }),
        "2 saved variants of this material cannot be read by this version and are not listed."
    );
    let none = Listing::Read { unreadable: 0 };
    assert!(note_for(&shipped, &none).contains("Save as Variant"));
    assert_eq!(note_for(&mine, &none), "");
}

#[test]
fn the_section_calls_a_row_a_variant() {
    assert_eq!(
        renamed_text("Old", "New"),
        "Renamed the variant 'Old' to 'New'."
    );
    assert_eq!(
        deleted_text("Old"),
        "Deleted the variant 'Old'. Designs that use it keep their own copy."
    );
    assert_eq!(
        duplicated_text("Old Copy"),
        "Saved the variant 'Old Copy'. You can rename or delete it here."
    );
    assert_eq!(
        STALE_TARGET,
        "This variant was changed or deleted meanwhile. Close the question and choose it again."
    );
}

#[test]
fn a_saved_color_can_be_changed_only_with_its_revision() {
    let rows = rows_for(&host_of("Sapphire", &[]), &[saved("user.1", "Mine")]);
    let (first, last) = (&rows[0], rows.last().expect("rows"));
    for (row, token, expected) in [
        (first, Some("7"), ""),
        (first, None, ""),
        (last, Some("7"), "7"),
        (last, None, ""),
    ] {
        let shown = window_row(row, token);
        assert_eq!(shown.edit_token, expected, "{} {token:?}", row.variant.label);
        assert_eq!(shown.key, row.variant.key.as_str());
        assert_eq!(shown.label, row.variant.label.as_str());
        assert_eq!(shown.detail, row.detail.as_str());
        assert_eq!(shown.estimated, row.estimated);
        assert_eq!(shown.tip, row.tip.as_str());
        assert_eq!(
            shown.swatch,
            slint::Color::from_rgb_u8(row.swatch[0], row.swatch[1], row.swatch[2])
        );
    }
}

/// A stored row of a saved variant, as the library returns it.
fn stored(key: &str, material: &str, label: &str) -> MaterialColorVariantRow {
    MaterialColorVariantRow {
        key: key.to_owned(),
        material_name: material.to_owned(),
        label: label.to_owned(),
        version: COLOR_VARIANT_FORMAT_VERSION,
        variant_json: concat!(
            r#"{"unit":"per_mm","reference_path_mm":7.0,"#,
            r#""absorption":{"o_ray":[],"e_ray":[],"pleochroic":false}}"#,
        )
        .to_owned(),
        created_utc: "same time".to_owned(),
        updated_utc: "same time".to_owned(),
    }
}

const fn listing_of(rows: Vec<MaterialColorVariantRow>) -> ColorVariantListing {
    ColorVariantListing { rows, damaged: 0 }
}

fn token_of(shown: &Shown, key: &str) -> Option<String> {
    shown.targets.get(key).map(|target| target.token().to_owned())
}

#[test]
fn the_first_paint_lists_the_shipped_rows() {
    let mut shown = Shown::default();
    shown.select_material("Sapphire".into());
    let rows = rows_for(&host_of("Sapphire", &shown.custom), &shown.saved);
    assert_eq!(shown.listing, Listing::Reading);
    let keys: Vec<String> = rows.iter().map(|row| row.variant.key.clone()).collect();
    let shipped: Vec<String> = built_in_variants("Sapphire")
        .iter()
        .map(|variant| variant.key.clone())
        .collect();
    assert_eq!(keys, shipped);
    assert!(rows.iter().all(|row| !row.saved));
    assert!(keys.iter().all(|key| token_of(&shown, key).is_none()));
}

#[test]
fn an_answer_for_another_material_changes_nothing() {
    let row = stored("user.1", "Sapphire", "Mine");
    let mut shown = Shown::default();
    shown.select_material("Sapphire".into());
    shown.select_material("Ruby".into());
    assert!(!shown.land_for("Sapphire", Ok(listing_of(vec![row.clone()]))));
    assert!(shown.saved.is_empty() && token_of(&shown, "user.1").is_none());
    assert_eq!(shown.listing, Listing::Reading);
    assert!(shown.land_for("RUBY", Ok(listing_of(Vec::new()))));
    assert_eq!(shown.listing, Listing::Read { unreadable: 0 });
    shown.select_material("Sapphire".into());
    assert!(shown.land_for("sapphire", Ok(listing_of(vec![row]))));
    assert_eq!(shown.saved.len(), 1);
    assert!(token_of(&shown, "user.1").is_some());
}

#[test]
fn a_failed_answer_keeps_the_rows_and_a_new_one_keeps_the_tokens() {
    let row = stored("user.1", "Sapphire", "Mine");
    let mut shown = Shown::default();
    shown.select_material("Sapphire".into());
    shown.land(Ok(listing_of(vec![row.clone()])));
    let token = token_of(&shown, "user.1").expect("a token");
    let failed = "The saved variants could not be read: disk.";
    shown.land(Err(failed.into()));
    assert_eq!(shown.saved.len(), 1);
    assert_eq!(token_of(&shown, "user.1").as_ref(), Some(&token));
    assert_eq!(shown.listing, Listing::Failed(failed.to_owned()));
    shown.land(Ok(listing_of(vec![row.clone()])));
    assert_eq!(token_of(&shown, "user.1").as_ref(), Some(&token));
    let renamed = MaterialColorVariantRow {
        label: "Yours".to_owned(),
        ..row
    };
    shown.land(Ok(listing_of(vec![renamed])));
    assert_ne!(token_of(&shown, "user.1").as_ref(), Some(&token));
    shown.land(Ok(listing_of(Vec::new())));
    assert_eq!(shown.saved, [] as [pleochroma::optics::materials::variants::ColorVariant; 0]);
}

#[test]
fn the_section_adds_up_what_it_cannot_read() {
    let good = stored("user.1", "Sapphire", "Good");
    let mut newer = stored("user.2", "Sapphire", "Newer");
    newer.version = COLOR_VARIANT_FORMAT_VERSION + 1;
    let mut shown = Shown::default();
    shown.select_material("Sapphire".into());
    shown.land(Ok(ColorVariantListing {
        rows: vec![good, newer],
        damaged: 1,
    }));
    assert_eq!(shown.saved.len(), 1);
    assert!(token_of(&shown, "user.1").is_some());
    assert!(token_of(&shown, "user.2").is_none());
    assert_eq!(shown.listing, Listing::Read { unreadable: 2 });
}

#[test]
fn a_copy_is_made_of_the_named_row() {
    let mut shown = Shown::default();
    shown.select_material("Sapphire".into());
    shown.saved = vec![saved("user.1", "Mine"), saved("user.2", "Mine Copy")];
    let of_saved = copy_for(&shown, "user.1").expect("a saved row");
    assert_eq!(of_saved.label, "Mine Copy 2");
    let first = built_in_variants("Sapphire")[0].key.clone();
    let of_shipped = copy_for(&shown, &first).expect("a shipped row");
    assert_eq!(of_shipped.label, "Material Default Copy");
    assert_eq!((of_saved.key.as_str(), of_shipped.key.as_str()), ("", ""));
    assert!(copy_for(&shown, "user.gone").is_none());
    assert!(copy_for(&shown, "").is_none());
}

/// A section on Sapphire in a window that is wired for nothing but messages.
fn sapphire_section() -> (MainWindow, Section) {
    let ui = MainWindow::new().expect("the window is built");
    messages::install(&ui);
    let section = Section::default();
    section
        .shown
        .borrow_mut()
        .select_material("Sapphire".into());
    present(&ui, &section);
    (ui, section)
}

#[test]
fn a_prompt_whose_row_is_gone_closes() {
    let rows: Vec<ColorVariantRow> = ["variant.a", "user.1"]
        .into_iter()
        .map(|key| ColorVariantRow {
            key: key.into(),
            ..ColorVariantRow::default()
        })
        .collect();
    assert!(prompt_stays("", &rows));
    assert!(prompt_stays("user.1", &rows));
    assert!(!prompt_stays("user.2", &rows));
    assert!(!prompt_stays("user.1", &[]));

    on_ui_thread(|| {
        let (ui, section) = sapphire_section();
        section.shown.borrow_mut().saved = vec![saved("user.1", "Mine")];
        present(&ui, &section);
        let model = ui.global::<ColorVariantsModel>();
        model.set_prompt_key("user.1".into());
        present(&ui, &section);
        assert_eq!(model.get_prompt_key(), "user.1");

        section
            .shown
            .borrow_mut()
            .select_material("Ruby".into());
        present(&ui, &section);
        assert_eq!(model.get_prompt_key(), "");
        crate::gui::window_local::release_all();
    });
}

fn listed_saved(ui: &MainWindow) -> Vec<String> {
    ui.global::<ColorVariantsModel>()
        .get_rows()
        .iter()
        .filter(|row| !row.edit_token.is_empty())
        .map(|row| row.key.to_string())
        .collect()
}

#[test]
fn a_finished_write_clears_the_state_and_tells_once() {
    on_ui_thread(|| {
        let (ui, section) = sapphire_section();
        let told = Rc::new(RefCell::new(Vec::new()));
        let tell = || {
            let told = Rc::clone(&told);
            move |_: &MainWindow, value: i32| told.borrow_mut().push(value)
        };
        let start = || {
            ui.global::<ColorVariantsModel>().set_saving(true);
            section.question.ask()
        };
        let saving = || ui.global::<ColorVariantsModel>().get_saving();
        let message = || ui.global::<MessageModel>().get_text().to_string();
        let row = stored("user.1", "Sapphire", "Mine");

        let asked = start();
        let rows = Ok(listing_of(vec![row]));
        land_write(&ui, &section, "Sapphire", Ok((7, rows)), tell());
        assert!(!saving() && !asked.still_wanted());
        assert_eq!(listed_saved(&ui), ["user.1"]);
        assert_eq!(*told.borrow(), [7]);

        let asked = start();
        let lost = Err("The library is locked.".into());
        land_write(&ui, &section, "Sapphire", lost, tell());
        assert!(!saving() && asked.still_wanted());
        assert_eq!(message(), "The library is locked.");
        assert_eq!(ui.global::<MessageModel>().get_kind(), "error");
        assert_eq!(*told.borrow(), [7]);
        assert_eq!(listed_saved(&ui), ["user.1"]);

        let asked = start();
        let rows = Ok(listing_of(Vec::new()));
        land_write(&ui, &section, "Ruby", Ok((8, rows)), tell());
        assert!(!saving() && asked.still_wanted());
        assert_eq!(*told.borrow(), [7, 8]);
        assert_eq!(listed_saved(&ui), ["user.1"]);

        start();
        let rows = Err("The saved variants could not be read: disk.".into());
        land_write(&ui, &section, "Sapphire", Ok((9, rows)), tell());
        assert!(!saving());
        assert_eq!(*told.borrow(), [7, 8, 9]);
        assert!(matches!(section.shown.borrow().listing, Listing::Failed(_)));
        assert_eq!(message(), "The library is locked.");
        assert_eq!(listed_saved(&ui), ["user.1"]);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_second_press_during_a_write_does_nothing() {
    on_ui_thread(|| {
        let (ui, section) = sapphire_section();
        let section = Rc::new(section);
        let asked = section.question.ask();
        ui.global::<ColorVariantsModel>().set_saving(true);
        write(
            &ui,
            &section,
            "x",
            |_| panic!("runs nothing"),
            |_, ()| panic!("tells nothing"),
        );
        assert!(ui.global::<ColorVariantsModel>().get_saving());
        assert!(asked.still_wanted());
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_stale_edit_says_so_and_a_stored_one_closes_the_prompt() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        messages::install(&ui);
        let model = ui.global::<ColorVariantsModel>();
        let said = || {
            let message = ui.global::<MessageModel>();
            (
                message.get_text().to_string(),
                message.get_kind().to_string(),
            )
        };
        model.set_edits_done(4);
        land_edit(&ui, false, "Done.", MessageKind::Success);
        assert_eq!(said(), (STALE_TARGET.to_owned(), "error".to_owned()));
        assert_eq!(model.get_edits_done(), 4);
        land_edit(&ui, true, "Done.", MessageKind::Success);
        assert_eq!(said(), ("Done.".to_owned(), "success".to_owned()));
        assert_eq!(model.get_edits_done(), 5);
        crate::gui::window_local::release_all();
    });
}

#[test]
fn a_read_that_landed_is_on_screen_and_a_library_error_names_itself() {
    on_ui_thread(|| {
        let (ui, section) = sapphire_section();
        let reading = || ui.global::<ColorVariantsModel>().get_reading();
        assert!(reading());
        let row = stored("user.1", "Sapphire", "Mine");
        land_read(&ui, &section, Ok(listing_of(vec![row])));
        assert!(!reading());
        assert_eq!(listed_saved(&ui), ["user.1"]);
        crate::gui::window_local::release_all();
    });

    let memory = Database::new(Some(":memory:")).expect("in-memory library");
    let copy = copy_of(&rows_for(&sapphire_host(), &[])[0].variant, &[]);
    save_user_color_variant(&memory, &copy).expect("saved");
    assert_eq!(
        read_rows(&memory, "sapphire").expect("read").rows.len(),
        1
    );

    let directory = tempfile::tempdir().expect("temporary library directory");
    let path = directory.path().join("vault.sqlite");
    let file = Database::new(path.to_str()).expect("library file");
    rusqlite::Connection::open(&path)
        .expect("a second connection")
        .execute_batch("ALTER TABLE material_color_variants RENAME COLUMN label TO name")
        .expect("renamed");
    let error = read_rows(&file, "Sapphire").expect_err("the column is gone");
    assert!(
        error.starts_with("The saved variants could not be read: ") && error.ends_with('.'),
        "{error}"
    );
}
