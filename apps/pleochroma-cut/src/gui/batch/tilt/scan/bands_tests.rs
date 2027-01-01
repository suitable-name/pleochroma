use super::*;
use crate::gui::batch::{
    test_records::{
        OPTICS_EDITS, OPTICS_MATERIAL, assert_optics_key, design_file_text,
        save_optics_material, store_design_file,
    },
    tilt::{HeldRow, SingleOutcome, compute_saved_design},
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_vault::model::preview::PreviewMaterialSource;
use std::sync::atomic::AtomicBool;

/// The entry ids the scan of `db` lists.
fn listed(db: &Mutex<Database>) -> Vec<i64> {
    let guard = db.lock().expect("the database lock is not poisoned");
    let ids = scan_missing_tilt_curve_ids(&guard).expect("the library reads");
    drop(guard);
    ids
}

/// Sweeps and stores the design of row `id` as the editor's action does.
fn sweep_and_store(db: &Mutex<Database>, id: i64) {
    let outcome = compute_saved_design(
        db,
        id,
        &|db: &Database| {
            Ok(Some(HeldRow {
                updated_at: db.entry_updated_at(id)?,
            }))
        },
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert_eq!(outcome, SingleOutcome::Stored { chosen: None });
}

#[test]
fn every_optics_edit_of_a_custom_material_lists_its_curves_again() {
    for case in OPTICS_EDITS {
        let directory = tempfile::tempdir().expect("test directory");
        let path = directory.path().join("vault.sqlite");
        let db = Mutex::new(Database::new(Some(path.to_str().expect("UTF-8 path"))).expect("database"));
        save_optics_material(&db, |_| {});
        (case.before_render)(&db);
        let id = store_named_design(&db);
        sweep_and_store(&db, id);
        let fingerprint: String = rusqlite::Connection::open(&path).expect("open second connection")
            .query_row("SELECT params_fingerprint FROM diagram_tilt_curves WHERE entry_id = ?1", [id], |r| r.get(0))
            .expect("the stored curve fingerprint");
        assert_optics_key(&fingerprint);
        assert!(listed(&db).is_empty(), "{}", case.label);

        (case.after_render)(&db);
        let expected = case.stale.then_some(id).into_iter().collect::<Vec<_>>();
        assert_eq!(listed(&db), expected, "{}", case.label);
    }
}

fn store_named_design(db: &Mutex<Database>) -> i64 {
    let selection = MaterialSelection {
        name: Some(OPTICS_MATERIAL.to_owned()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    let guard = db.lock().expect("database");
    let id = store_design_file(&guard, "garnet.psdd", text.into_bytes());
    guard.set_preview_material(id, OPTICS_MATERIAL, Some(9.0), PreviewMaterialSource::DesignFile)
        .expect("store material state");
    id
}

#[test]
fn a_skipped_design_is_offered_again_only_when_something_changed() {
    crate::gui::batch::test_records::assert_material_marks_follow_changes(scan_missing_tilt_curve_ids);
}
