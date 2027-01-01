//! The pure half of the browser design library: records, keys, error classes, the import plan.
//!
//! Nothing here touches the DOM, so it is tested natively: only the vault's `model` and `local`
//! types (`default-features = false`), `serde` and `std`. The page's `storage::library` moves
//! the records in and out of `IndexedDB`.
//!
//! # Identity
//!
//! An entry is keyed by its design id: the file's `[meta] id` when it has one, else the
//! name-based UUID of its url ([`catalogue_design_uuid`]), like the desktop's side tables. The
//! entry's `url` is `local://<file name>`; two names that differ only in letter case or in the
//! Unicode form of an accent are one name ([`LocalNames`]).
//!
//! # Importing the same name again
//!
//! [`plan_import`] settles a parsed file against the entry that holds its design with the
//! vault's `reconcile_import`: the same design replaces the entry (a field the owner edited by
//! hand keeps its value, see [`LibraryEntry::hand_edits`]), another design under a taken name is
//! stored beside the first under a numbered name.
//!
//! [`LibraryEntry`] is the summary record: [`DiagramListItem`] plus the light
//! `FacetingDiagramDetail`, tags and planner mark. Attachment bytes are a separate record
//! ([`StoredFiles`]), never part of a listing. The Rough Planner's measurement cache is a
//! side record ([`PlannerMeasureRecord`]).

use pleochroma_cut_core::rough_plan::measure::DesignMeasure;
use pleochroma_vault::{
    local::{primary_design_attachment, search::SearchRecord},
    model::{
        FieldSet,
        design_key::{catalogue_design_uuid, normalize_design_uuid},
        detail::FacetingDiagramDetail,
        entry::{DiagramListItem, FacetingDiagramEntry, FullDiagramRecord},
        file::AttachedFile,
        solid_extents::SOLID_EXTENTS_VERSION,
    },
};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeSet, fmt};

#[cfg(test)]
use pleochroma_vault::model::{
    cut_progress::CutProgressMark, design_lighting::DesignLighting, design_variant::NewVariant,
};

mod import;
mod side_records;
pub use import::{ImportPlan, LocalNames, StoreImport, plan_import, plan_import_among};
pub use side_records::{
    LightingRecord, MarkRecord, Thumbnail, VariantRecord, apply_mark, check_thumbnail, clean_note,
    remove_mark, variant_summaries,
};

/// The url scheme of every design the library holds (`local://<file name>`).
const LOCAL_URL_PREFIX: &str = "local://";

/// The version of the JSON shapes in this file.
///
/// A record carries it so a later build can migrate an older shape instead of failing to
/// read it.
pub const RECORD_VERSION: u32 = 1;

/// The largest thumbnail PNG the store accepts, in bytes.
pub const MAX_THUMBNAIL_BYTES: usize = 256 * 1024;

/// The first eight bytes of every PNG file.
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// The share of the quota at which [`StorageEstimate::is_nearly_full`] turns true.
const NEARLY_FULL_FRACTION: f64 = 0.9;

// ---------------------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------------------

/// Why a store call failed, in the classes a screen words differently.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StoreErrorKind {
    /// `IndexedDB` is missing, blocked or not allowed to write (private browsing in some
    /// browsers, site data blocked, an open that stays blocked).
    Unavailable,
    /// The browser refused the write for lack of space (`QuotaExceededError`).
    Quota,
    /// The caller's input was refused before anything was written (bad id, empty name).
    Invalid,
    /// A stored record could not be read back in the shape this build expects.
    Corrupt,
    /// Any other failure; the message says which.
    Other,
}

/// A failed store call: a class for the screen and the text for the log.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoreError {
    /// The class.
    pub kind: StoreErrorKind,
    /// The browser's or this module's message.
    pub message: String,
}

impl StoreError {
    /// An error of `kind` with `message`.
    #[must_use]
    pub fn new(kind: StoreErrorKind, message: impl Into<String>) -> Self {
        Self {
            kind,
            message: message.into(),
        }
    }

    /// An [`StoreErrorKind::Invalid`] error.
    #[must_use]
    pub fn invalid(message: impl Into<String>) -> Self {
        Self::new(StoreErrorKind::Invalid, message)
    }

    /// A [`StoreErrorKind::Corrupt`] error.
    #[must_use]
    pub fn corrupt(message: impl Into<String>) -> Self {
        Self::new(StoreErrorKind::Corrupt, message)
    }

    /// The error a browser failure text stands for, classified by [`classify_error_text`].
    #[must_use]
    pub fn from_text(text: impl Into<String>) -> Self {
        let message = text.into();
        Self {
            kind: classify_error_text(&message),
            message,
        }
    }

    /// Whether the browser refused for lack of space.
    #[must_use]
    pub fn is_quota(&self) -> bool {
        self.kind == StoreErrorKind::Quota
    }

    /// One plain sentence for the user; the message stays for the log.
    #[must_use]
    pub fn user_text(&self) -> String {
        match self.kind {
            StoreErrorKind::Unavailable => {
                "This browser does not let the page keep a library (private browsing or blocked site data). Your open design is not affected.".to_owned()
            }
            StoreErrorKind::Quota => {
                "The browser's storage for this site is full. Delete designs from the library or free space; your open design is not affected.".to_owned()
            }
            StoreErrorKind::Invalid => self.message.clone(),
            StoreErrorKind::Corrupt | StoreErrorKind::Other => {
                format!("The library could not be read or written: {}", self.message)
            }
        }
    }
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl From<String> for StoreError {
    fn from(text: String) -> Self {
        Self::from_text(text)
    }
}

/// The class of a failure text.
///
/// The browser layer words a `DOMException` as `"<Name>: <message>"`, so the exception name
/// decides: `QuotaExceededError` is [`StoreErrorKind::Quota`]; a missing `IndexedDB`, a
/// `SecurityError`, an `InvalidStateError` (Firefox's private-mode refusal), an
/// `UnknownError`, a `VersionError` or a blocked open is [`StoreErrorKind::Unavailable`].
#[must_use]
pub fn classify_error_text(text: &str) -> StoreErrorKind {
    let lower = text.to_ascii_lowercase();
    if lower.contains("quota") {
        return StoreErrorKind::Quota;
    }
    let unavailable = [
        "indexeddb is unavailable",
        "no window",
        "securityerror",
        "invalidstateerror",
        "unknownerror",
        "versionerror",
        "blocked",
        "notallowederror",
    ];
    if unavailable.iter().any(|needle| lower.contains(needle)) {
        return StoreErrorKind::Unavailable;
    }
    StoreErrorKind::Other
}

// ---------------------------------------------------------------------------------------
// Keys
// ---------------------------------------------------------------------------------------

/// The canonical design id of `text`, or an [`StoreErrorKind::Invalid`] error.
///
/// # Errors
///
/// `text` is not an `8-4-4-4-12` hexadecimal UUID.
pub fn require_design_id(text: &str) -> Result<String, StoreError> {
    normalize_design_uuid(text)
        .ok_or_else(|| StoreError::invalid(format!("'{text}' is not a design id")))
}

/// The design id an entry with `url` gets: the file's own `[meta] id` when it has a valid
/// one, else the deterministic UUID of the url.
#[must_use]
pub fn design_id_for(url: &str, meta_id: Option<&str>) -> String {
    meta_id
        .and_then(normalize_design_uuid)
        .unwrap_or_else(|| catalogue_design_uuid(url))
}

/// The url every file imported under `file_name` is stored under (the desktop rule).
#[must_use]
pub fn local_url(file_name: &str) -> String {
    format!("{LOCAL_URL_PREFIX}{file_name}")
}

/// The file name of a library url (`local://round.asc` gives `round.asc`); a url without the
/// scheme is its own name.
#[must_use]
pub fn local_file_name(url: &str) -> &str {
    url.strip_prefix(LOCAL_URL_PREFIX).unwrap_or(url)
}

/// What a side-data record holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SideKind {
    /// One saved variant (one record per variant).
    Variant,
    /// The steps marked done (one record per design).
    CutProgress,
    /// The design's own lighting choice (one record per design).
    Lighting,
    /// The design's cached Rough Planner measurement (one record per design).
    PlannerMeasure,
}

impl SideKind {
    /// The kind's name inside a key.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Variant => "variant",
            Self::CutProgress => "cut",
            Self::Lighting => "lighting",
            Self::PlannerMeasure => "planner",
        }
    }
}

/// The key of a side-data record: `<design id>/<kind>[/<sub, 20 digits>]`.
///
/// The padded `sub` keeps variants in id order under `IndexedDB`'s string ordering.
#[must_use]
pub fn side_key(design_id: &str, kind: SideKind, sub: Option<i64>) -> String {
    sub.map_or_else(
        || format!("{design_id}/{}", kind.name()),
        |sub| format!("{design_id}/{}/{sub:020}", kind.name()),
    )
}

/// The key of a variant's thumbnail in the thumbnail store.
#[must_use]
pub fn variant_thumbnail_key(design_id: &str, variant_id: i64) -> String {
    side_key(design_id, SideKind::Variant, Some(variant_id))
}

/// `[lower, upper)` such that every key starting with `prefix` is in the range and nothing
/// else is; `prefix` must end with `/`.
///
/// The upper bound is the prefix with its `/` replaced by the next character, `0`.
#[must_use]
pub fn prefix_bounds(prefix: &str) -> (String, String) {
    let stem = prefix.strip_suffix('/').unwrap_or(prefix);
    (format!("{stem}/"), format!("{stem}0"))
}

/// The bounds of every side-data key (and variant thumbnail key) of `design_id`.
#[must_use]
pub fn design_prefix_bounds(design_id: &str) -> (String, String) {
    prefix_bounds(&format!("{design_id}/"))
}

/// The bounds of every variant key of `design_id`.
#[must_use]
pub fn variant_prefix_bounds(design_id: &str) -> (String, String) {
    prefix_bounds(&format!("{design_id}/{}/", SideKind::Variant.name()))
}

// ---------------------------------------------------------------------------------------
// Entries
// ---------------------------------------------------------------------------------------

/// One library entry: what a listing, the search and the detail pane read.
///
/// `item.id` is a number from the store's own counter (stable for the life of the entry;
/// `0` before the first write). The web identity is [`Self::design_id`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryEntry {
    /// The record shape version, [`RECORD_VERSION`].
    pub version: u32,
    /// The key of the entry and of all its side data.
    pub design_id: String,
    /// The display row. Its `ignored` field is the ignored mark.
    pub item: DiagramListItem,
    /// The detail row without bytes: ratios, designer, concave counts, the angle table. Its
    /// `attached_files` is empty and its `diagram_image_data` is `None`: the diagram image's
    /// bytes are an attachment row (an [`AttachedFile`] named `diagram_image_name`), see
    /// [`StoredFiles`].
    pub detail: FacetingDiagramDetail,
    /// The flat tags, trimmed, de-duplicated and sorted.
    pub tags: Vec<String>,
    /// The design is excluded from the Rough Planner's candidate set.
    pub planner_excluded: bool,
    /// When the entry was first stored, milliseconds since the Unix epoch.
    pub added_ms: f64,
    /// When the entry was last written, milliseconds since the Unix epoch.
    pub updated_ms: f64,
    /// The name of the attachment that is the design file, if the import had one.
    pub design_file: Option<String>,
    /// The fields the owner edited by hand (the title, the designer, the shape, ...). A
    /// re-import of the design keeps their values. An entry stored before this field existed
    /// reads as empty.
    #[serde(default)]
    pub hand_edits: FieldSet,
    /// The fields the file imported last supplied a value for. A re-import whose file no longer
    /// has one of them clears it, unless the owner edited it by hand. An entry stored before
    /// this field existed reads as empty.
    #[serde(default)]
    pub file_fields: FieldSet,
}

impl LibraryEntry {
    /// Whether the entry is one of the user's own imports (`local://` url).
    #[must_use]
    pub fn is_local(&self) -> bool {
        self.item.url.starts_with(LOCAL_URL_PREFIX)
    }

    /// The full vault record of this entry with `attachments` attached.
    ///
    /// It is what the vault's `reconcile_import` compares a fresh parse against.
    #[must_use]
    pub fn full_record(&self, attachments: Vec<AttachedFile>) -> FullDiagramRecord {
        let detail = &self.detail;
        FullDiagramRecord {
            entry_id: self.item.id,
            title: self.item.title.clone(),
            url: self.item.url.clone(),
            design_id: self.item.design_id.clone(),
            page_url: detail.page_url.clone(),
            diagram_image_name: detail.diagram_image_name.clone(),
            diagram_image_data: detail.diagram_image_data.clone(),
            competition_diagram: detail.competition_diagram.clone(),
            lw_ratio: detail.lw_ratio.clone(),
            refractive_index: detail.refractive_index.clone(),
            index_gear: detail.index_gear.clone(),
            volume: detail.volume.clone(),
            facets_count: detail.facets_count.clone(),
            shape: detail.shape.clone(),
            designer_info: detail.designer_info.clone(),
            hw_ratio: detail.hw_ratio.clone(),
            tw_ratio: detail.tw_ratio.clone(),
            uw_ratio: detail.uw_ratio.clone(),
            pw_ratio: detail.pw_ratio.clone(),
            cw_ratio: detail.cw_ratio.clone(),
            symmetry_order: detail.symmetry_order.clone(),
            mirror_symmetry: detail.mirror_symmetry,
            designer: detail.designer.clone(),
            source_citation: detail.source_citation.clone(),
            pdf_file: detail.pdf_file.clone(),
            gem_file: detail.gem_file.clone(),
            shape_category: detail.shape_category.clone(),
            angle_settings: detail.angle_settings_table.clone(),
            attached_files: attachments,
            frosting: Vec::new(),
            hand_edits: self.hand_edits,
            file_fields: self.file_fields,
        }
    }

    /// The record the vault's pure search reads (`pleochroma_vault::local::search`).
    ///
    /// Built from the stored entry and detail rows, the ignored mark, the tags (matched by
    /// name) and the timestamps in Unix seconds. `search` borrows a slice of these, so the
    /// page maps its listing once per change, not per keystroke.
    #[must_use]
    pub fn search_record(&self) -> SearchRecord {
        let entry = FacetingDiagramEntry {
            title: self.item.title.clone(),
            url: self.item.url.clone(),
            design_id: self.item.design_id.clone().unwrap_or_default(),
        };
        SearchRecord::from_parts(self.item.id, &entry, &self.detail)
            .with_ignored(self.item.ignored)
            .with_tags(&self.tags)
            .with_timestamps(
                Some(ms_to_unix_seconds(self.added_ms)),
                Some(ms_to_unix_seconds(self.updated_ms)),
            )
    }

    /// Rebuilds [`Self::item`] from the title, url and detail, keeping the id and the
    /// ignored mark. Call it after editing `detail` or the title.
    pub fn refresh_item(&mut self) {
        let keep_id = self.item.id;
        let keep_ignored = self.item.ignored;
        let title = std::mem::take(&mut self.item.title);
        let url = std::mem::take(&mut self.item.url);
        let design_id = self.item.design_id.take();
        self.item = list_item(keep_id, title, url, design_id, &self.detail, keep_ignored);
    }
}

/// Unix seconds of a `Date.now()` value (milliseconds); negative or non-finite reads as `0`.
#[must_use]
pub fn ms_to_unix_seconds(ms: f64) -> i64 {
    if ms.is_finite() && ms > 0.0 {
        pleochroma::cast::f64_to_i64((ms / 1000.0).floor())
    } else {
        0
    }
}

/// The display row of a detail.
fn list_item(
    id: i64,
    title: String,
    url: String,
    design_id: Option<String>,
    detail: &FacetingDiagramDetail,
    ignored: bool,
) -> DiagramListItem {
    DiagramListItem {
        id,
        title,
        url,
        design_id,
        shape: detail.shape.clone(),
        index_gear: detail.index_gear.clone(),
        facets_count: detail.facets_count.clone(),
        designer_info: detail.designer_info.clone(),
        lw_ratio: detail.lw_ratio.clone(),
        refractive_index: detail.refractive_index.clone(),
        volume: detail.volume.clone(),
        competition_diagram: detail.competition_diagram.clone(),
        ignored,
        updated_at: None,
        concave_tiers: 0,
    }
}

/// Tags trimmed, empty ones dropped, de-duplicated and sorted.
#[must_use]
pub fn normalize_tags<I, S>(tags: I) -> Vec<String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    tags.into_iter()
        .map(|tag| tag.as_ref().trim().to_owned())
        .filter(|tag| !tag.is_empty())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The attachments of an entry: the bytes beside a summary record.
pub type StoredFiles = Vec<AttachedFile>;

/// The attachment that is the design file (the vault's rule: a native design first, then
/// `.asc`, `.gem`, `.gcs`).
#[must_use]
pub fn design_attachment(files: &[AttachedFile]) -> Option<&AttachedFile> {
    primary_design_attachment(files)
}

/// A design's cached Rough Planner measurement, stored as a side record (`<design id>/planner`).
#[derive(Serialize, Deserialize, Debug, Clone, PartialEq)]
pub struct PlannerMeasureRecord {
    /// The measuring rule version the measure came from (`SOLID_EXTENTS_VERSION`).
    pub rule_version: u32,
    /// The entry's `updated_ms` when the design was measured.
    pub entry_updated_ms: f64,
    /// The measured extents and convex hull.
    pub measure: DesignMeasure,
}

/// Whether `record` still describes `entry`: it came from the current measuring rule and the
/// entry has not been edited since (`updated_ms` changes on every entry edit).
#[must_use]
pub fn measure_is_current(record: &PlannerMeasureRecord, entry: &LibraryEntry) -> bool {
    stamp_is_current(record.rule_version, record.entry_updated_ms, entry)
}

/// The rule of [`measure_is_current`] on a measurement's stamp alone: the measuring rule
/// `rule_version` and the entry's `updated_ms` when the design was measured.
#[must_use]
pub fn stamp_is_current(rule_version: u32, entry_updated_ms: f64, entry: &LibraryEntry) -> bool {
    rule_version == SOLID_EXTENTS_VERSION && entry_updated_ms == entry.updated_ms
}

// ---------------------------------------------------------------------------------------
// Storage estimate
// ---------------------------------------------------------------------------------------

/// What `navigator.storage.estimate()` reported.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StorageEstimate {
    /// Bytes this origin uses.
    pub usage_bytes: f64,
    /// Bytes the browser lets this origin use (an estimate; browsers round it).
    pub quota_bytes: f64,
}

impl StorageEstimate {
    /// The used share of the quota, `0.0` while the quota is unknown.
    #[must_use]
    pub fn fraction_used(&self) -> f64 {
        if self.quota_bytes > 0.0 {
            (self.usage_bytes / self.quota_bytes).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }

    /// Whether the origin uses at least nine tenths of its quota.
    #[must_use]
    pub fn is_nearly_full(&self) -> bool {
        self.fraction_used() >= NEARLY_FULL_FRACTION
    }

    /// The bytes still free.
    #[must_use]
    pub fn bytes_free(&self) -> f64 {
        (self.quota_bytes - self.usage_bytes).max(0.0)
    }
}

#[cfg(test)]
mod tests;
