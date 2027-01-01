//! How the viewer's share of a final picture ended: [`LocalShareEnd`].

use crate::bridge::export_thread::batch::BatchEnd;
use glam::Vec3;

/// How the viewer's share of a final picture ended.
#[derive(Debug, PartialEq)]
pub(in crate::bridge::export_thread) enum LocalShareEnd {
    /// The sum of the whole range, not divided.
    Done(Vec<Vec3>),
    /// `stop` was raised before the range was finished; the counter `done` says how far it came.
    Stopped,
    /// The share could not be traced; the reason is a sentence for the cutter.
    Failed(String),
}

impl LocalShareEnd {
    /// The end of a share whose context was refused with `reason`. A stopped build is refused
    /// too, and that is no failure.
    #[must_use]
    pub(super) fn refused(reason: String, stopped: bool) -> Self {
        if stopped {
            Self::Stopped
        } else {
            Self::Failed(reason)
        }
    }

    /// The end of a share whose batches did not finish; `None` when they did.
    #[must_use]
    pub(super) fn cut_short(end: BatchEnd, stopped: bool) -> Option<Self> {
        match end {
            BatchEnd::Failed(reason) => Some(Self::Failed(reason)),
            BatchEnd::Cancelled | BatchEnd::Abandoned => Some(Self::Stopped),
            BatchEnd::Done => stopped.then_some(Self::Stopped),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_end_of_the_batches_has_one_end_of_the_share() {
        let failed = || BatchEnd::Failed("no".to_owned());
        let why = || Some(LocalShareEnd::Failed("no".to_owned()));
        let stopped = || Some(LocalShareEnd::Stopped);
        let rows = [
            (BatchEnd::Done, false, None),
            (BatchEnd::Done, true, stopped()),
            (BatchEnd::Cancelled, true, stopped()),
            (BatchEnd::Cancelled, false, stopped()),
            (BatchEnd::Abandoned, false, stopped()),
            (failed(), false, why()),
            (failed(), true, why()),
        ];
        for (end, raised, expected) in rows {
            assert_eq!(LocalShareEnd::cut_short(end, raised), expected);
        }
        assert_eq!(
            LocalShareEnd::refused("no".to_owned(), false),
            LocalShareEnd::Failed("no".to_owned())
        );
        assert_eq!(
            LocalShareEnd::refused("no".to_owned(), true),
            LocalShareEnd::Stopped
        );
    }
}
