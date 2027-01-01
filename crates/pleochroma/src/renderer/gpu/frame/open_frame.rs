//! The open-frame mark of the browser frame path.
//!
//! A browser pass is a future the caller may drop between two awaits, and a dropped future runs
//! no code after its last await. The path therefore marks a frame open when it begins and closed
//! when it ends; a frame that begins while the mark is still set found a frame that never closed,
//! and repairs what that frame left behind.

/// Whether a frame of the browser path is running.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct OpenFrame(bool);

impl OpenFrame {
    /// Starts a frame; returns whether the previous frame never closed.
    pub(super) const fn begin(&mut self) -> bool {
        let unclosed = self.0;
        self.0 = true;
        unclosed
    }

    /// Ends the running frame.
    pub(super) const fn close(&mut self) {
        self.0 = false;
    }
}

#[cfg(test)]
mod tests {
    use super::OpenFrame;

    /// A frame that begins after one that never closed (the dropped-future case) is told
    /// so once; a frame that closed leaves nothing to repair.
    #[test]
    fn an_open_frame_reports_a_frame_that_never_closed() {
        let mut frame = OpenFrame::default();
        assert!(!frame.begin(), "the first frame finds nothing open");
        frame.close();
        assert!(!frame.begin(), "a closed frame leaves nothing open");
        assert!(frame.begin(), "a frame that never closed is reported");
        frame.close();
        assert!(!frame.begin(), "closing clears the mark");
    }
}
