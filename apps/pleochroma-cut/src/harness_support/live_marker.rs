//! The marker of a second running instance, as a scenario plays it.

use std::{io, path::Path};

/// The marker of a running instance. Dropping it is the end of that instance.
#[derive(Debug)]
pub struct HeldMarker {
    _marker: crate::live_marker::LiveMarker,
}

/// Holds the marker of the instance that owns the recovery snapshots of `epoch_id` in `folder`.
///
/// # Errors
///
/// The marker is held already, or its file cannot be made or locked.
pub fn hold_live_marker(folder: &Path, epoch_id: &str) -> io::Result<HeldMarker> {
    crate::live_marker::LiveMarker::hold(folder, epoch_id)
        .map(|marker| HeldMarker { _marker: marker })
}
