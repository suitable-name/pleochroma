//! The browser's design library as the Rough Planner reads it: candidate designs, the
//! staleness stamp and a view for the saved-plan staleness check.
//!
//! - [`candidate_ids`]: the planner's candidate designs from the library's current filter or
//!   the whole library, without the designs excluded from planning and with how many were
//!   excluded.
//! - [`library_stamp`] and [`library_stamp_id`]: text and number stamps that change whenever
//!   an entry is added, removed or edited.
//! - [`BrowserLibraryView`]: the entries and their cached planner measurements, read through
//!   `pleochroma_cut_core::rough_plan::saved::staleness::LibraryView` by the saved-plan
//!   staleness check.
//! - [`design_records`]: the design titles and shapes a save stores; the shapes an opened
//!   saved plan recorded win over the library's current measurements, which a fresh plan
//!   takes.

use crate::{
    library_record::{LibraryEntry, PlannerMeasureRecord, measure_is_current},
    library_view::{LibraryQuery, run_query_in},
};
use pleochroma_cut_core::rough_plan::{
    measure::DesignMeasure,
    saved::{
        dto::{DesignShape, SavedDesignDto},
        format::{RankedLayout, design_shape},
        staleness::LibraryView,
    },
};
use pleochroma_vault::{local::search::SearchRecord, model::solid_extents::StoredSolidExtents};
use std::collections::{BTreeMap, BTreeSet};

/// The planner's candidate design ids and how many matching designs are excluded from planning.
///
/// `query` is the library screen's current filter, so "Current Filter" and the library list
/// agree; `None` means the whole library (ignored designs included). The ids of matching
/// designs with `planner_excluded` set are left out and counted; the remaining ids come back
/// sorted ascending and unique.
#[must_use]
pub fn candidate_ids(
    entries: &[LibraryEntry],
    records: &[SearchRecord],
    query: Option<&LibraryQuery>,
) -> (Vec<i64>, usize) {
    let matching: Vec<&LibraryEntry> = query.map_or_else(
        || entries.iter().collect(),
        |query| {
            run_query_in(records, query)
                .indexes
                .iter()
                .filter_map(|&index| entries.get(index))
                .collect()
        },
    );
    let excluded = matching
        .iter()
        .filter(|entry| entry.planner_excluded)
        .count();
    let ids: BTreeSet<i64> = matching
        .iter()
        .filter(|entry| !entry.planner_excluded)
        .map(|entry| entry.item.id)
        .collect();
    (ids.into_iter().collect(), excluded)
}

/// A text stamp of the library's entries: their count and the newest `updated_ms`.
///
/// The number is written as its bits, so the text is exact on every platform; any added,
/// removed or edited entry changes it. [`library_stamp_id`] is the numeric form saved plans
/// record.
#[must_use]
pub fn library_stamp(entries: &[LibraryEntry]) -> String {
    let newest = entries
        .iter()
        .map(|entry| entry.updated_ms)
        .filter(|ms| ms.is_finite())
        .reduce(f64::max);
    let bits = newest.map_or(0, f64::to_bits);
    format!("{}:{bits:016x}", entries.len())
}

/// The library identity a saved plan records as its `library_id`: a 32-bit FNV-1a hash of
/// [`library_stamp`], or `None` for an empty library.
///
/// Two libraries share the number only when their entry counts and newest edit times agree; a
/// plan of another library then resolves its designs by title and shape instead of trusting the
/// stored entry ids.
#[must_use]
pub fn library_stamp_id(entries: &[LibraryEntry]) -> Option<u32> {
    if entries.is_empty() {
        return None;
    }
    let mut hash: u32 = 2_166_136_261;
    for byte in library_stamp(entries).bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16_777_619);
    }
    Some(hash)
}

/// The browser library as the saved-plan staleness check reads it: the entries and their
/// cached planner measurements keyed by design id.
pub struct BrowserLibraryView<'a> {
    entries: &'a [LibraryEntry],
    measures: &'a [(String, PlannerMeasureRecord)],
    /// The library's lasting identity; `None` takes the stamp of the entries.
    library_id: Option<u32>,
}

impl<'a> BrowserLibraryView<'a> {
    /// A view of `entries` and the cached measurements `measures` (the answer of
    /// `storage::library::load_planner_measures`).
    #[must_use]
    pub const fn new(
        entries: &'a [LibraryEntry],
        measures: &'a [(String, PlannerMeasureRecord)],
    ) -> Self {
        Self {
            entries,
            measures,
            library_id: None,
        }
    }

    /// The view with the identity the library keeps through imports and edits: a saved plan
    /// that records it is checked by its entry ids, so a changed design stays that design.
    #[must_use]
    pub const fn with_library_id(mut self, library_id: Option<u32>) -> Self {
        self.library_id = library_id;
        self
    }

    /// The cached measurement of `entry` when one is stored and still current for it.
    fn current_measure(&self, entry: &LibraryEntry) -> Option<&PlannerMeasureRecord> {
        self.measures
            .iter()
            .rev()
            .find(|(design_id, _)| design_id == &entry.design_id)
            .map(|(_, record)| record)
            .filter(|record| measure_is_current(record, entry))
    }
}

impl LibraryView for BrowserLibraryView<'_> {
    fn titles_of(&self, ids: &[i64]) -> Result<BTreeMap<i64, String>, String> {
        Ok(self
            .entries
            .iter()
            .filter(|entry| ids.contains(&entry.item.id))
            .map(|entry| (entry.item.id, entry.item.title.clone()))
            .collect())
    }

    fn extents_of(&self, ids: &[i64]) -> Result<BTreeMap<i64, StoredSolidExtents>, String> {
        Ok(self
            .entries
            .iter()
            .filter(|entry| ids.contains(&entry.item.id))
            .filter_map(|entry| {
                let record = self.current_measure(entry)?;
                Some((entry.item.id, record.measure.stored))
            })
            .collect())
    }

    fn ids_titled(&self, titles: &[String]) -> Result<BTreeMap<String, Vec<i64>>, String> {
        let mut found: BTreeMap<String, Vec<i64>> = BTreeMap::new();
        for entry in self.entries {
            let key = entry.item.title.trim().to_ascii_lowercase();
            if titles
                .iter()
                .any(|title| title.trim().to_ascii_lowercase() == key)
            {
                found.entry(key).or_default().push(entry.item.id);
            }
        }
        for ids in found.values_mut() {
            ids.sort_unstable();
            ids.dedup();
        }
        Ok(found)
    }

    fn stamp(&self) -> Option<u32> {
        self.library_id.or_else(|| library_stamp_id(self.entries))
    }
}

/// The design records a save stores: the title and shape of every design the saved layouts
/// use, ordered by entry id.
///
/// `recorded` holds the shapes the plan records, by entry id (those an opened saved plan
/// came with, or those the designs had when a fresh plan was made), and wins over
/// `measures`, the library's cached measurements: a design that was rescaled or edited in
/// the library since keeps the shape the plan recorded. A design without a record takes the
/// measured shape; a design with neither keeps the unknown-shape default. The title comes
/// from `titles`, or `Design <id>` when absent.
#[must_use]
pub fn design_records(
    ranked: &[RankedLayout<'_>],
    titles: &BTreeMap<i64, String>,
    recorded: &BTreeMap<i64, DesignShape>,
    measures: &BTreeMap<i64, DesignMeasure>,
) -> Vec<SavedDesignDto> {
    let ids: BTreeSet<i64> = ranked
        .iter()
        .flat_map(|ranked| ranked.layout.stones.iter().map(|stone| stone.entry_id))
        .collect();
    ids.into_iter()
        .map(|entry_id| {
            let shape = recorded
                .get(&entry_id)
                .copied()
                .or_else(|| {
                    measures
                        .get(&entry_id)
                        .and_then(|measure| measure.stored.extents.as_ref())
                        .map(design_shape)
                })
                .unwrap_or_default();
            SavedDesignDto {
                entry_id,
                title: titles
                    .get(&entry_id)
                    .cloned()
                    .unwrap_or_else(|| format!("Design {entry_id}")),
                fingerprint: shape.fingerprint,
                width_caliper: shape.width_caliper,
                extents_version: shape.extents_version,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        library_record::RECORD_VERSION,
        library_view::{LibraryQuery, search_records},
    };
    use pleochroma_cut_core::rough_plan::measure::DesignMeasure;
    use pleochroma_vault::model::{
        FieldSet,
        detail::FacetingDiagramDetail,
        entry::DiagramListItem,
        solid_extents::{SOLID_EXTENTS_VERSION, SolidExtents, SolidExtentsSource},
    };

    fn entry(id: i64, title: &str, excluded: bool, updated_ms: f64) -> LibraryEntry {
        let detail = FacetingDiagramDetail::default();
        LibraryEntry {
            version: RECORD_VERSION,
            design_id: format!("00000000-0000-4000-8000-{id:012}"),
            item: DiagramListItem {
                id,
                title: title.to_owned(),
                url: format!("local://{id}.asc"),
                design_id: None,
                shape: Some("Round".to_owned()),
                index_gear: Some("96".to_owned()),
                facets_count: detail.facets_count.clone(),
                designer_info: detail.designer_info.clone(),
                lw_ratio: detail.lw_ratio.clone(),
                refractive_index: detail.refractive_index.clone(),
                volume: detail.volume.clone(),
                competition_diagram: detail.competition_diagram.clone(),
                ignored: false,
                updated_at: None,
                concave_tiers: 0,
            },
            detail,
            tags: Vec::new(),
            planner_excluded: excluded,
            added_ms: updated_ms,
            updated_ms,
            design_file: None,
            hand_edits: FieldSet::EMPTY,
            file_fields: FieldSet::EMPTY,
        }
    }

    fn measured(width: f64) -> DesignMeasure {
        DesignMeasure {
            stored: StoredSolidExtents {
                extents: Some(SolidExtents {
                    width_caliper: width,
                    length_caliper: width,
                    width_axis: width,
                    length_axis: width,
                    height: width,
                    volume: width * width * width,
                }),
                source: SolidExtentsSource::DesignFile,
            },
            hull: None,
        }
    }

    #[test]
    fn candidates_drop_excluded_designs_and_count_them() {
        let entries = vec![
            entry(1, "Brilliant", false, 1_000.0),
            entry(2, "Oval Step", true, 2_000.0),
            entry(3, "Heart Fancy", false, 3_000.0),
        ];
        let records = search_records(&entries);
        assert_eq!(candidate_ids(&entries, &records, None), (vec![1, 3], 1));
        let oval = LibraryQuery {
            text: "Oval".to_owned(),
            ..LibraryQuery::default()
        };
        assert_eq!(
            candidate_ids(&entries, &records, Some(&oval)),
            (Vec::new(), 1)
        );
        let brilliant = LibraryQuery {
            text: "brilliant".to_owned(),
            ..LibraryQuery::default()
        };
        assert_eq!(
            candidate_ids(&entries, &records, Some(&brilliant)),
            (vec![1], 0)
        );
        let listed = LibraryQuery {
            id_filter: Some(vec![1, 2]),
            ..LibraryQuery::default()
        };
        assert_eq!(
            candidate_ids(&entries, &records, Some(&listed)),
            (vec![1], 1)
        );
    }

    #[test]
    fn a_measure_goes_stale_after_an_edit_or_a_rule_change() {
        let entry = entry(1, "Brilliant", false, 5_000.0);
        let mut record = PlannerMeasureRecord {
            rule_version: SOLID_EXTENTS_VERSION,
            entry_updated_ms: entry.updated_ms,
            measure: measured(5.0),
        };
        assert!(measure_is_current(&record, &entry));
        let edited = LibraryEntry {
            updated_ms: 5_001.0,
            ..entry
        };
        assert!(!measure_is_current(&record, &edited));
        record.entry_updated_ms = edited.updated_ms;
        assert!(measure_is_current(&record, &edited));
        record.rule_version = SOLID_EXTENTS_VERSION + 1;
        assert!(!measure_is_current(&record, &edited));
    }

    #[test]
    fn the_browser_view_answers_the_staleness_queries_from_entries_and_measures() {
        let entries = vec![
            entry(4, "Brilliant", false, 1_000.0),
            entry(7, "  Oval Step ", false, 2_000.0),
        ];
        let stale = PlannerMeasureRecord {
            rule_version: SOLID_EXTENTS_VERSION,
            entry_updated_ms: 999.0,
            measure: measured(8.0),
        };
        let current = PlannerMeasureRecord {
            rule_version: SOLID_EXTENTS_VERSION,
            entry_updated_ms: 2_000.0,
            measure: measured(5.0),
        };
        let measures = vec![
            (entries[0].design_id.clone(), stale),
            (entries[1].design_id.clone(), current),
        ];
        let view = BrowserLibraryView::new(&entries, &measures);
        assert_eq!(
            view.titles_of(&[7, 99]).expect("titles"),
            BTreeMap::from([(7, "  Oval Step ".to_owned())])
        );
        assert!(
            view.extents_of(&[4]).expect("extents").is_empty(),
            "a stale measurement is not a current extents row"
        );
        let extents = view.extents_of(&[7]).expect("extents");
        assert_eq!(extents[&7].extents.expect("measured extents").volume, 125.0);
        let titled = view.ids_titled(&["oval step".to_owned()]).expect("titles");
        assert_eq!(titled.get("oval step"), Some(&vec![7]));
        assert_eq!(view.stamp(), library_stamp_id(&entries));
        assert!(view.stamp().is_some());
    }

    #[test]
    fn the_library_stamp_changes_with_the_count_and_the_newest_edit() {
        let one = vec![entry(1, "Brilliant", false, 1_000.0)];
        let two = vec![
            entry(1, "Brilliant", false, 1_000.0),
            entry(2, "Oval Step", false, 2_000.0),
        ];
        let edited = vec![entry(1, "Brilliant", false, 3_000.0)];
        assert_ne!(library_stamp(&one), library_stamp(&two));
        assert_ne!(library_stamp(&one), library_stamp(&edited));
        let same = vec![entry(1, "Brilliant", false, 1_000.0)];
        assert_eq!(library_stamp(&one), library_stamp(&same));
        assert!(library_stamp_id(&[]).is_none());
        assert_ne!(library_stamp_id(&one), library_stamp_id(&edited));
    }

    #[test]
    fn the_current_filter_follows_the_library_query() {
        let entries = vec![
            entry(1, "Round Brilliant", false, 1_000.0),
            entry(2, "Oval Step Cut", false, 2_000.0),
            entry(3, "Oval Brilliant", false, 3_000.0),
            entry(4, "Heart Fancy", false, 4_000.0),
        ];
        let records = search_records(&entries);
        let oval = LibraryQuery {
            text: "oval".to_owned(),
            ..LibraryQuery::default()
        };
        assert_eq!(
            candidate_ids(&entries, &records, Some(&oval)),
            (vec![2, 3], 0)
        );
        let narrowed = LibraryQuery {
            id_filter: Some(vec![4, 1, 3]),
            ..LibraryQuery::default()
        };
        assert_eq!(
            candidate_ids(&entries, &records, Some(&narrowed)),
            (vec![1, 3, 4], 0)
        );
        let nothing = LibraryQuery {
            id_filter: Some(vec![99]),
            ..LibraryQuery::default()
        };
        assert_eq!(
            candidate_ids(&entries, &records, Some(&nothing)),
            (Vec::new(), 0)
        );
    }

    #[test]
    fn a_desktop_plan_finds_its_designs_by_number_or_title() {
        use pleochroma_cut_core::rough_plan::saved::{
            fixtures::{plain_block, sample_layout, write},
            format::parse_and_validate_plan,
            staleness::{DesignStatus, resolve_designs},
        };
        let text = write(&plain_block(), &[sample_layout()]);
        let plan = parse_and_validate_plan(&text).expect("the fixture plan loads");
        assert_eq!(plan.designs.len(), 2, "the fixture layout uses two designs");
        let oval = plan.designs[0].clone();
        assert_eq!(oval.title, "Barion Oval");
        // This browser holds one design, under another entry number, with the saved title
        // (in other case and spacing) and shape; the plan's other design is not here.
        let local_id = 40;
        let local = entry(local_id, "  barion OVAL ", false, 5_000.0);
        let shape = oval.shape();
        let width = shape
            .width_caliper
            .expect("the fixture design records its width");
        let extents = SolidExtents {
            width_caliper: width,
            length_caliper: width * shape.fingerprint[0],
            width_axis: width,
            length_axis: width * shape.fingerprint[0],
            height: width * shape.fingerprint[1],
            volume: width * width * width * shape.fingerprint[2],
        };
        let record = PlannerMeasureRecord {
            rule_version: SOLID_EXTENTS_VERSION,
            entry_updated_ms: local.updated_ms,
            measure: DesignMeasure {
                stored: StoredSolidExtents {
                    extents: Some(extents),
                    source: SolidExtentsSource::DesignFile,
                },
                hull: None,
            },
        };
        let entries = vec![local];
        let measures = vec![(entries[0].design_id.clone(), record)];
        let view = BrowserLibraryView::new(&entries, &measures);
        assert_ne!(
            plan.library_id,
            view.stamp(),
            "the plan came from another library"
        );
        let staleness = resolve_designs(&view, &plan.designs, plan.library_id)
            .expect("the browser view answers the staleness check");
        assert_eq!(
            staleness.statuses.get(&oval.entry_id),
            Some(&DesignStatus::MatchedByTitle {
                resolved_entry_id: local_id
            })
        );
        assert_eq!(
            staleness.statuses.get(&plan.designs[1].entry_id),
            Some(&DesignStatus::Deleted)
        );
        // A design found under its own number in this library is unchanged.
        let mut here = oval;
        here.entry_id = local_id;
        let staleness = resolve_designs(&view, &[here], library_stamp_id(&entries))
            .expect("the browser view answers the staleness check");
        assert_eq!(
            staleness.statuses.get(&local_id),
            Some(&DesignStatus::Unchanged)
        );
    }

    #[test]
    fn a_saved_design_keeps_the_shape_its_plan_recorded_over_changed_library_measurements() {
        use pleochroma_cut_core::rough_plan::saved::fixtures::{sample_designs, sample_layout};
        let layout = sample_layout();
        let ranked = [RankedLayout {
            rank: 1,
            layout: &layout,
        }];
        let stored = sample_designs();
        let titles: BTreeMap<i64, String> = stored
            .iter()
            .map(|design| (design.entry_id, design.title.clone()))
            .collect();
        let recorded: BTreeMap<i64, DesignShape> = stored
            .iter()
            .map(|design| (design.entry_id, design.shape()))
            .collect();
        // The library rescaled both designs after the plan was saved: a save that read
        // today's measurements would record these shapes instead.
        let measures = BTreeMap::from([(1, measured(9.0)), (2, measured(4.0))]);
        assert_eq!(
            design_records(&ranked, &titles, &recorded, &measures),
            stored,
            "an opened plan keeps the shapes its file recorded, not today's measurements"
        );
    }

    #[test]
    fn a_fresh_plan_records_the_library_shapes_it_was_measured_from() {
        use pleochroma_cut_core::rough_plan::saved::fixtures::sample_layout;
        let layout = sample_layout();
        let ranked = [RankedLayout {
            rank: 1,
            layout: &layout,
        }];
        let titles = BTreeMap::from([(1, "Barion Oval".to_owned()), (2, "Emerald".to_owned())]);
        let measures = BTreeMap::from([(1, measured(9.0)), (2, measured(4.0))]);
        let records = design_records(&ranked, &titles, &BTreeMap::new(), &measures);
        assert_eq!(records.len(), 2);
        for (record, width) in records.iter().zip([9.0, 4.0]) {
            let extents = measured(width)
                .stored
                .extents
                .expect("the test measure has extents");
            assert_eq!(record.title, titles[&record.entry_id]);
            assert_eq!(record.shape(), design_shape(&extents));
        }
    }

    #[test]
    fn a_design_without_a_recorded_or_measured_shape_keeps_the_unknown_shape() {
        use pleochroma_cut_core::rough_plan::saved::fixtures::{sample_designs, sample_layout};
        let layout = sample_layout();
        let ranked = [RankedLayout {
            rank: 1,
            layout: &layout,
        }];
        let stored = sample_designs();
        // Only design 1 was recorded; design 2 has no record and takes its measurement.
        let recorded = BTreeMap::from([(1, stored[0].shape())]);
        let titles = BTreeMap::from([(1, "Barion Oval".to_owned()), (2, "Emerald".to_owned())]);
        let measures = BTreeMap::from([(1, measured(9.0)), (2, measured(4.0))]);
        let partial = design_records(&ranked, &titles, &recorded, &measures);
        assert_eq!(partial[0], stored[0]);
        let extents = measured(4.0)
            .stored
            .extents
            .expect("the test measure has extents");
        assert_eq!(partial[1].shape(), design_shape(&extents));
        // With neither a record nor a measurement, the design keeps the unknown shape and
        // the fallback title.
        let bare = design_records(
            &ranked,
            &BTreeMap::new(),
            &BTreeMap::new(),
            &BTreeMap::new(),
        );
        assert_eq!(bare[0].shape(), DesignShape::default());
        assert_eq!(bare[0].title, "Design 1");
    }
}
