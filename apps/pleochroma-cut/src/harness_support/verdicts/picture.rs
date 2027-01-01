//! Whether the Solid view's picture has been redrawn and then left alone.

use std::time::Duration;

/// How long the redrawn picture must stay the same.
const DWELL: Duration = Duration::from_millis(300);
/// How many equal reads in a row the dwell needs at least.
const READS: usize = 4;

/// Watches the picture after an action that must redraw it.
///
/// A missing picture is never a value of its own: it ends the dwell, and a picture that stays
/// missing never settles. Any hash is a valid picture, zero included.
#[derive(Clone, Copy, Debug)]
pub struct PictureWatch {
    before: u64,
    current: Option<u64>,
    since: Duration,
    reads: usize,
    changed: bool,
    missing: bool,
}

impl PictureWatch {
    /// A watch for a picture that differs from `before`, the one shown before the action.
    #[must_use]
    pub const fn new(before: u64) -> Self {
        Self {
            before,
            current: None,
            since: Duration::ZERO,
            reads: 0,
            changed: false,
            missing: false,
        }
    }

    /// Takes the read at time `at`; `true` once a changed picture stayed the same, without a
    /// gap, for the whole dwell.
    pub fn observe(&mut self, picture: Option<u64>, at: Duration) -> bool {
        self.missing = picture.is_none();
        let Some(hash) = picture.filter(|hash| *hash != self.before) else {
            self.current = None;
            self.reads = 0;
            return false;
        };
        self.changed = true;
        if self.current != Some(hash) {
            self.current = Some(hash);
            self.since = at;
            self.reads = 0;
        }
        self.reads += 1;
        self.reads >= READS && at.saturating_sub(self.since) >= DWELL
    }

    /// Why the watch did not settle.
    #[must_use]
    pub const fn failure(&self) -> &'static str {
        if self.missing {
            "the Solid view's picture is missing"
        } else if self.changed {
            "the Solid view's picture never stopped changing"
        } else {
            "the Solid view's picture did not change after the slider moved"
        }
    }
}
