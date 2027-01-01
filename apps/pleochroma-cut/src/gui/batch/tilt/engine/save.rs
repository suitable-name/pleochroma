//! Storing computed tilt curves -- the one place a sweep result reaches the catalogue,
//! whichever lane produced it.

use super::outcome::SaveOutcome;
use crate::{
    bridge::preview_render::{CacheKind, FingerprintMaterial, cache_fingerprint},
    gui::batch::frosting_scan::{RefusedInputs, checked_curve_inputs},
};
use pleochroma::color::metrics::FIGURE_MODEL_VERSION;
use pleochroma_vault::{db::sqlite::Database, model::tilt_curves::TiltPerformanceCurves};
use std::{
    sync::{Mutex, PoisonError},
    time::{SystemTime, UNIX_EPOCH},
};
use tracing::warn;

/// The library row while it still holds the design that was swept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HeldRow {
    /// The row's revision stamp now (`diagram_entries.updated_at`; `None`: a row whose stamp
    /// is `NULL`).
    pub updated_at: Option<i64>,
}

/// Persists `curves` for `entry_id` under the fingerprint of the sweep.
///
/// `material` gives the material, stone size and provenance the sweep used.
/// `engine::save_sweep` calls it for every lane. Returns the [`SaveOutcome`]:
/// stored, refused because the design moved on, or a database failure the caller may retry.
///
/// `expected_updated_at` is the catalogue row's revision stamp the design was resolved at
/// (`ResolvedDesign::updated_at`). The write is refused and logged when the row has moved
/// on: the sweep runs with the lock released, so a re-import or edit during it would leave
/// curves for a design that no longer exists.
///
/// `rendered_inputs` is the digest of the stored inputs the sweep ran with. The write is refused
/// when the digest read inside the write transaction differs
/// (`frosting_scan::checked_curve_inputs`): the curves would otherwise be stored under inputs
/// they were not swept with.
pub(super) fn save_curves(
    db: &Mutex<Database>,
    entry_id: i64,
    curves: &TiltPerformanceCurves,
    material: FingerprintMaterial<'_>,
    expected_updated_at: Option<i64>,
    rendered_inputs: Option<u64>,
) -> SaveOutcome {
    save_curves_while(
        db,
        entry_id,
        curves,
        material,
        rendered_inputs,
        |_| {
            Ok(Some(HeldRow {
                updated_at: expected_updated_at,
            }))
        },
    )
}

/// [`save_curves`], for a row whose stamp the caller reads at the save. `row_now` is asked inside
/// the write transaction, so what it reads cannot change before the curves are committed; its
/// stamp is the one the write is checked against. `None` refuses the curves as stale, an error
/// is a storage failure.
pub(super) fn save_curves_while(
    db: &Mutex<Database>,
    entry_id: i64,
    curves: &TiltPerformanceCurves,
    material: FingerprintMaterial<'_>,
    inputs: Option<u64>,
    row_now: impl FnOnce(&Database) -> anyhow::Result<Option<HeldRow>>,
) -> SaveOutcome {
    // Unix seconds fits in i64 until well past the year 292 billion; the column this
    // feeds (`diagram_tilt_curves.generated_at`) is already declared INTEGER (i64) to
    // match.
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| i64::try_from(d.as_secs()).unwrap_or(i64::MAX));
    let guard = db.lock().unwrap_or_else(PoisonError::into_inner);
    // One write transaction: the inputs compared are the inputs fingerprinted, and an input
    // that cannot be read stores nothing.
    let stored = guard.in_write_transaction(|db| -> Result<bool, RefusedInputs> {
        let Some(row) = row_now(db)? else {
            return Ok(false);
        };
        let inputs = checked_curve_inputs(db, entry_id, material.name, inputs)?;
        // A row saved or deleted since the sweep started is refused before anything is
        // written: the settling below is a write of its own, which the upsert's
        // compare-and-swap would not undo.
        if db.entries_updated_at(&[entry_id])?.get(&entry_id) != Some(&row.updated_at) {
            return Ok(false);
        }
        // The overrides the design's own file states (settled from the stored file once, as
        // the preview save does), which move the scores.
        let design_override = db.ensure_material_override_hash(entry_id)?;
        // Use the inputs just compared with the digest of the sweep.
        let fingerprint = cache_fingerprint(
            CacheKind::TiltCurves,
            material
                .with_frosting(inputs.frosting)
                .with_optics(inputs.optics.as_deref())
                .with_axis(inputs.axis)
                .with_design_override(design_override),
        );
        Ok(db.save_tilt_curves(
            entry_id,
            curves,
            now,
            &fingerprint,
            FIGURE_MODEL_VERSION,
            row.updated_at,
        )?)
    });
    drop(guard);
    match stored {
        Ok(true) => SaveOutcome::Stored,
        Ok(false) => {
            warn!(
                "Discarded the tilt curves computed for entry {entry_id}: the design changed \
                 while they were computed"
            );
            SaveOutcome::Stale
        }
        Err(RefusedInputs::Changed(sentence)) => {
            warn!("Discarded the tilt curves: {sentence}");
            SaveOutcome::Stale
        }
        Err(RefusedInputs::Storage(sentence)) => {
            warn!("Failed to save the tilt curves for entry {entry_id}: {sentence}");
            SaveOutcome::StorageFailed(sentence)
        }
    }
}

#[cfg(test)]
mod fault_tests;
#[cfg(test)]
mod model_tests;

#[cfg(test)]
mod tests {
    use super::{
        super::{BatchContext, resolve_design},
        *,
    };
    use crate::gui::batch::{
        catalogue_material::CatalogueMaterialSource,
        test_records::{design_file_text, flat_curves, store_design_file},
    };
    use pleochroma::{optics::materials::GemMaterial, render_setup};
    use pleochroma_cut_core::material::MaterialSelection;
    use pleochroma_vault::model::{
        material_match::RiPresetCandidate, preview::PreviewMaterialState,
    };
    use std::collections::BTreeSet;

    /// The vault cannot depend on the crate of the figures, so it states the figure model
    /// itself. Fails when the model of one crate moves and the other does not, which would make
    /// every stored curve read as current or as outdated wrongly.
    #[test]
    fn the_vaults_figure_model_is_the_crates() {
        assert_eq!(
            pleochroma_vault::model::tilt_curves::TILT_FIGURE_MODEL,
            pleochroma::color::metrics::FIGURE_MODEL_VERSION
        );
    }

    /// The designs the tilt scan lists for the fingerprint `material_of` builds from each
    /// persisted row.
    fn missing_with(
        db: &Mutex<Database>,
        material_of: impl Fn(&PreviewMaterialState) -> String,
    ) -> Vec<i64> {
        db.lock()
            .expect("the database lock is not poisoned")
            .entry_ids_missing_tilt_curves_with(|_, state| material_of(state))
            .expect("the scan runs")
    }

    /// The fingerprint the tilt scan builds from a persisted row.
    fn scan_fingerprint(state: &PreviewMaterialState) -> String {
        cache_fingerprint(
            CacheKind::TiltCurves,
            FingerprintMaterial::from_state(state),
        )
    }

    /// A design whose file names Sapphire at a 9 mm girdle width is swept in that
    /// material at that size. Its curves are stored under the fingerprint the scan rebuilds
    /// from the persisted row, so the scan finds them current. A fingerprint without the
    /// size and source reads as stale. The helper scans through
    /// `entry_ids_missing_tilt_curves_with` (the plain form is gone), so the scan the test runs is
    /// the one the batch runs.
    #[test]
    fn a_design_files_material_and_size_are_part_of_the_stored_fingerprint() {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let selection = MaterialSelection {
            name: Some("Sapphire".to_string()),
            ..MaterialSelection::none()
        };
        let text = design_file_text(selection, Some(9.0), None);
        let entry_id = store_design_file(
            &db.lock().expect("the database lock is not poisoned"),
            "sapphire.psdd",
            text.into_bytes(),
        );
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext::for_tests(&db, &angle_table_entries);

        let resolved = resolve_design(&ctx, entry_id, &std::sync::atomic::AtomicBool::new(false)).expect("the design resolves");
        assert_eq!(resolved.material_name, "Sapphire");
        assert_eq!(resolved.girdle_mm, 9.0);
        assert_eq!(
            resolved.material_source,
            CatalogueMaterialSource::DesignFile
        );
        assert_eq!(
            resolved.material,
            render_setup::material_for_stone(
                GemMaterial::by_name("Sapphire").expect("a built-in"),
                9.0,
                &resolved.planes
            )
        );

        assert_eq!(missing_with(&db, scan_fingerprint), vec![entry_id]);
        assert!(
            save_curves(
                &db,
                entry_id,
                &flat_curves(0.0),
                resolved.fingerprint_material(),
                resolved.updated_at,
                Some(resolved.inputs)
            )
            .is_stored()
        );
        assert_eq!(missing_with(&db, scan_fingerprint), Vec::<i64>::new());

        let legacy = cache_fingerprint(
            CacheKind::TiltCurves,
            FingerprintMaterial::picked(Some("Sapphire")),
        );
        assert_eq!(missing_with(&db, |_| legacy.clone()), vec![entry_id]);
    }

    /// Curves swept for a frosted design are stored under a fingerprint that names its
    /// frosting: the frosting-aware scan finds them current, a polished fingerprint finds
    /// them stale, and curves stored before the frosting was set go stale once it is.
    #[test]
    fn a_frosted_designs_curves_are_stored_under_its_frosting() {
        use crate::gui::batch::frosting_scan::outdated_ids;
        use pleochroma_vault::model::frosting::StoredTierFrosting;

        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let text = design_file_text(MaterialSelection::none(), None, None);
        let entry_id = store_design_file(
            &db.lock().expect("the database lock is not poisoned"),
            "frosted.psdd",
            text.into_bytes(),
        );
        // The entry has no persisted preview material (no batch ran), which is how the
        // scan reads it: no name.
        let material = FingerprintMaterial::picked(None);
        let scan = || {
            outdated_ids(
                &db.lock().expect("the database lock is not poisoned"),
                |state, frosting, design_axis| {
                    cache_fingerprint(
                        CacheKind::TiltCurves,
                        FingerprintMaterial::from_state(state)
                            .with_frosting(frosting)
                            .with_axis(design_axis),
                    )
                },
                |db, fingerprint| db.entry_ids_missing_tilt_curves_with(fingerprint),
            )
        };
        let updated_at = db
            .lock()
            .expect("the database lock is not poisoned")
            .entry_updated_at(entry_id)
            .expect("the stamp reads");

        // Swept polished, then frosted: the stored curves no longer describe the design.
        assert!(
            save_curves(&db, entry_id, &flat_curves(0.0), material, updated_at, None).is_stored()
        );
        assert_eq!(scan(), Vec::<i64>::new());
        db.lock()
            .expect("the database lock is not poisoned")
            .set_diagram_frosting(entry_id, &[StoredTierFrosting::whole(1)])
            .expect("frosting stores");
        assert_eq!(scan(), vec![entry_id], "curves stored unfrosted are stale");

        // The frosting write moved the revision stamp, so curves swept BEFORE it and
        // saved under the old stamp are refused: `save_curves` adds the design's stored frosting
        // to the fingerprint, and these curves never saw it.
        assert!(
            !save_curves(&db, entry_id, &flat_curves(0.0), material, updated_at, None).is_stored(),
            "curves swept before the frosting changed are refused"
        );
        assert_eq!(scan(), vec![entry_id], "and the design stays outdated");

        // Swept again from the frosted design (a stamp read after the write): stored under the
        // frosting, current for the frosted scan only.
        let updated_at = db
            .lock()
            .expect("the database lock is not poisoned")
            .entry_updated_at(entry_id)
            .expect("the stamp reads");
        assert!(
            save_curves(&db, entry_id, &flat_curves(0.0), material, updated_at, None).is_stored()
        );
        assert_eq!(scan(), Vec::<i64>::new());
        assert_eq!(
            missing_with(&db, scan_fingerprint),
            vec![entry_id],
            "a scan that knows no frosting does not take them for current"
        );
    }

    /// The row's stamp and the digest of its curves' inputs, as a sweep launched now holds them.
    fn revision(db: &Mutex<Database>, entry_id: i64) -> (Option<i64>, u64) {
        let guard = db.lock().expect("the database lock is not poisoned");
        let updated_at = guard.entry_updated_at(entry_id).expect("the stamp reads");
        let inputs = crate::gui::batch::frosting_scan::CurveInputs::read(&guard, entry_id, None)
            .expect("the inputs read")
            .digest();
        drop(guard);
        (updated_at, inputs)
    }

    /// A tilt save is checked against the stamp read when the run started. A row saved or
    /// reimported while the sweep ran refuses the result; a stamp read afterwards takes it.
    #[test]
    fn a_tilt_result_for_a_row_that_moved_on_since_the_run_started_is_refused() {
        use pleochroma_vault::model::frosting::StoredTierFrosting;

        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let text = design_file_text(MaterialSelection::none(), None, None);
        let entry_id = store_design_file(
            &db.lock().expect("the database lock is not poisoned"),
            "moved.psdd",
            text.into_bytes(),
        );
        let material = FingerprintMaterial::picked(None);
        let save = |id: i64, (updated_at, inputs): (Option<i64>, u64)| {
            save_curves(&db, id, &flat_curves(0.0), material, updated_at, Some(inputs))
        };
        let at_launch = revision(&db, entry_id);
        db.lock()
            .expect("the database lock is not poisoned")
            .set_diagram_frosting(entry_id, &[StoredTierFrosting::whole(1)])
            .expect("frosting stores");
        assert_eq!(
            save(entry_id, at_launch),
            SaveOutcome::Stale,
            "the row moved on while the sweep ran"
        );
        let now = revision(&db, entry_id);
        assert_ne!(at_launch, now, "the write moved the stamp");
        assert_eq!(save(entry_id, now), SaveOutcome::Stored);
        assert!(!save(999_999, now).is_stored(), "a missing row takes no curves");
    }

    /// Curves swept before the design's frosting changed are
    /// refused by the inputs digest even when the stamp is the one they were swept at (the
    /// digest differs while the stamp check alone would pass), and a digest read afterwards
    /// takes them; the batch resolve carries the digest of its own inputs.
    #[test]
    fn curves_swept_before_a_side_table_input_changed_are_refused_by_the_inputs_digest() {
        use pleochroma_vault::model::frosting::StoredTierFrosting;

        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let text = design_file_text(MaterialSelection::none(), None, None);
        let entry_id = store_design_file(
            &db.lock().expect("the database lock is not poisoned"),
            "digest.psdd",
            text.into_bytes(),
        );
        let (_, at_launch) = revision(&db, entry_id);
        let material = FingerprintMaterial::picked(None);
        db.lock()
            .expect("the database lock is not poisoned")
            .set_diagram_frosting(entry_id, &[StoredTierFrosting::whole(1)])
            .expect("frosting stores");
        // The stamp the sweep started at is still the row's current one for this check; only the
        // digest tells the curves apart.
        let (current_stamp, after) = revision(&db, entry_id);
        assert_ne!(at_launch, after, "the digest names the frosting");
        // The refusal is typed as stale, which the remote lane never
        // retries, not as a storage failure.
        assert_eq!(
            save_curves(
                &db,
                entry_id,
                &flat_curves(0.0),
                material,
                current_stamp,
                Some(at_launch)
            ),
            SaveOutcome::Stale
        );
        assert_eq!(
            save_curves(
                &db,
                entry_id,
                &flat_curves(0.0),
                material,
                current_stamp,
                Some(after)
            ),
            SaveOutcome::Stored
        );
    }

    /// A design whose file names no material and no size keeps the refractive-index pick,
    /// unsized. Its fingerprint is the plain picked-material one, so the stored curves match
    /// the unsized scan and are not computed again.
    #[test]
    fn an_unnamed_unsized_design_keeps_the_old_fingerprint() {
        let db = Mutex::new(Database::new(Some(":memory:")).expect("in-memory database opens"));
        let text = design_file_text(MaterialSelection::none(), None, None);
        let entry_id = store_design_file(
            &db.lock().expect("the database lock is not poisoned"),
            "plain.psdd",
            text.into_bytes(),
        );
        let candidates = [RiPresetCandidate {
            name: "Quartz".to_string(),
            refractive_index: 1.545,
        }];
        let angle_table_entries = Mutex::new(BTreeSet::new());
        let ctx = BatchContext {
            material_candidates: &candidates,
            ..BatchContext::for_tests(&db, &angle_table_entries)
        };

        let resolved = resolve_design(&ctx, entry_id, &std::sync::atomic::AtomicBool::new(false)).expect("the pick resolves");
        assert_eq!(resolved.material_name, "Quartz");
        assert_eq!(resolved.girdle_mm, 0.0);
        assert_eq!(
            resolved.material_source,
            CatalogueMaterialSource::RefractiveIndex
        );
        assert_eq!(
            resolved.fingerprint_material(),
            FingerprintMaterial::picked(Some("Quartz"))
        );
        assert!(
            save_curves(
                &db,
                entry_id,
                &flat_curves(0.0),
                resolved.fingerprint_material(),
                resolved.updated_at,
                Some(resolved.inputs)
            )
            .is_stored()
        );
        let old = cache_fingerprint(
            CacheKind::TiltCurves,
            FingerprintMaterial::picked(Some("Quartz")),
        );
        assert_eq!(missing_with(&db, |_| old.clone()), Vec::<i64>::new());
        assert_eq!(missing_with(&db, scan_fingerprint), Vec::<i64>::new());
    }
}
