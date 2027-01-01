//! The library database as the core planner's [`DesignStore`]: the desktop's implementation of
//! the three reads a plan job makes (the cached measurements and hulls, a fresh measurement of
//! a design with no cached outline, and the material by name). For a plan run the measurements
//! the scan just gathered are laid over the cache for the candidate ids, so what the scan could
//! not save and the cache rows the scan dropped are seen exactly as the run gathered them.
//!
//! The Crystal Axis logic itself (the rules, the locked stones, the alternatives, the single-
//! stone re-fit and the free turn) lives in `pleochroma_cut_core::rough_plan::job::axis`.

use super::{Gathered, scan};
use crate::gui::rough_plan::axis::material;
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::rough_plan::job::{DesignStore, StoredMeasures, owned_measures};
use pleochroma_vault::{
    db::sqlite::Database,
    model::{solid_extents::StoredSolidExtents, solid_hull::SolidHull},
};
use std::{borrow::Cow, collections::BTreeMap, sync::Mutex};

/// The measurements of one plan run the scan gathered, answered for the ids the scan covered.
struct Layer<'a> {
    /// The candidate ids the scan gathered for, sorted ascending (`IdSource::listed_in` sorts
    /// them, and `PlanJob::ids` promises it): they are searched by halves.
    covered: &'a [i64],
    /// The measurements the run plans with.
    stored: &'a BTreeMap<i64, StoredSolidExtents>,
    /// The hulls the run plans with.
    hulls: &'a BTreeMap<i64, SolidHull>,
}

/// The library's database as a [`DesignStore`].
pub(in crate::gui::rough_plan) struct LibraryStore<'a> {
    db: &'a Mutex<Database>,
    layer: Option<Layer<'a>>,
}

impl<'a> LibraryStore<'a> {
    /// The library's cache alone (the stone menu's one-design jobs).
    pub(in crate::gui::rough_plan) const fn new(db: &'a Mutex<Database>) -> Self {
        Self { db, layer: None }
    }

    /// The cache with a plan run's gathered measurements laid over the candidate ids `covered`.
    pub(in crate::gui::rough_plan) const fn layered(
        db: &'a Mutex<Database>,
        covered: &'a [i64],
        gathered: &'a Gathered,
    ) -> Self {
        Self {
            db,
            layer: Some(Layer {
                covered,
                stored: &gathered.stored,
                hulls: &gathered.hulls,
            }),
        }
    }
}

impl DesignStore for LibraryStore<'_> {
    fn measures(&self, ids: &[i64]) -> Result<StoredMeasures<'_>, String> {
        let Some(layer) = &self.layer else {
            return scan::load_extents_and_hulls(self.db, ids)
                .map(|(stored, hulls)| owned_measures(stored, hulls));
        };
        // The scan gathered both maps for exactly these ids, so they are the answer as they are.
        if ids == layer.covered {
            return Ok((Cow::Borrowed(layer.stored), Cow::Borrowed(layer.hulls)));
        }
        let mut stored = BTreeMap::new();
        let mut hulls = BTreeMap::new();
        let mut outside = Vec::new();
        for &id in ids {
            if layer.covered.binary_search(&id).is_ok() {
                if let Some(row) = layer.stored.get(&id) {
                    stored.insert(id, *row);
                }
                if let Some(hull) = layer.hulls.get(&id) {
                    hulls.insert(id, hull.clone());
                }
            } else {
                outside.push(id);
            }
        }
        if !outside.is_empty() {
            let (db_stored, db_hulls) = scan::load_extents_and_hulls(self.db, &outside)?;
            stored.extend(db_stored);
            hulls.extend(db_hulls);
        }
        Ok(owned_measures(stored, hulls))
    }

    fn measure_now(&self, id: i64) -> Option<StoredMeasures<'static>> {
        scan::measure_for_outline(self.db, id)
            .map(|(stored, hulls)| owned_measures(stored, hulls))
    }

    fn material(&self, name: &str) -> Option<GemMaterial> {
        material::resolve(self.db, name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_vault::model::{
        entry::FacetingDiagramEntry,
        solid_extents::{SolidExtents, SolidExtentsSource},
    };

    fn row(height: f64) -> StoredSolidExtents {
        StoredSolidExtents {
            extents: Some(SolidExtents {
                width_caliper: 1.0,
                length_caliper: 1.5,
                width_axis: 1.0,
                length_axis: 1.5,
                height,
                volume: 0.9,
            }),
            source: SolidExtentsSource::DesignFile,
        }
    }

    fn hull(x: f32) -> SolidHull {
        SolidHull {
            vertices: vec![[x, 0.0, 0.0]; 4],
        }
    }

    /// An in-memory library of nine designs (ids 1 to 9) with a row and a hull for design 9.
    fn library() -> Mutex<Database> {
        let db = Database::new(Some(":memory:")).expect("in-memory database opens");
        let ids: Vec<i64> = (1..=9)
            .map(|n| {
                db.save_diagram_entry(
                    &FacetingDiagramEntry {
                        title: format!("Store {n}"),
                        url: format!("local://store-{n}.asc"),
                        design_id: String::new(),
                    },
                    "local-import",
                )
                .expect("entry saved")
            })
            .collect();
        assert_eq!(ids, (1..=9).collect::<Vec<i64>>());
        db.save_solid_extents_and_hull(
            9,
            row(0.9).extents,
            SolidExtentsSource::DesignFile,
            Some(&hull(9.0)),
            1,
        )
        .expect("stored");
        Mutex::new(db)
    }

    #[test]
    fn a_plan_reads_the_gathered_measurements_where_they_are() {
        let db = library();
        let gathered = Gathered {
            stored: [1, 2, 3, 5].into_iter().map(|id| (id, row(0.7))).collect(),
            hulls: BTreeMap::from([(1, hull(1.0)), (2, hull(2.0))]),
            scanned: false,
            save_failures: 0,
            concave_unresolved: 0,
            unresolved: 0,
            incomplete: 0,
        };
        let covered = [1, 2, 3, 4, 5];
        let store = LibraryStore::layered(&db, &covered, &gathered);

        let (stored, hulls) = store.measures(&covered).expect("the covered ids");
        assert!(matches!(stored, Cow::Borrowed(map) if std::ptr::eq(map, &raw const gathered.stored)));
        assert!(matches!(hulls, Cow::Borrowed(map) if std::ptr::eq(map, &raw const gathered.hulls)));

        let (stored, hulls) = store.measures(&[2, 4, 9]).expect("other ids");
        assert!(matches!(stored, Cow::Owned(_)));
        assert!(matches!(hulls, Cow::Owned(_)));
        assert_eq!(
            stored.into_owned(),
            BTreeMap::from([(2, row(0.7)), (9, row(0.9))])
        );
        assert_eq!(
            hulls.into_owned(),
            BTreeMap::from([(2, hull(2.0)), (9, hull(9.0))])
        );

        let alone = LibraryStore::new(&db);
        let (stored, hulls) = alone.measures(&[9]).expect("the library's row");
        assert!(matches!(stored, Cow::Owned(_)));
        assert!(matches!(hulls, Cow::Owned(_)));
        assert_eq!(stored.into_owned(), BTreeMap::from([(9, row(0.9))]));
        assert_eq!(hulls.into_owned(), BTreeMap::from([(9, hull(9.0))]));

        let (stored, hulls) = store.measures(&[]).expect("no ids");
        assert!(matches!(stored, Cow::Owned(_)));
        assert!(matches!(hulls, Cow::Owned(_)));
        assert!(stored.is_empty() && hulls.is_empty());
    }
}
