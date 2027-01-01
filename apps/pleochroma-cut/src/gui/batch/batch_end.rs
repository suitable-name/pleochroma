//! How a library batch ended, and what its dialog and the chip of the status strip call it.

use crate::gui::background::Lost;

/// The library batches, as their dialogs name them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LibraryBatch {
    /// The preview pictures.
    Previews,
    /// The tilt curves.
    TiltCurves,
    /// The RI ranges.
    RiRanges,
}

/// How a library batch ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::gui) enum LibraryBatchEnd {
    /// It went through its list.
    Finished,
    /// The cutter stopped it.
    Cancelled,
    /// It could not do its work at all.
    Failed,
}

impl LibraryBatchEnd {
    /// The end that the answer of the batch thread means: an error or a lost thread is `Failed`,
    /// an outcome that `cancelled` calls stopped is `Cancelled`.
    #[must_use]
    pub(super) fn of<T>(
        answer: &Result<Result<T, String>, Lost>,
        cancelled: impl Fn(&T) -> bool,
    ) -> Self {
        match answer {
            Ok(Ok(outcome)) if cancelled(outcome) => Self::Cancelled,
            Ok(Ok(_)) => Self::Finished,
            Ok(Err(_)) | Err(_) => Self::Failed,
        }
    }

    /// The heading of the batch dialog's last step.
    #[must_use]
    pub(super) fn heading(self, batch: LibraryBatch) -> String {
        let subject = match batch {
            LibraryBatch::Previews => "Preview Images",
            LibraryBatch::TiltCurves => "Tilt Curves",
            LibraryBatch::RiRanges => "RI Ranges",
        };
        let end = match self {
            Self::Finished => "Finished",
            Self::Cancelled => "Cancelled",
            Self::Failed => "Not Computed",
        };
        format!("{subject}: {end}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heading_says_how_the_batch_ended() {
        for (batch, subject) in [
            (LibraryBatch::Previews, "Preview Images"),
            (LibraryBatch::TiltCurves, "Tilt Curves"),
            (LibraryBatch::RiRanges, "RI Ranges"),
        ] {
            for (end, said) in [
                (LibraryBatchEnd::Finished, "Finished"),
                (LibraryBatchEnd::Cancelled, "Cancelled"),
                (LibraryBatchEnd::Failed, "Not Computed"),
            ] {
                assert_eq!(end.heading(batch), format!("{subject}: {said}"));
            }
        }
    }

    #[test]
    fn an_answer_says_how_the_batch_ended() {
        for (answer, expected) in [
            (Ok(Ok(false)), LibraryBatchEnd::Finished),
            (Ok(Ok(true)), LibraryBatchEnd::Cancelled),
            (Ok(Err("no library".to_owned())), LibraryBatchEnd::Failed),
            (
                Err(Lost::NotStarted("no thread".into())),
                LibraryBatchEnd::Failed,
            ),
            (Err(Lost::Panicked), LibraryBatchEnd::Failed),
            (Err(Lost::Closed), LibraryBatchEnd::Failed),
        ] {
            let end = LibraryBatchEnd::of(&answer, |cancelled: &bool| *cancelled);
            assert_eq!(end, expected);
        }
    }
}
