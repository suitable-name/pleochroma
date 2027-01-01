//! The records stored beside a library entry: thumbnails, variants, cutting marks and the
//! design's lighting.

use super::{MAX_THUMBNAIL_BYTES, PNG_SIGNATURE, StoreError};
use pleochroma_vault::model::{
    cut_progress::CutProgressMark,
    design_lighting::DesignLighting,
    design_variant::{DesignVariant, NewVariant, VariantSummary},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// A cached PNG thumbnail with the stamp of what it was rendered from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Thumbnail {
    /// The PNG file bytes.
    pub png: Vec<u8>,
    /// Text the page chooses (a hash or generation of the design it drew); a thumbnail whose
    /// stamp differs from the design's current one is stale.
    pub stamp: String,
}

/// Refuses a thumbnail that is not a PNG or is too large to be worth the quota.
///
/// # Errors
///
/// `png` is empty, larger than [`MAX_THUMBNAIL_BYTES`], or lacks the PNG signature.
pub fn check_thumbnail(png: &[u8]) -> Result<(), StoreError> {
    if png.is_empty() {
        return Err(StoreError::invalid("the thumbnail is empty"));
    }
    if png.len() > MAX_THUMBNAIL_BYTES {
        return Err(StoreError::invalid(format!(
            "the thumbnail is {} bytes; the limit is {MAX_THUMBNAIL_BYTES}",
            png.len()
        )));
    }
    if !png.starts_with(&PNG_SIGNATURE) {
        return Err(StoreError::invalid("the thumbnail is not a PNG"));
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------
// Side data
// ---------------------------------------------------------------------------------------

/// A stored variant (the design text is kept here, the thumbnail beside it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VariantRecord {
    /// The variant's id (from the store's counter).
    pub variant_id: i64,
    /// The cutter's name.
    pub name: String,
    /// The variant this one was made from.
    pub parent_variant_id: Option<i64>,
    /// When it was made, Unix seconds.
    pub created_at: i64,
    /// The note, if any.
    pub note: Option<String>,
    /// The design as `.psdd` text.
    pub design_text: String,
}

impl VariantRecord {
    /// The record of `new` under `variant_id`, with the name and note trimmed.
    ///
    /// # Errors
    ///
    /// The trimmed name is empty, or the design text is.
    pub fn from_new(new: &NewVariant<'_>, variant_id: i64) -> Result<Self, StoreError> {
        let name = new.name.trim();
        if name.is_empty() {
            return Err(StoreError::invalid("a variant needs a name"));
        }
        if new.design_text.trim().is_empty() {
            return Err(StoreError::invalid("a variant needs the design text"));
        }
        Ok(Self {
            variant_id,
            name: name.to_owned(),
            parent_variant_id: new.parent_variant_id,
            created_at: new.created_at,
            note: clean_note(new.note),
            design_text: new.design_text.to_owned(),
        })
    }

    /// The list row of this record for `design_id`.
    #[must_use]
    pub fn summary(&self, design_id: &str) -> VariantSummary {
        VariantSummary {
            variant_id: self.variant_id,
            design_uuid: design_id.to_owned(),
            name: self.name.clone(),
            parent_variant_id: self.parent_variant_id,
            created_at: self.created_at,
            note: self.note.clone(),
        }
    }

    /// The variant with its design text.
    #[must_use]
    pub fn into_variant(self, design_id: &str) -> DesignVariant {
        DesignVariant {
            summary: VariantSummary {
                variant_id: self.variant_id,
                design_uuid: design_id.to_owned(),
                name: self.name,
                parent_variant_id: self.parent_variant_id,
                created_at: self.created_at,
                note: self.note,
            },
            design_text: self.design_text,
        }
    }
}

/// A note trimmed; blank means none.
#[must_use]
pub fn clean_note(note: Option<&str>) -> Option<String> {
    note.map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
}

/// The variant summaries in id order, a parent that is not in the list read as `None`
/// (the vault's rule for a variant whose parent was deleted).
#[must_use]
pub fn variant_summaries(design_id: &str, mut records: Vec<VariantRecord>) -> Vec<VariantSummary> {
    records.sort_by_key(|record| record.variant_id);
    let known: BTreeSet<i64> = records.iter().map(|record| record.variant_id).collect();
    records
        .iter()
        .map(|record| {
            let mut summary = record.summary(design_id);
            summary.parent_variant_id = summary
                .parent_variant_id
                .filter(|parent| known.contains(parent));
            summary
        })
        .collect()
}

/// One step marked done, as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MarkRecord {
    /// The tier (or concave tier) the step cuts.
    pub step_key: String,
    /// The fingerprint of the step's values when it was marked.
    pub step_signature: String,
    /// When it was marked, Unix seconds.
    pub done_at: i64,
}

impl From<&CutProgressMark> for MarkRecord {
    fn from(mark: &CutProgressMark) -> Self {
        Self {
            step_key: mark.step_key.clone(),
            step_signature: mark.step_signature.clone(),
            done_at: mark.done_at,
        }
    }
}

impl From<MarkRecord> for CutProgressMark {
    fn from(record: MarkRecord) -> Self {
        Self {
            step_key: record.step_key,
            step_signature: record.step_signature,
            done_at: record.done_at,
        }
    }
}

/// Marks a step done: replaces the mark with the same step key, else appends.
///
/// # Errors
///
/// The step key is blank.
pub fn apply_mark(marks: &mut Vec<MarkRecord>, mark: &CutProgressMark) -> Result<(), StoreError> {
    if mark.step_key.trim().is_empty() {
        return Err(StoreError::invalid("a step mark needs a step key"));
    }
    let record = MarkRecord::from(mark);
    match marks.iter_mut().find(|m| m.step_key == record.step_key) {
        Some(existing) => *existing = record,
        None => marks.push(record),
    }
    Ok(())
}

/// Removes the mark of `step_key`; `true` when there was one.
pub fn remove_mark(marks: &mut Vec<MarkRecord>, step_key: &str) -> bool {
    let before = marks.len();
    marks.retain(|m| m.step_key != step_key);
    marks.len() != before
}

/// A design's lighting choice, as stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LightingRecord {
    /// The preset the settings came from.
    pub preset_name: String,
    /// The settings text the page understands.
    pub settings_json: String,
    /// When it was stored, Unix seconds.
    pub updated_at: i64,
}

impl From<&DesignLighting> for LightingRecord {
    fn from(lighting: &DesignLighting) -> Self {
        Self {
            preset_name: lighting.preset_name.clone(),
            settings_json: lighting.settings_json.clone(),
            updated_at: lighting.updated_at,
        }
    }
}

impl From<LightingRecord> for DesignLighting {
    fn from(record: LightingRecord) -> Self {
        Self {
            preset_name: record.preset_name,
            settings_json: record.settings_json,
            updated_at: record.updated_at,
        }
    }
}
