//! Lets the harness see the beat of Optical Diagnostics.

/// Whether the beat of the overlay of this window runs.
#[must_use]
pub fn optical_beat_runs() -> bool {
    crate::bridge::optical_overlay::beat_runs()
}
