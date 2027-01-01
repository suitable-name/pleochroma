//! Training data: the SQLite design library, the train / validation / test split, and the mineral
//! spectrum the retarget task samples its target material from.
//!
//! Native documents retain authored inputs and embedded materials. Missing physical sizes
//! receive deterministic training augmentation unless millimetre targets need an authored scale;
//! unspecified source materials may be sampled at episode creation. Legacy ASC files also receive
//! an enclosing inferred rough. Unusable files are reported, never replaced by fixture designs.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
    ops::Deref,
    sync::Arc,
};

use pleochroma_ai::training::MAX_TIERS_LIMIT;
use pleochroma_cut_core::{Design, ResolvedMaterial};

#[path = "dataset_family.rs"]
mod family;
#[path = "dataset_identity.rs"]
mod identity;
#[path = "dataset_index.rs"]
mod index;
#[path = "dataset_inputs.rs"]
mod inputs;
use family::normalized_geometry_key;
pub use identity::CORPUS_IDENTITY_REVISION;
use index::DatasetIndex;
pub use index::EntryMembership;
#[path = "dataset_coverage.rs"]
mod coverage;
pub use coverage::DatasetCoverage;

#[path = "dataset_spectrum.rs"]
mod spectrum;
#[cfg(any(feature = "gui", test))]
pub use spectrum::resolve_material;
pub use spectrum::{MINERAL_SPECTRUM, find_spectrum_entry, resolve_entry, sample_target};

/// Largest tier count a design may have by default; larger designs are skipped at load time
/// (every training batch is padded to the largest design, so one outlier costs everybody).
pub const DEFAULT_MAX_TIERS_CAP: usize = 128;

/// Default salt of the split hash; recorded in the run statistics.
pub const DEFAULT_SPLIT_SEED: u64 = 0;

/// Share of the library entries that go to the train split, in percent.
pub const SPLIT_TRAIN_PERCENT: u64 = 75;
/// Share of the library entries that go to the validation split, in percent.
pub const SPLIT_VAL_PERCENT: u64 = 15;
/// Share of the library entries that go to the test split, in percent.
#[cfg(feature = "gui")]
pub const SPLIT_TEST_PERCENT: u64 = 100 - SPLIT_TRAIN_PERCENT - SPLIT_VAL_PERCENT;

/// Why the data set could not be built.
#[derive(Debug)]
pub enum DatasetError {
    /// No database file was found; the text says where it was looked for.
    DatabaseNotFound(String),
    /// SQLite reported an error while opening or reading the database.
    Database(String),
    /// No supported ASC or native attachments were found.
    NoDesigns,
    /// Every record was rejected (unparsable, empty, or too many tiers).
    NoLoadableDesigns {
        /// Number of rejected records.
        skipped: usize,
        /// Reason of the first rejection.
        first_reason: String,
    },
    /// A material name matches no entry of the mineral spectrum.
    UnknownMaterial(String),
}

impl fmt::Display for DatasetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DatabaseNotFound(searched) => {
                write!(f, "facet_diagrams.sqlite not found ({searched})")
            }
            Self::Database(msg) => write!(f, "database error: {msg}"),
            Self::NoDesigns => f.write_str("no .asc or .psdd designs were found"),
            Self::NoLoadableDesigns {
                skipped,
                first_reason,
            } => write!(
                f,
                "none of the {skipped} designs could be loaded (first reason: {first_reason})"
            ),
            Self::UnknownMaterial(name) => write!(f, "unknown material '{name}'"),
        }
    }
}

impl std::error::Error for DatasetError {}

/// One ASC/native attachment of a library entry, or one explicit directory file.
#[derive(Clone, Debug)]
pub struct DbDesignRecord {
    /// Library entry id (several attachments of one entry share it).
    pub id: i64,
    /// Library title.
    pub title: String,
    /// Attachment file name.
    pub filename: String,
    /// Raw attachment bytes: UTF-8 text for native files, ASC bytes otherwise. The name is kept
    /// for GUI compatibility.
    pub asc_bytes: Vec<u8>,
}

/// A record that was parsed into a design.
#[derive(Clone, Debug)]
pub struct DesignEntry {
    /// Library entry id.
    pub id: i64,
    /// Library title.
    pub title: String,
    /// Attachment file name.
    pub filename: String,
    /// The parsed design.
    pub design: Design,
    /// Exact authored source material, including an embedded custom-material snapshot.
    /// `None` permits episode sampling for an ASC or native file without material context.
    pub authored_material: Option<ResolvedMaterial>,
    /// Whether the physical width was filled in memory for training rather than authored.
    pub physical_size_augmented: bool,
}

impl DesignEntry {
    /// Whether this record came from a native PSDD, independent of authored material fields.
    #[must_use]
    pub fn is_native(&self) -> bool {
        inputs::is_native(&self.filename)
    }
}

/// A record that was left out, and why.
#[derive(Clone, Debug)]
pub struct SkippedRecord {
    /// Library title.
    pub title: String,
    /// Reason, ready to log.
    pub reason: String,
}

/// One immutable corpus revision. Clones share both the source data and its derived index.
#[derive(Clone, Debug)]
pub struct DatasetSplit(Arc<DatasetRevision>);

#[derive(Debug)]
struct DatasetRevision {
    data: DatasetData,
    index: DatasetIndex,
}

/// Source data for an immutable corpus. The split exposes only a shared view.
#[derive(Clone, Debug)]
pub struct DatasetData {
    /// All loadable designs, in record order.
    pub entries: DesignEntries,
    shared_smoke_fixture: bool,
    /// Indices into entries of the train split.
    pub train: Vec<usize>,
    /// Indices into entries of the validation split.
    pub val: Vec<usize>,
    /// Indices into entries of the test split.
    pub test: Vec<usize>,
    /// For every input record, its index in entries, or None when it was skipped.
    pub by_record: Vec<Option<usize>>,
    /// Records that were left out.
    pub skipped: Vec<SkippedRecord>,
    /// Tier slots training batches are padded to, set by the largest loaded design.
    pub max_tiers: usize,
    /// Salt of the split hash.
    pub split_seed: u64,
}

/// Shared parsed entries in record order.
#[derive(Clone, Debug)]
pub struct DesignEntries(Arc<[DesignEntry]>);

impl From<Vec<DesignEntry>> for DesignEntries {
    fn from(entries: Vec<DesignEntry>) -> Self {
        Self(entries.into())
    }
}

impl Deref for DesignEntries {
    type Target = [DesignEntry];

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl<'a> IntoIterator for &'a DesignEntries {
    type Item = &'a DesignEntry;
    type IntoIter = std::slice::Iter<'a, DesignEntry>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

#[cfg(test)]
impl DatasetData {
    pub(crate) fn entries_mut(&mut self) -> &mut [DesignEntry] {
        Arc::make_mut(&mut self.entries.0)
    }
}

impl Deref for DatasetSplit {
    type Target = DatasetData;

    fn deref(&self) -> &Self::Target {
        &self.0.data
    }
}

/// FNV-1a over the salt and the entry id.
fn split_bucket(id: i64, salt: u64) -> u64 {
    let hash = crate::hash::fnv1a64(salt.to_le_bytes().into_iter().chain(id.to_le_bytes()));
    hash % 100
}

impl DatasetSplit {
    fn new(mut data: DatasetData, groups: &BTreeMap<i64, Vec<usize>>) -> Self {
        data.max_tiers = data
            .entries
            .iter()
            .map(|entry| entry.design.tiers.len())
            .max()
            .unwrap_or(1)
            .max(1);
        let index = DatasetIndex::new(&data, groups);
        Self(Arc::new(DatasetRevision { data, index }))
    }

    fn from_data(data: DatasetData) -> Self {
        let groups = group_entries(&data.entries);
        Self::new(data, &groups)
    }

    pub(crate) fn from_smoke_fixture(entry: DesignEntry) -> Self {
        Self::from_data(DatasetData {
            entries: vec![entry].into(),
            shared_smoke_fixture: true,
            train: vec![0],
            val: vec![0],
            test: vec![0],
            by_record: vec![Some(0)],
            skipped: Vec::new(),
            max_tiers: 1,
            split_seed: DEFAULT_SPLIT_SEED,
        })
    }

    #[cfg(test)]
    pub(crate) fn with_test_changes(&self, change: impl FnOnce(&mut DatasetData)) -> Self {
        let mut data = self.0.data.clone();
        change(&mut data);
        Self::from_data(data)
    }

    pub(crate) fn is_shared_smoke_fixture(&self) -> bool {
        self.0.index.shared_smoke_fixture
    }

    pub(crate) fn validate_training_families(&self) -> Result<(), String> {
        self.0.index.training_admission.clone()
    }

    pub(crate) fn family_by_entry(&self) -> &[i64] {
        &self.0.index.family_by_entry
    }

    pub(crate) fn entry_membership(&self, entry: usize) -> EntryMembership {
        self.0
            .index
            .membership
            .get(entry)
            .copied()
            .unwrap_or_default()
    }

    pub(crate) fn is_training_entry(&self, entry: usize) -> bool {
        matches!(
            self.entry_membership(entry),
            EntryMembership::Train | EntryMembership::SharedSmoke
        )
    }

    /// Narrow training to a subset of the original training entries, in caller order.
    pub(crate) fn with_training_entries(&self, entries: &[usize]) -> Result<Self, String> {
        self.validate_training_families()?;
        if entries == self.train {
            return Ok(self.clone());
        }
        let mut selected = BTreeSet::new();
        for &entry in entries {
            if !self.is_training_entry(entry) {
                return Err(format!(
                    "pipeline entry {entry} is not in the original training split"
                ));
            }
            if !selected.insert(entry) {
                return Err(format!("pipeline entry {entry} is selected more than once"));
            }
        }
        let mut data = self.0.data.clone();
        data.train = entries.to_vec();
        let index = DatasetIndex::from_families(
            &data,
            Arc::clone(&self.0.index.family_by_entry),
            self.0.index.family_count,
        );
        index.training_admission.clone()?;
        Ok(Self(Arc::new(DatasetRevision { data, index })))
    }

    pub(crate) fn is_holdout_entry(&self, entry: usize) -> bool {
        matches!(
            self.entry_membership(entry),
            EntryMembership::Validation | EntryMembership::Test | EntryMembership::SharedSmoke
        )
    }

    /// Parses the records and splits them deterministically, keeping connected designs together.
    ///
    /// Designs with more than `max_tiers_cap` tiers (at most [`MAX_TIERS_LIMIT`]) are skipped
    /// and listed in [`Self::skipped`].
    ///
    /// # Errors
    ///
    /// [`DatasetError::NoDesigns`] for an empty record list,
    /// [`DatasetError::NoLoadableDesigns`] when every record was rejected.
    pub fn from_records(
        records: &[DbDesignRecord],
        split_seed: u64,
        max_tiers_cap: usize,
    ) -> Result<Self, DatasetError> {
        if records.is_empty() {
            return Err(DatasetError::NoDesigns);
        }
        let cap = max_tiers_cap.clamp(1, MAX_TIERS_LIMIT);
        let mut entries = Vec::new();
        let mut by_record = Vec::with_capacity(records.len());
        let mut skipped = Vec::new();
        for record in records {
            match inputs::load_design_data(record, cap) {
                Ok(loaded) => {
                    by_record.push(Some(entries.len()));
                    entries.push(DesignEntry {
                        id: record.id,
                        title: record.title.clone(),
                        filename: record.filename.clone(),
                        design: loaded.design,
                        authored_material: loaded.authored_material,
                        physical_size_augmented: loaded.physical_size_augmented,
                    });
                }
                Err(reason) => {
                    by_record.push(None);
                    skipped.push(SkippedRecord {
                        title: record.title.clone(),
                        reason,
                    });
                }
            }
        }
        if entries.is_empty() {
            return Err(DatasetError::NoLoadableDesigns {
                skipped: skipped.len(),
                first_reason: skipped
                    .first()
                    .map(|s| format!("'{}': {}", s.title, s.reason))
                    .unwrap_or_default(),
            });
        }

        let groups = group_entries(&entries);
        let [train, val, test] = assign_splits(&groups, split_seed);
        Ok(Self::new(
            DatasetData {
                entries: entries.into(),
                shared_smoke_fixture: false,
                train,
                val,
                test,
                by_record,
                skipped,
                max_tiers: 1,
                split_seed,
            },
            &groups,
        ))
    }
}

fn group_entries(entries: &[DesignEntry]) -> BTreeMap<i64, Vec<usize>> {
    let keys: Vec<_> = entries
        .iter()
        .map(|e| normalized_geometry_key(&e.design))
        .collect();
    connected_design_groups(entries, &keys)
}

fn assign_splits(groups: &BTreeMap<i64, Vec<usize>>, split_seed: u64) -> [Vec<usize>; 3] {
    let group_count = groups.len();
    let mut group_counts = [0usize; 3];
    let mut assignments = Vec::with_capacity(group_count);
    for (&key, members) in groups {
        let bucket = split_bucket(key, split_seed);
        let target = if bucket < SPLIT_TRAIN_PERCENT {
            0
        } else if bucket < SPLIT_TRAIN_PERCENT + SPLIT_VAL_PERCENT {
            1
        } else {
            2
        };
        group_counts[target] += 1;
        assignments.push((target, members.as_slice()));
    }
    rebalance_splits(&mut assignments, &mut group_counts, group_count);
    let mut splits: [Vec<usize>; 3] = std::array::from_fn(|_| Vec::new());
    for (part, members) in assignments {
        splits[part].extend_from_slice(members);
    }
    for split in &mut splits {
        split.sort_unstable();
    }
    splits
}

/// Moves whole groups so training is never empty and, with three or more groups, each split
/// gets one. Held-out splits stay empty when there are too few independent groups.
fn rebalance_splits(
    assignments: &mut [(usize, &[usize])],
    group_counts: &mut [usize; 3],
    group_count: usize,
) {
    if group_counts[0] == 0 {
        let donor = (1..=2)
            .filter(|&part| group_counts[part] > 0)
            .max_by_key(|&part| group_counts[part]);
        if let Some(donor) = donor {
            let candidate = assignments
                .iter()
                .enumerate()
                .filter(|(_, (part, _))| *part == donor)
                .min_by_key(|(_, (_, members))| members.len())
                .map(|(index, _)| index)
                .expect("a donor split contains a group");
            assignments[candidate].0 = 0;
            group_counts[donor] -= 1;
            group_counts[0] += 1;
        }
    }
    if group_count >= 3 {
        for target in 0..3 {
            if group_counts[target] == 0 {
                let donor = (0..3)
                    .filter(|&part| group_counts[part] > 1)
                    .max_by_key(|&part| group_counts[part])
                    .expect("three groups leave one donor for each missing split");
                let candidate = assignments
                    .iter()
                    .enumerate()
                    .filter(|(_, (part, _))| *part == donor)
                    .min_by_key(|(_, (_, members))| members.len())
                    .map(|(index, _)| index)
                    .expect("a donor split contains a group");
                assignments[candidate].0 = target;
                group_counts[donor] -= 1;
                group_counts[target] += 1;
            }
        }
    }
}

#[cfg(test)]
thread_local! {
    static GROUPING_PASSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Transitive closure of shared entry ids and normalized geometry keys.
fn connected_design_groups(
    entries: &[DesignEntry],
    contents: &[Vec<u8>],
) -> BTreeMap<i64, Vec<usize>> {
    #[cfg(test)]
    GROUPING_PASSES.with(|passes| passes.set(passes.get() + 1));

    let mut parent: Vec<usize> = (0..entries.len()).collect();
    let mut sizes = vec![1usize; entries.len()];
    let mut by_id = BTreeMap::<i64, usize>::new();
    let mut by_content = BTreeMap::<&[u8], usize>::new();
    for (index, entry) in entries.iter().enumerate() {
        for previous in [
            by_id.insert(entry.id, index),
            by_content.insert(contents[index].as_slice(), index),
        ]
        .into_iter()
        .flatten()
        {
            union(&mut parent, &mut sizes, index, previous);
        }
    }
    let mut members = BTreeMap::<usize, Vec<usize>>::new();
    for index in 0..entries.len() {
        let root = find_root(&mut parent, index);
        members.entry(root).or_default().push(index);
    }
    members
        .into_values()
        .map(|indices| {
            let key = indices
                .iter()
                .map(|&i| entries[i].id)
                .min()
                .unwrap_or_default();
            (key, indices)
        })
        .collect()
}

const fn find_root(parent: &mut [usize], mut index: usize) -> usize {
    while parent[index] != index {
        parent[index] = parent[parent[index]];
        index = parent[index];
    }
    index
}

const fn union(parent: &mut [usize], sizes: &mut [usize], left: usize, right: usize) {
    let mut left_root = find_root(parent, left);
    let mut right_root = find_root(parent, right);
    if left_root != right_root {
        if sizes[left_root] < sizes[right_root] {
            std::mem::swap(&mut left_root, &mut right_root);
        }
        parent[right_root] = left_root;
        sizes[left_root] += sizes[right_root];
    }
}

#[path = "dataset_library.rs"]
mod library;
pub use library::{find_db_path, load_db_designs_from};

#[cfg(test)]
#[path = "dataset_index_tests.rs"]
mod index_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_split_hash_is_deterministic_and_salted() {
        assert_eq!(split_bucket(42, 0), split_bucket(42, 0));
        assert!(split_bucket(42, 0) < 100);
        assert_ne!(
            (0..50).map(|i| split_bucket(i, 0)).collect::<Vec<_>>(),
            (0..50).map(|i| split_bucket(i, 1)).collect::<Vec<_>>()
        );
    }

    #[test]
    fn normalized_content_connects_same_cut_across_ids_and_material_metadata() {
        let design = Design::concave_fixture();
        let mut duplicate = design.clone();
        duplicate.material.name = Some("Quartz".to_owned());
        let entries = vec![
            DesignEntry {
                id: 11,
                title: "first".into(),
                filename: "a.asc".into(),
                authored_material: None,
                physical_size_augmented: false,
                design,
            },
            DesignEntry {
                id: 99,
                title: "renamed".into(),
                filename: "b.asc".into(),
                authored_material: None,
                physical_size_augmented: false,
                design: duplicate,
            },
        ];
        let contents: Vec<_> = entries
            .iter()
            .map(|e| normalized_geometry_key(&e.design))
            .collect();
        let groups = connected_design_groups(&entries, &contents);
        assert_eq!(groups.len(), 1);
        assert_eq!(groups.values().next().unwrap(), &vec![0, 1]);
    }

    #[test]
    fn shared_entry_ids_connect_changed_attachments_transitively() {
        let design = Design::concave_fixture();
        let mut changed = design.clone();
        changed.tiers[0].angle_deg += 1.0;
        let entries = vec![
            DesignEntry {
                id: 7,
                title: "original".into(),
                filename: "a.asc".into(),
                authored_material: None,
                physical_size_augmented: false,
                design,
            },
            DesignEntry {
                id: 7,
                title: "attachment".into(),
                filename: "b.asc".into(),
                authored_material: None,
                physical_size_augmented: false,
                design: changed,
            },
        ];
        let contents: Vec<_> = entries
            .iter()
            .map(|e| normalized_geometry_key(&e.design))
            .collect();
        assert_ne!(contents[0], contents[1]);
        assert_eq!(connected_design_groups(&entries, &contents).len(), 1);
    }

    #[test]
    fn large_duplicate_and_alternating_id_geometry_chains_keep_canonical_members() {
        std::thread::Builder::new()
            .stack_size(128 * 1024)
            .spawn(check_family_chains)
            .unwrap()
            .join()
            .unwrap();
    }

    fn check_family_chains() {
        let template = DatasetSplit::fixture().entries[0].clone();
        let mut entries = vec![template; 32_768];
        let duplicates = vec![vec![42]; entries.len()];
        assert_eq!(
            connected_design_groups(&entries, &duplicates)[&-1],
            (0..entries.len()).collect::<Vec<_>>(),
        );

        let mut alternating = Vec::with_capacity(entries.len());
        for (index, entry) in entries.iter_mut().enumerate() {
            entry.id = i64::try_from(index / 2).unwrap() - 3;
            alternating.push(index.div_ceil(2).to_le_bytes().to_vec());
        }
        let families = connected_design_groups(&entries, &alternating);
        assert_eq!(families.len(), 1);
        assert_eq!(families[&-3], (0..entries.len()).collect::<Vec<_>>());
    }

    #[test]
    fn facet_index_order_and_signed_zero_do_not_change_geometry_identity() {
        let design = Design::concave_fixture();
        let mut reordered = design.clone();
        reordered.tiers[0].indices.reverse();
        reordered.tiers[0].angle_deg = -0.0;
        let mut zero = design;
        zero.tiers[0].angle_deg = 0.0;
        assert_eq!(
            normalized_geometry_key(&zero),
            normalized_geometry_key(&reordered)
        );
    }

    #[test]
    fn fixture_fills_every_split() {
        let f = DatasetSplit::fixture();
        assert_eq!((f.train.len(), f.val.len(), f.test.len()), (1, 1, 1));
        assert!(f.max_tiers >= 5);
    }

    #[test]
    fn empty_and_unparsable_records_are_rejected_loudly() {
        assert!(matches!(
            DatasetSplit::from_records(&[], 0, 32),
            Err(DatasetError::NoDesigns)
        ));
        let bad = DbDesignRecord {
            id: 1,
            title: "bad".into(),
            filename: "bad.asc".into(),
            asc_bytes: b"not an asc file".to_vec(),
        };
        assert!(matches!(
            DatasetSplit::from_records(&[bad], 0, 32),
            Err(DatasetError::NoLoadableDesigns { skipped: 1, .. })
        ));
    }
}
