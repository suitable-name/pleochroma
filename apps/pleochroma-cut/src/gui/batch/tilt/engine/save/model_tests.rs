//! The figure model of a saved curve, and what preparing and saving a design writes.

use super::{
    super::{BatchContext, process_remote_entry, remote_fetch},
    *,
};
use crate::gui::batch::{
    remote_dispatch::RemoteStep,
    remote_peer::Shortfall,
    remote_phases::tls_peer::TlsPeer,
    test_records::{design_file_text, flat_curves, store_design_file},
};
use pleochroma_cut_core::material::MaterialSelection;
use pleochroma_vault::model::{preview::PreviewMaterialState, tilt_curves::TILT_FIGURE_MODEL};
use std::{collections::BTreeSet, sync::atomic::AtomicBool};

/// A library holding one design whose file names Sapphire at 9 mm, with no settled override
/// hash, so any preparation that writes shows.
fn library() -> (Mutex<Database>, i64) {
    let db = Database::new(Some(":memory:")).expect("in-memory database opens");
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    };
    let text = design_file_text(selection, Some(9.0), None);
    let entry_id = store_design_file(&db, "sapphire.psdd", text.into_bytes());
    db.set_material_override_hash(entry_id, None)
        .expect("the hash clears");
    (Mutex::new(db), entry_id)
}

/// Everything of a design that preparing or saving curves may write: its revision stamp, its
/// preview material, its override hash and its curves.
#[derive(Debug, PartialEq)]
struct Snapshot {
    updated_at: Option<i64>,
    material: Option<String>,
    override_hash: Option<u64>,
    curves: Option<TiltPerformanceCurves>,
}

fn snapshot(db: &Mutex<Database>, entry_id: i64) -> Snapshot {
    let db = db.lock().expect("the database lock is not poisoned");
    Snapshot {
        updated_at: db.entry_updated_at(entry_id).expect("reads"),
        material: db.get_preview_material(entry_id).expect("reads"),
        override_hash: db.material_override_hash(entry_id).expect("reads"),
        curves: db.get_tilt_curves(entry_id).expect("reads"),
    }
}

/// The designs the scan lists against the fingerprint of an unprepared design.
fn stale(db: &Mutex<Database>, fingerprint: &str) -> Vec<i64> {
    db.lock()
        .expect("the database lock is not poisoned")
        .entry_ids_missing_tilt_curves_with(|_, _| fingerprint.to_owned())
        .expect("the scan runs")
}

/// Stores `curves` under the row's current revision, as the batch does.
fn save_now(db: &Mutex<Database>, entry_id: i64, curves: &TiltPerformanceCurves) -> SaveOutcome {
    let updated_at = snapshot(db, entry_id).updated_at;
    save_curves(
        db,
        entry_id,
        curves,
        FingerprintMaterial::picked(None),
        updated_at,
        None,
    )
}

/// A second sweep of a design replaces the stored curves.
#[test]
fn a_second_sweep_replaces_the_stored_curves() {
    let (db, entry_id) = library();
    assert_eq!(save_now(&db, entry_id, &flat_curves(10.0)), SaveOutcome::Stored);
    assert_eq!(snapshot(&db, entry_id).curves, Some(flat_curves(10.0)));
    assert_eq!(save_now(&db, entry_id, &flat_curves(90.0)), SaveOutcome::Stored);
    assert_eq!(snapshot(&db, entry_id).curves, Some(flat_curves(90.0)));
}

/// A saved row carries the current figure model, so it is read and reused; the same
/// fingerprint under an older model, and the fingerprint without a model that an older build
/// stored, are both listed for a new sweep. Fails when either is taken for current.
#[test]
fn a_saved_curve_carries_its_figure_model() {
    let (db, entry_id) = library();
    let current = cache_fingerprint(
        CacheKind::TiltCurves,
        FingerprintMaterial::from_state(&PreviewMaterialState::default()),
    );
    let older = current.replacen(&format!("model={TILT_FIGURE_MODEL};"), "", 1);
    assert_ne!(older, current, "premise: the fingerprint names the model");
    let store = |fingerprint: &str, model: u32| {
        let db = db.lock().expect("the database lock is not poisoned");
        let revision = db.entry_updated_at(entry_id).expect("reads");
        assert!(
            db.save_tilt_curves(entry_id, &flat_curves(10.0), 1, fingerprint, model, revision)
                .expect("stores")
        );
        drop(db);
    };

    store(&current, TILT_FIGURE_MODEL - 1);
    assert_eq!(stale(&db, &current), [entry_id], "an older model");
    assert_eq!(snapshot(&db, entry_id).curves, None);
    store(&older, TILT_FIGURE_MODEL);
    assert_eq!(stale(&db, &current), [entry_id], "a text without the model");

    assert_eq!(save_now(&db, entry_id, &flat_curves(10.0)), SaveOutcome::Stored);
    assert_eq!(stale(&db, &current), [] as [i64; 0]);
    assert_eq!(snapshot(&db, entry_id).curves, Some(flat_curves(10.0)));
}

/// A remote lane writes the design's preview material and sends its one request. An edit
/// while a sweep runs is refused at the commit, with no change.
#[test]
fn an_edit_during_a_sweep_is_refused_at_the_commit() {
    let (db, entry_id) = library();
    let peer = TlsPeer::start(true);
    let angle_table_entries = Mutex::new(BTreeSet::new());
    let cancel = AtomicBool::new(false);

    // The peer closes without an answer, after the design was prepared.
    let ctx = BatchContext::for_tests(&db, &angle_table_entries);
    let step = {
        let fetch = remote_fetch(peer.worker());
        process_remote_entry(&ctx, &fetch, entry_id, &cancel, |_| {})
    };
    assert!(
        matches!(
            &step,
            RemoteStep::Short { title, short: Shortfall::Lost(_) } if title == "Stored Design"
        ),
        "{step:?}"
    );
    assert_eq!(peer.received(), vec!["tilt curves"], "one request in all");
    assert_eq!(
        snapshot(&db, entry_id).material.as_deref(),
        Some("Sapphire")
    );

    // An edit between the sweep and its commit: the stamp read before it no longer matches.
    let started = snapshot(&db, entry_id);
    db.lock()
        .expect("the database lock is not poisoned")
        .set_diagram_frosting(
            entry_id,
            &[pleochroma_vault::model::frosting::StoredTierFrosting::whole(1)],
        )
        .expect("frosting stores");
    let edited = snapshot(&db, entry_id);
    assert_eq!(
        save_curves(
            &db,
            entry_id,
            &flat_curves(10.0),
            FingerprintMaterial::picked(None),
            started.updated_at,
            None,
        ),
        SaveOutcome::Stale
    );
    assert_eq!(snapshot(&db, entry_id), edited);
}
