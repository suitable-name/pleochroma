//! The opening of the Material Editor: what is read, what an answer does and how the dialog is
//! filled, without a wired window.

use super::*;
use crate::{
    MessageModel,
    gui::{messages, optics::custom_materials::tests::setup},
};
use pleochroma_cut_core::native::CustomMaterialSnapshot;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_vault::db::sqlite::CustomMaterialParams;
use std::sync::Arc;

fn of_design() -> OpenRequest {
    OpenRequest {
        source: String::new(),
        new_name: String::new(),
        as_copy: false,
        template: String::new(),
    }
}

fn named(source: &str) -> OpenRequest {
    OpenRequest {
        source: source.to_owned(),
        ..of_design()
    }
}

fn read(known: bool) -> OpeningRead {
    OpeningRead {
        known,
        ..OpeningRead::default()
    }
}

#[test]
fn an_opening_opens_asks_again_or_says_why() {
    let tell = |text: &str| OpeningAnswer::Tell(text.to_owned());
    let template = OpenRequest {
        template: "Custom".to_owned(),
        ..of_design()
    };
    let unreadable = "The library could not be read: disk.";
    let rows = [
        (of_design(), "Mine", "Mine", Ok(read(true)), OpeningAnswer::Open),
        (of_design(), "Mine", "Ruby", Ok(read(true)), OpeningAnswer::AskAgain),
        (named("Mine"), "Mine", "Ruby", Ok(read(true)), OpeningAnswer::Open),
        (
            named("Gone"),
            "Gone",
            "Ruby",
            Ok(read(false)),
            tell("Gone is no longer a material."),
        ),
        (of_design(), "(none)", "(none)", Ok(read(false)), OpeningAnswer::Open),
        (template, "", "Ruby", Ok(read(false)), OpeningAnswer::Open),
        (
            of_design(),
            "Mine",
            "Mine",
            Err(unreadable.to_owned()),
            tell(unreadable),
        ),
    ];
    for (request, asked_for, selected, answer, expected) in rows {
        assert_eq!(
            judge_opening(&request, asked_for, selected, &answer),
            expected,
            "{} {asked_for} {selected}",
            request.source
        );
    }
}

/// A library without a file gives a row and no revision; a file library gives both.
#[test]
fn a_draft_of_an_in_memory_library_has_a_row_and_no_revision() {
    let mine = CustomMaterialParams {
        name: "Mine",
        refractive_index: 1.55,
        dispersion: 0.01,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    };
    let read = |db: &Database, name: &str| read_fields(db, name, None, 7.0).expect("read");

    let memory = Database::new(Some(":memory:")).expect("in-memory library");
    assert!(memory.path().is_none());
    memory.save_custom_material(&mine).expect("saved");
    let saved = read(&memory, "Mine");
    assert!(saved.row.is_some() && saved.source.saved().is_none());
    let blank = read(&memory, "");
    assert!(blank.row.is_none() && blank.source.saved().is_none());

    let (_directory, file, _ctx) = setup();
    let file = file.lock().expect("the library");
    file.save_custom_material(&mine).expect("saved");
    let saved = read(&file, "Mine");
    assert!(saved.row.is_some() && saved.source.saved().is_some());
    let nobody = read(&file, "Nobody");
    drop(file);
    assert!(nobody.row.is_none() && nobody.source.saved().is_none());
}

#[test]
fn a_request_names_the_material_that_is_read() {
    let sapphire = OpenRequest {
        template: "Sapphire".to_owned(),
        ..named("Sapphire")
    };
    let template = OpenRequest {
        template: "Custom".to_owned(),
        ..of_design()
    };
    for (request, expected) in [
        (named("Mine"), Some("Mine")),
        (sapphire, Some("Sapphire")),
        (of_design(), Some("Ruby")),
        (template, None),
    ] {
        assert_eq!(material_to_read(&request, "Ruby"), expected);
    }
}

/// Which material fills the editor for each kind of request: a named source is read whatever
/// the template says.
#[test]
fn a_named_source_is_read_whatever_the_template_says() {
    let request = |source: &str, template: &str| OpenRequest {
        source: source.into(),
        new_name: String::new(),
        as_copy: false,
        template: template.into(),
    };
    for (asked, selected, expected) in [
        (request("Sapphire", "Sapphire"), "My Tourmaline", Some("Sapphire")),
        (request("Peridot", ""), "My Tourmaline", Some("Peridot")),
        (request("", ""), "My Tourmaline", Some("My Tourmaline")),
        (request("", "Ruby"), "My Tourmaline", None),
        (request("", ""), "", Some("")),
    ] {
        assert_eq!(
            material_to_read(&asked, selected),
            expected,
            "{} {} {selected}",
            asked.source,
            asked.template
        );
    }
}

/// Stores a plain material called `name` with the index `ri`.
fn store(db: &Database, name: &str, ri: f32) {
    db.save_custom_material(&CustomMaterialParams {
        name,
        refractive_index: ri,
        dispersion: 0.013,
        birefringence: 0.0,
        absorption_rgb: [0.0; 3],
        crystal_system: None,
        optical_character: None,
        biaxial_delta_beta_alpha: None,
        per_axis_dispersion_json: None,
        specific_gravity: None,
        color_recipe_json: None,
        dispersion_model_json: None,
        absorption_bands_json: None,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .expect("stored");
}

/// An open design's own material of the native name `native`.
fn embedded(native: &str) -> EmbeddedMaterial {
    EmbeddedMaterial {
        selection_name: format!("{native} (from design file)"),
        native_name: native.to_owned(),
        snapshot: Arc::new(CustomMaterialSnapshot::new(
            1.62, 0.017, 0.0, None, "Cubic", "Isotropic",
        )),
    }
}

#[test]
fn what_the_editor_opens_on_is_read_once() {
    let (directory, db, _ctx) = setup();
    let guard = db.lock().unwrap();
    store(&guard, "Mine", 1.80);
    store(&guard, "Odd", 1.80);
    store(&guard, "Zorbium", 1.62);
    let side = rusqlite::Connection::open(directory.path().join("vault.sqlite")).unwrap();
    side.execute(
        "UPDATE custom_gem_materials SET inclusion_families_json = 'not json' WHERE name = 'Odd'",
        [],
    )
    .unwrap();
    let open = |name: &str, carried: Option<&EmbeddedMaterial>| {
        read_opening(&guard, name, carried, 7.0).expect("read")
    };

    let mine = open("Mine", None);
    assert!(mine.source.saved().is_some() && mine.known);
    assert!((mine.row.expect("the row").refractive_index - 1.80).abs() < 1e-6);
    assert_eq!(mine.draft_error, "");

    let odd = open("Odd", None);
    assert!(odd.source.saved().is_some());
    assert_eq!(
        odd.draft_error,
        "The stored inclusion families of 'Odd' cannot be edited by this version."
    );

    let built_in = open("ametrine", None);
    assert!(matches!(&built_in.source, EditorSource::BuiltIn(name) if name == "Ametrine"));
    assert!(built_in.known && built_in.row.is_none());

    let nobody = open("Nobody", None);
    assert!(matches!(nobody.source, EditorSource::Blank) && !nobody.known);

    let carried = open("Zorbium (from design file)", Some(&embedded("Zorbium")));
    assert!(matches!(carried.source, EditorSource::Carried(_)) && carried.known);
    assert_eq!(carried.copy_name, "Zorbium 2");
    assert_eq!(carried.row.expect("the row").name, "Zorbium 2");

    let memory = Database::new(Some(":memory:")).expect("a memory library");
    store(&memory, "Mine", 1.80);
    let unfiled = read_opening(&memory, "Mine", None, 7.0).expect("read");
    assert!(matches!(unfiled.source, EditorSource::Blank));
    assert!(unfiled.known && unfiled.row.is_some());

    side.execute("DROP TABLE material_pattern", []).unwrap();
    let error = read_opening(&guard, "Mine", None, 7.0).map(drop).unwrap_err();
    drop(guard);
    assert!(error.starts_with("The library could not be read: "), "{error}");
}

#[test]
fn a_landed_opening_fills_the_dialog_before_it_shows() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        messages::install(&ui);
        let (_directory, db, ctx) = setup();
        store(&db.lock().unwrap(), "Mine", 1.80);
        let model = ui.global::<ViewportModel>();
        let drafts = DraftSession::default();
        let saved = |drafts: &DraftSession| {
            drafts.with_drafts(|held| (held.source.saved().is_some(), held.opening))
        };

        drafts.with_drafts(|held| held.opening = true);
        let answer = read_opening(&db.lock().unwrap(), "Mine", None, 7.0);
        land_opening(&ui, &ctx, &drafts, named("Mine"), "Mine", answer);
        assert!(model.get_material_editor_open());
        assert!((model.get_selected_custom_material_ri() - 1.80).abs() < 1e-6);
        assert_eq!(model.get_material_editor_edit_name(), "Mine");
        assert_eq!(saved(&drafts), (true, false));

        model.set_material_editor_open(false);
        let drafts = DraftSession::default();
        drafts.with_drafts(|held| held.opening = true);
        let sentence = "The library could not be read: disk.";
        let lost = Err(sentence.to_owned());
        land_opening(&ui, &ctx, &drafts, named("Mine"), "Mine", lost);
        assert!(!model.get_material_editor_open());
        assert_eq!(ui.global::<MessageModel>().get_text(), sentence);
        assert_eq!(saved(&drafts), (false, false));
        assert!(drafts.with_drafts(|held| matches!(held.source, EditorSource::Blank)));

        let request = OpenRequest {
            new_name: "Custom Peridot".to_owned(),
            ..named("Peridot")
        };
        let answer = read_opening(&db.lock().unwrap(), "Peridot", None, 7.0);
        land_opening(&ui, &ctx, &drafts, request, "Peridot", answer);
        assert!(model.get_material_editor_open());
        let peridot = pleochroma_cut_core::material::built_in_material_by_exact_name("Peridot")
            .expect("a built-in");
        assert!((model.get_selected_custom_material_ri() - peridot.dispersion.n_d()).abs() < 1e-6);
        assert_eq!(model.get_material_editor_new_name(), "Custom Peridot");
        assert_eq!(model.get_material_draft_source(), "");
        assert!(drafts.with_drafts(
            |held| matches!(&held.source, EditorSource::BuiltIn(name) if name == "Peridot")
        ));
    });
}

#[test]
fn a_second_request_waits_for_the_first() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the main window is built");
        let drafts = DraftSession::default();
        setup_opening_alone(&ui, &drafts);
        let model = ui.global::<ViewportModel>();
        let ask = || {
            model.invoke_open_material_editor_on("Mine".into(), "".into(), false, "".into());
        };
        let untouched = |open: bool| {
            assert_eq!(model.get_material_editor_edit_name(), "");
            assert!(!model.get_material_editor_as_copy());
            assert_eq!(model.get_material_editor_new_name(), "");
            assert_eq!(model.get_material_editor_template(), "");
            assert_eq!(model.get_material_editor_open(), open);
        };

        drafts.with_drafts(|held| held.opening = true);
        ask();
        untouched(false);
        assert!(drafts.with_drafts(|held| held.opening));

        drafts.with_drafts(|held| held.opening = false);
        model.set_material_editor_open(true);
        ask();
        untouched(true);
        assert!(!drafts.with_drafts(|held| held.opening));
    });
}

/// The one handler under test.
fn setup_opening_alone(ui: &MainWindow, drafts: &DraftSession) {
    super::setup(ui, &Arc::new(Mutex::new(RenderContext::default())), drafts);
}
