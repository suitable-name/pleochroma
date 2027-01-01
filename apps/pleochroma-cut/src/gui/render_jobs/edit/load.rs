//! The one loader of every edit path: a queued job's row, its file and its legacy color zones.
//!
//! Edit, Duplicate, Copy to Materials and Load Job View read a job through
//! [`load_from`], so a row written before format 5 keeps the zones its side table holds.
//! A successful save of the row forgets that side table (`edit::save`, `view::update`).

use crate::gui::rough_colour::store;
use pleochroma_render_jobs::{RenderJobFile, codec};
use pleochroma_vault::{
    db::sqlite::{Database, ExpectedRow},
    model::render_job::{RenderJob, RenderJobMeta},
};

/// Reads job `id` of `db`: the row, the decoded file and `complete_job_zoning`, which adds the
/// zones its legacy side-table row holds.
///
/// A job that already holds its zones is left as it is.
///
/// # Errors
///
/// One plain sentence: the job is gone, its row or file cannot be read, or its stored zones are
/// unusable.
pub(in crate::gui) fn load_from(
    db: &Database,
    id: i64,
) -> Result<(RenderJobMeta, RenderJobFile), String> {
    load_with_zoning(db, id, store::complete_job_zoning)
}

/// The job the stored `row` holds: its text, with the zones of the legacy side table.
///
/// # Errors
///
/// One plain sentence: the file cannot be read, or its stored zones are unusable.
pub(in crate::gui::render_jobs) fn job_of_row(
    db: &Database,
    row: &RenderJob,
) -> Result<RenderJobFile, String> {
    let mut job = codec::from_text(&row.snapshot).map_err(|error| error.to_string())?;
    if job.zoning.is_none() {
        store::complete_job_zoning(db, row.meta.job_id, &mut job)
            .map_err(|error| format!("{error:#}"))?;
    }
    Ok(job)
}

fn load_with_zoning(
    db: &Database,
    id: i64,
    complete: impl FnOnce(&Database, i64, &mut RenderJobFile) -> anyhow::Result<bool>,
) -> Result<(RenderJobMeta, RenderJobFile), String> {
    let row = db
        .get_render_job(id)
        .map_err(|error| format!("The job could not be read: {error}"))?
        .ok_or_else(|| "This job no longer exists.".to_string())?;
    let mut job = codec::from_text(&row.snapshot).map_err(|error| error.to_string())?;
    if job.zoning.is_none() {
        let zones = complete(db, id, &mut job);
        let fresh = db
            .get_render_job(id)
            .map_err(|error| format!("The job could not be reread: {error}"))?;
        if fresh.is_none_or(|current| {
            ExpectedRow::from_meta(&current.meta) != ExpectedRow::from_meta(&row.meta)
        }) {
            return Err("The job changed while it was loading. Load it again.".to_string());
        }
        zones.map_err(|error| format!("{error:#}"))?;
    }
    Ok((row.meta, job))
}

/// Forgets the side-table zones of row `id`, as a save does once the job file holds them.
///
/// A failure is logged, not shown: the zones are in the job file already. Every path that writes a
/// job row (edit save, insert after, update from the view) calls this one helper.
pub(in crate::gui) fn forget_job_zones(db: &Database, id: i64) {
    if let Err(error) = store::delete_job_zoning(db, id) {
        tracing::warn!("The color zones of render job {id} were not removed: {error:#}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::test_store::save_legacy_job_zoning;
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_vault::model::render_job::{NewRenderJob, RenderJobKind};

    /// A queued row for `job`, with the job's file as its snapshot.
    fn add_row(db: &Database, job: &RenderJobFile) -> i64 {
        let text = codec::to_text(job).expect("the job encodes");
        db.add_render_job(
            &NewRenderJob {
                kind: RenderJobKind::Still,
                label: &job.label,
                summary: "test",
                frames_total: 1,
                output_path: &job.output,
                snapshot_version: job.format,
                snapshot: &text,
            },
            0,
        )
        .expect("the row is added")
    }

    /// A missing job is a sentence, not a panic, and a stored job loads whole.
    #[test]
    fn a_stored_job_loads_and_a_missing_one_is_a_sentence() {
        let db = Database::new(Some(":memory:")).expect("vault");
        let job = super::super::tests_material::still_job("Sapphire", false);
        let id = add_row(&db, &job);
        let (meta, loaded) = load_from(&db, id).expect("loads");
        assert_eq!(meta.job_id, id);
        assert_eq!(loaded, job);
        assert_eq!(
            load_from(&db, id + 99),
            Err("This job no longer exists.".to_string())
        );
    }

    /// A row from before format 5 gets its zones from the side table, and the zones are
    /// forgotten after a save.
    #[test]
    fn legacy_side_table_zones_are_attached_and_then_forgotten() {
        let db = Database::new(Some(":memory:")).expect("vault");
        let zoned = GemMaterial::by_name("Ametrine").expect("the zoned built-in");
        let mut legacy = super::super::tests_material::still_job("Ametrine", false);
        legacy.scene.material = zoned.clone();
        legacy.move_scene_zoning_to_file();
        legacy.zoning = None;
        legacy.format = pleochroma_render_jobs::format_for(&legacy);
        let id = add_row(&db, &legacy);
        save_legacy_job_zoning(&db, id, &zoned);

        let (_, loaded) = load_from(&db, id).expect("loads");
        assert_eq!(loaded.zoning, zoned.zoning);
        assert_eq!(loaded.format, 5);
        assert_eq!(loaded.validate(), Ok(()));
        let of_row = |id| job_of_row(&db, &db.get_render_job(id).expect("reads").expect("exists"));
        assert_eq!(of_row(id), Ok(loaded));

        forget_job_zones(&db, id);
        let (_, after) = load_from(&db, id).expect("loads");
        assert!(after.zoning.is_none(), "the side table is gone");
        assert_eq!(of_row(id), Ok(after));

        let broken = db
            .add_render_job(
                &NewRenderJob {
                    kind: RenderJobKind::Still,
                    label: "broken",
                    summary: "test",
                    frames_total: 1,
                    output_path: "broken.png",
                    snapshot_version: 1,
                    snapshot: "not a job",
                },
                0,
            )
            .expect("the row is added");
        assert_eq!(
            of_row(broken),
            Err("This is not a Pleochroma render job file.".to_string())
        );
    }

    /// The one cleanup helper forgets the zones of its row and keeps the other rows' zones.
    #[test]
    fn forgetting_the_zones_of_a_row_keeps_the_zones_of_other_rows() {
        let db = Database::new(Some(":memory:")).expect("vault");
        let zoned = GemMaterial::by_name("Ametrine").expect("the zoned built-in");
        let job = super::super::tests_material::still_job("Ametrine", false);
        let (first, second) = (add_row(&db, &job), add_row(&db, &job));
        save_legacy_job_zoning(&db, first, &zoned);
        save_legacy_job_zoning(&db, second, &zoned);
        forget_job_zones(&db, first);
        let mut probe = job.clone();
        probe.zoning = None;
        assert!(
            !store::complete_job_zoning(&db, first, &mut probe).expect("lookup"),
            "the forgotten row has no side-table zones"
        );
        let mut other = job;
        other.zoning = None;
        assert!(
            store::complete_job_zoning(&db, second, &mut other).expect("lookup"),
            "the other row keeps its zones"
        );
    }

    #[test]
    fn a_source_changed_during_the_legacy_zoning_lookup_is_never_seeded() {
        use pleochroma_vault::db::sqlite::UpdatedJob;
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("vault.sqlite");
        let path = path.to_str().expect("UTF-8 vault path");
        let first = Database::new(Some(path)).expect("vault");
        let second = Database::new(Some(path)).expect("other window");
        let mut job = super::super::tests_material::still_job("Ametrine", false);
        job.zoning = None;
        job.format = pleochroma_render_jobs::format_for(&job);
        let id = add_row(&first, &job);
        let zoned = GemMaterial::by_name("Ametrine").expect("zoned material");
        save_legacy_job_zoning(&first, id, &zoned);
        let result = load_with_zoning(&first, id, |db, id, job| {
            let row = second.get_render_job(id)?.expect("job row");
            let expected = ExpectedRow::from_meta(&row.meta);
            let updated = UpdatedJob {
                label: "Edited elsewhere".to_string(),
                summary: row.meta.summary,
                output_path: row.meta.output_path,
                frames_total: row.meta.frames_total,
                snapshot_version: row.snapshot_version,
                snapshot: row.snapshot,
                new_state: None,
                reset_progress: false,
            };
            assert!(second.update_render_job_at(id, &expected, &updated, 2)?);
            store::delete_job_zoning(&second, id)?;
            store::complete_job_zoning(db, id, job)
        });
        assert!(
            result
                .expect_err("the stale seed is refused")
                .contains("changed")
        );
        assert_eq!(
            load_from(&first, id).expect("reload latest").0.label,
            "Edited elsewhere"
        );
    }

    /// A legacy Ray-Traced row gets the zones its side table holds, in format 10.
    #[test]
    fn a_legacy_ray_traced_row_loads_with_its_zones() {
        let db = Database::new(Some(":memory:")).expect("vault");
        let zoned = GemMaterial::by_name("Ametrine").expect("the zoned built-in");
        let mut ray = super::super::tests_material::still_job("Ametrine", true);
        ray.scene.material = zoned.clone();
        ray.move_scene_zoning_to_file();
        ray.zoning = None;
        ray.format = pleochroma_render_jobs::format_for(&ray);
        let id = add_row(&db, &ray);
        save_legacy_job_zoning(&db, id, &zoned);
        let (_, loaded) = load_from(&db, id).expect("loads");
        assert_eq!(loaded.zoning, zoned.zoning);
        assert!(loaded.scene.material.zoning.is_none());
        assert_eq!(loaded.format, 10);
        assert_eq!(loaded.validate(), Ok(()));
    }
}
