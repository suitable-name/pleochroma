//! The designs a batch completed without usable geometry or material.

use super::{UnusableGeometry, catalogue_material::Untraceable};
use crate::bridge::preview_render::unusable_geometry_text;
use pleochroma_vault::{db::sqlite::Database, model::entry::FullDiagramRecord};
use std::{
    collections::{BTreeMap, btree_map::Entry},
    sync::{Mutex, MutexGuard, PoisonError},
};
use tracing::warn;

enum Reason {
    Material(Untraceable),
    Geometry { title: String, why: UnusableGeometry },
}

/// The skipped designs counted by reason, with the first name of the kinds that are named.
#[derive(Default)]
struct Counts {
    no_material: usize,
    no_match: usize,
    missing: usize,
    bad_index: usize,
    inexact: usize,
    empty: usize,
    needs_path_traced: usize,
    first_missing: Option<String>,
    first_inexact: Option<(String, String)>,
}

impl Counts {
    fn of(skipped: &BTreeMap<i64, Reason>) -> Self {
        let mut counts = Self::default();
        // Ascending ids, so each "first" is the lowest one.
        for reason in skipped.values() {
            match reason {
                Reason::Material(Untraceable::NoMaterial) => counts.no_material += 1,
                Reason::Material(Untraceable::NoMatch) => counts.no_match += 1,
                Reason::Material(Untraceable::NotInLibrary(name)) => {
                    counts.missing += 1;
                    counts.first_missing.get_or_insert_with(|| name.clone());
                }
                Reason::Material(Untraceable::IndexDoesNotFit(_)) => counts.bad_index += 1,
                Reason::Material(Untraceable::NeedsPathTraced) => counts.needs_path_traced += 1,
                Reason::Geometry {
                    title,
                    why: UnusableGeometry::Approximate(why),
                } => {
                    counts.inexact += 1;
                    counts
                        .first_inexact
                        .get_or_insert_with(|| (title.clone(), why.clone()));
                }
                Reason::Geometry {
                    why: UnusableGeometry::NoPlanes,
                    ..
                } => counts.empty += 1,
            }
        }
        counts
    }
}

/// One skip reason per design, even when both preview views or several lanes encounter it.
#[derive(Default)]
pub struct SkippedDesigns(Mutex<BTreeMap<i64, Reason>>);

impl SkippedDesigns {
    fn entries(&self) -> MutexGuard<'_, BTreeMap<i64, Reason>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Notes that `entry_id` has nothing to be traced in; the first reason stays.
    pub fn note(&self, entry_id: i64, why: Untraceable) {
        self.entries()
            .entry(entry_id)
            .or_insert(Reason::Material(why));
    }

    /// Notes that `entry_id` (`title`) has no geometry to use. `true` when the design was not in
    /// the list yet; the first reason stays.
    pub fn note_geometry(&self, entry_id: i64, title: &str, why: UnusableGeometry) -> bool {
        match self.entries().entry(entry_id) {
            Entry::Occupied(_) => false,
            Entry::Vacant(slot) => {
                slot.insert(Reason::Geometry {
                    title: title.to_owned(),
                    why,
                });
                true
            }
        }
    }

    /// Whether `entry_id` was left out.
    #[must_use]
    pub fn holds(&self, entry_id: i64) -> bool {
        self.entries().contains_key(&entry_id)
    }

    /// Why `entry_id` was left out, as a clause about that one design without a full stop;
    /// `None` for a design that is not held.
    #[must_use]
    pub fn reason(&self, entry_id: i64) -> Option<String> {
        let text = match self.entries().get(&entry_id)? {
            Reason::Material(Untraceable::NoMaterial) => "it has neither a material nor a \
                 refractive index; pick a material on the Stone tab and save it"
                .to_owned(),
            Reason::Material(Untraceable::NoMatch) => "no built-in material has its refractive \
                 index; pick a material on the Stone tab and save it"
                .to_owned(),
            Reason::Material(Untraceable::NotInLibrary(name)) => {
                format!("its material {name} is not in the library")
            }
            Reason::Material(Untraceable::IndexDoesNotFit(name)) => {
                format!("its refractive index does not fit {name}")
            }
            Reason::Material(Untraceable::NeedsPathTraced) => {
                "its material has a Physics color, which only Path-Traced draws".to_owned()
            }
            Reason::Geometry {
                why: UnusableGeometry::NoPlanes,
                ..
            } => "it has no facets".to_owned(),
            Reason::Geometry {
                why: UnusableGeometry::Approximate(why),
                ..
            } => format!(
                "its stone cannot be rebuilt exactly: {}",
                why.trim_end_matches('.')
            ),
        };
        Some(text)
    }

    /// The sentence about the designs left out, empty for none.
    #[must_use]
    pub fn summary(&self) -> String {
        let (count, counts) = {
            let skipped = self.entries();
            (skipped.len(), Counts::of(&skipped))
        };
        if count == 0 {
            return String::new();
        }
        let Counts {
            no_material,
            no_match,
            missing,
            bad_index,
            inexact,
            empty,
            needs_path_traced,
            first_missing,
            first_inexact,
        } = counts;
        let mut parts = Vec::new();
        if no_material > 0 {
            parts.push(format!("{no_material} without a material or a refractive index"));
        }
        if no_match > 0 {
            parts.push(format!("{no_match} with a refractive index that no built-in material has"));
        }
        if let Some(name) = first_missing {
            parts.push(format!("{missing} with a material that is not in the library (first: {name})"));
        }
        if bad_index > 0 {
            parts.push(format!("{bad_index} with a refractive index their material cannot take"));
        }
        if let Some((title, why)) = first_inexact {
            let why = why.trim_end_matches('.');
            parts.push(format!(
                "{inexact} whose stone cannot be rebuilt exactly (first: \"{title}\": {why})"
            ));
        }
        if empty > 0 {
            parts.push(format!("{empty} without any facets"));
        }
        if needs_path_traced > 0 {
            parts.push(format!(
                "{needs_path_traced} with a Physics color, which only Path-Traced draws"
            ));
        }
        let noun = if count == 1 { "design" } else { "designs" };
        format!(" Skipped {count} {noun}: {}.", parts.join("; "))
    }
}

/// Skips `full` for its geometry: noted for the summary, logged, and marked in the library so that
/// the start-up scan leaves it alone until the design changes or the program is another build.
pub fn skip_geometry(
    db: &Mutex<Database>,
    skipped: &SkippedDesigns,
    full: &FullDiagramRecord,
    read_at: Option<i64>,
    why: &UnusableGeometry,
) {
    if !skipped.note_geometry(full.entry_id, &full.title, why.clone()) {
        // The design's other view was here before.
        return;
    }
    let reason = match why {
        UnusableGeometry::NoPlanes => "no facets",
        UnusableGeometry::Approximate(reason) => reason.as_str(),
    };
    warn!("Skipping catalog design #{} ({reason})", full.entry_id);
    let marked = db
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .mark_preview_fingerprint(full.entry_id, &unusable_geometry_text(), read_at);
    if let Err(error) = marked {
        warn!(
            "Could not mark catalog design #{}; it is offered once more: {error:#}",
            full.entry_id
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::batch::test_records::store_titled_design_file;
    use Untraceable::{IndexDoesNotFit, NeedsPathTraced, NoMatch, NoMaterial, NotInLibrary};

    fn approximate(why: &str) -> UnusableGeometry {
        UnusableGeometry::Approximate(why.to_owned())
    }

    #[test]
    fn the_summary_names_geometry_after_material_and_the_lowest_id_first() {
        let skipped = SkippedDesigns::default();
        assert!(skipped.note_geometry(7, "Empty", UnusableGeometry::NoPlanes));
        assert!(skipped.holds(7));
        assert_eq!(skipped.summary(), " Skipped 1 design: 1 without any facets.");

        let skipped = SkippedDesigns::default();
        skipped.note_geometry(9, "B", approximate("why B."));
        skipped.note_geometry(4, "A", approximate("why A"));
        assert_eq!(
            skipped.summary(),
            " Skipped 2 designs: 2 whose stone cannot be rebuilt exactly (first: \"A\": why A)."
        );

        let skipped = SkippedDesigns::default();
        skipped.note(1, NoMaterial);
        skipped.note_geometry(2, "Empty", UnusableGeometry::NoPlanes);
        skipped.note_geometry(3, "A", approximate("why"));
        assert_eq!(
            skipped.summary(),
            " Skipped 3 designs: 1 without a material or a refractive index; 1 whose stone cannot \
             be rebuilt exactly (first: \"A\": why); 1 without any facets."
        );

        let skipped = SkippedDesigns::default();
        assert!(skipped.note_geometry(7, "A", approximate("first.")));
        assert!(!skipped.note_geometry(7, "A", approximate("second")));
        assert_eq!(
            skipped.summary(),
            " Skipped 1 design: 1 whose stone cannot be rebuilt exactly (first: \"A\": first)."
        );
    }

    #[test]
    fn a_mark_that_cannot_be_written_only_costs_another_offer() {
        let library = || {
            let directory = tempfile::tempdir().expect("a scratch folder");
            let path = directory.path().join("vault.sqlite");
            let db = Database::new(path.to_str()).expect("the library opens");
            let id = store_titled_design_file(&db, "Broken", "broken.asc", b"no".to_vec());
            let full = db
                .get_diagram_full(id)
                .expect("the record reads")
                .expect("the record exists");
            let stamp = db.entry_updated_at(id).expect("the stamp reads");
            (directory, path, Mutex::new(db), full, stamp)
        };
        let marks = |db: &Mutex<Database>| {
            db.lock()
                .expect("the database lock is not poisoned")
                .entries_with_preview_fingerprint(&unusable_geometry_text())
                .expect("the marks read")
        };
        let skip = |db: &Mutex<Database>, skipped: &SkippedDesigns, full: &_, read_at| {
            skip_geometry(db, skipped, full, read_at, &UnusableGeometry::NoPlanes);
        };

        let (_directory, path, db, full, stamp) = library();
        rusqlite::Connection::open(&path)
            .expect("a second connection opens")
            .execute_batch(
                "DROP TABLE diagram_previews; CREATE TABLE diagram_previews (entry_id INTEGER);",
            )
            .expect("the table is replaced");
        let skipped = SkippedDesigns::default();
        skip(&db, &skipped, &full, stamp);
        assert!(skipped.holds(full.entry_id));

        let (_directory, _path, db, full, _) = library();
        let skipped = SkippedDesigns::default();
        skip(&db, &skipped, &full, Some(i64::MAX));
        assert!(skipped.holds(full.entry_id));
        assert_eq!(marks(&db), [] as [i64; 0]);

        let (_directory, _path, db, full, stamp) = library();
        let skipped = SkippedDesigns::default();
        skipped.note_geometry(full.entry_id, "Broken", UnusableGeometry::NoPlanes);
        skip(&db, &skipped, &full, stamp);
        assert!(skipped.holds(full.entry_id));
        assert_eq!(marks(&db), [] as [i64; 0]);
    }

    #[test]
    fn the_summary_of_skipped_designs_names_each_reason_once() {
        let skipped = SkippedDesigns::default();
        skipped.note(1, NoMaterial);
        skipped.note(2, NeedsPathTraced);
        skipped.note(3, NeedsPathTraced);
        assert_eq!(
            skipped.summary(),
            " Skipped 3 designs: 1 without a material or a refractive index; \
             2 with a Physics color, which only Path-Traced draws."
        );
    }

    #[test]
    fn the_summary_names_each_reason_with_its_count() {
        let skipped = SkippedDesigns::default();
        assert_eq!(skipped.summary(), "");
        let single = SkippedDesigns::default();
        single.note(7, NoMatch);
        assert_eq!(
            single.summary(),
            " Skipped 1 design: 1 with a refractive index that no built-in material has."
        );
        skipped.note(9, NotInLibrary("B".to_owned()));
        skipped.note(4, NotInLibrary("A".to_owned()));
        skipped.note(5, NoMaterial);
        skipped.note(6, NoMaterial);
        skipped.note(7, NoMatch);
        skipped.note(8, IndexDoesNotFit("Tourmaline".to_owned()));
        skipped.note(5, NoMaterial);
        assert!(skipped.holds(5));
        assert!(!skipped.holds(1));
        assert_eq!(
            skipped.summary(),
            " Skipped 6 designs: 2 without a material or a refractive index; \
             1 with a refractive index that no built-in material has; \
             2 with a material that is not in the library (first: A); \
             1 with a refractive index their material cannot take."
        );
    }
}
