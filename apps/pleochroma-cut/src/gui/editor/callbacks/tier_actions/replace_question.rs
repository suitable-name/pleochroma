//! What a command that replaces the open design asks first: whether its unsaved changes may go,
//! and whether a run on it may end without a result.
//!
//! An explicit command is not refused, it asks. A plain Solve and the rough plan are not named:
//! a Solve is seconds of work and is made again, and the plan belongs to the planner's window.

use pleochroma_editor::long_jobs::{JobGroup, LongJob};
use slint::ComponentHandle;

use crate::{
    EditorModel, MainWindow,
    gui::{editor::native_io::ask_write_confirm_or, long_jobs},
};

/// What a command that replaces the open design has to ask first.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::gui::editor) enum ReplaceQuestion {
    /// The Save/Discard/Cancel question. It names the run too when one would end.
    Unsaved {
        /// The text of the question.
        message: String,
        /// Whether there is something to save.
        can_save: bool,
    },
    /// Only a run would be lost: a plain question with this sentence.
    CancelsRun(String),
}

/// Whether `job` is a run on the design whose result is lost when the design is replaced.
pub(super) const fn loses_its_result(job: LongJob) -> bool {
    matches!(job.group(), JobGroup::DesignRun)
        && !matches!(job, LongJob::Solve | LongJob::RoughPlan)
}

/// `unsaved`: the sentence of `unsaved_question` for this command; `running`: the jobs that run.
/// `None`: nothing to ask.
fn question(unsaved: Option<String>, dirty: bool, running: &[LongJob]) -> Option<ReplaceQuestion> {
    let warning = running
        .iter()
        .copied()
        .find(|&job| loses_its_result(job))
        .map(LongJob::cancel_warning);
    match (unsaved, warning) {
        (Some(sentence), warning) => Some(ReplaceQuestion::Unsaved {
            message: match warning {
                Some(warning) => format!("{sentence} {warning}"),
                None => sentence,
            },
            can_save: dirty,
        }),
        (None, warning) => warning.map(ReplaceQuestion::CancelsRun),
    }
}

/// What a command has to ask with what the window and the job list say now. `sentence` says what
/// happens to the unsaved changes of a `dirty` design.
#[must_use]
pub(in crate::gui::editor) fn replace_question(
    ui: &MainWindow,
    dirty: bool,
    sentence: &str,
) -> Option<ReplaceQuestion> {
    let unsaved = crate::gui::editor::unsaved_question(ui, dirty, sentence);
    question(unsaved, dirty, &long_jobs::running())
}

/// Opens the question. The pending action stands in the state already, and no borrow of it is
/// held. The plain question answers through the callbacks of the unsaved-changes question, which
/// resume or drop the pending action.
pub(in crate::gui::editor) fn ask(ui: &MainWindow, question: ReplaceQuestion) {
    match question {
        ReplaceQuestion::Unsaved { message, can_save } => {
            crate::gui::editor::ask_unsaved(ui, &message, can_save);
        }
        ReplaceQuestion::CancelsRun(sentence) => ask_write_confirm_or(
            ui,
            "Cancel the Running Action?",
            sentence,
            "Continue",
            |ui| ui.global::<EditorModel>().invoke_unsaved_dialog_discard(),
            |ui| ui.global::<EditorModel>().invoke_unsaved_dialog_cancel(),
        ),
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use pleochroma_cut_ui_units::on_ui_thread;

    use super::*;
    use crate::gui::{editor::native_io::setup_write_confirm_dialog_callbacks, long_jobs::JobSpec};

    const UNSAVED: &str = "Loading another design will discard the current one's unsaved changes.";

    fn unsaved(message: &str, can_save: bool) -> ReplaceQuestion {
        ReplaceQuestion::Unsaved {
            message: message.to_owned(),
            can_save,
        }
    }

    #[test]
    fn the_question_names_what_would_be_lost() {
        use LongJob::{
            AngleSweep, DeepSolve, Optimize, PreviewBatch, RoughPlan, Solve, TiltCurves,
        };
        let ask_of = |sentence: Option<&str>, dirty: bool, running: &[LongJob]| {
            question(sentence.map(str::to_owned), dirty, running)
        };
        let none: [&[LongJob]; 4] = [&[], &[Solve], &[RoughPlan], &[Solve, PreviewBatch]];
        for running in none {
            assert_eq!(ask_of(None, false, running), None, "{running:?}");
        }
        let harmless: [&[LongJob]; 2] = [&[], &[Solve]];
        for running in harmless {
            for dirty in [true, false] {
                assert_eq!(
                    ask_of(Some(UNSAVED), dirty, running),
                    Some(unsaved(UNSAVED, dirty)),
                    "{running:?}"
                );
            }
        }
        let both = format!(
            "{UNSAVED} Optimize is running on this design. It ends without a result when you \
             continue."
        );
        assert_eq!(
            ask_of(Some(UNSAVED), true, &[Optimize]),
            Some(unsaved(&both, true))
        );
        assert_eq!(
            ask_of(None, false, &[AngleSweep]),
            Some(ReplaceQuestion::CancelsRun(
                "The Angle Sweep is running on this design. It ends without a result when you \
                 continue."
                    .to_owned()
            ))
        );
        let first = ask_of(None, false, &[Solve, DeepSolve, TiltCurves]);
        assert!(
            matches!(&first, Some(ReplaceQuestion::CancelsRun(text)) if text.starts_with("Deep Solve")),
            "{first:?}"
        );
    }

    #[test]
    fn the_fitting_question_is_opened() {
        const RUN: &str =
            "Optimize is running on this design. It ends without a result when you continue.";
        const PREFORM: &str = "The Preform tab holds sizes that were not applied.";
        on_ui_thread(|| {
            let ui = MainWindow::new().expect("the window is built");
            setup_write_confirm_dialog_callbacks(&ui);
            let editor = ui.global::<EditorModel>();
            let discards = Rc::new(Cell::new(0));
            let cancels = Rc::new(Cell::new(0));
            editor.on_unsaved_dialog_discard({
                let discards = Rc::clone(&discards);
                move || discards.set(discards.get() + 1)
            });
            editor.on_unsaved_dialog_cancel({
                let cancels = Rc::clone(&cancels);
                move || cancels.set(cancels.get() + 1)
            });

            assert_eq!(replace_question(&ui, false, UNSAVED), None);

            let asked = replace_question(&ui, true, UNSAVED).expect("unsaved changes are asked");
            ask(&ui, asked);
            assert!(editor.get_unsaved_dialog_open());
            assert_eq!(editor.get_unsaved_dialog_message().as_str(), UNSAVED);
            assert!(editor.get_unsaved_dialog_can_save());
            editor.set_unsaved_dialog_open(false);

            let job = long_jobs::enter(&ui, JobSpec::plain(LongJob::Optimize));
            let asked = replace_question(&ui, false, UNSAVED).expect("the run is asked about");
            ask(&ui, asked);
            assert!(editor.get_write_confirm_open());
            assert_eq!(
                editor.get_write_confirm_heading().as_str(),
                "Cancel the Running Action?"
            );
            assert_eq!(editor.get_write_confirm_message().as_str(), RUN);
            assert_eq!(editor.get_write_confirm_primary_label().as_str(), "Continue");
            assert!(!editor.get_unsaved_dialog_open());
            editor.invoke_write_confirm_accept();
            assert_eq!((discards.get(), cancels.get()), (1, 0));
            assert!(!editor.get_write_confirm_open());

            let asked = replace_question(&ui, false, UNSAVED).expect("the run is asked about");
            ask(&ui, asked);
            editor.invoke_write_confirm_cancel();
            assert_eq!((discards.get(), cancels.get()), (1, 1));
            assert!(!editor.get_write_confirm_open());
            job.finish(&ui);

            editor.set_preform_edit_pending(true);
            let asked = replace_question(&ui, false, UNSAVED).expect("the form is asked about");
            ask(&ui, asked);
            assert!(editor.get_unsaved_dialog_open());
            assert_eq!(editor.get_unsaved_dialog_message().as_str(), PREFORM);
            assert!(!editor.get_unsaved_dialog_can_save());
            crate::gui::window_local::release_all();
        });
    }
}
