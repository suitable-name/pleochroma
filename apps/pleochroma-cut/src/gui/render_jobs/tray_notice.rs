//! What the app says when a stored job loses the Stone Shadow or the Tray Reflection.
//!
//! A job stored with either option under the Grading tray is read without it
//! (`codec::from_text_with_notes`); its row keeps the stored text until something writes or
//! runs it. Every path that does so asks here first, about the stored text, and shows the
//! sentence only after its write succeeded. A failed write leaves the row as it was, so the
//! retry finds the options again and says it once; a written row holds neither option, so it
//! is not said a second time.

use crate::gui::messages::MessageKind;
use pleochroma_render_jobs::codec::{self, ReadNotes};
use pleochroma_vault::db::sqlite::Database;

/// The options reading a stored job switched off in it: at least one of the two.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct TrayDrop(ReadNotes);

impl TrayDrop {
    /// What `notes` report, or `None` when the reader switched nothing off.
    pub(super) fn of(notes: ReadNotes) -> Option<Self> {
        (notes.shadow_dropped || notes.reflection_dropped).then_some(Self(notes))
    }

    /// What reading `snapshot` switches off. A text that is no job switches nothing off: the
    /// path that reads it as a job refuses it with its own sentence.
    pub(super) fn of_text(snapshot: &str) -> Option<Self> {
        codec::from_text_with_notes(snapshot)
            .ok()
            .and_then(|(_, notes)| Self::of(notes))
    }

    /// [`Self::of_text`] of the stored text of job `id`; `None` for a job that is gone.
    ///
    /// # Errors
    ///
    /// The sentence that the row could not be read.
    pub(super) fn of_row(db: &Database, id: i64) -> Result<Option<Self>, String> {
        let row = db
            .get_render_job(id)
            .map_err(|error| format!("The job could not be read: {error}"))?;
        Ok(row.and_then(|row| Self::of_text(&row.snapshot)))
    }

    /// The sentence for the cutter; `what` names the job or jobs written without the options.
    pub(super) fn sentence(self, what: &str) -> String {
        let (options, verb, pronoun) = match (self.0.shadow_dropped, self.0.reflection_dropped) {
            (true, true) => ("Stone Shadow and Tray Reflection", "were", "them"),
            (true, false) => ("Stone Shadow", "was", "it"),
            _ => ("Tray Reflection", "was", "it"),
        };
        format!(
            "{options} {verb} switched off in {what}: the Grading tray does not take {pronoun}."
        )
    }
}

/// One sentence for all jobs in `drops` (label and what was switched off), `None` for none.
///
/// `one` names a single job, `many` a number of them. With several jobs each job's own
/// sentence goes to the log.
pub(super) fn summary(
    drops: &[(String, TrayDrop)],
    one: impl Fn(&str) -> String,
    many: impl Fn(usize) -> String,
) -> Option<String> {
    let ((label, shared), rest) = drops.split_first()?;
    if rest.is_empty() {
        return Some(shared.sentence(&one(label)));
    }
    for (label, options) in drops {
        tracing::info!("{}", options.sentence(&one(label)));
    }
    let what = many(drops.len());
    Some(if rest.iter().all(|(_, options)| options == shared) {
        shared.sentence(&what)
    } else {
        format!(
            "Stone Shadow or Tray Reflection was switched off in {what}: the Grading tray takes \
             neither."
        )
    })
}

/// How a job is named by its label in a sentence.
pub(super) fn job_named(label: &str) -> String {
    format!("job \"{label}\"")
}

/// `message` followed by the sentence in `notice`, when there is one.
pub(super) fn with_notice(mut message: String, notice: Option<&str>) -> String {
    if let Some(notice) = notice {
        message.push(' ');
        message.push_str(notice);
    }
    message
}

/// The toast type: a message that says an option was switched off stays until it is
/// dismissed.
pub(super) const fn toast_kind(plain: MessageKind, switched_off: bool) -> MessageKind {
    if switched_off { MessageKind::Warning } else { plain }
}

#[cfg(test)]
mod tests {
    use super::{TrayDrop, job_named, summary, toast_kind};
    use crate::gui::messages::MessageKind;
    use pleochroma_render_jobs::codec::ReadNotes;

    /// The pair of a job label and what reading it switched off.
    fn lost(label: &str, shadow: bool, reflection: bool) -> (String, TrayDrop) {
        let notes = ReadNotes {
            shadow_dropped: shadow,
            reflection_dropped: reflection,
        };
        (label.to_owned(), TrayDrop::of(notes).expect("an option is off"))
    }

    fn said(drops: &[(String, TrayDrop)]) -> Option<String> {
        summary(
            drops,
            |label| format!("the exported copy of {}", job_named(label)),
            |n| format!("the exported copies of {n} jobs"),
        )
    }

    #[test]
    fn many_jobs_give_one_tray_sentence() {
        assert_eq!(said(&[]), None);
        assert_eq!(
            said(&[lost("a", true, true)]).as_deref(),
            Some(
                "Stone Shadow and Tray Reflection were switched off in the exported copy of job \
                 \"a\": the Grading tray does not take them."
            )
        );
        let twenty: Vec<_> = (0..20).map(|_| lost("a", true, false)).collect();
        assert_eq!(
            said(&twenty).as_deref(),
            Some(
                "Stone Shadow was switched off in the exported copies of 20 jobs: the Grading \
                 tray does not take it."
            )
        );
        assert_eq!(
            said(&[lost("a", false, true), lost("b", false, true)]).as_deref(),
            Some(
                "Tray Reflection was switched off in the exported copies of 2 jobs: the Grading \
                 tray does not take it."
            )
        );
        assert_eq!(
            said(&[lost("a", true, true), lost("b", true, true)]).as_deref(),
            Some(
                "Stone Shadow and Tray Reflection were switched off in the exported copies of 2 \
                 jobs: the Grading tray does not take them."
            )
        );
        assert_eq!(
            said(&[lost("a", true, false), lost("b", false, true)]).as_deref(),
            Some(
                "Stone Shadow or Tray Reflection was switched off in the exported copies of 2 \
                 jobs: the Grading tray takes neither."
            )
        );
    }

    #[test]
    fn disabled_options_make_an_outcome_a_warning() {
        for kind in [MessageKind::Info, MessageKind::Success] {
            assert_eq!(toast_kind(kind, true), MessageKind::Warning);
            assert_eq!(toast_kind(kind, false), kind);
        }
    }
}
