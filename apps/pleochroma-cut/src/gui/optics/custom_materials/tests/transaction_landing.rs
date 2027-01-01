//! What a save and a delete take from the library and from the dialog's source: the saved
//! colors, the check box of the zones, and each kind of start.

use super::{
    super::delete_refusal,
    transaction_save::{DESTINATION, SOURCE, connection, seed, side, variants_of},
    *,
};
use crate::{
    bridge::render_thread::{DesignFileMaterial, PlanesOwner, RowMaterial},
    gui::{
        optics::{
            color_variant_store::{
                delete_user_color_variant, rename_user_color_variant, save_user_color_variant,
            },
            custom_materials::{
                save::{
                    commit_job, commit_material, delete_job, delete_with_draft, forget_traced,
                    publish_deleted_material, save_with_draft,
                },
                transaction::{
                    DraftRevision, EditorSource, Revision, source_of, write_saved_pattern,
                },
            },
            draft_session::Drafts,
        },
        rough_colour::material_zones::built_in_zoning,
    },
};
use pleochroma::optics::materials::variants::ColorVariant;
use pleochroma_cut_core::{
    material::{MaterialSelection, pattern::TemplateId},
    native::CustomMaterialSnapshot,
    rough_plan::zoned_plan::decode_zoned,
};
use pleochroma_editor::material_editor::carried_material;
use pleochroma_vault::model::zoning::MaterialColorVariantRow;
use rusqlite::{Connection, params};

/// The dialog's source revision of `source` and destination revision of `destination`.
fn drafts_of(
    db: &Arc<Mutex<Database>>,
    source: &str,
    destination: &str,
) -> (DraftRevision, DraftRevision) {
    let guard = db.lock().unwrap();
    (
        DraftRevision::capture(&guard, source).unwrap(),
        DraftRevision::capture(&guard, destination).unwrap(),
    )
}

fn key_of(db: &Database, label: &str) -> String {
    db.load_color_variants_of_material(SOURCE)
        .unwrap()
        .into_iter()
        .find(|row| row.label == label)
        .expect("a saved color")
        .key
}

/// What the Color Variants section does: duplicate, rename and delete.
fn edit_colors(db: &Database) {
    save_user_color_variant(db, &side("Side C", 0.25)).unwrap();
    rename_user_color_variant(db, &key_of(db, "Side A"), "Renamed").unwrap();
    delete_user_color_variant(db, &key_of(db, "Side B")).unwrap();
}

/// `(label, key, text)` of every saved color of `name`, by label.
fn colors(sql: &Connection, name: &str) -> Vec<(String, String, String)> {
    let mut colors: Vec<_> = variants_of(sql, name)
        .into_iter()
        .map(|row| (row.label, row.key, row.variant_json))
        .collect();
    colors.sort();
    colors
}

fn labels(sql: &Connection, name: &str) -> Vec<String> {
    colors(sql, name).into_iter().map(|color| color.0).collect()
}

#[test]
fn colors_changed_in_the_dialog_do_not_refuse_its_save() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    let (original, destination) = drafts_of(&db, SOURCE, SOURCE);
    edit_colors(&db.lock().unwrap());
    let before = colors(&sql, SOURCE);

    let mut edit = form(SOURCE, CUSTOM_KEEP_COLOR_INDEX, "");
    edit.ri = 1.80;
    let mut source = EditorSource::Saved(original);
    save_with_draft(&db, &ctx, edit, &mut source, destination)
        .map(drop)
        .unwrap();

    assert!((stored(&db, SOURCE).refractive_index - 1.80).abs() < 1e-6);
    assert_eq!(labels(&sql, SOURCE), ["Renamed", "Side C"]);
    assert_eq!(colors(&sql, SOURCE), before);
}

/// Gives the destination a material with a saved color of its own.
fn fill_the_destination(db: &Arc<Mutex<Database>>, ctx: &Arc<Mutex<RenderContext>>) {
    apply_custom_material_save(db, ctx, form(DESTINATION, 3, "")).unwrap();
    let old = ColorVariant {
        material: DESTINATION.to_owned(),
        ..side("Old", 0.1)
    };
    save_user_color_variant(&db.lock().unwrap(), &old).unwrap();
}

#[test]
fn a_copy_takes_the_colors_as_they_are_at_the_save() {
    for with_old_color in [false, true] {
        let (dir, db, ctx) = setup();
        let sql = connection(&dir);
        seed(&db, &ctx, &sql, TemplateId::Uniform);
        if with_old_color {
            fill_the_destination(&db, &ctx);
        }
        let (original, destination) = drafts_of(&db, SOURCE, DESTINATION);
        edit_colors(&db.lock().unwrap());
        let before = colors(&sql, SOURCE);
        let own = colors(&sql, DESTINATION);
        save_with_draft(
            &db,
            &ctx,
            form(DESTINATION, CUSTOM_KEEP_COLOR_INDEX, ""),
            &mut EditorSource::Saved(original),
            destination,
        )
        .map(drop)
        .unwrap();

        if with_old_color {
            // The replaced material's own colors stay under their keys.
            assert_eq!(labels(&sql, DESTINATION), ["Old"]);
            assert_eq!(colors(&sql, DESTINATION), own);
        } else {
            assert_eq!(labels(&sql, DESTINATION), ["Renamed", "Side C"]);
            for (copy, source) in colors(&sql, DESTINATION).iter().zip(&before) {
                assert_eq!(copy.2, source.2);
                assert_ne!(copy.1, source.1);
            }
        }
        assert_eq!(colors(&sql, SOURCE), before);
    }

    // The blank form copies no colors, and leaves those of the destination.
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    fill_the_destination(&db, &ctx);
    let own = colors(&sql, DESTINATION);
    let destination = DraftRevision::capture(&db.lock().unwrap(), DESTINATION).unwrap();
    save_with_draft(
        &db,
        &ctx,
        form(DESTINATION, 3, ""),
        &mut EditorSource::Blank,
        destination,
    )
    .map(drop)
    .unwrap();
    assert_eq!(colors(&sql, DESTINATION), own);
    assert_eq!(labels(&sql, SOURCE), ["Side A", "Side B"]);
}

#[test]
fn a_pattern_edit_goes_through_after_a_color_was_saved() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    let guard = db.lock().unwrap();
    let mut draft = DraftRevision::capture(&guard, SOURCE).unwrap();
    save_user_color_variant(&guard, &side("Side C", 0.25)).unwrap();

    draft.validate_current(&guard).expect("still current");
    let mut pattern = draft.duplicate_current(&guard).expect("a second draft");
    let before = pattern.witness();
    let row = guard.load_material_pattern(SOURCE).unwrap().unwrap();
    write_saved_pattern(&mut pattern, &guard, row, None, Some("[[500.0,40.0,0.2]]"))
        .expect("the pattern saves");
    drop(guard);
    assert!(draft.accept_pattern_revision(&before, &pattern));
}

#[test]
fn an_edit_of_the_material_itself_still_refuses() {
    for statement in [
        "UPDATE custom_gem_materials SET refractive_index = 1.85 WHERE name = ?1",
        "UPDATE material_zoning SET relative_to_stone = 1 - relative_to_stone WHERE material_name = ?1",
        "UPDATE material_pattern SET version = version + 1 WHERE material_name = ?1",
    ] {
        let (dir, db, ctx) = setup();
        let sql = connection(&dir);
        seed(&db, &ctx, &sql, TemplateId::Bicolor);
        let (original, destination) = drafts_of(&db, SOURCE, SOURCE);
        sql.execute(statement, params![SOURCE]).unwrap();
        let before = Revision::read(&sql, SOURCE).unwrap();
        let mut edit = form(SOURCE, CUSTOM_KEEP_COLOR_INDEX, "");
        edit.ri = 1.80;
        let error = save_with_draft(
            &db,
            &ctx,
            edit,
            &mut EditorSource::Saved(original),
            destination,
        )
        .err()
        .expect("refused");
        assert!(
            error.contains("changed. Reopen the editor before editing it"),
            "{statement}: {error}"
        );
        assert!(before == Revision::read(&sql, SOURCE).unwrap(), "{statement}");
    }
}

#[test]
fn the_dialogs_delete_goes_through_after_a_color_was_renamed() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed(&db, &ctx, &sql, TemplateId::Uniform);
    let guard = db.lock().unwrap();
    let mut draft = DraftRevision::capture(&guard, SOURCE).unwrap();
    rename_user_color_variant(&guard, &key_of(&guard, "Side A"), "Renamed").unwrap();
    let deleted = delete_with_draft(&guard, SOURCE, &mut draft);
    drop(guard);
    assert_eq!(deleted, Ok(true));
    assert!(Revision::read(&sql, SOURCE).unwrap().material.is_none());
    assert_eq!(labels(&sql, SOURCE), [] as [String; 0]);
}

/// A core-and-rim material whose zones are in millimeters, with no pattern row.
fn seed_fixed_zones(
    db: &Arc<Mutex<Database>>,
    ctx: &Arc<Mutex<RenderContext>>,
    sql: &Connection,
) {
    // A core has a radius that a change of the size mode rescales.
    seed(db, ctx, sql, TemplateId::CoreAndRim);
    sql.execute("UPDATE material_zoning SET relative_to_stone = 0", [])
        .unwrap();
    sql.execute("DELETE FROM material_pattern", []).unwrap();
}

/// `(relative to the stone, zone text)` of `name`.
fn zones(db: &Arc<Mutex<Database>>, name: &str) -> (bool, String) {
    let row = db
        .lock()
        .unwrap()
        .load_material_zoning(name)
        .unwrap()
        .expect("zoned");
    (row.relative_to_stone, row.zoned_json)
}

#[test]
fn the_check_box_reaches_the_zones_of_this_save_only() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed_fixed_zones(&db, &ctx, &sql);
    let (_, text) = zones(&db, SOURCE);
    let save = |name: &str, relative_to_stone: Option<bool>| {
        let entry = CustomMaterialForm {
            relative_to_stone,
            ..form(name, CUSTOM_KEEP_COLOR_INDEX, "")
        };
        apply_custom_material_save(&db, &ctx, entry).map(drop)
    };

    assert_eq!(
        save("Diamond", Some(true)),
        Err("'Diamond' is a built-in material name. Pick another name.".to_owned())
    );
    for relative_to_stone in [None, Some(false)] {
        save(SOURCE, relative_to_stone).unwrap();
        assert_eq!(zones(&db, SOURCE), (false, text.clone()));
    }
    save(SOURCE, Some(true)).unwrap();
    let (relative, converted) = zones(&db, SOURCE);
    assert!(relative);
    assert_ne!(converted, text);
    save(SOURCE, None).unwrap();
    assert!(zones(&db, SOURCE).0);
}

#[test]
fn the_form_carries_everything_a_worker_cannot_read() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    seed_fixed_zones(&db, &ctx, &sql);
    let (original, destination) = drafts_of(&db, SOURCE, "Mine");
    let before = zones(&db, SOURCE);
    let worker = Arc::clone(&db);
    std::thread::spawn(move || {
        let entry = CustomMaterialForm {
            relative_to_stone: Some(true),
            ..form("Mine", CUSTOM_KEEP_COLOR_INDEX, "")
        };
        let mut source = EditorSource::Saved(original);
        commit_material(&worker.lock().unwrap(), entry, &mut source, Some(destination), 7.0)
            .map(drop)
    })
    .join()
    .unwrap()
    .expect("saves");

    assert!(zones(&db, "Mine").0);
    assert_eq!(zones(&db, SOURCE), before);
}

#[test]
fn a_blank_form_copies_no_side_rows_and_a_built_in_copies_its_zones() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    let save = |entry: CustomMaterialForm, mut source: EditorSource| {
        let name = entry.name.to_string();
        let destination = DraftRevision::capture(&db.lock().unwrap(), &name).unwrap();
        save_with_draft(&db, &ctx, entry, &mut source, destination)
            .map(drop)
            .unwrap();
        Revision::read(&sql, &name).unwrap().side
    };

    let plain = save(form("Plain", 3, ""), EditorSource::Blank);
    assert!(plain.zoning.is_none() && plain.pattern.is_none());
    assert_eq!(variants_of(&sql, "Plain"), [] as [MaterialColorVariantRow; 0]);

    let mut ametrine = form("My Ametrine", 0, "");
    ametrine.ri = 1.544;
    ametrine.biref = 0.0091;
    ametrine.optical_character_idx = 1;
    let copy = save(ametrine, EditorSource::BuiltIn("Ametrine".to_owned()));
    let row = copy.zoning.expect("the zones come along");
    assert!(!row.relative_to_stone);
    let zoned = decode_zoned(&row.zoned_json).unwrap();
    assert_eq!(Some(&zoned), built_in_zoning("Ametrine").as_ref());
    assert_eq!(zoned.zones.len(), 1);
    assert!(copy.pattern.is_none());
    assert_eq!(
        variants_of(&sql, "My Ametrine"),
        [] as [MaterialColorVariantRow; 0]
    );

    let citrine = save(
        form("My Citrine", 3, ""),
        EditorSource::BuiltIn("Citrine".to_owned()),
    );
    assert!(citrine.zoning.is_none());

    seed(&db, &ctx, &sql, TemplateId::Bicolor);
    let kept = colors(&sql, SOURCE);
    let shouting = SOURCE.to_uppercase();
    for name in [SOURCE, shouting.as_str()] {
        let original = DraftRevision::capture(&db.lock().unwrap(), SOURCE).unwrap();
        let own = save(
            form(name, CUSTOM_KEEP_COLOR_INDEX, ""),
            EditorSource::Saved(original),
        );
        assert!(own.zoning.is_some() && own.pattern.is_some());
        assert_eq!(colors(&sql, SOURCE), kept, "{name} keeps its color keys");
    }
    let original = DraftRevision::capture(&db.lock().unwrap(), SOURCE).unwrap();
    let copy = save(
        form(DESTINATION, CUSTOM_KEEP_COLOR_INDEX, ""),
        EditorSource::Saved(original),
    );
    assert!(copy.zoning.is_some() && copy.pattern.is_some());
    assert_eq!(labels(&sql, DESTINATION), ["Side A", "Side B"]);
    for (copy, source) in colors(&sql, DESTINATION).iter().zip(&kept) {
        assert_ne!(copy.1, source.1);
    }
}

#[test]
fn a_copy_of_a_files_material_keeps_its_pattern_without_the_window() {
    let (_dir, db, _ctx) = setup();
    let snapshot =
        CustomMaterialSnapshot::new(1.58, 0.014, -0.006, None, "Hexagonal", "UniaxialNegative");
    let carried = carried_material("Beryl Copy", &snapshot, 7.0).expect("copies");
    let destination = DraftRevision::capture(&db.lock().unwrap(), "Beryl Copy").unwrap();
    let worker = Arc::clone(&db);
    std::thread::spawn(move || {
        let mut source = EditorSource::Carried(Box::new(carried));
        commit_material(
            &worker.lock().unwrap(),
            form("Beryl Copy", 0, ""),
            &mut source,
            Some(destination),
            7.0,
        )
        .map(drop)
    })
    .join()
    .unwrap()
    .expect("saves");

    let stored = db.lock().unwrap().get_custom_material("Beryl Copy").unwrap();
    assert!(stored.is_some());
    let pattern = db.lock().unwrap().load_material_pattern("Beryl Copy").unwrap();
    assert!(pattern.is_none());

    let (_, committed) = commit_job(
        &db.lock().unwrap(),
        form("Diamond", 0, ""),
        Drafts::default(),
        None,
        7.0,
    );
    assert_eq!(
        committed.map(drop),
        Err("'Diamond' is a built-in material name. Pick another name.".to_owned())
    );
    let refused = db.lock().unwrap().get_custom_material("Diamond").unwrap();
    assert!(refused.is_none());
}

/// Save and Delete ask different questions: data this version cannot edit refuses the save and
/// not the delete.
#[test]
fn a_material_this_version_cannot_edit_can_be_deleted() {
    let (dir, db, ctx) = setup();
    let sql = connection(&dir);
    apply_custom_material_save(&db, &ctx, form(SOURCE, 3, "")).unwrap();
    let families = serde_json::to_string(&[pleochroma::optics::inclusions::Family {
        kind: pleochroma::optics::inclusions::FamilyKind::Needle,
        dir: pleochroma::optics::inclusions::CrystalDir::AlongC,
        sigma: 0.2,
        p: 3,
        lobe: 0.15,
        rho: 0.3,
    }])
    .unwrap();
    sql.execute(
        "UPDATE custom_gem_materials SET inclusion_families_json = ?1 WHERE name = ?2",
        [families.as_str(), SOURCE],
    )
    .unwrap();
    let (capture, destination) = drafts_of(&db, SOURCE, SOURCE);
    let mut source = source_of(SOURCE, Some(capture));
    let guard = db.lock().unwrap();
    let refused = commit_material(
        &guard,
        form(SOURCE, 5, ""),
        &mut source,
        Some(destination),
        7.0,
    )
    .map(drop)
    .unwrap_err();
    assert!(refused.contains("inclusion families"), "{refused}");
    assert_eq!(delete_refusal(&source, SOURCE), None);
    let draft = source.saved_mut().expect("a saved source");
    assert_eq!(delete_with_draft(&guard, SOURCE, draft), Ok(true));
    drop(guard);
    assert!(Revision::read(&sql, SOURCE).unwrap().material.is_none());
}

#[test]
fn delete_says_why_it_is_not_available() {
    const NEEDS_ITS_NAME: &str =
        "Delete removes the saved material this editor was opened on. Put its name back first.";
    const NOT_SAVED: &str = "This material is not saved yet.";
    let (_dir, db, ctx) = setup();
    apply_custom_material_save(&db, &ctx, form("Mine", 3, "")).unwrap();
    let guard = db.lock().unwrap();
    let saved = source_of("Mine", Some(DraftRevision::capture(&guard, "Mine").unwrap()));
    let built_in = EditorSource::BuiltIn("Ametrine".to_owned());
    for (source, typed, expected) in [
        (&saved, " MINE ", None),
        (&saved, "Mine 2", Some(NEEDS_ITS_NAME)),
        (&saved, "", Some(NEEDS_ITS_NAME)),
        (&EditorSource::Blank, "Mine", Some(NOT_SAVED)),
        (&built_in, "Ametrine", Some(NOT_SAVED)),
    ] {
        assert_eq!(delete_refusal(source, typed), expected, "{typed:?}");
    }
    let mut draft = DraftRevision::capture(&guard, "Mine").unwrap();
    assert_eq!(
        delete_with_draft(&guard, "Mine 2", &mut draft),
        Err(NEEDS_ITS_NAME.to_owned())
    );
    let (_, deleted) = delete_job(&guard, "Mine", Drafts::default());
    drop(guard);
    assert_eq!(deleted, Err(NOT_SAVED.to_owned()));
}

/// A traced context of `owner`, with nothing to redraw.
fn traced(
    owner: PlanesOwner,
    name: &str,
    shown: Option<GemMaterial>,
) -> RenderContext {
    RenderContext {
        planes_owner: owner,
        material_name: name.to_owned(),
        material_override: shown,
        dirty: false,
        ..RenderContext::default()
    }
}

fn plain(name: &str) -> GemMaterial {
    GemMaterial::new_custom(name, 1.70, 0.02, 0.0, [0.0; 3])
}

#[test]
fn deleting_the_designs_material_puts_nothing_in_its_place() {
    for (name, with_override) in [("Layered", true), ("Ruby", true), ("LAYERED", false)] {
        let (_dir, db, ctx) = setup();
        apply_custom_material_save(&db, &ctx, form("Layered", 3, "")).unwrap();
        let shown = live(&ctx, "Layered");
        {
            let mut held = ctx.lock().unwrap();
            held.planes_owner = PlanesOwner::Editor { generation: 1 };
            held.material_name = name.to_owned();
            held.material_override = with_override.then_some(shown);
            held.dirty = false;
        }
        let outcome = apply_custom_material_delete(&db, &ctx, "Layered").expect("deletes");
        assert!(outcome.existed && outcome.was_traced, "{name}");
        let held = ctx.lock().unwrap();
        assert_eq!(held.material_name, name);
        assert!(held.custom_materials.iter().all(|m| m.name != "Layered"));
        drop(held);
    }
}

#[test]
fn every_owner_of_the_picture_gets_its_own_answer() {
    let row = |preview: Option<&str>, file: DesignFileMaterial| {
        Arc::new(RowMaterial {
            preview_material: preview.map(str::to_owned),
            file,
            ..RowMaterial::default()
        })
    };
    let catalogue = PlanesOwner::Catalogue { entry_id: 1 };
    let refusal = "Material Layered is not in the library.";
    let is_refused = |ctx: &RenderContext| {
        ctx.material_unresolved
            .as_deref()
            .is_some_and(|text| text.starts_with(refusal))
    };

    let mut ctx = traced(catalogue, "Layered", None);
    ctx.catalogue_row = Some(row(Some("Quartz"), DesignFileMaterial::default()));
    assert!(forget_traced(&mut ctx, "Layered"));
    assert_eq!(ctx.material_name, "Quartz");
    assert_eq!(ctx.material_unresolved, None);

    let named = DesignFileMaterial {
        selection: Some(MaterialSelection {
            name: Some("Layered".to_owned()),
            ..MaterialSelection::none()
        }),
        ..DesignFileMaterial::default()
    };
    let mut ctx = traced(catalogue, "Layered", Some(plain("Layered")));
    ctx.catalogue_row = Some(row(None, named));
    assert!(forget_traced(&mut ctx, "Layered"));
    assert_eq!(ctx.material_name, "");
    assert_eq!(ctx.material_override, None);
    assert!(is_refused(&ctx));

    let job = PlanesOwner::Job { job_id: 3 };
    let mut ctx = traced(job, "x", Some(plain("Layered")));
    assert!(!forget_traced(&mut ctx, "Layered"));
    assert_eq!(ctx.material_override, Some(plain("Layered")));

    for owner in [PlanesOwner::default(), catalogue] {
        let mut ctx = traced(owner, "Layered", None);
        assert!(forget_traced(&mut ctx, "Layered"), "{owner:?}");
        assert_eq!(ctx.material_name, "");
        assert!(is_refused(&ctx));
    }

    let editor = PlanesOwner::Editor { generation: 1 };
    let mut ctx = traced(editor, "Ruby", Some(GemMaterial::ruby()));
    assert!(!forget_traced(&mut ctx, "Layered"));
    assert!(!ctx.dirty);
}

#[test]
fn a_deleted_material_that_is_not_on_the_picture_moves_nothing() {
    let context = || {
        let mut ctx = traced(PlanesOwner::default(), "Layered", None);
        ctx.custom_materials = Arc::new(vec![plain("Layered"), plain("Other")]);
        Arc::new(Mutex::new(ctx))
    };

    let ctx = context();
    let outcome = publish_deleted_material(&ctx, "Other", true);
    assert!(!outcome.was_traced);
    {
        let held = ctx.lock().unwrap();
        assert!(!held.dirty);
        assert_eq!(held.custom_materials.len(), 1);
        assert_eq!(held.custom_materials[0].name, "Layered");
    }

    let ctx = context();
    let outcome = publish_deleted_material(&ctx, "Layered", false);
    assert!(!outcome.was_traced);
    {
        let held = ctx.lock().unwrap();
        assert!(!held.dirty);
        assert_eq!(held.custom_materials.len(), 2);
        assert_eq!(held.material_name, "Layered");
    }

    let ctx = context();
    let outcome = publish_deleted_material(&ctx, "Layered", true);
    assert!(outcome.was_traced);
    let held = ctx.lock().unwrap();
    assert!(held.dirty);
    assert_eq!(held.material_name, "");
    assert!(held.material_unresolved.is_some());
    drop(held);
}

/// Whether something was deleted is the answer of the transaction, not of the list in memory.
#[test]
fn deleting_a_name_that_is_not_stored_says_so() {
    let (_dir, db, ctx) = setup();
    ctx.lock().unwrap().custom_materials = Arc::new(vec![plain("Ghost")]);
    let outcome = apply_custom_material_delete(&db, &ctx, "Ghost").expect("answers");
    assert!(!outcome.existed);
    let listed = |name: &str| {
        let held = ctx.lock().unwrap();
        held.custom_materials.iter().any(|m| m.name == name)
    };
    assert!(listed("Ghost"));

    apply_custom_material_save(&db, &ctx, form("Real", 3, "")).expect("saves");
    let job_copy = Arc::clone(&ctx.lock().unwrap().custom_materials);
    let outcome = apply_custom_material_delete(&db, &ctx, "Real").expect("deletes");
    assert!(outcome.existed);
    assert!(!listed("Real"));
    assert!(job_copy.iter().any(|m| m.name == "Real"));
}

/// Publication never writes the override: a job's and the open design's stay as they were.
#[test]
fn a_job_on_view_keeps_the_material_it_was_made_with() {
    let (_dir, db, ctx) = setup();
    let save = |ri: f32| {
        let entry = CustomMaterialForm {
            ri,
            ..form("Layered", 3, "")
        };
        apply_custom_material_save(&db, &ctx, entry).expect("saves")
    };
    save(1.70);
    let old = live(&ctx, "Layered");
    for owner in [
        PlanesOwner::Job { job_id: 1 },
        PlanesOwner::Editor { generation: 1 },
    ] {
        {
            let mut held = ctx.lock().unwrap();
            held.planes_owner = owner;
            held.material_override = Some(old.clone());
        }
        assert!(!save(1.80).row_changed, "{owner:?}");
        let held = ctx.lock().unwrap();
        assert_eq!(held.material_override.as_ref(), Some(&old), "{owner:?}");
        assert!((held.custom_materials[0].dispersion.n_d() - 1.80).abs() < 1e-6);
        drop(held);
    }
    {
        let mut held = ctx.lock().unwrap();
        held.planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
        held.material_override = None;
        held.material_name = "Layered".to_owned();
        held.dirty = false;
    }
    save(1.75);
    assert!(ctx.lock().unwrap().dirty);
}
