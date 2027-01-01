//! The frosting half of the catalogue staleness scans.
//!
//! A cached preview or tilt-curve set is stored under a fingerprint that names the design's
//! frosting (`bridge::preview_render::FingerprintMaterial::frosting`), so a frosted design
//! never reuses an unfrosted picture. The vault's scans
//! (`Database::entry_ids_missing_previews_with` / `entry_ids_missing_tilt_curves_with`) hand
//! their fingerprint function the entry id beside the persisted material state, and the
//! frosting lives in a side table (`Database::diagram_frosting`). So the side tables are read
//! once, and the scan runs once: its fingerprint function looks a design's own frosting, axis
//! and effects up by the entry id.

use super::{ScanDb, stored_materials::StoredMaterials};
use crate::bridge::preview_render::{
    AxisKey, EffectsKey, frosting_hash, untraceable_text, unusable_geometry_text,
};
use pleochroma::optics::raytracer::surface::FacetingMachine;
use pleochroma_vault::{
    db::sqlite::Database,
    model::{material_match::usable_index, preview::PreviewMaterialState},
};
use std::collections::{BTreeMap, BTreeSet};

mod inputs;
#[cfg(test)]
pub mod test_faults;

pub use inputs::{
    RefusedInputs, RenderInputs, checked_curve_inputs, checked_inputs, curve_inputs_digest_with,
    render_inputs_digest_with, stored_material, unread_frosting,
};
#[cfg(test)]
pub use inputs::{CurveInputs, stored_frosting_hash};


/// What a scan could not read, a sentence each. A scan that has one lists nothing.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct Unread {
    sentences: Vec<String>,
}

impl Unread {
    /// One sentence about something that could not be read.
    #[must_use]
    pub fn of(sentence: &str) -> Self {
        Self {
            sentences: vec![sentence.to_owned()],
        }
    }

    /// The value of a table that was read; for one that was not, its default and a noted
    /// sentence.
    pub fn take<T: Default>(&mut self, table: Result<T, String>) -> T {
        table.unwrap_or_else(|error| {
            tracing::warn!("{error}");
            self.sentences.push(error);
            T::default()
        })
    }

    /// # Errors
    ///
    /// Everything noted, when anything was.
    pub fn check(self) -> Result<(), Self> {
        if self.sentences.is_empty() {
            Ok(())
        } else {
            Err(self)
        }
    }

    /// The line a batch shows for a scan of `what` that could not read everything.
    #[must_use]
    pub fn summary_line(&self, what: &str) -> String {
        format!(
            "The library scan for {what} could not read everything and listed nothing: {}.",
            self.sentences.join("; ")
        )
    }
}

/// Runs `scan` against the library `db` reaches.
///
/// # Errors
///
/// What `scan` could not read, or that the library could not be opened.
pub(in crate::gui) fn read_or_say<T>(
    db: &ScanDb,
    scan: impl FnOnce(&Database) -> Result<T, Unread>,
) -> Result<T, Unread> {
    db.read(scan)
        .unwrap_or_else(|| Err(Unread::of("the library could not be read")))
}

/// The designs a scan leaves alone: those marked as having nothing to be traced in, while
/// their material and index are unchanged, and those whose geometry this build cannot draw.
///
/// # Errors
///
/// The marks cannot be read (a sentence for the scan's summary).
pub fn still_skipped(db: &Database, materials: &StoredMaterials) -> Result<BTreeSet<i64>, String> {
    let failed = |e: anyhow::Error| format!("the skipped designs could not be read: {e}");
    let mut skipped: BTreeSet<i64> = db
        .unresolved_preview_materials()
        .map_err(failed)?
        .into_iter()
        .filter(|row| {
            let name = row.name.as_deref();
            let text = untraceable_text(
                name,
                materials.stamp(name),
                usable_index(row.refractive_index.as_deref()),
            );
            row.fingerprint.as_deref() == Some(text.as_str())
        })
        .map(|row| row.entry_id)
        .collect();
    skipped.extend(
        db.entries_with_preview_fingerprint(&unusable_geometry_text())
            .map_err(failed)?,
    );
    Ok(skipped)
}


/// The row state a scan cannot read per row from the persisted material state: a design's
/// frosting hash, its own crystal axis, the key of its stored surface finish and the hash of the
/// material overrides its own file states (`None` while the library does not know it yet).
type DesignState = (u64, Option<AxisKey>, EffectsKey, Option<u64>);

/// The entry ids whose stored picture is outdated, with frosting and the design's own
/// crystal axis taken into account.
///
/// `query` runs one of the vault's scans, once, with the fingerprint function it is given (the
/// `_with` forms, whose function gets the entry id: `entry_ids_missing_previews_with`,
/// `entry_ids_missing_tilt_curves_with`); `fingerprint` builds a row's current fingerprint from
/// its persisted material state, the [`frosting_hash`] of its design (`0` for none) and the
/// crystal axis the design's own file sets (`None` for none; the caller falls back to the
/// material's stored default).
#[cfg(test)]
pub fn outdated_ids(
    db: &Database,
    fingerprint: impl Fn(&PreviewMaterialState, u64, Option<AxisKey>) -> String,
    query: impl Fn(&Database, &dyn Fn(i64, &PreviewMaterialState) -> String) -> anyhow::Result<Vec<i64>>,
) -> Vec<i64> {
    outdated_ids_with_effects(
        db,
        StoredMaterials::empty(),
        Unread::default(),
        None,
        |state, frosting, axis, _effects, _override| fingerprint(state, frosting, axis),
        query,
    )
    .expect("the library reads")
}

/// `outdated_ids` for a picture whose fingerprint also names the stored render physics.
///
/// That is the render physics a design states in the library (`machine` is `Some`): the surface
/// finish and abraded edge the vault keeps in its side tables ([`EffectsKey::of_stored`], with
/// the user's faceting machine). `fingerprint` receives that key as its fourth argument; a design
/// that states none gets [`EffectsKey::NONE`], which adds nothing to the fingerprint text. With
/// `machine` `None` no effects are read and the key is always `NONE`.
///
/// The fifth argument is the hash of the material overrides the design's own file states
/// (`Database::material_override_hash`), read with the effects; `None` while the library does not
/// know it (an old row no render has settled yet), which the caller must list as outdated. It is
/// read whatever `machine` is.
///
/// `unread` holds what the caller could not read before (the materials).
///
/// # Errors
///
/// `Ok` only when everything was read; `Err` names every table that could not be, and the
/// query did not run then.
pub fn outdated_ids_with_effects(
    db: &Database,
    materials: &StoredMaterials,
    mut unread: Unread,
    machine: Option<&FacetingMachine>,
    fingerprint: impl Fn(&PreviewMaterialState, u64, Option<AxisKey>, EffectsKey, Option<u64>) -> String,
    query: impl Fn(&Database, &dyn Fn(i64, &PreviewMaterialState) -> String) -> anyhow::Result<Vec<i64>>,
) -> Result<Vec<i64>, Unread> {
    // One query each for every frosted design and every design with an axis of its own, read
    // before the scan. All tables are tried before the scan gives up. The scan then runs once,
    // and the fingerprint function it is given looks the design's state up by the entry id.
    let mut special: BTreeMap<i64, DesignState> = BTreeMap::new();
    let frosting = db
        .all_diagram_frosting()
        .map_err(|e| format!("the frosting could not be read: {e}"));
    for (entry_id, rows) in unread.take(frosting) {
        let hash = frosting_hash(&rows);
        if hash != 0 {
            special.entry(entry_id).or_default().0 = hash;
        }
    }
    let axes = db
        .all_preview_axes()
        .map_err(|e| format!("the crystal axes could not be read: {e}"));
    for (entry_id, axis) in unread.take(axes) {
        special.entry(entry_id).or_default().1 = Some(AxisKey::from_preview(axis));
    }
    if let Some(machine) = machine {
        let finishes = db
            .all_diagram_surface_finish()
            .map_err(|e| format!("the surface finishes could not be read: {e}"));
        for (entry_id, finish) in unread.take(finishes) {
            let key = EffectsKey::of_stored(&finish, machine);
            if key != EffectsKey::NONE {
                special.entry(entry_id).or_default().2 = key;
            }
        }
        // ... and the inclusion and play-of-color choice the design file states.
        let inclusions = db
            .all_diagram_inclusion_effects()
            .map_err(|e| format!("the inclusion effects could not be read: {e}"));
        for (entry_id, text) in unread.take(inclusions) {
            let slot = &mut special.entry(entry_id).or_default().2;
            *slot = slot.with_stored_inclusions(Some(&text));
        }
    }
    // The overrides the design's own file states (a design absent here is unknown), read for
    // every scan: the preview and the tilt key both name them.
    let overrides = db
        .all_material_override_hashes()
        .map_err(|e| format!("the material overrides could not be read: {e}"));
    for (entry_id, hash) in unread.take(overrides) {
        special.entry(entry_id).or_default().3 = Some(hash);
    }
    let skipped = unread.take(still_skipped(db, materials));
    unread.check()?;
    let mut found = query(db, &|entry_id, state| {
        let (hash, crystal_axis, effects, design_override) =
            special.get(&entry_id).copied().unwrap_or_default();
        fingerprint(state, hash, crystal_axis, effects, design_override)
    })
    .map_err(|e| Unread::of(&format!("the stored results could not be listed: {e}")))?;
    found.retain(|entry_id| !skipped.contains(entry_id));
    Ok(found)
}

#[cfg(test)]
mod tests {
    use super::*;

    use crate::bridge::preview_render::{CacheKind, FingerprintMaterial, cache_fingerprint};
    use pleochroma_vault::model::{entry::FacetingDiagramEntry, frosting::StoredTierFrosting};

    pub(super) const PREVIEW: CacheKind = CacheKind::Preview {
        size: 160,
        spp: 4,
        max_bounces: 12,
    };

    pub(super) fn entry(db: &Database, name: &str) -> i64 {
        db.save_diagram_entry(
            &FacetingDiagramEntry {
                title: name.to_string(),
                url: format!("local://{name}.asc"),
                design_id: String::new(),
            },
            "local-import",
        )
        .expect("the entry saves")
    }

    /// Stores a preview pair for `entry_id` under the fingerprint of a design with `frosting`.
    pub(super) fn store_preview(db: &Database, entry_id: i64, frosting: u64) {
        let state = PreviewMaterialState::default();
        let fingerprint = cache_fingerprint(
            PREVIEW,
            FingerprintMaterial::from_state(&state).with_frosting(frosting),
        );
        let updated_at = db.entry_updated_at(entry_id).expect("the stamp reads");
        assert!(
            db.save_preview_images(
                entry_id,
                Some(b"front".as_slice()),
                Some(b"top".as_slice()),
                1,
                &fingerprint,
                updated_at,
            )
            .expect("the images save")
        );
    }

    fn scan(db: &Database) -> Vec<i64> {
        outdated_ids(
            db,
            |state, frosting, design_axis| {
                cache_fingerprint(
                    PREVIEW,
                    FingerprintMaterial::from_state(state)
                        .with_frosting(frosting)
                        .with_axis(design_axis),
                )
            },
            |db, fingerprint| db.entry_ids_missing_previews_with(fingerprint),
        )
    }

    /// A frosted design does not reuse an unfrosted cached preview, one stored under its own
    /// frosting is current, a different frosting is outdated again, and polished designs are
    /// judged exactly as a polished design is.
    #[test]
    fn a_frosted_design_is_outdated_until_its_preview_names_its_frosting() {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let polished = entry(&db, "polished");
        let frosted = entry(&db, "frosted");
        store_preview(&db, polished, 0);
        store_preview(&db, frosted, 0);
        assert_eq!(scan(&db), Vec::<i64>::new());

        let rows = [StoredTierFrosting::whole(1)];
        db.set_diagram_frosting(frosted, &rows)
            .expect("frosting stores");
        let hash = stored_frosting_hash(&db, frosted).expect("the frosting reads");
        assert_ne!(hash, 0);
        assert_eq!(
            scan(&db),
            vec![frosted],
            "the unfrosted picture of a frosted design is outdated"
        );

        store_preview(&db, frosted, hash);
        assert_eq!(
            scan(&db),
            Vec::<i64>::new(),
            "stored under its own frosting"
        );

        db.set_diagram_frosting(frosted, &[StoredTierFrosting::whole(2)])
            .expect("frosting stores");
        assert_eq!(
            scan(&db),
            vec![frosted],
            "another frosting is outdated again"
        );

        db.set_diagram_frosting(frosted, &[])
            .expect("frosting clears");
        assert_eq!(
            scan(&db),
            vec![frosted],
            "a picture stored frosted is outdated once the frosting is gone"
        );
        store_preview(&db, frosted, 0);
        assert_eq!(scan(&db), Vec::<i64>::new());
    }

    /// Stores a preview pair for `entry_id` under the fingerprint of a design drawn with
    /// `axis`.
    fn store_preview_with_axis(db: &Database, entry_id: i64, axis: Option<AxisKey>) {
        let state = PreviewMaterialState::default();
        let fingerprint = cache_fingerprint(
            PREVIEW,
            FingerprintMaterial::from_state(&state).with_axis(axis),
        );
        let updated_at = db.entry_updated_at(entry_id).expect("the stamp reads");
        assert!(
            db.save_preview_images(
                entry_id,
                Some(b"front".as_slice()),
                Some(b"top".as_slice()),
                1,
                &fingerprint,
                updated_at,
            )
            .expect("the images save")
        );
    }

    /// A design whose own file sets the crystal axis is outdated until its preview names that
    /// axis, goes outdated again when only the axis changes, and is current again once the
    /// override is off and the preview is stored without it. A design with no axis of its own
    /// is judged as a polished design is, and the texts of the two never collide.
    #[test]
    fn a_designs_own_crystal_axis_is_part_of_its_fingerprint() {
        use pleochroma_vault::model::preview::PreviewAxis;

        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let plain = entry(&db, "plain");
        let oriented = entry(&db, "oriented");
        store_preview_with_axis(&db, plain, None);
        store_preview_with_axis(&db, oriented, None);
        assert_eq!(scan(&db), Vec::<i64>::new());

        let axis = PreviewAxis {
            tilt_deg: 30.0,
            azimuth_deg: 120.0,
            second_deg: None,
        };
        db.set_preview_axis(oriented, Some(axis)).expect("stores");
        assert_eq!(
            scan(&db),
            vec![oriented],
            "the picture drawn without the axis is outdated"
        );
        assert_eq!(
            db.preview_axis(oriented).expect("design axis reads").map(AxisKey::from_preview),
            Some(AxisKey::from_preview(axis))
        );
        assert_eq!(db.preview_axis(plain).expect("plain axis reads"), None);

        store_preview_with_axis(&db, oriented, Some(AxisKey::from_preview(axis)));
        assert_eq!(scan(&db), Vec::<i64>::new(), "stored under its own axis");

        db.set_preview_axis(
            oriented,
            Some(PreviewAxis {
                tilt_deg: 31.0,
                ..axis
            }),
        )
        .expect("stores");
        assert_eq!(scan(&db), vec![oriented], "another axis is outdated again");

        db.set_preview_axis(oriented, None).expect("clears");
        assert_eq!(
            scan(&db),
            vec![oriented],
            "a picture stored with an axis is outdated once the override is off"
        );
        store_preview_with_axis(&db, oriented, None);
        assert_eq!(scan(&db), Vec::<i64>::new());
    }


    /// A side table the scan cannot read is an error with a summary
    /// line for the batch dialog, not an empty table that reads as "everything is current"; a
    /// scan that read everything has no line.
    #[test]
    fn an_unreadable_side_table_is_a_scan_error_with_a_summary_line() {
        let dir = tempfile::tempdir().expect("a temporary folder");
        let path = dir.path().join("vault.sqlite");
        let db = Database::new(Some(path.to_str().expect("a UTF-8 path"))).expect("opens");
        assert_eq!(Unread::default().check(), Ok(()));
        let mut readable = Unread::default();
        assert_eq!(
            readable.take(StoredMaterials::read_from(&db).map_err(|e| format!("{e:#}"))).materials(),
            [] as [pleochroma::optics::materials::GemMaterial; 0]
        );
        assert_eq!(readable.check(), Ok(()));

        rusqlite::Connection::open(&path)
            .expect("a second connection opens")
            // A missing table reads as empty (`tolerate_missing_table`), so the table is
            // replaced by one the listing cannot read.
            .execute_batch(
                "DROP TABLE material_zoning; CREATE TABLE material_zoning (material_name TEXT);",
            )
            .expect("the table is replaced by an unreadable one");
        let mut notes = Unread::default();
        assert_eq!(
            notes.take(StoredMaterials::read_from(&db).map_err(|e| format!("{e:#}"))).materials(),
            [] as [pleochroma::optics::materials::GemMaterial; 0]
        );
        let line = notes
            .check()
            .expect_err("the failed read is reported")
            .summary_line("previews");
        assert!(line.contains("color zones of the library could not be read"), "{line}");
        assert!(line.contains("listed nothing"), "{line}");
    }

    /// The function the RI range count asks leaves out the same designs as the scans do.
    #[test]
    fn the_scans_and_the_count_use_one_rule() {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let no_material = entry(&db, "No material");
        db.set_unresolved_preview_material(
            no_material,
            None,
            &untraceable_text(None, None, None),
        )
        .expect("the mark is written");
        let broken = entry(&db, "Broken");
        let stamp = db.entry_updated_at(broken).expect("the stamp reads");
        assert!(
            db.mark_preview_fingerprint(broken, &unusable_geometry_text(), stamp)
                .expect("the mark is written")
        );
        let old = entry(&db, "Old range");
        let current = entry(&db, "Current");

        assert_eq!(
            still_skipped(&db, StoredMaterials::empty()),
            Ok(BTreeSet::from([no_material, broken]))
        );
        let found = outdated_ids_with_effects(
            &db,
            StoredMaterials::empty(),
            Unread::default(),
            None,
            |_, _, _, _, _| String::new(),
            |_, _| Ok(vec![no_material, broken, old, current]),
        );
        assert_eq!(found, Ok(vec![old, current]));
    }

    /// The sentence of a refused result names every kind of input that can have changed.
    #[test]
    fn the_refusal_names_the_material() {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let id = entry(&db, "refused");
        let machine = pleochroma::optics::raytracer::surface::FacetingMachine::DEFAULT;
        let digest =
            render_inputs_digest_with(&db, id, None, &machine).expect("the inputs read");

        let refused = checked_inputs(&db, id, None, Some(digest ^ 1), &machine);
        assert_eq!(
            refused,
            Err(RefusedInputs::Changed(format!(
                "The result for entry {id} was not stored: its frosting, crystal axis, effects \
                 or material changed after the batch read them"
            )))
        );
        assert!(checked_inputs(&db, id, None, Some(digest), &machine).is_ok());
        assert!(checked_inputs(&db, id, None, None, &machine).is_ok());
    }

    /// Of the stored inputs beside a design's row, only a changed frosting moves the revision
    /// stamp; the others are noticed by the comparison of the inputs alone.
    #[test]
    fn changing_the_frosting_moves_the_designs_stamp() {
        use crate::gui::{batch::test_zoning, rough_colour::test_store::store_zones};
        use pleochroma_vault::model::{
            preview::PreviewAxis,
            surface_finish::{StoredSurfaceFinish, StoredSurfaceGrade, StoredTierSurface},
        };

        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let id = entry(&db, "stamped");
        let moved = |write: &dyn Fn()| {
            let before = db.entry_updated_at(id).expect("the stamp reads");
            write();
            db.entry_updated_at(id).expect("the stamp reads") != before
        };
        let frosting = || {
            db.set_diagram_frosting(id, &[StoredTierFrosting::whole(1)])
                .expect("frosting stores");
        };
        assert!(moved(&frosting), "a new frosting");
        assert!(!moved(&frosting), "the same frosting again");

        let axis = PreviewAxis {
            tilt_deg: 30.0,
            azimuth_deg: 120.0,
            second_deg: None,
        };
        assert!(!moved(&|| db.set_preview_axis(id, Some(axis)).expect("the axis stores")));
        assert!(!moved(&|| {
            db.set_diagram_inclusion_effects(id, Some("silk"))
                .expect("the choice stores");
        }));
        let finish = StoredSurfaceFinish {
            tiers: vec![StoredTierSurface {
                tier: 1,
                grade: StoredSurfaceGrade {
                    surface: Some("Commercial".to_string()),
                    ..StoredSurfaceGrade::default()
                },
                facets: Vec::new(),
            }],
            edge: None,
        };
        assert!(!moved(&|| {
            db.set_diagram_surface_finish(id, &finish)
                .expect("the finish stores");
        }));
        let zoning = test_zoning::zoned_diamond()
            .zoning
            .expect("the fixture is zoned");
        assert!(!moved(&|| store_zones(&db, "Sapphire", &zoning)));
    }
}

#[cfg(test)]
mod unread_tests;
