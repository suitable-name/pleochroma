//! Pure key and format helpers for the page's browser storage layers.
//!
//! No `web-sys`, so they compile and test on a native host (the page's `storage` module
//! calls them from the wasm-only side).
//!
//! Every key is `pleochroma.<name>.v<version>`. The version is part of the key, so a
//! changed format starts from an empty slot instead of misreading an old entry.
//!
//! # Cutting marks
//!
//! The marks blob of Cutting Mode is filed under one stone key ([`marks_key`]). The stone
//! key of a design is [`mark_keys`]: `id-<design id>` when the design has an id (every open
//! design gets a UUID at open), else `sha-<SHA-256 of the design's native text>`. This is
//! the rule of the Android app (`pleochroma-mobile-core`, `cutting/key.rs`), so a design
//! hashes to the same name on both. A design that gets its id after marks were saved under
//! its text hash still finds them: the text-hash key is the legacy stem
//! ([`MarkKeys::legacy`]). The blob is [`StoredMarks`].
//! The marks live in this browser only: nothing leaves it, and another browser or a
//! cleared site starts without them.
//!
//! # Tutorials
//!
//! Two small `localStorage` entries belong to the tutorial runner: the lessons the reader has
//! finished ([`TutorialMarks`], key [`tutorials_key`]) and the place in the running lesson
//! ([`GuidePlace`], key [`guide_place_key`]). Both keep ids only, never lesson text, so a
//! reworded lesson keeps its mark.

use pleochroma_cut_core::{
    Design,
    native::{CompatColorMemo, DesignExtras, design_to_file_remembering},
};
use pleochroma_formats::native::design as design_file;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// The prefix every key this app writes starts with.
pub const PREFIX: &str = "pleochroma.";
/// The `<name>` of the per-stone cutting-mark blobs (`storage::marks`).
pub const MARKS_NAME: &str = "marks";
/// The format version of a marks blob.
pub const MARKS_VERSION: u32 = 1;
/// The `<name>` of the per-adapter GPU admission records (`storage::admission`).
pub const ADMISSION_NAME: &str = "admission";
/// The format version of an admission record.
pub const ADMISSION_VERSION: u32 = 1;
/// The longest sanitized `<segment>` a caller-supplied key part may contribute, so a
/// long adapter description cannot grow a key without bound.
pub const MAX_SEGMENT_CHARS: usize = 96;

/// `pleochroma.<name>.v<version>`.
#[must_use]
pub fn local_key(name: &str, version: u32) -> String {
    format!("{PREFIX}{name}.v{version}")
}

/// A caller-supplied string made safe as one key segment.
///
/// ASCII letters and digits are lower-cased, `-` and `_` kept, every other character (dots
/// included, so a segment can never forge the `.v<version>` suffix) becomes `_`; at most
/// [`MAX_SEGMENT_CHARS`] characters. The empty string becomes `_`.
#[must_use]
pub fn sanitize_segment(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .take(MAX_SEGMENT_CHARS)
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else if c == '-' || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if cleaned.is_empty() {
        "_".to_string()
    } else {
        cleaned
    }
}

/// `pleochroma.marks.<stone>.v1`: the cutting-mark blob of one stone.
#[must_use]
pub fn marks_key(stone: &str) -> String {
    local_key(
        &format!("{MARKS_NAME}.{}", sanitize_segment(stone)),
        MARKS_VERSION,
    )
}

/// `pleochroma.admission.<adapter>.v1`: the GPU admission record of one adapter.
#[must_use]
pub fn admission_key(adapter: &str) -> String {
    local_key(
        &format!("{ADMISSION_NAME}.{}", sanitize_segment(adapter)),
        ADMISSION_VERSION,
    )
}

/// Normalizes `adapter_or_key` into a full admission storage key: a value that already begins
/// with [`PREFIX`] is returned unchanged, anything else is an adapter name for
/// [`admission_key`].
#[must_use]
pub fn resolve_admission_key(adapter_or_key: &str) -> String {
    if adapter_or_key.starts_with(PREFIX) {
        adapter_or_key.to_owned()
    } else {
        admission_key(adapter_or_key)
    }
}

/// Whether `key` is one this app wrote (starts with [`PREFIX`]).
#[must_use]
pub fn is_app_key(key: &str) -> bool {
    key.starts_with(PREFIX)
}

/// The stone key a design whose text cannot be written is filed under. Every such design
/// shares it, so it is never something to adopt marks from or to delete on behalf of one
/// of them.
pub const UNREADABLE_TEXT_KEY: &str = "sha-unreadable";
/// The `version` written into every [`StoredMarks`] blob.
pub const STORED_MARKS_VERSION: u32 = 1;

/// The cutting marks of one design as stored: step key (or index key) to the fingerprint
/// of the step's cutting values at the moment it was marked.
///
/// The same shape as the Android app's progress file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredMarks {
    /// [`STORED_MARKS_VERSION`] when written; 0 when the field was missing.
    #[serde(default)]
    pub version: u32,
    /// Step key (or index key) to the step fingerprint it was marked at.
    #[serde(default)]
    pub marks: BTreeMap<String, String>,
}

impl StoredMarks {
    /// The blob that stores `marks`.
    #[must_use]
    pub const fn new(marks: BTreeMap<String, String>) -> Self {
        Self {
            version: STORED_MARKS_VERSION,
            marks,
        }
    }
}

/// The two stone keys of a design's cutting marks. See the module docs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkKeys {
    /// The stone key the marks are stored under now.
    pub primary: String,
    /// The stone key the marks had before the design got an id, when [`Self::primary`] is
    /// an id key. Read when the primary slot is empty; removed together with the primary
    /// by a reset.
    pub legacy: Option<String>,
}

impl MarkKeys {
    /// Every stone key a blob of this design can sit under, the current one first. The
    /// shared key of an unwritable design is left out.
    #[must_use]
    pub fn into_stems(self) -> Vec<String> {
        let mut stems = vec![self.primary];
        stems.extend(self.legacy);
        stems.retain(|stem| stem != UNREADABLE_TEXT_KEY);
        stems
    }
}

/// The stone keys of `design`, whose `[meta]` id is `id` (empty when it has none).
///
/// The text hashed is the design's native text without metadata, so the marks of an
/// unsaved design belong to exactly this design and are gone after any edit (an undo
/// brings them back). `compat_color` is the memo of whoever holds the design.
#[must_use]
pub fn mark_keys(id: &str, design: &Design, compat_color: &CompatColorMemo) -> MarkKeys {
    mark_keys_from_text(id, native_text(design, compat_color).as_deref())
}

/// [`mark_keys`] over the design's already written native `text` (`None` when it could not
/// be written). The pure core of the rule.
#[must_use]
pub fn mark_keys_from_text(id: &str, text: Option<&str>) -> MarkKeys {
    let text_key = text.map_or_else(
        || UNREADABLE_TEXT_KEY.to_owned(),
        |text| format!("sha-{}", sha256_hex(text.as_bytes())),
    );
    let id = sanitize_id(id);
    if id.is_empty() {
        MarkKeys {
            primary: text_key,
            legacy: None,
        }
    } else {
        MarkKeys {
            primary: format!("id-{id}"),
            // The shared key of an unwritable design belongs to no design in particular:
            // binding to it would adopt the marks of another design.
            legacy: (text_key != UNREADABLE_TEXT_KEY).then_some(text_key),
        }
    }
}

/// The native design text without metadata, the text [`mark_keys`] hashes; `None` when it
/// cannot be written.
#[must_use]
pub fn native_text(design: &Design, compat_color: &CompatColorMemo) -> Option<String> {
    let extras = DesignExtras::default();
    let file = design_to_file_remembering(design, None, &extras, compat_color);
    design_file::to_string(&file).ok()
}

/// `id` reduced to the characters of a UUID in lower case, so it is safe as a key segment
/// and the same id always reads as the same key.
#[must_use]
pub fn sanitize_id(id: &str) -> String {
    id.trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// SHA-256 of `data` as 64 lowercase hexadecimal digits.
#[must_use]
pub fn sha256_hex(data: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;

    Sha256::digest(data)
        .iter()
        .fold(String::with_capacity(64), |mut hex, byte| {
            let _ = write!(hex, "{byte:02x}");
            hex
        })
}

/// The `<name>` of the finished-lessons entry (`editor::tutorials`).
pub const TUTORIALS_NAME: &str = "tutorials";
/// The format version of the finished-lessons entry.
pub const TUTORIALS_VERSION: u32 = 1;
/// The `<name>` of the running lesson's place (`editor::guide`).
pub const GUIDE_PLACE_NAME: &str = "guide";
/// The format version of the running lesson's place. Version 1 entries are converted by
/// [`GuidePlace::from_legacy`].
pub const GUIDE_PLACE_VERSION: u32 = 2;
/// The most finished lessons one browser remembers. Far above the built-in lesson count; the
/// rest is room for lessons built from library designs.
pub const MAX_TUTORIAL_MARKS: usize = 512;

/// `pleochroma.tutorials.v1`: the lessons the reader has finished.
#[must_use]
pub fn tutorials_key() -> String {
    local_key(TUTORIALS_NAME, TUTORIALS_VERSION)
}

/// `pleochroma.guide.v2`: where the reader is in the running lesson.
#[must_use]
pub fn guide_place_key() -> String {
    local_key(GUIDE_PLACE_NAME, GUIDE_PLACE_VERSION)
}

/// The lessons the reader has finished, as stored: a set of lesson ids.
///
/// The tutorial browser shows a "Done" mark on each of them. An entry that is not a lesson id
/// is dropped when the blob is read, and a full blob (see [`MAX_TUTORIAL_MARKS`]) refuses new
/// ids rather than forgetting old ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TutorialMarks {
    /// [`TUTORIALS_VERSION`] when written; 0 when the field was missing.
    #[serde(default)]
    pub version: u32,
    /// The ids of the finished lessons.
    #[serde(default)]
    pub done: BTreeSet<String>,
}

impl TutorialMarks {
    /// Parses a stored blob and repairs it (see [`Self::sanitized`]).
    ///
    /// # Errors
    ///
    /// The JSON parser's message (the caller discards the stored entry).
    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str::<Self>(text)
            .map(Self::sanitized)
            .map_err(|e| e.to_string())
    }

    /// The JSON to store.
    ///
    /// # Errors
    ///
    /// The serializer's message (in practice unreachable for these types).
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    /// `self` with only valid lesson ids, at most [`MAX_TUTORIAL_MARKS`] of them, and the
    /// current version.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        self.done
            .retain(|id| pleochroma_editor::guide::is_valid_guide_id(id));
        while self.done.len() > MAX_TUTORIAL_MARKS {
            self.done.pop_last();
        }
        self.version = TUTORIALS_VERSION;
        self
    }

    /// Notes that lesson `id` was finished. Returns whether that changed anything: `false` for
    /// an id seen before, an id that is not a lesson id, and any id once the blob is full.
    pub fn record(&mut self, id: &str) -> bool {
        if !pleochroma_editor::guide::is_valid_guide_id(id) || self.done.len() >= MAX_TUTORIAL_MARKS
        {
            return false;
        }
        self.version = TUTORIALS_VERSION;
        self.done.insert(id.to_owned())
    }

    /// Forgets every mark. Returns whether there was any.
    pub fn clear(&mut self) -> bool {
        let had_any = !self.done.is_empty();
        self.done.clear();
        had_any
    }
}

/// Where the reader is in the running lesson: which lesson, and the panel's state.
///
/// Only the place is stored, never a "done" moment: a step is judged from the design, and the
/// restored design decides again whether the restored step is already complete.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GuidePlace {
    /// The lesson id (`pleochroma_editor::guide::Guide::id`).
    pub guide: String,
    /// The panel is showing (and its locks are in force).
    pub open: bool,
    /// The current step, 0-based index into the lesson's steps.
    pub step: usize,
    /// The panel is collapsed to its "Guide - Step N of M" pill.
    pub collapsed: bool,
    /// The floating panel was dragged; [`Self::float_x`] and [`Self::float_y`] hold the spot.
    pub float_placed: bool,
    /// The dragged panel's left edge, logical pixels.
    pub float_x: f32,
    /// The dragged panel's top edge, logical pixels.
    pub float_y: f32,
}

impl Default for GuidePlace {
    fn default() -> Self {
        Self {
            guide: pleochroma_editor::guide::WORKED_EXAMPLE_ID.to_owned(),
            open: false,
            step: 0,
            collapsed: false,
            float_placed: false,
            float_x: 0.0,
            float_y: 0.0,
        }
    }
}

impl GuidePlace {
    /// Parses a stored place and repairs it (see [`Self::sanitized`]).
    ///
    /// # Errors
    ///
    /// The JSON parser's message (the caller discards the stored entry).
    pub fn from_json(text: &str) -> Result<Self, String> {
        serde_json::from_str::<Self>(text)
            .map(Self::sanitized)
            .map_err(|e| e.to_string())
    }

    /// The JSON to store.
    ///
    /// # Errors
    ///
    /// The serializer's message (in practice unreachable for these types).
    pub fn to_json(&self) -> Result<String, String> {
        serde_json::to_string(self).map_err(|e| e.to_string())
    }

    /// Converts a version 1 place (the old ten-step walkthrough) into a place in that lesson.
    #[must_use]
    pub fn from_legacy(legacy: &crate::guide::GuideProgress) -> Self {
        Self {
            guide: pleochroma_editor::guide::WORKED_EXAMPLE_ID.to_owned(),
            open: legacy.open,
            step: legacy.step,
            collapsed: legacy.collapsed,
            float_placed: legacy.float_placed,
            float_x: legacy.float_x,
            float_y: legacy.float_y,
        }
    }

    /// `self` with every field in range: a position that is not a finite, non-negative pair
    /// counts as never dragged, and a lesson id that is not one is a closed panel on the
    /// default lesson.
    #[must_use]
    pub fn sanitized(mut self) -> Self {
        let sane = |v: f32| v.is_finite() && v >= 0.0;
        if !(sane(self.float_x) && sane(self.float_y)) {
            self.float_placed = false;
            self.float_x = 0.0;
            self.float_y = 0.0;
        }
        if !pleochroma_editor::guide::is_valid_guide_id(&self.guide) {
            self = Self::default();
        }
        self
    }

    /// The step, kept inside a lesson of `steps` steps (the last step when it is past the end).
    #[must_use]
    pub const fn step_within(&self, steps: usize) -> usize {
        let last = steps.saturating_sub(1);
        if self.step > last { last } else { self.step }
    }
}

#[cfg(test)]
mod tests;
