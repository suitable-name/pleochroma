//! Stable recovery identity for the parsed, sampling-relevant corpus.
//!
//! Preserve the original Debug wire representation so adding reporting metadata cannot strand
//! an unchanged ASC run or its validation journal. Actual augmented sizes and authored-material
//! eligibility remain in this identity; changing either must refuse old episode/replay reuse.
//!
//! [`DatasetSplit::semantic_identity_fields`] is the field-level form recovery bundles store
//! beside it: explicit field names, no skip-reason text, and a named field per difference.

use std::{
    collections::BTreeMap,
    fmt::{self, Write as _},
};

use super::{DatasetSplit, DesignEntry};

/// Revision of [`DatasetSplit::semantic_identity_fields`]: bump it when a listed field changes
/// meaning (adding a field with a recorded legacy value does not need a bump).
pub const CORPUS_IDENTITY_REVISION: u32 = 2;

impl DatasetSplit {
    /// Exact legacy-shaped identity shared by recovery and completed evaluation journals.
    #[must_use]
    pub fn recovery_identity(&self) -> String {
        format!("{:?}", CorpusIdentity(self))
    }

    /// Field-level identity of historical revision-one recovery bundles.
    #[must_use]
    pub fn semantic_identity_fields(&self) -> BTreeMap<String, String> {
        let mut fields = self.common_identity_fields();
        for (index, entry) in self.entries.iter().enumerate() {
            let material = entry
                .authored_material
                .as_ref()
                .map_or_else(|| "none".to_owned(), debug_digest);
            fields.insert(
                format!("entries[{index}].design"),
                debug_digest(&entry.design),
            );
            fields.insert(format!("entries[{index}].authored_material"), material);
        }
        fields
    }

    /// Canonical field identities written by current recovery and evaluation.
    pub(crate) fn canonical_identity_fields(
        &self,
    ) -> Result<BTreeMap<String, String>, pleochroma_ai::env::EnvError> {
        use pleochroma_ai::env::recovery::{authored_design_identity, resolved_material_identity};

        let mut fields = self.common_identity_fields();
        for (index, entry) in self.entries.iter().enumerate() {
            let design = authored_design_identity(&entry.design)?;
            let material = entry
                .authored_material
                .as_ref()
                .map(resolved_material_identity)
                .transpose()?
                .unwrap_or_else(|| "none".to_owned());
            fields.insert(format!("entries[{index}].design"), design);
            fields.insert(format!("entries[{index}].authored_material"), material);
        }
        fields.insert(
            "family_by_entry".to_owned(),
            self.family_by_entry()
                .iter()
                .map(i64::to_string)
                .collect::<Vec<_>>()
                .join(","),
        );
        Ok(fields)
    }

    fn common_identity_fields(&self) -> BTreeMap<String, String> {
        let list = |indices: &[usize]| {
            indices
                .iter()
                .map(usize::to_string)
                .collect::<Vec<_>>()
                .join(",")
        };
        let records = self
            .by_record
            .iter()
            .map(|entry| entry.map_or_else(|| "-".to_owned(), |index| index.to_string()))
            .collect::<Vec<_>>()
            .join(",");
        let mut fields = BTreeMap::from([
            ("split_seed".to_owned(), self.split_seed.to_string()),
            ("max_tiers".to_owned(), self.max_tiers.to_string()),
            ("train".to_owned(), list(&self.train)),
            ("val".to_owned(), list(&self.val)),
            ("test".to_owned(), list(&self.test)),
            ("records".to_owned(), records),
            ("entries".to_owned(), self.entries.len().to_string()),
            ("skipped".to_owned(), self.skipped.len().to_string()),
        ]);
        for (index, skipped) in self.skipped.iter().enumerate() {
            fields.insert(format!("skipped[{index}].title"), skipped.title.clone());
        }
        for (index, entry) in self.entries.iter().enumerate() {
            let prefix = format!("entries[{index}]");
            fields.extend([
                (format!("{prefix}.id"), entry.id.to_string()),
                (format!("{prefix}.title"), entry.title.clone()),
                (format!("{prefix}.filename"), entry.filename.clone()),
            ]);
        }
        fields
    }
}

/// 64-bit FNV-1a over everything written to it, without keeping the text.
struct DigestWriter {
    hash: u64,
    bytes: usize,
}

impl fmt::Write for DigestWriter {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        for byte in text.bytes() {
            self.hash = crate::hash::fnv1a64_round(self.hash, byte);
        }
        self.bytes += text.len();
        Ok(())
    }
}

/// A compact, deterministic digest of `value`'s `Debug` text (the text the legacy identity
/// embeds in full): equal parsed values give equal digests.
fn debug_digest(value: &impl fmt::Debug) -> String {
    let mut digest = DigestWriter {
        hash: crate::hash::FNV1A64_BASIS,
        bytes: 0,
    };
    // The writer itself never fails; an error could only come from a faulty `Debug` impl, and
    // the partial digest then still differs from any complete one.
    let _ = write!(digest, "{value:?}");
    format!("fnv1a64:{:016x}:{}", digest.hash, digest.bytes)
}

struct CorpusIdentity<'a>(&'a DatasetSplit);

impl fmt::Debug for CorpusIdentity<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let split = self.0;
        f.debug_struct("DatasetSplit")
            .field("entries", &EntryIdentities(&split.entries))
            .field("train", &split.train)
            .field("val", &split.val)
            .field("test", &split.test)
            .field("by_record", &split.by_record)
            .field("skipped", &split.skipped)
            .field("max_tiers", &split.max_tiers)
            .field("split_seed", &split.split_seed)
            .finish()
    }
}

struct EntryIdentities<'a>(&'a [DesignEntry]);

impl fmt::Debug for EntryIdentities<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list()
            .entries(self.0.iter().map(EntryIdentity))
            .finish()
    }
}

struct EntryIdentity<'a>(&'a DesignEntry);

impl fmt::Debug for EntryIdentity<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let entry = self.0;
        // physical_size_augmented describes provenance only. The effective physical size is
        // already part of design; authored_material determines source-sampling eligibility.
        f.debug_struct("DesignEntry")
            .field("id", &entry.id)
            .field("title", &entry.title)
            .field("filename", &entry.filename)
            .field("design", &entry.design)
            .field("authored_material", &entry.authored_material)
            .finish()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corpus_identity_keeps_the_legacy_debug_wire_shape() {
        let split = DatasetSplit::fixture();
        let entry = &split.entries[0];
        // Spell out the layout without provenance rather than deriving it from the entry.
        let legacy_entry = format!(
            "DesignEntry {{ id: {:?}, title: {:?}, filename: {:?}, design: {:?}, authored_material: {:?} }}",
            entry.id, entry.title, entry.filename, entry.design, entry.authored_material,
        );
        let legacy_corpus = format!(
            "DatasetSplit {{ entries: [{legacy_entry}], train: {:?}, val: {:?}, test: {:?}, by_record: {:?}, skipped: {:?}, max_tiers: {:?}, split_seed: {:?} }}",
            split.train,
            split.val,
            split.test,
            split.by_record,
            split.skipped,
            split.max_tiers,
            split.split_seed,
        );
        assert_eq!(split.recovery_identity(), legacy_corpus);
    }

    #[test]
    fn reporting_provenance_does_not_change_identity_but_sampling_inputs_do() {
        let split = DatasetSplit::fixture();
        let identity = split.recovery_identity();
        let provenance = split.with_test_changes(|data| {
            data.entries_mut()[0].physical_size_augmented =
                !data.entries[0].physical_size_augmented;
        });
        assert_eq!(provenance.recovery_identity(), identity);
        let width = split.with_test_changes(|data| {
            let design = &mut data.entries_mut()[0].design;
            design.girdle_diameter_mm = Some(design.girdle_diameter_mm.unwrap_or(7.0) + 1.0);
        });
        assert_ne!(width.recovery_identity(), identity);
        let material = split.with_test_changes(|data| {
            let entry = &mut data.entries_mut()[0];
            entry.authored_material =
                Some(pleochroma_ai::env::design_source_material(&entry.design));
        });
        assert_ne!(material.recovery_identity(), identity);
    }

    #[test]
    fn semantic_identity_ignores_skip_text_and_provenance_but_names_changed_inputs() {
        let split = DatasetSplit::fixture().with_test_changes(|data| {
            data.by_record.push(None);
            data.skipped.push(crate::dataset::SkippedRecord {
                title: "Broken attachment".to_owned(),
                reason: ".asc parse error: line 3".to_owned(),
            });
        });
        let fields = split.semantic_identity_fields();
        let legacy = split.recovery_identity();
        let split = split.with_test_changes(|data| {
            data.skipped[0].reason = "unsupported design representation: reworded".to_owned();
            data.entries_mut()[0].physical_size_augmented =
                !data.entries[0].physical_size_augmented;
        });
        assert_eq!(split.semantic_identity_fields(), fields);
        assert_ne!(
            split.recovery_identity(),
            legacy,
            "the legacy form embeds the reason text"
        );

        let changed = split
            .with_test_changes(|data| {
                let design = &mut data.entries_mut()[0].design;
                design.girdle_diameter_mm = Some(design.girdle_diameter_mm.unwrap_or(7.0) + 1.0);
            })
            .semantic_identity_fields();
        assert_ne!(changed["entries[0].design"], fields["entries[0].design"]);
        assert_eq!(changed["entries[0].title"], fields["entries[0].title"]);
        assert_eq!(changed["entries[0].authored_material"], "none");
        assert_eq!(changed["records"], "0,-");
    }
}
