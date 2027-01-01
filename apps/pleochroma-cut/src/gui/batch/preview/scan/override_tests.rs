//! A design file's own body-color override is part of the preview key.

use super::*;
use crate::gui::batch::{
    frosting_scan::RenderInputs,
    preview::engine::{BatchContext, preview_fingerprint, resolve_design},
    test_records::{design_file_text, store_design_file},
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_vault::{
    local::{LOCAL_SOURCE_ID, import_native_design},
    model::field_set::FieldSet,
};
use std::{collections::BTreeSet, sync::atomic::AtomicBool};

const SIZE: u32 = 160;
const SPP: u32 = 4;
const YELLOW: [f32; 3] = [0.2, 0.4, 2.8];
const GREEN: [f32; 3] = [0.2, 2.8, 0.4];

/// Imports a Sapphire design with body color `rgb` the way the library import does (the row
/// states the hash of its overrides) and returns its entry id; the same file name is the same row.
fn import_with_color(db: &Mutex<Database>, rgb: [f32; 3]) -> i64 {
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        body_color_override: Some(rgb),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    let imported = import_native_design("stone.psdd", text.as_bytes()).expect("imports");
    db.lock()
        .expect("the database lock is not poisoned")
        .save_design_with_extras(
            &imported.entry,
            &imported.detail,
            &imported.extras,
            FieldSet::EMPTY,
            LOCAL_SOURCE_ID,
        )
        .expect("the import is stored")
}

/// Stores the picture pair a finished batch stores for `entry_id` under the key of `ctx` and the
/// override hash the row states now.
fn store_like_the_batch(db: &Mutex<Database>, ctx: &BatchContext<'_>, entry_id: i64) {
    let guard = db.lock().expect("the database lock is not poisoned");
    let state = guard
        .get_preview_material_state(entry_id)
        .expect("the state reads");
    let design_override = guard
        .material_override_hash(entry_id)
        .expect("reads")
        .expect("an import states the overrides");
    let fingerprint = preview_fingerprint(ctx, &state, &RenderInputs::default(), design_override);
    let updated_at = guard.entry_updated_at(entry_id).expect("the stamp reads");
    let saved = guard
        .save_preview_images(
            entry_id,
            Some(b"front".as_slice()),
            Some(b"top".as_slice()),
            1,
            &fingerprint,
            updated_at,
        )
        .expect("the images save");
    drop(guard);
    assert!(saved);
}

/// An edited body-color override of a design file changes the key and the scan lists the design;
/// a design whose file did not change stays current, also after an identical re-import.
#[test]
fn an_edited_design_override_makes_the_stored_picture_stale_and_an_untouched_one_stays_current() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let entry_id = import_with_color(&db, YELLOW);
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        preview_size: SIZE,
        preview_spp: SPP,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
    store_like_the_batch(&db, &ctx, entry_id);
    assert_eq!(
        scan_missing_preview_ids(&db, SIZE, SPP),
        Vec::<i64>::new(),
        "the scan's key equals the key the batch stored"
    );

    assert_eq!(import_with_color(&db, YELLOW), entry_id);
    assert_eq!(
        scan_missing_preview_ids(&db, SIZE, SPP),
        Vec::<i64>::new(),
        "an untouched design stays current"
    );

    assert_eq!(import_with_color(&db, GREEN), entry_id);
    assert_eq!(
        scan_missing_preview_ids(&db, SIZE, SPP),
        vec![entry_id],
        "an edited override lists the design"
    );
    resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
    store_like_the_batch(&db, &ctx, entry_id);
    assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), Vec::<i64>::new());
}

/// A row whose overrides the library does not know (written before the column existed) is listed
/// whatever its picture was stored under, until a batch's save settles it from the design file.
#[test]
fn a_row_with_unknown_overrides_is_listed_until_a_save_settles_it() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        body_color_override: Some(YELLOW),
        ..MaterialSelection::none()
    };
    let entry_id = {
        let text = design_file_text(selection, Some(9.0), None);
        let guard = db.lock().expect("the database lock is not poisoned");
        store_design_file(&guard, "old.psdd", text.into_bytes())
    };
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let ctx = BatchContext {
        preview_size: SIZE,
        preview_spp: SPP,
        ..BatchContext::for_tests(&db, &angle_table_entries)
    };
    resolve_design(&ctx, entry_id, &AtomicBool::new(false)).expect("the design resolves");
    assert_eq!(
        db.lock()
            .expect("the database lock is not poisoned")
            .material_override_hash(entry_id)
            .expect("reads"),
        None
    );
    assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), vec![entry_id]);

    let settled = db
        .lock()
        .expect("the database lock is not poisoned")
        .ensure_material_override_hash(entry_id)
        .expect("settles");
    assert_ne!(settled, 0, "the file states a body color");
    store_like_the_batch(&db, &ctx, entry_id);
    assert_eq!(scan_missing_preview_ids(&db, SIZE, SPP), Vec::<i64>::new());
}
