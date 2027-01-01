use super::{
    super::{
        context::stored_material,
        present,
        session::Deps,
        store,
        store_tests::{add_material, solved},
    },
    CHANGED_SENTENCE, NoRemoval, PatternWrite, REOPEN_SENTENCE, StoredForOpening,
    land_pattern_write, put_back, read_for_opening, read_for_removal, records_now, stone_width_mm,
    take_draft,
};
use crate::{
    MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        background::Lost,
        optics::{
            crystal_optics::gem_material_from_row,
            custom_materials::transaction::{DraftRevision, DraftWitness, write_saved_pattern},
            draft_session::DraftSession,
        },
        render::stone_width::shown_width,
    },
};
use pleochroma::{optics::materials::GemMaterial, render_setup::PHYSICS_DEFAULT_STONE_WIDTH_MM};
use pleochroma_cut_core::{
    material::pattern::TemplateId,
    rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::color_pattern::{
    section::{
        NEEDS_COLOR_SENTENCE, NOTHING_TO_REMOVE_SENTENCE, SAVE_FIRST_SENTENCE, SectionButton,
    },
    stone::takes_two_colors,
};
use pleochroma_vault::{
    db::sqlite::{CustomMaterialParams, Database},
    model::zoning::{MaterialPatternRow, MaterialZoningRow},
};
use std::{
    cell::RefCell,
    sync::{Arc, Mutex},
};

const BANDS: &str = "[[515.0,42.0,0.2]]";
const WIDTH_MM: f64 = 7.0;

fn library() -> (tempfile::TempDir, String, Database) {
    let folder = tempfile::tempdir().expect("temporary vault directory");
    let path = folder.path().join("vault.sqlite");
    let path = path.to_str().expect("a UTF-8 path").to_owned();
    let db = Database::new(Some(&path)).expect("file-backed vault");
    (folder, path, db)
}

/// A saved material with `bands` as its color and no recipe.
fn save_material(db: &Database, name: &str, bands: Option<&str>, refractive_index: f32) {
    db.save_custom_material(&CustomMaterialParams {
        name,
        refractive_index,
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
        absorption_bands_json: bands,
        c_axis_tilt_deg: None,
        c_axis_azimuth_deg: None,
        c_axis_second_azimuth_deg: None,
        inclusion_families_json: None,
        structure_json: None,
        gem_data_json: None,
    })
    .expect("material saved");
}

/// A saved material answers from its row and from its optics alike: two colors need some
/// birefringence and a crystal system that is not cubic.
#[test]
fn a_saved_material_answers_the_same_from_its_row_and_from_its_optics() {
    let (_folder, _path, db) = library();
    let cases = [
        ("Cubic", 0.0, false),
        ("Cubic", 0.008, false),
        ("Cubic", -0.01, false),
        ("Trigonal", 0.0, false),
        ("Trigonal", 0.008, true),
        ("Trigonal", -0.01, true),
    ];
    for (at, (system, birefringence, expected)) in cases.into_iter().enumerate() {
        let name = format!("Row {at}");
        db.save_custom_material(&CustomMaterialParams {
            name: &name,
            refractive_index: 1.6,
            dispersion: 0.01,
            birefringence,
            absorption_rgb: [0.0; 3],
            crystal_system: Some(system),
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
        .expect("material saved");
        let row = db
            .get_custom_material(&name)
            .expect("the library reads")
            .expect("the row is there");
        let material = gem_material_from_row(&row);
        assert_eq!(takes_two_colors(&material), expected, "{system} {birefringence}");
    }
}

fn witness(db: &Database, name: &str) -> DraftWitness {
    DraftRevision::capture(db, name)
        .expect("a draft")
        .witness()
}

fn opened(db: &Database, name: &str, adding: bool) -> Result<StoredForOpening, String> {
    let held = witness(db, name);
    read_for_opening(db, Some(&held), name, adding, WIDTH_MM)
}

fn sentence(answer: Result<StoredForOpening, String>) -> String {
    match answer {
        Ok(_) => panic!("the editor would open"),
        Err(sentence) => sentence,
    }
}

/// The returned draft of `found` is one the library takes a write from.
fn writes(db: &Database, name: &str, mut found: StoredForOpening) {
    let records = store::pattern_records(name, &solved(TemplateId::Watermelon), WIDTH_MM)
        .expect("records");
    write_saved_pattern(
        &mut found.draft,
        db,
        records.pattern,
        records.zoning,
        records.bands_json.as_deref(),
    )
    .expect("the returned draft writes");
}

fn preset_names(found: &StoredForOpening) -> Vec<&str> {
    found
        .stored
        .saved_presets
        .iter()
        .map(|(name, _)| name.as_str())
        .collect()
}

/// The pattern takes the width of the picture, or the default when none is set.
#[test]
fn the_pattern_takes_the_width_of_the_picture_or_the_default() {
    let fallback = f64::from(PHYSICS_DEFAULT_STONE_WIDTH_MM);
    for (width, expected) in [(9.0_f32, 9.0_f64), (0.0, fallback), (-1.0, fallback)] {
        let ctx = Mutex::new(RenderContext {
            stone_width_mm: width,
            ..RenderContext::default()
        });
        assert_eq!(
            stone_width_mm(&ctx).to_bits(),
            expected.to_bits(),
            "{width}"
        );
        assert_eq!(shown_width(&ctx).to_bits(), width.to_bits(), "{width}");
    }
}

/// The width is read when the pattern is stored, not when the editor opened.
#[test]
fn a_material_pattern_is_stored_at_the_width_of_now() {
    let ctx = Mutex::new(RenderContext::default());
    let pattern = solved(TemplateId::Watermelon);
    let fallback = f64::from(PHYSICS_DEFAULT_STONE_WIDTH_MM);
    for (set, width) in [(7.0, 7.0), (12.0, 12.0), (0.0, fallback)] {
        RenderContext::lock(&ctx).stone_width_mm = set;
        let (records, read) = records_now(&ctx, "Melon", &pattern).expect("records");
        assert_eq!(read.to_bits(), width.to_bits(), "{set}");
        let direct = store::pattern_records("Melon", &pattern, width).expect("records");
        assert_eq!(records.bands_json, direct.bands_json);
        assert_eq!(
            records.zoning.map(|row| row.zoned_json),
            direct.zoning.map(|row| row.zoned_json)
        );
    }
    let unsolved = pleochroma_cut_core::material::pattern::template(
        TemplateId::Watermelon,
        pleochroma_cut_core::material::pattern::PatternAxis::TABLE_NORMAL,
    );
    assert!(records_now(&ctx, "Melon", &unsolved).is_err());
}

/// The materials of the opening test: with a color, without one, with a pattern, with zones
/// only and with a pattern text that does not read.
fn seed(db: &Database) {
    save_material(db, "Host", None, 1.55);
    for name in ["Bands", "Stored", "Zones", "Plain", "Broken", "Changed"] {
        save_material(db, name, Some(BANDS), 1.55);
    }
    store::save_preset(db, "Mine", &solved(TemplateId::Watermelon)).expect("preset");
    store::save_pattern(db, "Stored", &solved(TemplateId::Watermelon), WIDTH_MM)
        .expect("pattern");
    let pattern = solved(TemplateId::Watermelon);
    let zones = pattern.to_zoned().expect("zones").expect("a zoned pattern");
    db.save_material_zoning(&MaterialZoningRow {
        material_name: "Zones".to_owned(),
        relative_to_stone: pattern.relative_to_stone,
        version: ZONING_FORMAT_VERSION,
        zoned_json: encode_zoned(&zones).expect("encodes"),
    })
    .expect("zoning");
    db.save_material_pattern(&MaterialPatternRow {
        material_name: "Broken".to_owned(),
        version: 1,
        pattern_json: "{".to_owned(),
    })
    .expect("row");
}

/// Pins: every refusal of an opening, and nothing is written while it is read.
#[test]
fn what_the_pattern_editor_opens_on_is_refused_with_its_sentence() {
    let (_folder, path, db) = library();
    seed(&db);
    let before = db.materials_revision().expect("revision");

    assert_eq!(
        sentence(read_for_opening(&db, None, "Host", true, WIDTH_MM)),
        REOPEN_SENTENCE
    );
    assert_eq!(sentence(opened(&db, "Nobody", true)), SAVE_FIRST_SENTENCE);
    assert_eq!(sentence(opened(&db, "Host", true)), NEEDS_COLOR_SENTENCE);
    let refused = |name: &str, button| {
        present::refusal(&present::read_section(&db, name), name, button)
    };
    let offered = refused("Stored", SectionButton::Add).expect("not offered");
    assert_eq!(sentence(opened(&db, "Stored", true)), offered);
    let expected = refused("Plain", SectionButton::Edit)
        .unwrap_or("This material has no pattern to edit.");
    assert_eq!(sentence(opened(&db, "Plain", false)), expected);
    assert!(opened(&db, "Broken", false).is_err());
    assert_eq!(db.materials_revision().expect("revision"), before);

    let held = witness(&db, "Changed");
    let other = Database::new(Some(&path)).expect("a second connection");
    save_material(&other, "Changed", Some(BANDS), 1.7);
    assert_eq!(
        sentence(read_for_opening(
            &db,
            Some(&held),
            "Changed",
            true,
            WIDTH_MM
        )),
        "Material 'Changed' changed. Reopen the editor before editing it"
    );
}

/// Pins: each source of the pattern, the lists read with it, and a draft that writes.
#[test]
fn what_the_pattern_editor_opens_on_is_read_in_one_job() {
    let (_folder, _path, db) = library();
    seed(&db);

    let added = opened(&db, "Bands", true).expect("a material with a color");
    assert_eq!(
        added.pattern.zones,
        [] as [pleochroma_cut_core::material::pattern::PatternZone; 0]
    );
    assert_eq!(added.import_note, None);
    assert_eq!(preset_names(&added), ["Mine"]);
    writes(&db, "Bands", added);

    let edited = opened(&db, "Stored", false).expect("a stored pattern");
    assert_eq!(edited.pattern, solved(TemplateId::Watermelon));
    assert_eq!(edited.import_note, None);
    assert_eq!(preset_names(&edited), ["Mine"]);
    writes(&db, "Stored", edited);

    let zoned = opened(&db, "Zones", false).expect("zones without a pattern");
    assert_eq!(
        zoned.import_note.as_deref(),
        Some("This material stores these zones without a color pattern.")
    );
    assert_eq!(preset_names(&zoned), ["Mine"]);
    writes(&db, "Zones", zoned);
}

/// Pins: a removal is refused without a pattern, fails without the dialog's revision and else
/// takes a draft.
#[test]
fn a_removal_is_asked_about_only_with_a_pattern_and_a_draft() {
    let (_folder, _path, db) = library();
    seed(&db);

    let plain = witness(&db, "Plain");
    assert!(matches!(
        read_for_removal(&db, Some(&plain), "Plain"),
        Err(NoRemoval::Refused(NOTHING_TO_REMOVE_SENTENCE))
    ));
    assert!(matches!(
        read_for_removal(&db, None, "Stored"),
        Err(NoRemoval::Failed(error)) if error == REOPEN_SENTENCE
    ));
    let held = witness(&db, "Stored");
    assert!(read_for_removal(&db, Some(&held), "Stored").is_ok());
}

/// Pins: the draft of the material port is taken once until it is put back; a loss, a refused
/// write and a stored pattern each end as they should.
#[test]
fn a_stored_pattern_lands_in_the_dialog_and_the_render() {
    on_ui_thread(|| {
        let (_folder, _path, db) = library();
        add_material(&db, "Host");
        store::save_pattern(&db, "Host", &solved(TemplateId::Watermelon), WIDTH_MM)
            .expect("pattern");
        let draft = DraftRevision::capture(&db, "Host").expect("a draft");
        let material = stored_material(&db, "Host").expect("the material");
        let asked = PatternWrite {
            name: "Host".to_owned(),
            original: draft.witness(),
            bands_json: None,
        };
        let mut listed = GemMaterial::sapphire();
        listed.name = "Host".into();
        let deps = Deps {
            db: Arc::new(Mutex::new(db)),
            render_ctx: Arc::new(Mutex::new(RenderContext::default())),
            drafts: DraftSession::default(),
        };
        {
            let mut ctx = RenderContext::lock(&deps.render_ctx);
            ctx.custom_materials = Arc::new(vec![listed]);
            // Only the material on the picture restarts the render.
            ctx.material_name = "Host".to_owned();
            ctx.dirty = false;
        }
        let cell = RefCell::new(Some(draft));
        let draft = take_draft(&cell).expect("the draft is there");
        assert_eq!(take_draft(&cell).err().as_deref(), Some(CHANGED_SENTENCE));
        put_back(&cell, draft);
        let draft = take_draft(&cell).expect("the draft is back");

        let ui = MainWindow::new().expect("the main window is built");
        assert_eq!(
            land_pattern_write(&ui, &deps, &cell, &asked, Err(Lost::Panicked)),
            Err(
                "The color pattern could not be saved: the work stopped because of an \
                 internal error."
                    .to_owned()
            )
        );
        assert!(cell.borrow().is_none());

        let refused = Ok((draft, Err("changed".to_owned())));
        assert_eq!(
            land_pattern_write(&ui, &deps, &cell, &asked, refused),
            Err("changed".to_owned())
        );
        let draft = take_draft(&cell).expect("the draft is back");
        assert!(!RenderContext::lock(&deps.render_ctx).dirty);

        let stored = Ok((draft, Ok((Some(material), present::StoredSection::default()))));
        assert_eq!(
            land_pattern_write(&ui, &deps, &cell, &asked, stored),
            Ok(true)
        );
        assert!(cell.borrow().is_some());
        let (zoned, dirty) = {
            let ctx = RenderContext::lock(&deps.render_ctx);
            (ctx.custom_materials[0].zoning.is_some(), ctx.dirty)
        };
        assert!(zoned);
        assert!(dirty);
    });
}
