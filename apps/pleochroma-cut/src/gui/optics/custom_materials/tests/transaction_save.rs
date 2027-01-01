use super::*;
use crate::gui::optics::{
    color_variant_store::save_user_color_variant,
    custom_materials::{
        save::{commit_material, save_with_draft},
        transaction::{DraftRevision, EditorSource, Revision, variant_rows},
    },
};
use pleochroma_editor::embedded_material::embedded_name_problem;
use pleochroma::optics::{
    absorption::{AbsorptionBand, AbsorptionTensor},
    materials::{
        AbsorptionUnit,
        variants::{ColorVariant, VariantProvenance},
    },
};
use pleochroma_cut_core::{
    material::pattern::{
        ColorPattern, PatternAxis, PatternColor, TemplateId, ZoneColor, encode_pattern, template,
    },
    rough_plan::zoned_plan::{ZONING_FORMAT_VERSION, encode_zoned},
};
use pleochroma_vault::model::zoning::{
    MaterialColorVariantRow, MaterialPatternRow, MaterialZoningRow,
};
use rusqlite::{Connection, params};

pub(super) const SOURCE: &str = "Draft Source";
pub(super) const DESTINATION: &str = "Draft Destination";
const RGB: [f32; 3] = [0.115, 0.047, 0.283];

/// The saved colors of `name`, row by row.
pub(super) fn variants_of(sql: &Connection, name: &str) -> Vec<MaterialColorVariantRow> {
    variant_rows(sql, name).unwrap()
}

/// One saved color of [`SOURCE`] called `label`.
pub(super) fn side(label: &str, peak: f32) -> ColorVariant {
    ColorVariant {
        key: String::new(),
        material: SOURCE.to_owned(),
        label: label.to_owned(),
        unit: AbsorptionUnit::PerMm,
        reference_path_mm: 7.0,
        absorption: AbsorptionTensor::uniaxial(
            vec![AbsorptionBand::new(500.0, 40.0, peak)],
            vec![AbsorptionBand::new(545.0, 38.0, peak)],
        ),
        provenance: VariantProvenance::User,
    }
}

pub(super) fn connection(dir: &tempfile::TempDir) -> Connection {
    Connection::open(dir.path().join("vault.sqlite")).unwrap()
}

pub(super) fn seed(
    db: &Arc<Mutex<Database>>,
    ctx: &Arc<Mutex<RenderContext>>,
    sql: &Connection,
    pattern: TemplateId,
) {
    apply_custom_material_save(db, ctx, form(SOURCE, 0, "")).unwrap();
    sql.execute(
        "UPDATE custom_gem_materials SET absorption_r=?1, absorption_g=?2, absorption_b=?3 WHERE name=?4",
        params![RGB[0], RGB[1], RGB[2], SOURCE],
    ).unwrap();
    let mut pattern = template(pattern, PatternAxis::TABLE_NORMAL);
    pattern.base.color = PatternColor::Single(ZoneColor::solved(
        [60.0, 30.0, 110.0],
        vec![[515.0, 42.0, 0.2]],
    ));
    for zone in &mut pattern.zones {
        zone.color = PatternColor::Single(ZoneColor::solved(
            [50.0, 32.0, 60.0],
            vec![[580.0, 35.0, 0.1]],
        ));
    }
    seed_side_rows(&db.lock().unwrap(), &pattern);
}

fn seed_side_rows(db: &Database, pattern: &ColorPattern) {
    db.save_material_pattern(&MaterialPatternRow {
        material_name: SOURCE.to_owned(),
        version: pattern.format_version(),
        pattern_json: encode_pattern(pattern).unwrap(),
    })
    .unwrap();
    if let Some(zones) = pattern.to_zoned().unwrap() {
        db.save_material_zoning(&MaterialZoningRow {
            material_name: SOURCE.to_owned(),
            relative_to_stone: pattern.relative_to_stone,
            version: ZONING_FORMAT_VERSION,
            zoned_json: encode_zoned(&zones).unwrap(),
        })
        .unwrap();
    }
    for (label, peak) in [("Side A", 0.15), ("Side B", 0.2)] {
        save_user_color_variant(db, &side(label, peak)).unwrap();
    }
}

pub(super) fn save_as(
    db: &Arc<Mutex<Database>>,
    ctx: &Arc<Mutex<RenderContext>>,
) -> Result<(), String> {
    let (original, destination) = {
        let guard = db.lock().unwrap();
        (
            DraftRevision::capture(&guard, SOURCE).unwrap(),
            DraftRevision::capture(&guard, DESTINATION).unwrap(),
        )
    };
    save_with_draft(
        db,
        ctx,
        form(DESTINATION, CUSTOM_KEEP_COLOR_INDEX, ""),
        &mut EditorSource::Saved(original),
        destination,
    )
    .map(drop)
}

/// A material saved under a new name gets its colors with new keys, and the source keeps its own.
#[test]
fn a_material_saved_under_a_new_name_gets_its_variants_with_new_keys() {
    let (directory, db, ctx) = setup();
    let sql = connection(&directory);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    let before = variants_of(&sql, SOURCE);

    save_as(&db, &ctx).expect("saved under the new name");

    let copies = variants_of(&sql, DESTINATION);
    let labels: Vec<&str> = copies.iter().map(|row| row.label.as_str()).collect();
    assert_eq!(labels, ["Side A", "Side B"]);
    for (copy, original) in copies.iter().zip(&before) {
        assert_eq!(copy.variant_json, original.variant_json);
        assert_eq!(copy.version, original.version);
        assert!(copy.key.starts_with("user."));
        assert!(before.iter().all(|row| row.key != copy.key));
        assert_eq!(copy.material_name, DESTINATION);
    }
    assert_eq!(variants_of(&sql, SOURCE), before);
}

/// A new material takes the zones of the material the dialog was filled from: a built-in with
/// zones hands over both halves, stored and on the picture's list; one without, and a blank
/// form, hand over none; and a physics recipe is refused beside them.
#[test]
fn a_copy_of_ametrine_from_the_selection_keeps_both_halves() {
    use crate::gui::rough_colour::material_zones::built_in_zoning;
    use pleochroma_cut_core::rough_plan::zoned_plan::decode_zoned;
    use pleochroma_editor::material_editor::PHYSICS_WITH_PATTERN_SENTENCE;

    const NAME: &str = "My Ametrine";
    let built_in = |name: &str| EditorSource::BuiltIn(name.to_owned());
    let ruby = json_of(&ruby_mode());
    for (mut source, recipe, zoned) in [
        (built_in("Ametrine"), "", true),
        (built_in("Citrine"), "", false),
        (EditorSource::Blank, "", false),
        (built_in("Ametrine"), ruby.as_str(), false),
    ] {
        let (_directory, db, ctx) = setup();
        let entry = CustomMaterialForm {
            ri: 1.544,
            biref: 0.0091,
            optical_character_idx: 1,
            relative_to_stone: Some(false),
            ..form(NAME, 0, recipe)
        };
        let destination = DraftRevision::capture(&db.lock().unwrap(), NAME).unwrap();
        let committed = commit_material(
            &db.lock().unwrap(),
            entry,
            &mut source,
            Some(destination),
            7.0,
        );
        if !recipe.is_empty() {
            let refused = committed.map(drop).expect_err("a recipe beside zones");
            assert!(refused.contains(PHYSICS_WITH_PATTERN_SENTENCE), "{refused}");
            assert!(db.lock().unwrap().get_custom_material(NAME).unwrap().is_none());
            continue;
        }
        committed.expect("saves").stored().publish(&ctx);
        let row = db.lock().unwrap().load_material_zoning(NAME).unwrap();
        let expected = zoned.then(|| built_in_zoning("Ametrine").expect("two halves"));
        assert_eq!(
            row.as_ref().map(|row| decode_zoned(&row.zoned_json).unwrap()),
            expected
        );
        assert!(row.is_none_or(|row| !row.relative_to_stone));
        assert_eq!(live(&ctx, NAME).zoning, expected);
    }
}

/// The names the open design uses for its own materials refuse a save only when given.
fn the_taken_names_come_from_the_form() {
    let (_dir, db, _ctx) = setup();
    let taken = CustomMaterialForm {
        taken_names: vec!["My Beryl".to_owned()],
        ..form("my beryl", 0, "")
    };
    let save = |form| {
        commit_material(
            &db.lock().unwrap(),
            form,
            &mut EditorSource::Blank,
            None,
            7.0,
        )
        .map(drop)
    };
    let sentence = embedded_name_problem("my beryl", ["My Beryl"]).unwrap();
    assert_eq!(save(taken), Err(sentence.to_owned()));
    assert_eq!(save(form("my beryl", 0, "")), Ok(()));
}

/// Pins: the save job takes the open design's names from its input alone, so it gives the same
/// answer on a worker.
#[test]
fn the_save_of_a_material_needs_nothing_of_the_window_thread() {
    std::thread::spawn(the_taken_names_come_from_the_form)
        .join()
        .unwrap();
}

/// A save registers, replaces or removes the unit zones, and the list has the present width.
#[test]
fn a_saved_material_takes_the_width_of_the_stone_that_is_shown_now() {
    use crate::gui::rough_colour::{
        material_zones::size_relative_materials, test_store::watermelon,
    };
    use pleochroma_cut_core::rough_plan::zoned_plan::{make_relative, resolve_relative};

    let (_dir, db, ctx) = setup();
    let unit = make_relative(&watermelon(), 6.0).expect("a unit rod");
    apply_custom_material_save(&db, &ctx, form("Banded", 0, "")).unwrap();
    db.lock()
        .unwrap()
        .save_material_zoning(&MaterialZoningRow {
            material_name: "Banded".to_owned(),
            relative_to_stone: true,
            version: ZONING_FORMAT_VERSION,
            zoned_json: encode_zoned(&unit).unwrap(),
        })
        .unwrap();
    let entry = || {
        let held = ctx.lock().unwrap();
        let entry = held
            .custom_materials
            .iter()
            .find(|gem| gem.name == "Banded")
            .expect("listed");
        let zoning = entry.zoning.clone();
        drop(held);
        zoning
    };
    let registered = || -> Vec<String> {
        let held = ctx.lock().unwrap();
        held.relative_zones
            .iter()
            .map(|(name, _)| name.to_owned())
            .collect()
    };

    let save = |relative_to_stone: Option<bool>, width: f32| {
        let db = db.lock().unwrap();
        let form = CustomMaterialForm {
            relative_to_stone,
            ..form("Banded", 0, "")
        };
        let capture = || DraftRevision::capture(&db, "Banded").unwrap();
        let mut source = EditorSource::Saved(capture());
        commit_material(&db, form, &mut source, Some(capture()), width)
            .expect("saves")
            .stored()
    };

    let committed = save(None, 7.0);
    ctx.lock().unwrap().stone_width_mm = 14.0;
    committed.publish(&ctx);
    let at_14 = resolve_relative(&unit, 14.0);
    assert_eq!(entry(), at_14);
    assert_eq!(registered(), ["banded"]);

    let committed = save(Some(false), 14.0);
    ctx.lock().unwrap().stone_width_mm = 20.0;
    committed.publish(&ctx);
    size_relative_materials(&mut ctx.lock().unwrap());
    assert_eq!(registered(), [] as [String; 0]);
    assert_eq!(entry(), at_14);

    ctx.lock()
        .unwrap()
        .relative_zones
        .set("Banded", Some(unit));
    apply_custom_material_delete(&db, &ctx, "Banded").expect("deletes");
    assert_eq!(registered(), [] as [String; 0]);
}

#[test]
fn publication_uses_the_committed_optics_and_details_after_an_intervening_write() {
    let (dir, db, ctx) = setup();
    let mut authored = form(SOURCE, 0, "");
    authored.ri = 1.65;
    authored.specific_gravity = 3.25;
    authored.gem_data = GemDataForm {
        care: "Committed care".to_owned(),
        ..GemDataForm::default()
    };
    let destination = DraftRevision::capture(&db.lock().unwrap(), SOURCE).unwrap();
    let committed = commit_material(
        &db.lock().unwrap(),
        authored,
        &mut EditorSource::Blank,
        Some(destination),
        7.0,
    )
    .expect("commit the first revision")
    .stored();
    let sql = connection(&dir);
    sql.execute(
        "UPDATE custom_gem_materials SET refractive_index = ?1, specific_gravity = ?2,
         gem_data_json = ?3 WHERE name = ?4",
        params![1.85, 4.5, r#"{"care":"Intervening care"}"#, SOURCE],
    )
    .unwrap();
    let outcome = committed.publish(&ctx);
    assert_eq!(outcome.specific_gravity, Some(3.25));
    assert!(!outcome.overwrote_existing);
    let held = ctx.lock().unwrap();
    assert_eq!(held.custom_specific_gravity(SOURCE), Some(3.25));
    assert_eq!(
        held.custom_gem_data(SOURCE).unwrap().care.as_deref(),
        Some("Committed care")
    );
    assert!((held.custom_materials[0].dispersion.n_d() - 1.65).abs() < 1e-6);
    drop(held);
    let later = stored(&db, SOURCE);
    assert_eq!(later.specific_gravity, Some(4.5));
    assert!(later.gem_data_json.unwrap().contains("Intervening care"));

    let destination = DraftRevision::capture(&db.lock().unwrap(), SOURCE).unwrap();
    let second = commit_material(
        &db.lock().unwrap(),
        form(SOURCE, 0, ""),
        &mut EditorSource::Blank,
        Some(destination),
        7.0,
    )
    .expect("commit over the first")
    .stored()
    .publish(&ctx);
    assert!(second.overwrote_existing);
}

#[test]
fn an_unzoned_color_pattern_and_all_variants_copy_exactly() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    save_as(&db, &ctx).unwrap();
    assert_eq!(stored(&db, DESTINATION).absorption_rgb, RGB);
    let source = Revision::read(&sql, SOURCE).unwrap().side;
    let copy = Revision::read(&sql, DESTINATION).unwrap().side;
    assert!(source.zoning.is_none());
    assert!(copy.zoning.is_none());
    assert_eq!(
        source.pattern.unwrap().pattern_json,
        copy.pattern.unwrap().pattern_json
    );
    let mut a = variants_of(&sql, SOURCE);
    let mut b = variants_of(&sql, DESTINATION);
    a.sort_by(|a, b| a.label.cmp(&b.label));
    b.sort_by(|a, b| a.label.cmp(&b.label));
    assert_eq!(a.len(), 2);
    assert_eq!(b.len(), 2);
    for (a, b) in a.iter().zip(b) {
        assert_ne!(a.key, b.key);
        assert_eq!(a.label, b.label);
        assert_eq!(a.version, b.version);
        assert_eq!(a.variant_json, b.variant_json);
    }
}

#[test]
fn late_refusals_roll_back_every_table_and_the_same_name_can_be_retried() {
    for index in [
        "custom_gem_materials(refractive_index)",
        "material_zoning(zoned_json)",
        "material_pattern(pattern_json)",
        "material_color_variants(variant_json)",
    ] {
        let (dir, db, ctx) = setup();
        let sql = connection(&dir);
        seed(&db, &ctx, &sql, TemplateId::Bicolor);
        let mut incumbent = form(DESTINATION, 3, "");
        incumbent.ri = 1.53;
        apply_custom_material_save(&db, &ctx, incumbent).unwrap();
        let before = Revision::read(&sql, DESTINATION).unwrap();
        let colors = variants_of(&sql, DESTINATION);
        sql.execute(&format!("CREATE UNIQUE INDEX refusal ON {index}"), [])
            .unwrap();
        let error = save_as(&db, &ctx).unwrap_err();
        assert!(error.contains("Could not save"), "{index}: {error}");
        assert!(
            before == Revision::read(&sql, DESTINATION).unwrap(),
            "{index} altered the destination"
        );
        assert_eq!(variants_of(&sql, DESTINATION), colors);
        sql.execute("DROP INDEX refusal", []).unwrap();
        save_as(&db, &ctx).unwrap();
        assert_eq!(stored(&db, DESTINATION).absorption_rgb, RGB);
        assert_eq!(variants_of(&sql, DESTINATION).len(), 2);
    }
}

#[test]
fn late_delete_refusals_roll_back_side_rows_and_allow_reuse() {
    for (table, key) in [
        ("material_color_variants", "key"),
        ("material_pattern", "material_name"),
        ("material_zoning", "material_name"),
        ("custom_gem_materials", "name"),
    ] {
        let (dir, db, ctx) = setup();
        let sql = connection(&dir);
        seed(&db, &ctx, &sql, TemplateId::Bicolor);
        let before = Revision::read(&sql, SOURCE).unwrap();
        let colors = variants_of(&sql, SOURCE);
        let value = if key == "key" {
            colors[0].key.as_str()
        } else {
            SOURCE
        };
        sql.execute(
            &format!("CREATE TABLE refusal (link TEXT REFERENCES {table}({key}))"),
            [],
        )
        .unwrap();
        sql.execute("INSERT INTO refusal VALUES (?1)", [value])
            .unwrap();
        let error = apply_custom_material_delete(&db, &ctx, SOURCE)
            .err()
            .expect(table);
        assert!(error.contains("Could not delete"), "{table}: {error}");
        assert!(
            before == Revision::read(&sql, SOURCE).unwrap(),
            "{table} altered the source"
        );
        assert_eq!(variants_of(&sql, SOURCE), colors);
        sql.execute("DROP TABLE refusal", []).unwrap();
        assert!(
            apply_custom_material_delete(&db, &ctx, SOURCE)
                .unwrap()
                .existed
        );
        let gone = Revision::read(&sql, SOURCE).unwrap();
        assert!(
            gone.material.is_none() && gone.side.zoning.is_none() && gone.side.pattern.is_none()
        );
        assert_eq!(variants_of(&sql, SOURCE), [] as [MaterialColorVariantRow; 0]);
        apply_custom_material_save(&db, &ctx, form(SOURCE, 0, "")).unwrap();
        assert_eq!(variants_of(&sql, SOURCE), [] as [MaterialColorVariantRow; 0]);
    }
}

/// Through the app's own delete and save, the zones and the pattern of a deleted material do
/// not reach a new material of the same name, whatever the letter case of the new name.
#[test]
fn the_zones_of_a_deleted_material_do_not_reach_a_new_material_of_the_same_name() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Bicolor);
    let before = Revision::read(&sql, SOURCE).unwrap();
    assert!(before.side.zoning.is_some(), "the seed has zones");
    assert!(
        apply_custom_material_delete(&db, &ctx, SOURCE)
            .unwrap()
            .existed
    );
    let shouting = SOURCE.to_uppercase();
    apply_custom_material_save(&db, &ctx, form(&shouting, 0, "")).unwrap();
    let fresh = Revision::read(&sql, &shouting).unwrap();
    assert!(fresh.material.is_some(), "the new material is saved");
    assert!(
        fresh.side.zoning.is_none(),
        "no zones of the deleted material"
    );
    assert!(
        fresh.side.pattern.is_none(),
        "no pattern of the deleted material"
    );
    assert!(
        variants_of(&sql, &shouting).is_empty(),
        "no variants of the deleted material"
    );
    assert!(
        db.lock()
            .unwrap()
            .all_material_zonings()
            .unwrap()
            .is_empty(),
        "no zones row is left in the vault"
    );
}

/// A new swatch on a zoned material reaches the base zone's stored
/// color and leaves the shaped zones alone. Fails when only picked band rows reach the zones.
#[test]
fn a_new_swatch_reaches_the_base_zone() {
    use pleochroma_cut_core::rough_plan::zoned_plan::{base_zone_bands, decode_zoned};
    use pleochroma_editor::material_editor::zone_colors::swatch_rows;

    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Bicolor);
    let zones_of = || {
        let row = Revision::read(&sql, SOURCE).unwrap().side.zoning.unwrap();
        decode_zoned(&row.zoned_json).unwrap()
    };
    let before = zones_of();
    apply_custom_material_save(&db, &ctx, form(SOURCE, 5, "")).unwrap();
    let after = zones_of();
    let rgb = stored(&db, SOURCE).absorption_rgb;
    assert_ne!(rgb, RGB, "the swatch changed the color");
    assert_eq!(base_zone_bands(&after.base), swatch_rows(rgb));
    assert_eq!(after.zones, before.zones);
}

#[test]
fn an_optical_rank_change_that_would_invalidate_saved_variants_rolls_back() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    let before = Revision::read(&sql, SOURCE).unwrap();
    let colors = variants_of(&sql, SOURCE);
    let mut invalid = form(SOURCE, CUSTOM_KEEP_COLOR_INDEX, "");
    invalid.biref = 0.0;
    invalid.crystal_system_idx = 0;
    invalid.optical_character_idx = 0;
    let error = apply_custom_material_save(&db, &ctx, invalid)
        .err()
        .unwrap();
    assert!(error.contains("does not fit"), "{error}");
    assert!(before == Revision::read(&sql, SOURCE).unwrap());
    assert_eq!(variants_of(&sql, SOURCE), colors);
}

#[test]
fn a_new_destination_after_approval_is_never_overwritten() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    let (original, approved) = {
        let guard = db.lock().unwrap();
        (
            DraftRevision::capture(&guard, SOURCE).unwrap(),
            DraftRevision::capture(&guard, DESTINATION).unwrap(),
        )
    };
    apply_custom_material_save(&db, &ctx, form(DESTINATION, 3, "")).unwrap();
    let before = Revision::read(&sql, DESTINATION).unwrap();
    let error = save_with_draft(
        &db,
        &ctx,
        form(DESTINATION, CUSTOM_KEEP_COLOR_INDEX, ""),
        &mut EditorSource::Saved(original),
        approved,
    )
    .err()
    .unwrap();
    assert!(error.contains("changed"), "{error}");
    assert!(before == Revision::read(&sql, DESTINATION).unwrap());
}

/// Every write of the zones by the cutter clears the mark that Use Color made the material: a
/// save under the same name, a save of the pattern editor, and a save under a new name for the
/// copy (the source was not saved).
#[test]
fn a_save_in_the_material_editor_makes_an_adopted_material_the_cutters_own() {
    use crate::gui::optics::custom_materials::transaction::write_saved_pattern;
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Bicolor);
    let mark = || {
        sql.execute("UPDATE material_zoning SET adopted = 1", [])
            .unwrap();
    };
    let marked = |name: &str| db.lock().unwrap().material_zoning_adopted(name).unwrap();

    mark();
    assert!(marked(SOURCE));
    apply_custom_material_save(&db, &ctx, form(SOURCE, CUSTOM_KEEP_COLOR_INDEX, "")).unwrap();
    assert!(!marked(SOURCE), "a save under the same name");

    mark();
    let bands = stored(&db, SOURCE).absorption_bands_json;
    {
        let guard = db.lock().unwrap();
        let mut draft = DraftRevision::capture(&guard, SOURCE).unwrap();
        let pattern = guard.load_material_pattern(SOURCE).unwrap().unwrap();
        let zoning = guard.load_material_zoning(SOURCE).unwrap();
        write_saved_pattern(&mut draft, &guard, pattern, zoning, bands.as_deref()).unwrap();
        drop(guard);
    }
    assert!(!marked(SOURCE), "a save of the pattern editor");

    mark();
    save_as(&db, &ctx).unwrap();
    assert!(!marked(DESTINATION), "the copy");
    assert!(marked(SOURCE), "the source was not saved");
}

/// A save under a new name (the rename path) writes a zone row that is not adopted, while
/// the source keeps the Use Color mark it had: a renamed material is never replaced by Use Color.
#[test]
fn a_rename_drops_the_adopted_mark_of_the_zones() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Bicolor);
    sql.execute(
        "UPDATE material_zoning SET adopted = 1 WHERE material_name = ?1",
        [SOURCE],
    )
    .unwrap();
    assert!(db.lock().unwrap().material_zoning_adopted(SOURCE).unwrap());
    save_as(&db, &ctx).unwrap();
    let (copied, copy_adopted, source_adopted) = {
        let guard = db.lock().unwrap();
        (
            guard.load_material_zoning(DESTINATION).unwrap().is_some(),
            guard.material_zoning_adopted(DESTINATION).unwrap(),
            guard.material_zoning_adopted(SOURCE).unwrap(),
        )
    };
    assert!(copied, "the zones were copied");
    assert!(!copy_adopted, "the copy is not adopted");
    assert!(source_adopted, "the source keeps its mark");
}

#[test]
fn a_zone_conversion_failure_after_the_row_write_rolls_back() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Bicolor);
    sql.execute(
        "UPDATE material_zoning SET relative_to_stone = 1 WHERE material_name = ?1",
        [SOURCE],
    )
    .unwrap();
    let before = Revision::read(&sql, DESTINATION).unwrap();
    ctx.lock().unwrap().stone_width_mm = f32::INFINITY;
    let error = save_as(&db, &ctx).unwrap_err();
    assert!(error.contains("cannot be scaled"), "{error}");
    assert!(before == Revision::read(&sql, DESTINATION).unwrap());
    ctx.lock().unwrap().stone_width_mm = 7.0;
    save_as(&db, &ctx).unwrap();
    assert!(
        Revision::read(&sql, DESTINATION)
            .unwrap()
            .side
            .zoning
            .unwrap()
            .relative_to_stone
    );
}

#[test]
fn an_accepted_pattern_save_and_remove_update_only_the_source_revision() {
    use crate::gui::optics::custom_materials::transaction::{
        remove_saved_pattern, write_saved_pattern,
    };
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    let mut draft = DraftRevision::capture(&db.lock().unwrap(), SOURCE).unwrap();
    let mut authored = form(SOURCE, CUSTOM_KEEP_COLOR_INDEX, "");
    authored.default_axis.tilt = Some(31.0);
    authored.default_axis.azimuth = Some(47.0);
    authored.gem_data = GemDataForm {
        care: "Still edited".to_owned(),
        ..GemDataForm::default()
    };
    let row = db
        .lock()
        .unwrap()
        .load_material_pattern(SOURCE)
        .unwrap()
        .unwrap();

    let mut pattern = draft.duplicate_current(&db.lock().unwrap()).unwrap();
    let before = pattern.witness();
    let bands = "[[500.0,40.0,0.2]]";
    write_saved_pattern(&mut pattern, &db.lock().unwrap(), row, None, Some(bands)).unwrap();
    assert!(draft.accept_pattern_revision(&before, &pattern));
    let before = pattern.witness();
    remove_saved_pattern(&mut pattern, &db.lock().unwrap()).unwrap();
    assert!(draft.accept_pattern_revision(&before, &pattern));

    authored.body_bands = Some(vec![[500.0, 40.0, 0.2]]);
    let destination = DraftRevision::capture(&db.lock().unwrap(), SOURCE).unwrap();
    let mut source = EditorSource::Saved(draft);
    save_with_draft(&db, &ctx, authored, &mut source, destination).unwrap();
    let row = stored(&db, SOURCE);
    assert_eq!(row.c_axis_tilt_deg, Some(31.0));
    assert_eq!(row.c_axis_azimuth_deg, Some(47.0));
    assert!(row.gem_data_json.unwrap().contains("Still edited"));
    let state = Revision::read(&sql, SOURCE).unwrap();
    assert!(state.side.pattern.is_none());
    assert_eq!(variants_of(&sql, SOURCE).len(), 2);
}

#[test]
fn an_unrelated_material_edit_refuses_a_later_pattern_commit() {
    use crate::gui::optics::custom_materials::transaction::remove_saved_pattern;
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    let mut draft = DraftRevision::capture(&db.lock().unwrap(), SOURCE).unwrap();
    sql.execute(
        "UPDATE custom_gem_materials SET refractive_index = ?1 WHERE name = ?2",
        params![1.85, SOURCE],
    )
    .unwrap();
    let before = Revision::read(&sql, SOURCE).unwrap();
    assert!(remove_saved_pattern(&mut draft, &db.lock().unwrap()).is_err());
    assert!(before == Revision::read(&sql, SOURCE).unwrap());
}

#[test]
fn unknown_structure_and_inclusion_order_refuse_an_unrelated_save() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    let families = serde_json::to_string(&[pleochroma::optics::inclusions::Family {
        kind: pleochroma::optics::inclusions::FamilyKind::Needle,
        dir: pleochroma::optics::inclusions::CrystalDir::AlongC,
        sigma: 0.2,
        p: 3,
        lobe: 0.15,
        rho: 0.3,
    }])
    .unwrap();
    assert!(pleochroma_cut_core::material::inclusion_families_from_json(&families).is_some());
    apply_custom_material_save(&db, &ctx, form(SOURCE, 3, "")).unwrap();
    for (column, bad, message) in [
        ("structure_json", "not json", "play-of-color structure"),
        (
            "inclusion_families_json",
            families.as_str(),
            "inclusion families",
        ),
    ] {
        sql.execute(
            &format!("UPDATE custom_gem_materials SET {column}=?1 WHERE name=?2"),
            [bad, SOURCE],
        )
        .unwrap();
        let before = Revision::read(&sql, SOURCE).unwrap();
        let error = apply_custom_material_save(&db, &ctx, form(SOURCE, 5, ""))
            .err()
            .unwrap();
        assert!(error.contains(message), "{error}");
        assert!(before == Revision::read(&sql, SOURCE).unwrap());
        sql.execute(
            &format!("UPDATE custom_gem_materials SET {column}=NULL WHERE name=?1"),
            [SOURCE],
        )
        .unwrap();
    }
}
