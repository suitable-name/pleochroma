//! How a design's cached renders are told to be outdated: the material, stone size and
//! provenance `diagram_previews` persists for a design
//! ([`crate::model::preview::PreviewMaterialState`]) and the two staleness scans that
//! compare a stored fingerprint with the one a render made now would carry
//! ([`Database::entry_ids_missing_previews`], [`Database::entry_ids_missing_tilt_curves_with`]).
//!
//! The image storage itself is in `super::previews`, the curve storage in
//! `super::tilt_curves`; see `Database::migrate_diagram_previews_table`'s doc comment (in
//! `super::migrations`) for why all of it is a side table keyed by `entry_id`.

use super::{Database, entries::bump_entry_stamp};
use crate::model::preview::{PreviewMaterialSource, PreviewMaterialState};
use anyhow::{Context, Result};
use rusqlite::{OptionalExtension, params};

mod unresolved;

impl Database {
    /// Records the material `entry_id`'s renders are made in, OVERWRITING whatever the
    /// row holds: the name, the girdle width the material is sized with (`None`, or a
    /// value that is not a finite positive number, is stored as "not set") and how the
    /// name was decided. Creates the `diagram_previews` row if the design has none yet;
    /// the images and the fingerprint of an existing row are left untouched.
    ///
    /// The overwrite is the point: a name taken from the design's own file
    /// ([`PreviewMaterialSource::DesignFile`]) is re-read from that file whenever the
    /// design is resolved, so the file is the authority and the stored copy never needs
    /// to outlive an edit. Only a refractive-index pick is "rolled once, reused
    /// forever" ([`Self::ensure_preview_material_by`]), and that method still returns
    /// whatever name is stored, a design file's included.
    ///
    /// A write that changes the stored name, size or source moves `diagram_entries.updated_at`
    /// in the same transaction (the material is part of what a `DesignRecord` carries, so a
    /// revision token taken before the write must not validate after it); a write of the state
    /// already stored leaves the stamp alone. A call that changes nothing only reads: it takes
    /// no write lock.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `INSERT ... ON CONFLICT` fails, including when
    /// `entry_id` names no `diagram_entries` row.
    pub fn set_preview_material(
        &self,
        entry_id: i64,
        name: &str,
        girdle_mm: Option<f64>,
        source: PreviewMaterialSource,
    ) -> Result<()> {
        let girdle_mm = girdle_mm.filter(|mm| mm.is_finite() && *mm > 0.0);
        let wanted = PreviewMaterialState {
            name: Some(name.to_owned()),
            girdle_mm,
            source,
        };
        // Asked before the transaction: one that only reads would still have to be ended.
        if self.get_preview_material_state(entry_id)? == wanted {
            return Ok(());
        }
        let tx = self
            .conn
            .unchecked_transaction()
            .context("Failed to start the preview-material transaction")?;
        tx.execute(
            "INSERT INTO diagram_previews (
                 entry_id, preview_material, preview_girdle_mm, preview_material_source
             )
             VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(entry_id) DO UPDATE SET
                preview_material = excluded.preview_material,
                preview_girdle_mm = excluded.preview_girdle_mm,
                preview_material_source = excluded.preview_material_source",
            params![entry_id, name, girdle_mm, source.as_column_text()],
        )
        .with_context(|| format!("Failed to set preview_material for entry_id: {entry_id}"))?;
        bump_entry_stamp(&tx, entry_id)?;
        tx.commit()
            .with_context(|| format!("Failed to commit preview_material for entry_id: {entry_id}"))
    }

    /// Records the girdle width `entry_id`'s material is sized with, beside a name that
    /// is kept as it is (a refractive-index pick, which stays write-once): `None`, or a
    /// value that is not a finite positive number, is stored as "not set". Only the
    /// size is written; the name, the source, the images and the fingerprint of the row are
    /// untouched, and a design with no `diagram_previews` row is left without one. `Ok(true)`
    /// when the width was written. A call that changes nothing only reads: it takes no write
    /// lock.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` or `UPDATE` fails.
    pub fn set_preview_girdle_mm(&self, entry_id: i64, girdle_mm: Option<f64>) -> Result<bool> {
        let girdle_mm = girdle_mm.filter(|mm| mm.is_finite() && *mm > 0.0);
        let stored = self
            .conn
            .query_row(
                "SELECT preview_girdle_mm FROM diagram_previews WHERE entry_id = ?1",
                params![entry_id],
                |row| row.get::<_, Option<f64>>(0),
            )
            .optional()
            .with_context(|| {
                format!("Failed to read preview_girdle_mm for entry_id: {entry_id}")
            })?;
        if stored.is_none_or(|stored| stored == girdle_mm) {
            return Ok(false);
        }
        let rows = self
            .conn
            .execute(
                "UPDATE diagram_previews SET preview_girdle_mm = ?2 WHERE entry_id = ?1",
                params![entry_id, girdle_mm],
            )
            .with_context(|| format!("Failed to set preview_girdle_mm for entry_id: {entry_id}"))?;
        Ok(rows > 0)
    }

    /// `entry_id`'s persisted material state: name, size and source. For an unresolved
    /// mark, the name records what was refused. A design with no
    /// `diagram_previews` row, or a row written before the size and source columns
    /// existed, reads as [`PreviewMaterialState::default`] with whatever the row does
    /// hold (no size, a refractive-index source).
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying `SELECT` fails.
    pub fn get_preview_material_state(&self, entry_id: i64) -> Result<PreviewMaterialState> {
        let row = self
            .conn
            .query_row(
                "SELECT preview_material, preview_girdle_mm, preview_material_source
                 FROM diagram_previews WHERE entry_id = ?1",
                params![entry_id],
                |row| {
                    Ok((
                        row.get::<_, Option<String>>(0)?,
                        row.get::<_, Option<f64>>(1)?,
                        row.get::<_, Option<String>>(2)?,
                    ))
                },
            )
            .optional()
            .with_context(|| {
                format!("Failed to read the preview material state for entry_id: {entry_id}")
            })?;
        Ok(row.map_or_else(
            PreviewMaterialState::default,
            |(name, girdle_mm, source)| PreviewMaterialState {
                name,
                girdle_mm,
                source: PreviewMaterialSource::from_column_text(source.as_deref()),
            },
        ))
    }

    /// The ids of the designs whose renders are made in the material named `material`, in any
    /// letter case, in ascending order. A row marked as unresolved names what is missing, not
    /// the material it is made in, and is left out.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying query fails.
    pub fn entry_ids_previewed_in(&self, material: &str) -> Result<Vec<i64>> {
        let rows = self
            .conn
            .prepare_cached(
                "SELECT entry_id FROM diagram_previews
                 WHERE preview_material = ?1 COLLATE NOCASE
                   AND preview_material_source IS NOT ?2
                 ORDER BY entry_id",
            )
            .and_then(|mut statement| {
                statement
                    .query_map(
                        params![material, PreviewMaterialSource::Unresolved.as_column_text()],
                        |row| row.get(0),
                    )?
                    .collect::<rusqlite::Result<Vec<i64>>>()
            });
        rows.with_context(|| format!("Failed to list the designs previewed in '{material}'"))
    }

    /// Every non-ignored `diagram_entries.id` whose cached preview render is missing or
    /// was made with other parameters than the current ones. Ordered by id for a stable,
    /// resumable walk.
    ///
    /// A design needs a render when `diagram_previews` has no row for it, the row's
    /// `preview_generated_at` is `NULL`, EITHER view (`preview_front` / `preview_top`) is
    /// missing -- [`Self::save_preview_images`] stamps an attempt even when one view's
    /// render failed, so the stamp alone would call such a half-rendered row current --
    /// or the row's `params_fingerprint` differs from
    /// `current_fingerprint(material)` -- the fingerprint a render made NOW would store,
    /// given the row's persisted material state (`PreviewMaterialState::default()` when it
    /// has none). A row written before fingerprints existed carries `NULL` there and so
    /// counts as outdated: it is re-rendered once, then tracked like any other. The
    /// caller builds the string (renderer build, image size, sample count, bounce cap,
    /// lighting, material, stone size); this crate only compares it, so what goes into it
    /// never needs a schema change.
    ///
    /// The material state is what makes a design's own material and size count: a
    /// design file is never opened here (that would solve every design in the library),
    /// so the render that last used the file recorded its outcome with
    /// [`Self::set_preview_material`], and the fingerprint is compared against that.
    ///
    /// The query selects no blob column: the stamp and the "either view missing" test
    /// (`preview_front IS NULL OR preview_top IS NULL`) read only record headers, so a
    /// startup scan over the whole catalogue loads no preview image.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying query fails.
    pub fn entry_ids_missing_previews(
        &self,
        current_fingerprint: impl Fn(&PreviewMaterialState) -> String,
    ) -> Result<Vec<i64>> {
        self.entry_ids_missing_previews_with(|_, state| current_fingerprint(state))
    }

    /// [`Self::entry_ids_missing_previews`] with the entry id handed to the fingerprint
    /// function: `current_fingerprint(entry_id, material)`. A fingerprint that names parts of
    /// the design kept in other side tables keyed by `entry_id` (frosting, own crystal axis,
    /// surface finish, inclusion effects) looks them up by that id, so one pass over the
    /// library finds every outdated design whatever its state.
    ///
    /// # Errors
    ///
    /// Returns an error if the underlying query fails.
    pub fn entry_ids_missing_previews_with(
        &self,
        current_fingerprint: impl Fn(i64, &PreviewMaterialState) -> String,
    ) -> Result<Vec<i64>> {
        self.outdated_entry_ids_with(
            "SELECT de.id,
                    CASE WHEN p.preview_front IS NULL OR p.preview_top IS NULL
                         THEN NULL ELSE p.preview_generated_at END,
                    p.params_fingerprint, p.preview_material,
                    p.preview_girdle_mm, p.preview_material_source
             FROM diagram_entries de
             LEFT JOIN diagram_previews p ON p.entry_id = de.id
             WHERE de.ignored = 0
             ORDER BY de.id",
            current_fingerprint,
        )
        .context("Failed to read entry ids missing previews")
    }

    /// Runs `sql` -- one row per design to consider, as `(entry id, generated-at stamp,
    /// stored fingerprint, persisted material, persisted girdle width, persisted
    /// material source)`, each of the last five `NULL` when the cache row is absent (the
    /// caller may also null the stamp to mark an incomplete row, as
    /// [`Self::entry_ids_missing_previews`] does for a missing view) -- and returns, in row
    /// order, the ids whose cache entry is not current: no stamp, or a stored fingerprint
    /// other than `current_fingerprint(entry_id, state)`, `state` being the last three columns
    /// read as a [`PreviewMaterialState`]. Shared by
    /// [`Self::entry_ids_missing_previews_with`] and
    /// [`Self::entry_ids_missing_tilt_curves_with`](Database::entry_ids_missing_tilt_curves_with),
    /// which differ only in the cache table they read; a caller's fingerprint can read the
    /// design's own side-table state in one pass.
    ///
    /// # Errors
    ///
    /// Returns an error if `sql` fails to prepare or run, or a row fails to decode.
    pub(super) fn outdated_entry_ids_with(
        &self,
        sql: &str,
        current_fingerprint: impl Fn(i64, &PreviewMaterialState) -> String,
    ) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map([], |row| {
            Ok((
                row.get::<_, i64>(0)?,
                row.get::<_, Option<i64>>(1)?,
                row.get::<_, Option<String>>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<f64>>(4)?,
                row.get::<_, Option<String>>(5)?,
            ))
        })?;
        let mut outdated = Vec::new();
        for row in rows {
            let (entry_id, generated_at, stored, name, girdle_mm, source) = row?;
            let state = PreviewMaterialState {
                name,
                girdle_mm,
                source: PreviewMaterialSource::from_column_text(source.as_deref()),
            };
            let current = generated_at.is_some()
                && stored.as_deref() == Some(current_fingerprint(entry_id, &state).as_str());
            if !current {
                outdated.push(entry_id);
            }
        }
        Ok(outdated)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{entry::FacetingDiagramEntry, material_match::RiPresetCandidate};

    /// An in-memory database with one design.
    fn db_with_one_entry() -> (Database, i64) {
        let db = Database::new(Some(":memory:")).expect("an in-memory database opens");
        let entry_id = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Material Test".to_string(),
                    url: "local://material-test.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("the entry saves");
        (db, entry_id)
    }

    fn quartz_candidate() -> [RiPresetCandidate; 1] {
        [RiPresetCandidate {
            name: "Quartz".to_string(),
            refractive_index: 1.545,
        }]
    }

    #[test]
    fn the_designs_previewed_in_a_material_are_found_in_any_letter_case() {
        let (db, first) = db_with_one_entry();
        let save = |title: &str| {
            db.save_diagram_entry(
                &FacetingDiagramEntry {
                    title: title.to_string(),
                    url: format!("local://{title}.asc"),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("the entry saves")
        };
        let second = save("Second");
        let quartz = save("Quartz");
        let unresolved = save("Unresolved");
        save("Without a row");
        for (id, name) in [(second, "Glow Ruby"), (first, "Glow Ruby"), (quartz, "Quartz")] {
            db.set_preview_material(id, name, None, PreviewMaterialSource::DesignFile)
                .expect("the material stores");
        }
        db.set_unresolved_preview_material(unresolved, Some("Glow Ruby"), "x")
            .expect("the mark stores");
        let found = |name: &str| db.entry_ids_previewed_in(name).expect("the query runs");
        assert_eq!(found("glow ruby"), [first, second]);
        assert_eq!(found("Quartz"), [quartz]);
        assert_eq!(found("Emerald"), [] as [i64; 0]);
    }

    /// The fingerprint the tests store: every part of the material state, spelled out.
    fn fingerprint_of(state: &PreviewMaterialState) -> String {
        format!(
            "material={};size={:?};source={}",
            state.name.as_deref().unwrap_or("none"),
            state.girdle_mm,
            state.source.as_column_text()
        )
    }

    /// Stores one finished render of the design under `fingerprint`.
    fn save_render(db: &Database, entry_id: i64, fingerprint: &str) {
        let revision = db.entry_updated_at(entry_id).expect("the entry exists");
        assert!(
            db.save_preview_images(entry_id, Some(&[1]), Some(&[2]), 1, fingerprint, revision)
                .expect("the images save"),
            "a write at the current revision is stored"
        );
    }

    #[test]
    fn a_design_with_no_row_has_the_default_material_state() {
        let (db, entry_id) = db_with_one_entry();
        assert_eq!(
            db.get_preview_material_state(entry_id).unwrap(),
            PreviewMaterialState::default()
        );
        assert_eq!(
            PreviewMaterialState::default().source,
            PreviewMaterialSource::RefractiveIndex
        );
    }

    /// `set_preview_material` replaces what the row holds, including a name the
    /// refractive-index pick wrote (which `ensure_preview_material_by` never replaces),
    /// and `ensure_preview_material_by` afterwards keeps the design file's name.
    #[test]
    fn set_preview_material_overwrites_and_ensure_then_keeps_the_design_files_name() {
        let (db, entry_id) = db_with_one_entry();
        let mut never_asked = || -> f64 { panic!("a single match needs no draw") };
        db.ensure_preview_material(entry_id, 1.544, &quartz_candidate(), 0.02, &mut never_asked)
            .unwrap();
        assert_eq!(
            db.get_preview_material_state(entry_id).unwrap(),
            PreviewMaterialState {
                name: Some("Quartz".to_string()),
                girdle_mm: None,
                source: PreviewMaterialSource::RefractiveIndex,
            },
            "a pick reads as a refractive-index source with no size"
        );

        db.set_preview_material(
            entry_id,
            "Sapphire",
            Some(9.0),
            PreviewMaterialSource::DesignFile,
        )
        .unwrap();
        assert_eq!(
            db.get_preview_material_state(entry_id).unwrap(),
            PreviewMaterialState {
                name: Some("Sapphire".to_string()),
                girdle_mm: Some(9.0),
                source: PreviewMaterialSource::DesignFile,
            }
        );
        assert_eq!(
            db.get_preview_material(entry_id).unwrap().as_deref(),
            Some("Sapphire")
        );

        let kept = db
            .ensure_preview_material_by(entry_id, 1.544, &quartz_candidate(), 0.02, &mut |_| {
                panic!("a stored material is never picked again")
            })
            .unwrap();
        assert_eq!(kept.as_deref(), Some("Sapphire"));

        // A second resolution overwrites again, with no size and the other source.
        db.set_preview_material(
            entry_id,
            "Ruby",
            None,
            PreviewMaterialSource::RefractiveIndex,
        )
        .unwrap();
        assert_eq!(
            db.get_preview_material_state(entry_id).unwrap(),
            PreviewMaterialState {
                name: Some("Ruby".to_string()),
                girdle_mm: None,
                source: PreviewMaterialSource::RefractiveIndex,
            }
        );
    }

    #[test]
    fn a_size_that_is_not_a_finite_positive_number_is_stored_as_not_set() {
        let (db, entry_id) = db_with_one_entry();
        for bad in [0.0, -3.0, f64::NAN, f64::INFINITY] {
            db.set_preview_material(
                entry_id,
                "Sapphire",
                Some(bad),
                PreviewMaterialSource::DesignFile,
            )
            .unwrap();
            assert_eq!(
                db.get_preview_material_state(entry_id).unwrap().girdle_mm,
                None,
                "{bad}"
            );
        }
    }

    /// The `_with` scan hands each design's own id to the fingerprint function, so one pass
    /// finds the designs whose fingerprint depends on a side table keyed by that id.
    #[test]
    fn the_with_scan_hands_the_entry_id_to_the_fingerprint_function() {
        let (db, first) = db_with_one_entry();
        let second = db
            .save_diagram_entry(
                &FacetingDiagramEntry {
                    title: "Second".to_string(),
                    url: "local://second.asc".to_string(),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("the second entry saves");
        save_render(&db, first, "fp-for-first");
        save_render(&db, second, "fp-for-second");
        let by_id = |id: i64, _: &PreviewMaterialState| {
            if id == first {
                "fp-for-first".to_string()
            } else {
                "fp-for-second".to_string()
            }
        };
        assert_eq!(
            db.entry_ids_missing_previews_with(by_id).unwrap(),
            Vec::<i64>::new(),
            "each design is compared with the fingerprint made for its own id"
        );
        let one_for_all = |_: i64, _: &PreviewMaterialState| "fp-for-second".to_string();
        assert_eq!(
            db.entry_ids_missing_previews_with(one_for_all).unwrap(),
            vec![first],
            "only the design whose own fingerprint changed is listed"
        );
    }

    /// `WHITTED_VERSION` 6: a ray preview stored under the text of an
    /// older version (`v=5`) is outdated for the current fingerprint (`v=6`), so it is
    /// rendered again, and storing the new render replaces the design's row instead of adding one.
    #[test]
    fn a_ray_preview_of_an_older_version_is_rendered_again() {
        let (db, entry_id) = db_with_one_entry();
        let older = "ray-preview;v=5;size=160;taps=8;fire=true";
        let current = "ray-preview;v=6;size=160;taps=8;fire=true";
        let rows = |db: &Database| -> i64 {
            db.conn
                .query_row(
                    "SELECT COUNT(*) FROM diagram_previews WHERE entry_id = ?1",
                    params![entry_id],
                    |row| row.get(0),
                )
                .unwrap()
        };
        save_render(&db, entry_id, older);
        assert_eq!(
            db.entry_ids_missing_previews(|_| older.to_string())
                .unwrap(),
            Vec::<i64>::new(),
            "the stored text is current for itself"
        );
        assert_eq!(
            db.entry_ids_missing_previews(|_| current.to_string())
                .unwrap(),
            vec![entry_id],
            "another version is a miss"
        );
        save_render(&db, entry_id, current);
        assert_eq!(rows(&db), 1, "the row is replaced, not added to");
        assert_eq!(
            db.entry_ids_missing_previews(|_| current.to_string())
                .unwrap(),
            Vec::<i64>::new()
        );
        assert_eq!(
            db.entry_ids_missing_previews(|_| older.to_string())
                .unwrap(),
            vec![entry_id],
            "the old text no longer matches the row"
        );
    }

    /// Setting the material leaves a stored render and its fingerprint alone: only the
    /// next scan, comparing the new state against the old fingerprint, calls it outdated.
    #[test]
    fn set_preview_material_leaves_the_images_and_the_fingerprint_untouched() {
        let (db, entry_id) = db_with_one_entry();
        save_render(&db, entry_id, "stored");
        db.set_preview_material(
            entry_id,
            "Sapphire",
            Some(9.0),
            PreviewMaterialSource::DesignFile,
        )
        .unwrap();
        let images = db.get_preview_images(entry_id).unwrap();
        assert_eq!(images.front, Some(vec![1]));
        assert_eq!(images.top, Some(vec![2]));
        assert_eq!(images.generated_at, Some(1));
        assert_eq!(images.material.as_deref(), Some("Sapphire"));
        assert_eq!(
            db.entry_ids_missing_previews(|_| "stored".to_string())
                .unwrap(),
            Vec::<i64>::new()
        );
    }

    /// The size is recorded beside a pick that stays as it is, and a design with no row
    /// is not given one.
    #[test]
    fn set_preview_girdle_mm_records_only_the_size() {
        let (db, entry_id) = db_with_one_entry();
        db.set_preview_girdle_mm(entry_id, Some(9.0)).unwrap();
        assert_eq!(
            db.get_preview_material_state(entry_id).unwrap(),
            PreviewMaterialState::default(),
            "no row, nothing to size"
        );

        let mut never_asked = || -> f64 { panic!("a single match needs no draw") };
        db.ensure_preview_material(entry_id, 1.544, &quartz_candidate(), 0.02, &mut never_asked)
            .unwrap();
        db.set_preview_girdle_mm(entry_id, Some(9.0)).unwrap();
        assert_eq!(
            db.get_preview_material_state(entry_id).unwrap(),
            PreviewMaterialState {
                name: Some("Quartz".to_string()),
                girdle_mm: Some(9.0),
                source: PreviewMaterialSource::RefractiveIndex,
            }
        );
        db.set_preview_girdle_mm(entry_id, None).unwrap();
        assert_eq!(
            db.get_preview_material_state(entry_id).unwrap().girdle_mm,
            None
        );
    }

    #[test]
    fn a_material_state_that_is_already_stored_is_not_written_again() {
        let path = crate::db::sqlite::tests::fixtures::temp_db_path("unchanged_material_state");
        let db = Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("opens");
        let save = |title: &str| {
            db.save_diagram_entry(
                &FacetingDiagramEntry {
                    title: title.to_string(),
                    url: format!("local://{title}.asc"),
                    design_id: String::new(),
                },
                "local-import",
            )
            .expect("the entry saves")
        };
        let id = save("Settled");
        let other = save("Without a row");
        db.set_preview_material(
            id,
            "Sapphire",
            Some(9.0),
            PreviewMaterialSource::DesignFile,
        )
        .expect("stores");
        let second = rusqlite::Connection::open(&path).expect("a second connection opens");
        let now = || {
            (
                db.get_preview_material_state(id).expect("reads"),
                db.entry_updated_at(id).expect("reads"),
            )
        };

        let before = now();
        second.execute_batch("BEGIN IMMEDIATE;").expect("locks");
        db.set_preview_material(
            id,
            "Sapphire",
            Some(9.0),
            PreviewMaterialSource::DesignFile,
        )
        .expect("nothing to write");
        assert!(!db.set_preview_girdle_mm(id, Some(9.0)).expect("reads"));
        assert_eq!(now(), before);
        second.execute_batch("ROLLBACK;").expect("unlocks");

        db.set_preview_material(
            id,
            "Quartz",
            Some(9.0),
            PreviewMaterialSource::RefractiveIndex,
        )
        .expect("stores");
        let before = now();
        second.execute_batch("BEGIN IMMEDIATE;").expect("locks");
        assert!(!db.set_preview_girdle_mm(id, Some(9.0)).expect("reads"));
        assert!(!db.set_preview_girdle_mm(other, Some(9.0)).expect("reads"));
        assert_eq!(now(), before);
        second.execute_batch("ROLLBACK;").expect("unlocks");
    }

    #[test]
    fn a_changed_width_is_written_and_a_design_without_a_row_gets_none() {
        let (db, entry_id) = db_with_one_entry();
        let width = || {
            db.get_preview_material_state(entry_id)
                .expect("reads")
                .girdle_mm
        };
        let set = |mm| db.set_preview_girdle_mm(entry_id, mm).expect("writes");

        assert!(!set(Some(9.0)));
        assert_eq!(
            db.get_preview_material_state(entry_id).expect("reads"),
            PreviewMaterialState::default()
        );
        let mut never_asked = || -> f64 { panic!("a single match needs no draw") };
        db.ensure_preview_material(entry_id, 1.544, &quartz_candidate(), 0.02, &mut never_asked)
            .expect("picks");
        assert!(set(Some(9.0)));
        assert_eq!(width(), Some(9.0));
        assert!(!set(Some(9.0)));
        assert_eq!(width(), Some(9.0));
        assert!(set(Some(f64::NAN)));
        assert_eq!(width(), None);
        assert!(!set(None));
        assert_eq!(width(), None);
    }

    /// The staleness scans see the persisted size and source, so a design that was
    /// re-rendered in another size, or whose name came from another source, is listed.
    #[test]
    fn the_scans_hand_the_persisted_size_and_source_to_the_fingerprint_function() {
        let (db, entry_id) = db_with_one_entry();
        db.set_preview_material(
            entry_id,
            "Sapphire",
            Some(9.0),
            PreviewMaterialSource::DesignFile,
        )
        .unwrap();
        save_render(
            &db,
            entry_id,
            "material=Sapphire;size=Some(9.0);source=design",
        );
        assert_eq!(
            db.entry_ids_missing_previews(fingerprint_of).unwrap(),
            Vec::<i64>::new(),
            "the render matches the persisted state"
        );

        db.set_preview_material(
            entry_id,
            "Sapphire",
            Some(10.5),
            PreviewMaterialSource::DesignFile,
        )
        .unwrap();
        assert_eq!(
            db.entry_ids_missing_previews(fingerprint_of).unwrap(),
            vec![entry_id],
            "another size makes the render outdated"
        );

        db.set_preview_material(
            entry_id,
            "Sapphire",
            Some(9.0),
            PreviewMaterialSource::RefractiveIndex,
        )
        .unwrap();
        assert_eq!(
            db.entry_ids_missing_previews(fingerprint_of).unwrap(),
            vec![entry_id],
            "another source makes the render outdated"
        );

        // Both scans read the same persisted state.
        assert_eq!(
            db.entry_ids_missing_tilt_curves_with(|_, state| fingerprint_of(state))
                .unwrap(),
            vec![entry_id],
            "a design with no curves is listed whatever its state"
        );
    }
}
