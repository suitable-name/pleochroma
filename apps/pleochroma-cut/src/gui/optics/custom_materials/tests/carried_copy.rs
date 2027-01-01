//! A library copy of the material a design file carries: the records it starts from, and what a
//! save makes of them.

use super::*;
use crate::{
    MainWindow, MessageModel, ViewportModel,
    gui::{
        messages,
        optics::{
            custom_materials::{
                carried::carried_start,
                save::commit_material,
                setup_save_callback,
                transaction::{DraftRevision, EditorSource},
            },
            draft_session::DraftSession,
            physics_state::PhysicsState,
        },
    },
};
use pleochroma_cut_core::{
    material::{
        LibraryMaterial,
        pattern::{ColorPattern, PatternAxis, TemplateId, decode_pattern, encode_pattern, template},
    },
    native::CustomMaterialSnapshot,
    rough_plan::zoned_plan::{base_zone_bands, decode_zoned},
};
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::material_editor::zone_colors::swatch_rows;
use pleochroma_formats::native::CustomGemDataTable;
use pleochroma_vault::{db::sqlite::Database, model::zoning::MaterialColorVariantRow};
use slint::ComponentHandle;

const NAME: &str = "Zorbium";

/// A template with every color solved.
fn solved(id: TemplateId) -> ColorPattern {
    let mut pattern = template(id, PatternAxis::TABLE_NORMAL);
    for (n, at) in pattern.unsolved_colors().into_iter().enumerate() {
        let centre = 40.0_f32.mul_add(f32::from(u8::try_from(n).unwrap_or(u8::MAX)), 450.0);
        assert!(pattern.set_color_bands(at, vec![[centre, 30.0, 0.5]]));
    }
    pattern
}

fn snapshot(pattern: Option<String>) -> CustomMaterialSnapshot {
    let mut snapshot = CustomMaterialSnapshot::new(
        1.7,
        0.02,
        -0.008,
        Some(3.1),
        "Trigonal",
        "UniaxialNegative",
    );
    snapshot.pattern = pattern;
    snapshot
}

fn patterned(pattern: &ColorPattern) -> CustomMaterialSnapshot {
    snapshot(Some(encode_pattern(pattern).unwrap()))
}

/// Saves `entry` as the dialog opened on `source` does, and publishes it.
fn save(
    db: &Arc<Mutex<Database>>,
    ctx: &Arc<Mutex<RenderContext>>,
    entry: CustomMaterialForm,
    source: &mut EditorSource,
) {
    let guard = db.lock().unwrap();
    let destination = DraftRevision::capture(&guard, &entry.name).unwrap();
    let committed = commit_material(&guard, entry, source, Some(destination), 7.0)
        .expect("saves")
        .stored();
    drop(guard);
    committed.publish(ctx);
}

#[test]
fn a_copy_of_a_files_bicolor_material_renders_its_zones() {
    for (id, zoned) in [(TemplateId::Bicolor, true), (TemplateId::Uniform, false)] {
        let (_dir, db, ctx) = setup();
        let (row, mut source, error) = carried_start(NAME, &patterned(&solved(id)), 7.0);
        assert_eq!(error, "");
        save(&db, &ctx, opened_on(&row), &mut source);

        let guard = db.lock().unwrap();
        assert!(guard.load_material_pattern(NAME).unwrap().is_some());
        assert_eq!(guard.load_material_zoning(NAME).unwrap().is_some(), zoned);
        drop(guard);
        let zoning = live(&ctx, NAME).zoning;
        assert_eq!(zoning.map(|zoning| zoning.zones.len()), zoned.then_some(1));
    }
}

#[test]
fn a_copy_keeps_the_files_own_color_and_unknown_gem_keys() {
    let (_dir, db, ctx) = setup();
    let mut data = snapshot(None);
    data.absorption_rgb = Some([0.31, 0.07, 0.52]);
    let mut unknown = toml::Table::new();
    unknown.insert("future_key".to_owned(), toml::Value::from("kept"));
    data.gem_data = Some(CustomGemDataTable {
        mohs: None,
        toughness: None,
        cleavage: None,
        fracture: None,
        care: None,
        source: None,
        unknown,
    });
    let (row, mut source, error) = carried_start(NAME, &data, 7.0);
    assert_eq!(error, "");
    assert_eq!(opened_on(&row).color_idx, CUSTOM_KEEP_COLOR_INDEX);

    save(&db, &ctx, opened_on(&row), &mut source);
    let mut again = opened_on(&row);
    again.name = "Zorbium Two".into();
    again.gem_data.care = "Dry with a cloth".to_owned();
    save(&db, &ctx, again, &mut source);

    for name in [NAME, "Zorbium Two"] {
        let saved = stored(&db, name);
        assert_eq!(saved.absorption_rgb, [0.31, 0.07, 0.52], "{name}");
        let json = saved.gem_data_json.expect("gem data");
        assert!(json.contains("future_key"), "{name}: {json}");
        assert!(LibraryMaterial::decode_gem_data(&json).is_some());
    }
}

#[test]
fn a_relative_pattern_stays_relative_in_the_copy() {
    let (_dir, db, ctx) = setup();
    let mut pattern = solved(TemplateId::Bicolor);
    pattern.relative_to_stone = true;
    let (row, mut source, _) = carried_start(NAME, &patterned(&pattern), 7.0);
    let entry = CustomMaterialForm {
        relative_to_stone: Some(false),
        ..opened_on(&row)
    };
    save(&db, &ctx, entry, &mut source);

    let (zones, text) = {
        let guard = db.lock().unwrap();
        (
            guard.load_material_zoning(NAME).unwrap().expect("zoned"),
            guard.load_material_pattern(NAME).unwrap().expect("pattern"),
        )
    };
    assert!(zones.relative_to_stone);
    assert!(decode_pattern(&text.pattern_json).unwrap().relative_to_stone);
}

#[test]
fn a_changed_color_of_a_copy_goes_into_the_base_zone() {
    let (_dir, db, ctx) = setup();
    let pattern = solved(TemplateId::Bicolor);
    let (row, mut source, _) = carried_start(NAME, &patterned(&pattern), 7.0);
    let entry = CustomMaterialForm {
        color_idx: 2,
        body_bands: None,
        body_rays: None,
        ..opened_on(&row)
    };
    save(&db, &ctx, entry, &mut source);

    let rgb = stored(&db, NAME).absorption_rgb;
    let (zones, copied_colors) = {
        let guard = db.lock().unwrap();
        (
            guard.load_material_zoning(NAME).unwrap().expect("zoned"),
            guard.load_color_variants_of_material(NAME).unwrap(),
        )
    };
    let zones = decode_zoned(&zones.zoned_json).unwrap();
    assert_eq!(base_zone_bands(&zones.base), swatch_rows(rgb));
    let original = pattern.to_stored_zoned().unwrap().expect("zoned");
    assert_eq!(zones.zones, original.zones);
    assert_eq!(copied_colors, [] as [MaterialColorVariantRow; 0]);
}

#[test]
fn a_pattern_this_version_cannot_read_turns_save_off() {
    let unreadable = snapshot(Some(r#"{"version":99}"#.to_owned()));
    let (row, source, error) = carried_start(NAME, &unreadable, 7.0);
    assert!((row.refractive_index - 1.7).abs() < 1e-6);
    assert!(matches!(source, EditorSource::Blank));
    assert!(
        error.starts_with("The color pattern of 'Zorbium' cannot be copied by this version: "),
        "{error}"
    );

    let mut families = snapshot(None);
    families.inclusions = Some("not json".to_owned());
    let (_, source, sentence) = carried_start(NAME, &families, 7.0);
    assert!(matches!(source, EditorSource::Blank));
    assert_eq!(
        sentence,
        "The stored inclusion families of 'Zorbium' cannot be edited by this version."
    );

    let (_, source, none) = carried_start(NAME, &snapshot(None), 7.0);
    assert!(matches!(source, EditorSource::Carried(_)));
    assert_eq!(none, "");

    on_ui_thread(move || {
        let ui = MainWindow::new().expect("the main window is built");
        messages::install(&ui);
        let (_dir, db, ctx) = setup();
        let physics = Arc::new(Mutex::new(PhysicsState::open(
            "",
            [0.0; 3],
            NAME,
            0.0,
            ChromophoreCatalogue::global(),
            0,
        )));
        setup_save_callback(&ui, &ctx, physics, &DraftSession::default());
        let model = ui.global::<ViewportModel>();
        model.set_material_editor_open(true);
        model.set_material_draft_error(error.as_str().into());
        model.invoke_save_custom_material(
            NAME.into(),
            1.7,
            0.02,
            -0.008,
            0,
            3,
            2,
            0.0,
            0.0,
            false,
        );
        assert_eq!(ui.global::<MessageModel>().get_text().as_str(), error);
        assert_eq!(
            db.lock().unwrap().get_custom_materials().unwrap(),
            [] as [CustomMaterialRow; 0]
        );
    });
}
