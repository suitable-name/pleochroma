//! The browser's clock and random source for the design file's `[meta]` table.
//!
//! The file codec reads neither, so the page supplies them: the wall clock for the
//! modification time and random bytes for a design id. The text shapes are
//! `pleochroma_web_core::design_meta`'s, where they are tested natively.

use super::state::DesignState;
use crate::platform::{epoch_ms, random_bytes};
use pleochroma_cut_core::native::DesignMetadata;
use pleochroma_web_core::design_meta::{iso8601_utc_from_epoch_ms, stamped_for_save};

/// Now as ISO-8601 UTC text (`2026-10-02T09:30:00Z`).
fn now_iso() -> String {
    iso8601_utc_from_epoch_ms(epoch_ms())
}

/// Sixteen random bytes for a fresh design id (`design_meta::ensure_design_id`).
#[must_use]
pub fn random_id_bytes() -> [u8; 16] {
    random_bytes()
}

/// The metadata a save of `design` writes: what the design was opened with, stamped
/// with the current time, an id when it had none, and sorted tags.
#[must_use]
pub fn stamped_metadata(design: &DesignState) -> DesignMetadata {
    stamped_for_save(&design.metadata, &now_iso(), random_id_bytes)
}
