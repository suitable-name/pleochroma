//! The descriptive `[meta]` table of a `.psdd` design file as the browser app
//! handles it: kept from the opened file, stamped on save, written back unchanged.
//!
//! The file codec reads no clock and generates no randomness, so the page supplies both:
//! [`iso8601_utc_from_epoch_ms`] turns `Date.now()` into the stamp the file stores and
//! [`uuid_v4_from_bytes`] turns 16 random bytes into a design id. [`stamped_for_save`]
//! applies them to the metadata a design was opened with, leaving every other field
//! (including keys this build does not know) exactly as read. [`ensure_design_id`] gives
//! a design an id as soon as it is installed, so its saved variants can be found before
//! its first save.

use pleochroma_cut_core::rough_plan::saved::naming::civil_from_unix_seconds;
use pleochroma_formats::native::design::{DesignMetadata, is_uuid};
use std::fmt::Write;

/// The ISO-8601 UTC text (`2026-10-02T09:30:00Z`) for a time given as milliseconds since
/// the Unix epoch (what `Date.now()` returns). A non-finite value reads as the epoch.
#[must_use]
pub fn iso8601_utc_from_epoch_ms(epoch_ms: f64) -> String {
    let seconds = if epoch_ms.is_finite() {
        // Saturating float-to-int conversion; dates outside the representable range are
        // not a case a browser clock produces.
        pleochroma::cast::f64_to_i64((epoch_ms / 1000.0).floor())
    } else {
        0
    };
    let (year, month, day, hour, minute, second) = civil_from_unix_seconds(seconds);
    format!("{year:04}-{month:02}-{day:02}T{hour:02}:{minute:02}:{second:02}Z")
}

/// A version-4 UUID string (`8-4-4-4-12` lowercase hexadecimal) from 16 random bytes: the
/// version and variant bits are set, every other bit is taken from `bytes`.
#[must_use]
pub fn uuid_v4_from_bytes(mut bytes: [u8; 16]) -> String {
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let mut text = String::with_capacity(36);
    for (i, byte) in bytes.iter().enumerate() {
        if matches!(i, 4 | 6 | 8 | 10) {
            text.push('-');
        }
        let _ = write!(text, "{byte:02x}");
    }
    text
}

/// Gives `metadata` a design id when it has none or its id is not a UUID, using
/// [`uuid_v4_from_bytes`] of `random`; `true` when it assigned one.
///
/// The id is the key the library's per-design data (saved variants among it) is kept
/// under, so the page calls this when a design is installed: every open design then has a
/// stable id that a save writes back unchanged.
#[must_use]
pub fn ensure_design_id(metadata: &mut DesignMetadata, random: [u8; 16]) -> bool {
    if is_uuid(&metadata.id) {
        return false;
    }
    metadata.id = uuid_v4_from_bytes(random);
    true
}

/// The metadata to write for a design opened with `opened`.
///
/// It is the same table with `modified_at` set to `now`, `created_at` set to `now` when the
/// file had none, an `id` from `fresh_id_bytes` when the file had none, and the tags sorted.
/// Everything else, including unknown keys, is carried over unchanged. `fresh_id_bytes`
/// runs only when an id is needed.
///
/// The attachments of the opened file are written under the names the loader gave them,
/// which are always writable (see `pleochroma_formats::native::design::attachment_blobs`).
#[must_use]
pub fn stamped_for_save(
    opened: &DesignMetadata,
    now: &str,
    fresh_id_bytes: impl FnOnce() -> [u8; 16],
) -> DesignMetadata {
    let mut meta = opened.clone();
    if meta.id.is_empty() {
        meta.id = uuid_v4_from_bytes(fresh_id_bytes());
    }
    if meta.created_at.is_empty() {
        meta.created_at = now.to_string();
    }
    meta.modified_at = now.to_string();
    meta.tags.sort();
    meta
}

#[cfg(test)]
mod tests;
