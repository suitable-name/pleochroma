//! The Rough Planner's cached measurements and its excluded designs.

use super::{StoreResult, entries::mark_entry, side_get, side_put, with_store};
use crate::{
    platform::{self, Mode},
    storage::{
        LocalFuture,
        idb::STORE_SIDE,
        library_record::{
            LibraryEntry, PlannerMeasureRecord, SideKind, StoreError, require_design_id, side_key,
        },
    },
};

/// Reads the cached Rough Planner measurements of `design_ids` in one transaction; designs
/// without a stored record are left out. The pairs come back in the order of `design_ids`.
///
/// Each measurement is a side record (`<design id>/planner`, [`PlannerMeasureRecord`]); a
/// record is current for its entry only while `library_record::measure_is_current` holds, so
/// a caller re-measures the designs whose record is missing or stale.
pub fn load_planner_measures(
    design_ids: Vec<String>,
    done: impl FnOnce(StoreResult<Vec<(String, PlannerMeasureRecord)>>) + 'static,
) {
    platform::spawn_local(async move {
        done(planner_measures(design_ids).await);
    });
}

/// [`load_planner_measures`] as a future.
///
/// # Errors
///
/// An id is not a UUID, `IndexedDB` is unavailable or a record is unreadable.
pub fn planner_measures(
    design_ids: Vec<String>,
) -> LocalFuture<'static, StoreResult<Vec<(String, PlannerMeasureRecord)>>> {
    Box::pin(async move {
        let ids = design_ids
            .iter()
            .map(|id| require_design_id(id))
            .collect::<Result<Vec<String>, StoreError>>()?;
        with_store(|db| async move {
            let tx = db.transaction(&[STORE_SIDE], Mode::Read)?;
            let side = tx.store(STORE_SIDE)?;
            let mut found = Vec::new();
            for id in &ids {
                let key = side_key(id, SideKind::PlannerMeasure, None);
                if let Some(record) = side_get::<PlannerMeasureRecord>(&side, &key).await? {
                    found.push((id.to_owned(), record));
                }
            }
            Ok(found)
        })
        .await
    })
}

/// Stores the Rough Planner measurements `records` (design id, record) in one transaction,
/// replacing earlier records of the same designs.
pub fn store_planner_measures(
    records: Vec<(String, PlannerMeasureRecord)>,
    done: impl FnOnce(StoreResult<()>) + 'static,
) {
    platform::spawn_local(async move {
        let ids = records
            .iter()
            .map(|(design_id, _)| require_design_id(design_id))
            .collect::<Result<Vec<String>, StoreError>>();
        let result = match ids {
            Ok(ids) => {
                with_store(|db| async move {
                    let tx = db.transaction(&[STORE_SIDE], Mode::Write)?;
                    let side = tx.store(STORE_SIDE)?;
                    for (id, (_, record)) in ids.iter().zip(&records) {
                        side_put(&side, id, SideKind::PlannerMeasure, None, record)?;
                    }
                    tx.done().await?;
                    Ok(())
                })
                .await
            }
            Err(error) => Err(error),
        };
        done(result);
    });
}

/// Marks the design excluded from the Rough Planner's candidates (`true`) or restores it
/// (`false`). `updated_ms` stays: it stamps the design's revision, and the mark says nothing
/// about the design (the desktop vault leaves `updated_at` alone too), so a cached planner
/// measurement stays current. `Ok(None)` when the design has no entry.
pub fn set_planner_excluded(
    design_id: String,
    excluded: bool,
    done: impl FnOnce(StoreResult<Option<LibraryEntry>>) + 'static,
) {
    platform::spawn_local(async move {
        let result = mark_entry(&design_id, move |entry| entry.planner_excluded = excluded).await;
        done(result);
    });
}
