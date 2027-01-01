//! Corpus provenance and deterministic held-out cohort coverage.

use pleochroma::optics::materials::GemMaterial;
use pleochroma_ai::env::material_features::material_scope_notes;
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use super::{DatasetData, DatasetSplit};

/// Counts for retained files, not assertions of model competence or measured accuracy.
#[derive(Debug, Clone, Serialize)]
pub struct DatasetCoverage {
    pub asc: usize,
    pub native: usize,
    pub custom_native_materials: usize,
    pub concave: usize,
    pub relations: usize,
    pub dimensional_targets: usize,
    /// Designs with an effective physical size, including deterministic augmentation.
    pub physical_size: usize,
    /// Designs whose physical size was supplied by the source.
    pub authored_physical_size: usize,
    /// Designs assigned a physical size because their source did not specify one.
    pub augmented_physical_size: usize,
    /// Entries eligible for source-material sampling, not a count of sampled episodes.
    pub augmented_source_materials: usize,
    pub authored_axis: usize,
    pub geometric_families: usize,
    pub tier_bands: BTreeMap<String, usize>,
    pub native_materials: BTreeMap<String, usize>,
    pub analytical_scope_notes: Vec<String>,
    /// Counts per split reveal whether a supported capability actually appears in training.
    pub split_capabilities: BTreeMap<String, BTreeMap<String, usize>>,
}

impl DatasetSplit {
    /// Counts connected source/geometry families represented by these entry indices.
    #[must_use]
    pub fn distinct_families(&self, indices: &[usize]) -> usize {
        indices
            .iter()
            .filter_map(|&index| self.family_by_entry().get(index))
            .collect::<BTreeSet<_>>()
            .len()
    }

    /// Describe actual retained training data and limitations of its analytical labels.
    #[must_use]
    pub fn coverage(&self) -> DatasetCoverage {
        self.0
            .index
            .coverage
            .get_or_init(|| self.build_coverage())
            .clone()
    }

    fn build_coverage(&self) -> DatasetCoverage {
        let mut result = DatasetCoverage {
            asc: 0,
            native: 0,
            custom_native_materials: 0,
            concave: 0,
            relations: 0,
            dimensional_targets: 0,
            physical_size: 0,
            authored_physical_size: 0,
            augmented_physical_size: 0,
            augmented_source_materials: 0,
            authored_axis: 0,
            geometric_families: self.0.index.family_count,
            tier_bands: BTreeMap::new(),
            native_materials: BTreeMap::new(),
            analytical_scope_notes: Vec::new(),
            split_capabilities: self.split_capabilities(),
        };
        let mut notes = BTreeSet::new();
        for entry in &self.entries {
            let d = &entry.design;
            result.concave += usize::from(!d.concave_tiers.is_empty());
            result.relations += usize::from(!d.tier_relations.is_empty());
            result.dimensional_targets += usize::from(!d.tier_targets.is_empty());
            result.physical_size += usize::from(d.girdle_diameter_mm.is_some());
            result.authored_physical_size +=
                usize::from(d.girdle_diameter_mm.is_some() && !entry.physical_size_augmented);
            result.augmented_physical_size +=
                usize::from(d.girdle_diameter_mm.is_some() && entry.physical_size_augmented);
            result.augmented_source_materials += usize::from(entry.authored_material.is_none());
            result.native += usize::from(entry.is_native());
            result.asc += usize::from(!entry.is_native());
            result.authored_axis += usize::from(
                d.render_effects.c_axis_override_enabled || d.crystal_axis_plan.is_some(),
            );
            *result
                .tier_bands
                .entry(tier_band(d.tiers.len()).to_owned())
                .or_default() += 1;
            if let Some(material) = &entry.authored_material {
                let name = d.material.name.as_deref().unwrap_or("Authored index");
                *result.native_materials.entry(name.to_owned()).or_default() += 1;
                result.custom_native_materials += usize::from(
                    d.material.name.is_some()
                        && !GemMaterial::built_in()
                            .iter()
                            .any(|g| g.name.eq_ignore_ascii_case(name)),
                );
                notes.extend(material_scope_notes(d, &material.gem));
            }
        }
        // Built-in catalog materials can be sampled for training, so their scope notes are
        // listed even when no corpus entry uses those effects.
        if let Some(entry) = self.entries.first() {
            for gem in GemMaterial::built_in() {
                notes.extend(material_scope_notes(&entry.design, gem));
            }
        }
        result.analytical_scope_notes = notes.into_iter().map(str::to_owned).collect();
        result
    }

    fn split_capabilities(&self) -> BTreeMap<String, BTreeMap<String, usize>> {
        [
            ("train", &self.train),
            ("validation", &self.val),
            ("test", &self.test),
        ]
        .into_iter()
        .map(|(name, indices)| {
            let mut counts = BTreeMap::from([
                ("designs".to_owned(), indices.len()),
                ("native".to_owned(), 0),
                ("relations".to_owned(), 0),
                ("dimensional_targets".to_owned(), 0),
                ("concave".to_owned(), 0),
                ("authored_axis".to_owned(), 0),
                ("physical_size".to_owned(), 0),
                ("authored_physical_size".to_owned(), 0),
                ("augmented_physical_size".to_owned(), 0),
                ("authored_source_materials".to_owned(), 0),
                ("augmented_source_materials".to_owned(), 0),
            ]);
            for entry in indices.iter().filter_map(|&index| self.entries.get(index)) {
                let design = &entry.design;
                for (key, present) in [
                    ("native", entry.is_native()),
                    ("relations", !design.tier_relations.is_empty()),
                    ("dimensional_targets", !design.tier_targets.is_empty()),
                    ("concave", !design.concave_tiers.is_empty()),
                    ("physical_size", design.girdle_diameter_mm.is_some()),
                    (
                        "authored_physical_size",
                        design.girdle_diameter_mm.is_some() && !entry.physical_size_augmented,
                    ),
                    (
                        "augmented_physical_size",
                        design.girdle_diameter_mm.is_some() && entry.physical_size_augmented,
                    ),
                    (
                        "authored_source_materials",
                        entry.authored_material.is_some(),
                    ),
                    (
                        "augmented_source_materials",
                        entry.authored_material.is_none(),
                    ),
                    (
                        "authored_axis",
                        design.render_effects.c_axis_override_enabled
                            || design.crystal_axis_plan.is_some(),
                    ),
                ] {
                    *counts.entry(key.to_owned()).or_default() += usize::from(present);
                }
            }
            (name.to_owned(), counts)
        })
        .collect()
    }

    /// A reproducible coverage-oriented cohort drawn only from the existing validation split.
    ///
    /// Round-robin strata cover format, tier band, concavity and authored relation programs;
    /// this intentionally is not a population-unbiased random estimate.
    #[must_use]
    pub fn validation_cohort(&self, limit: usize) -> Vec<usize> {
        self.validation_prefix(limit).to_vec()
    }

    pub(crate) fn validation_prefix(&self, limit: usize) -> &[usize] {
        let order = &self.0.index.validation_order;
        &order[..limit.min(order.len())]
    }
}

pub(super) fn validation_order(data: &DatasetData, family_by_entry: &[i64]) -> Vec<usize> {
    let mut strata = BTreeMap::<_, VecDeque<usize>>::new();
    for &index in &data.val {
        let Some(entry) = data.entries.get(index) else {
            // Invalid indices are diagnosed by dataset admission.
            continue;
        };
        let design = &entry.design;
        let key = (
            entry.is_native(),
            tier_band(design.tiers.len()),
            !design.concave_tiers.is_empty(),
            !design.tier_relations.is_empty(),
        );
        strata.entry(key).or_default().push_back(index);
    }
    // Pick one representative per family before revisiting any family. Preserve the
    // stratum order within both passes so every prefix is a reproducible cohort.
    let mut seen = BTreeSet::new();
    let mut unique = Vec::with_capacity(data.val.len());
    let mut repeated = Vec::new();
    while strata.values().any(|queue| !queue.is_empty()) {
        for queue in strata.values_mut() {
            if let Some(index) = queue.pop_front() {
                if seen.insert(family_by_entry[index]) {
                    unique.push(index);
                } else {
                    repeated.push(index);
                }
            }
        }
    }
    unique.extend(repeated);
    unique
}

const fn tier_band(tiers: usize) -> &'static str {
    match tiers {
        0..=8 => "1-8",
        9..=16 => "9-16",
        17..=32 => "17-32",
        33..=64 => "33-64",
        _ => "65-128",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn native_format_and_augmentation_coverage_are_independent_of_authored_material() {
        let split = DatasetSplit::fixture();
        let mut authored = split.entries[0].clone();
        authored.filename = "authored.PSDD".to_owned();
        authored.design.girdle_diameter_mm = Some(9.25);
        authored.physical_size_augmented = false;
        authored.authored_material =
            Some(pleochroma_ai::env::design_source_material(&authored.design));
        let mut unknown_native = authored.clone();
        unknown_native.filename = "unknown.psdd".to_owned();
        unknown_native.authored_material = None;
        unknown_native.design.girdle_diameter_mm = Some(7.0);
        unknown_native.physical_size_augmented = true;
        let mut asc = unknown_native.clone();
        asc.filename = "legacy.asc".to_owned();
        asc.id = 42;
        asc.design.tiers[2].angle_deg += 1.0;
        let split = split.with_test_changes(|data| {
            data.entries = vec![authored, unknown_native, asc].into();
            data.train = vec![0, 1];
            data.val = vec![2];
            data.test.clear();
        });

        let coverage = split.coverage();
        assert_eq!((coverage.native, coverage.asc), (2, 1));
        assert_eq!(coverage.physical_size, 3);
        assert_eq!(coverage.authored_physical_size, 1);
        assert_eq!(coverage.augmented_physical_size, 2);
        assert_eq!(coverage.augmented_source_materials, 2);
        assert_eq!(coverage.native_materials.values().sum::<usize>(), 1);
        let training = &coverage.split_capabilities["train"];
        assert_eq!(training["native"], 2);
        assert_eq!(training["physical_size"], 2);
        assert_eq!(training["authored_physical_size"], 1);
        assert_eq!(training["augmented_physical_size"], 1);
        assert_eq!(training["authored_source_materials"], 1);
        assert_eq!(training["augmented_source_materials"], 1);
        assert_eq!(coverage.split_capabilities["validation"]["native"], 0);
        assert_eq!(
            coverage.split_capabilities["validation"]["augmented_physical_size"],
            1
        );
        assert_eq!(
            coverage.split_capabilities["test"]["augmented_source_materials"],
            0
        );
    }

    #[test]
    fn native_material_presence_does_not_create_another_format_stratum() {
        let split = DatasetSplit::fixture();
        let mut authored = split.entries[0].clone();
        authored.filename = "authored.psdd".to_owned();
        authored.authored_material =
            Some(pleochroma_ai::env::design_source_material(&authored.design));
        let mut unknown = authored.clone();
        unknown.filename = "unknown.psdd".to_owned();
        unknown.authored_material = None;
        let split = split.with_test_changes(|data| {
            data.entries = vec![authored.clone(), unknown, authored].into();
            data.train.clear();
            data.val = vec![0, 1, 2];
            data.test.clear();
        });

        // All three share one geometry family and one native-format stratum, so source
        // material provenance must not reorder their existing validation order.
        assert_eq!(split.validation_cohort(3), vec![0, 1, 2]);
    }

    #[test]
    fn validation_cohort_never_borrows_from_training_and_is_repeatable() {
        let split = DatasetSplit::fixture();
        assert_eq!(split.validation_cohort(0), [] as [usize; 0]);
        let mut all = split.validation_cohort(10);
        all.sort_unstable();
        let mut expected = split.val.clone();
        expected.sort_unstable();
        assert_eq!(all, expected);
        assert_eq!(split.validation_cohort(1), split.validation_cohort(1));
        let empty = split.with_test_changes(|data| data.val.clear());
        assert_eq!(empty.validation_cohort(8), [] as [usize; 0]);
    }

    #[test]
    fn cohort_prefers_distinct_connected_families_before_contexts() {
        let split = DatasetSplit::fixture().with_test_changes(|data| {
            let first = data.entries[0].clone();
            let mut independent = first.clone();
            independent.id = 31;
            independent.design.tiers[2].angle_deg += 1.0;
            data.entries = vec![first.clone(), first, independent].into();
            data.train.clear();
            data.val = vec![0, 1, 2];
            data.test.clear();
        });
        assert_eq!(split.validation_cohort(3), [0, 2, 1]);
        assert_eq!(split.validation_cohort(2), [0, 2]);
        assert_eq!(split.distinct_families(&[0, 1, 2]), 2);
    }

    #[test]
    fn capability_report_distinguishes_training_from_held_out_support() {
        let split = DatasetSplit::fixture().with_test_changes(|data| data.train.clear());
        let coverage = split.coverage();
        assert_eq!(coverage.split_capabilities["train"]["designs"], 0);
        assert_eq!(coverage.split_capabilities["train"]["concave"], 0);
        assert_eq!(
            coverage.split_capabilities["validation"]["designs"],
            split.val.len()
        );
        assert_eq!(
            coverage.split_capabilities["test"]["designs"],
            split.test.len()
        );
    }
}
