//! A design file's own body-color override is part of the tilt key.

use super::*;
use crate::gui::batch::{
    UnusableGeometry,
    skipped_designs::{SkippedDesigns, skip_geometry},
    test_records::{ASC_TEXT, design_file_text, store_design_file, store_titled_design_file},
    tilt::{HeldRow, SingleOutcome, compute_saved_design},
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_vault::{
    local::{LOCAL_SOURCE_ID, import_native_design},
    model::{detail::FacetingDiagramDetail, field_set::FieldSet, file::AttachedFile},
};
use std::sync::atomic::AtomicBool;

const YELLOW: [f32; 3] = [0.2, 0.4, 2.8];
const GREEN: [f32; 3] = [0.2, 2.8, 0.4];

/// The entry ids the scan of `db` lists.
fn listed(db: &Mutex<Database>) -> Vec<i64> {
    let guard = db.lock().expect("the database lock is not poisoned");
    let ids = scan_missing_tilt_curve_ids(&guard).expect("the library reads");
    drop(guard);
    ids
}

fn selection(rgb: [f32; 3]) -> MaterialSelection {
    MaterialSelection {
        name: Some("Sapphire".to_string()),
        body_color_override: Some(rgb),
        ..MaterialSelection::none()
    }
}

/// Imports a design with body color `rgb` the way the library import does; the same file name is
/// the same row.
fn import_with_color(db: &Mutex<Database>, rgb: [f32; 3]) -> i64 {
    let text = design_file_text(selection(rgb), Some(9.0), None);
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

fn sweep_and_store(db: &Mutex<Database>, entry_id: i64) {
    let outcome = compute_saved_design(
        db,
        entry_id,
        &|db: &Database| {
            Ok(Some(HeldRow {
                updated_at: db.entry_updated_at(entry_id)?,
            }))
        },
        &AtomicBool::new(false),
        &mut |_| {},
    );
    assert_eq!(outcome, SingleOutcome::Stored { chosen: None });
}

/// An edited body-color override of a design file makes the stored tilt curves stale; a design
/// whose file did not change stays current, also after an identical re-import.
#[test]
fn an_edited_design_override_makes_the_stored_tilt_curves_stale_and_an_untouched_one_stays_current()
{
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let entry_id = import_with_color(&db, YELLOW);
    sweep_and_store(&db, entry_id);
    assert_eq!(
        listed(&db),
        Vec::<i64>::new(),
        "the scan's key equals the key the save stored"
    );

    assert_eq!(import_with_color(&db, YELLOW), entry_id);
    assert_eq!(
        listed(&db),
        Vec::<i64>::new(),
        "an untouched design stays current"
    );

    assert_eq!(import_with_color(&db, GREEN), entry_id);
    assert_eq!(
        listed(&db),
        vec![entry_id],
        "an edited override lists the design"
    );
    sweep_and_store(&db, entry_id);
    assert_eq!(listed(&db), Vec::<i64>::new());
}

/// A design that cannot be rebuilt is not offered again in this build until its file changes.
#[test]
fn a_design_that_cannot_be_rebuilt_is_not_offered_again_until_its_file_changes() {
    let broken_library = || {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let id =
            store_titled_design_file(&db, "Broken", "broken.asc", b"not a schedule".to_vec());
        let stamp = db.entry_updated_at(id).expect("the stamp reads");
        (Mutex::new(db), id, stamp)
    };
    let (db, entry_id, stamp) = broken_library();
    let full = db
        .lock()
        .expect("the database lock is not poisoned")
        .get_diagram_full(entry_id)
        .expect("the record reads")
        .expect("the record exists");
    skip_geometry(
        &db,
        &SkippedDesigns::default(),
        &full,
        stamp,
        &UnusableGeometry::NoPlanes,
    );
    assert_eq!(listed(&db), Vec::<i64>::new());

    {
        let guard = db.lock().expect("the database lock is not poisoned");
        let detail = FacetingDiagramDetail {
            refractive_index: Some("1.54".to_string()),
            attached_files: vec![AttachedFile {
                name: "broken.asc".to_string(),
                url: String::new(),
                content: ASC_TEXT.as_bytes().to_vec(),
            }],
            ..FacetingDiagramDetail::default()
        };
        guard
            .save_diagram_detail(&detail, entry_id)
            .expect("the new file saves");
        guard
            .delete_preview_images(entry_id)
            .expect("the preview row goes");
        guard
            .delete_tilt_curves(entry_id)
            .expect("the curves go");
    }
    assert_eq!(listed(&db), vec![entry_id]);

    let (db, entry_id, stamp) = broken_library();
    assert!(
        db.lock()
            .expect("the database lock is not poisoned")
            .mark_preview_fingerprint(entry_id, "unusable-geometry;tracer=another-build", stamp)
            .expect("the mark is written")
    );
    assert_eq!(listed(&db), vec![entry_id]);
}

/// A row whose overrides the library does not know is listed until a save settles it.
#[test]
fn a_row_with_unknown_overrides_is_listed_until_a_tilt_save_settles_it() {
    let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
    let text = design_file_text(selection(YELLOW), Some(9.0), None);
    let entry_id = store_design_file(
        &db.lock().expect("the database lock is not poisoned"),
        "old.psdd",
        text.into_bytes(),
    );
    assert_eq!(listed(&db), vec![entry_id]);
    sweep_and_store(&db, entry_id);
    assert_eq!(listed(&db), Vec::<i64>::new());
}
