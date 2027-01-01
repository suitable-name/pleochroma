//! The planner's measurements in memory, each stamped with the design revision it was made
//! from, so a design that was replaced or edited is measured again instead of reusing the
//! old figures (the rule of the stored records, `library_record::stamp_is_current`).

use pleochroma_cut_core::rough_plan::measure::DesignMeasure;
use pleochroma_vault::model::solid_extents::SOLID_EXTENTS_VERSION;
use pleochroma_web_core::library_record::{LibraryEntry, stamp_is_current};
use std::collections::BTreeMap;

/// What a measurement was made from.
struct Stamp {
    design_id: String,
    rule_version: u32,
    entry_updated_ms: f64,
}

impl Stamp {
    fn is_current(&self, entry: &LibraryEntry) -> bool {
        self.design_id == entry.design_id
            && stamp_is_current(self.rule_version, self.entry_updated_ms, entry)
    }
}

/// The measurements by library entry id.
#[derive(Default)]
pub(super) struct Measures {
    measures: BTreeMap<i64, DesignMeasure>,
    stamps: BTreeMap<i64, Stamp>,
}

impl Measures {
    /// Every measurement held.
    pub(super) const fn all(&self) -> &BTreeMap<i64, DesignMeasure> {
        &self.measures
    }

    /// The measurement of entry `id`, whatever revision it was made from.
    pub(super) fn get(&self, id: i64) -> Option<&DesignMeasure> {
        self.measures.get(&id)
    }

    /// The measurement of `entry`, only when it was made from this revision of it.
    pub(super) fn current(&self, entry: &LibraryEntry) -> Option<&DesignMeasure> {
        let id = entry.item.id;
        self.stamps
            .get(&id)
            .filter(|stamp| stamp.is_current(entry))
            .and_then(|_| self.measures.get(&id))
    }

    /// Keeps `measure`, made under the current rule from the revision `updated_ms` of the
    /// design `design_id` that is entry `id`.
    pub(super) fn insert(
        &mut self,
        id: i64,
        design_id: &str,
        updated_ms: f64,
        measure: DesignMeasure,
    ) {
        self.measures.insert(id, measure);
        self.stamps.insert(
            id,
            Stamp {
                design_id: design_id.to_owned(),
                rule_version: SOLID_EXTENTS_VERSION,
                entry_updated_ms: updated_ms,
            },
        );
    }

    /// Drops every measurement whose entry is gone or has another revision now.
    pub(super) fn retain_current(&mut self, entries: &[LibraryEntry]) {
        let by_id: BTreeMap<i64, &LibraryEntry> =
            entries.iter().map(|entry| (entry.item.id, entry)).collect();
        self.stamps
            .retain(|id, stamp| by_id.get(id).is_some_and(|entry| stamp.is_current(entry)));
        let stamps = &self.stamps;
        self.measures.retain(|id, _| stamps.contains_key(id));
    }
}
