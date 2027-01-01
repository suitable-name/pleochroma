//! The question the rig window asks before work is lost or a stored rig is deleted or
//! replaced, and what each answer does. A pure child of the window module, which owns the state these steps read
//! and write.

use super::{
    RigHost, blank_form, calibration, push_all, push_list, read_header, save_rig, set_error,
    set_message, state::Unsaved, store_now, stored_rigs, update_rigs, window,
};
use crate::locate_io::{rig_form::RigForm, rig_store};
use pleochroma_cut_core::rough_plan::locate::RigProfile;
use std::rc::Rc;

/// Where the window goes after it left the open form.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Next {
    /// A stored rig, by name: positions can change.
    Open(String),
    /// A new rig.
    New,
}

/// A question on screen.
#[derive(Debug, Clone, PartialEq)]
pub(super) enum RigQuestion {
    /// Leaving the open form would lose work.
    Leave(Next, Unsaved),
    /// Delete the named stored rig.
    Delete(String),
    /// Store `rig` over another stored rig of its name.
    Replace {
        rig: Box<RigProfile>,
        /// The beginning of the message after the store.
        said: &'static str,
        /// It comes from Save Calibrated Rig.
        calibrated: bool,
    },
}

/// The words of a question card. An empty primary label means that Enter does nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct QuestionText {
    pub(super) heading: &'static str,
    pub(super) message: String,
    pub(super) primary: &'static str,
    pub(super) secondary: &'static str,
}

impl RigQuestion {
    /// The words for the rig `open_rig`; `calibrated` says whether the stored rig to delete or
    /// replace has a calibration.
    pub(super) fn text(&self, open_rig: &str, calibrated: bool) -> QuestionText {
        match self {
            Self::Leave(_, Unsaved::Rig) => QuestionText {
                heading: "Unsaved Rig",
                message: format!("The rig \"{open_rig}\" has changes that are not saved."),
                primary: "Save",
                secondary: "Discard",
            },
            Self::Leave(_, Unsaved::Marks) => QuestionText {
                heading: "Open Another Rig",
                message: format!(
                    "The marks on the cube photos belong to the rig \"{open_rig}\" and are \
                     dropped when another rig is opened."
                ),
                primary: "",
                secondary: "Drop Marks",
            },
            Self::Delete(name) => {
                let with = if calibrated {
                    " and its calibration"
                } else {
                    ""
                };
                QuestionText {
                    heading: "Delete Rig",
                    message: format!("Delete the rig \"{name}\"{with}? This cannot be undone."),
                    primary: "",
                    secondary: "Delete",
                }
            }
            Self::Replace { rig, .. } => {
                let with = if calibrated {
                    ", with a calibration"
                } else {
                    ""
                };
                QuestionText {
                    heading: "Replace the Rig",
                    message: format!(
                        "A rig named \"{}\" is stored already{with}. Replace it with this one?",
                        rig.name
                    ),
                    primary: "",
                    secondary: "Replace Rig",
                }
            }
        }
    }
}

/// Shows the question the state holds, or takes the card away.
pub(super) fn push_question(host: &RigHost) {
    let text = {
        let state = host.state.borrow();
        state.question.as_ref().map(|question| {
            let calibrated = match question {
                RigQuestion::Delete(name) => rig_store::position(&state.rigs, name)
                    .and_then(|position| state.rigs.get(position))
                    .is_some_and(|rig| rig.calibration.is_some()),
                RigQuestion::Replace { rig, .. } => stored_rigs()
                    .iter()
                    .any(|stored| stored.name == rig.name && stored.calibration.is_some()),
                RigQuestion::Leave(..) => false,
            };
            question.text(&state.form.name, calibrated)
        })
    };
    let window = &host.window;
    window.set_question_open(text.is_some());
    if let Some(text) = text {
        window.set_question_heading(text.heading.into());
        window.set_question_message(text.message.into());
        window.set_question_primary(text.primary.into());
        window.set_question_secondary(text.secondary.into());
    }
}

/// Puts `question` on screen.
pub(super) fn ask(host: &RigHost, question: RigQuestion) {
    host.state.borrow_mut().question = Some(question);
    push_question(host);
}

/// Goes to `next`, asking first when the open form holds work that would be lost.
pub(super) fn leave_form(host: &Rc<RigHost>, next: Next) {
    read_header(host);
    let unsaved = host.state.borrow().unsaved();
    match unsaved {
        Some(unsaved) => ask(host, RigQuestion::Leave(next, unsaved)),
        None => go(host, next),
    }
}

/// Replaces the form with `next`, without asking.
pub(super) fn go(host: &Rc<RigHost>, next: Next) {
    match next {
        Next::Open(name) => {
            let found = {
                let mut state = host.state.borrow_mut();
                state.rigs = stored_rigs();
                let found = rig_store::position(&state.rigs, &name).and_then(|position| {
                    let rig = state.rigs.get(position).cloned()?;
                    Some((position, rig))
                });
                match found {
                    Some((position, rig)) => {
                        state.rig_index = Some(position);
                        state.open_form(RigForm::from_profile(&rig), Some(rig));
                        true
                    }
                    None => false,
                }
            };
            if !found {
                set_error(host, &format!("The rig \"{name}\" is no longer stored."));
                push_list(host);
                return;
            }
            set_message(host, "");
        }
        Next::New => {
            {
                let mut state = host.state.borrow_mut();
                let form = blank_form(&state.rigs);
                state.rig_index = None;
                state.open_form(form, None);
            }
            set_message(
                host,
                "A new rig with the default eight views. Edit them to match your rig, then press Save Rig.",
            );
        }
    }
    push_all(host);
}

/// Deletes the stored rig `name` and opens the first one that is left.
fn remove_rig(host: &Rc<RigHost>, name: &str) {
    if rig_store::position(&stored_rigs(), name).is_none() {
        set_error(host, &format!("The rig \"{name}\" is no longer stored."));
        return;
    }
    if !update_rigs(|rigs| {
        rig_store::remove(rigs, name);
    }) {
        set_error(
            host,
            "The settings are not available, so the rig cannot be deleted.",
        );
        return;
    }
    {
        let mut state = host.state.borrow_mut();
        state.rigs = stored_rigs();
        let first = state.rigs.first().cloned();
        let form = first
            .as_ref()
            .map_or_else(|| blank_form(&state.rigs), RigForm::from_profile);
        state.rig_index = first.as_ref().map(|_| 0);
        state.open_form(form, first);
    }
    set_message(host, &format!("Deleted the rig {name}."));
    push_all(host);
    window::rigs_changed();
}

/// Takes the question out of the state and the card off the screen, so that an answer acts with
/// no borrow held.
fn take_question(host: &RigHost) -> Option<RigQuestion> {
    let question = host.state.borrow_mut().question.take();
    push_question(host);
    question
}

/// The primary answer: save, and go on only when the save worked.
pub(super) fn answer_yes(host: &Rc<RigHost>) {
    let Some(RigQuestion::Leave(next, _)) = take_question(host) else {
        return;
    };
    read_header(host);
    let fields = calibration::calib_fields(host);
    let calibrated = host.state.borrow().saves_calibration(&fields);
    let saved = if calibrated {
        calibration::save_calibrated(host)
    } else {
        save_rig(host)
    };
    if saved {
        go(host, next);
    }
}

/// The secondary answer: go on without saving, delete, or replace.
pub(super) fn answer_no(host: &Rc<RigHost>) {
    match take_question(host) {
        Some(RigQuestion::Leave(next, _)) => go(host, next),
        Some(RigQuestion::Delete(name)) => remove_rig(host, &name),
        Some(RigQuestion::Replace {
            rig,
            said,
            calibrated,
        }) => {
            if store_now(host, RigProfile::clone(&rig), said) && calibrated {
                calibration::calibrated_stored(host, &rig);
            }
        }
        None => {}
    }
}

/// Cancel changes nothing.
pub(super) fn answer_cancel(host: &RigHost) {
    take_question(host);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_questions_name_the_rig_and_what_goes() {
        let text = |question: RigQuestion, calibrated: bool| {
            let QuestionText {
                heading,
                message,
                primary,
                secondary,
            } = question.text("Bench", calibrated);
            (heading, message, primary, secondary)
        };
        assert_eq!(
            text(RigQuestion::Leave(Next::New, Unsaved::Rig), false),
            (
                "Unsaved Rig",
                "The rig \"Bench\" has changes that are not saved.".to_owned(),
                "Save",
                "Discard"
            )
        );
        assert_eq!(
            text(
                RigQuestion::Leave(Next::Open("B".into()), Unsaved::Marks),
                false
            ),
            (
                "Open Another Rig",
                "The marks on the cube photos belong to the rig \"Bench\" and are dropped when \
                 another rig is opened."
                    .to_owned(),
                "",
                "Drop Marks"
            )
        );
        assert_eq!(
            text(RigQuestion::Delete("Bench".into()), true),
            (
                "Delete Rig",
                "Delete the rig \"Bench\" and its calibration? This cannot be undone.".to_owned(),
                "",
                "Delete"
            )
        );
        assert_eq!(
            text(RigQuestion::Delete("Bench".into()), false).1,
            "Delete the rig \"Bench\"? This cannot be undone."
        );
    }
}
