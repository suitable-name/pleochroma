//! Publication permission is independent of optical data reuse and presentation.

/// The stamp of a beauty frame: its scene generation and its size in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Displayed {
    /// The scene generation the frame was rendered for.
    pub generation: u64,
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
}

/// Records the stamp of the beauty frame that is now on screen.
///
/// Returns `true` when the stamp differs from the previous one, i.e. when the overlay
/// shown for the previous frame must be hidden. The frame itself is **always** shown by
/// its setter: a frame whose scene generation has already moved on (the user is still
/// dragging) is displayed like any other, and the stale stamp only keeps the overlay
/// hidden until a frame of the current generation arrives (see [`may_publish`]).
pub fn record_displayed(current: &mut Option<Displayed>, stamp: Displayed) -> bool {
    let changed = *current != Some(stamp);
    *current = Some(stamp);
    changed
}

/// Rechecked on the UI thread after background completion, including queued-frame changes.
///
/// `requested` is the stamp of the frame the trace was requested for: a result is only
/// published on a frame of the same size. Its generation is not compared, because an
/// unchanged optical input (an exposure or sample-target change) keeps its data across
/// generations; what matters is that the frame on screen (`displayed`) belongs to the
/// scene that is current now (`current_generation`).
#[must_use]
pub fn may_publish(
    request: u64,
    completed: u64,
    requested: Displayed,
    displayed: Option<Displayed>,
    current_generation: u64,
    enabled: bool,
) -> bool {
    enabled
        && request == completed
        && displayed.is_some_and(|d| {
            d.generation == current_generation
                && d.width == requested.width
                && d.height == requested.height
        })
}
