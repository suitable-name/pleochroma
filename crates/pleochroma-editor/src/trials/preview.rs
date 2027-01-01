//! When the stone's preview of a selected trial stops being the right thing to show.

use super::TrialBook;

/// The design the stone shows as a preview of a selected trial: the design it was asked over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PreviewMark {
    /// The design epoch at the time of the preview.
    pub epoch: u64,
    /// The design generation at the time of the preview.
    pub generation: u64,
}

impl TrialBook {
    /// Ends the preview `mark` when it stopped being right: the design changed under it, or the
    /// Trials view is not on screen any more. The selection goes with it.
    ///
    /// `now` is the design's epoch and generation (no generation without a design), or `None`
    /// when the editor cannot be read, which changes nothing about the design. Returns whether
    /// the real design has to be put back on the stone: only when the view left the screen (an
    /// edit's own replan already put the real design back).
    pub fn end_stale_preview(
        &mut self,
        mark: &mut Option<PreviewMark>,
        now: Option<(u64, Option<u64>)>,
        showing: bool,
    ) -> bool {
        let Some(shown) = *mark else {
            return false;
        };
        let moved = now.is_some_and(|(epoch, generation)| {
            epoch != shown.epoch || generation != Some(shown.generation)
        });
        if !moved && showing {
            return false;
        }
        *mark = None;
        self.select(None);
        !moved
    }
}
