//! The questions of the window: what they say and what an answer does. The card is mounted by
//! the window; [`super::view_model::push_question`] shows the question that is open.

use super::{
    actions,
    host::{Host, set_error},
    state::{LocateFacts, State},
    view_model,
};
use crate::gui::rough_colour::accept_guard::{ConflictKind, StoredConflict};
use std::rc::Rc;

/// A question the window has open; the answer carries it out or drops it.
pub(in crate::gui::rough_colour) enum Question {
    /// Another camera rig was picked while work is stored nowhere.
    ChangeRig { name: String },
    /// The Locate window changed the rig or the alignment while work is stored nowhere.
    TakeLocate(Box<LocateFacts>),
    /// Accept found other stored data than the window loaded.
    ReplaceStored(StoredConflict),
}

/// The words of a question and of its two buttons.
pub(in crate::gui::rough_colour) struct QuestionText {
    pub heading: String,
    pub message: String,
    /// The button that carries the question out.
    pub accept: &'static str,
    /// The button that drops it.
    pub keep: &'static str,
}

impl Question {
    /// What the card says for `state`.
    pub fn text(&self, state: &State) -> QuestionText {
        match self {
            Self::ChangeRig { name } => {
                let earlier = state.rig().map_or_else(
                    || "a rig that is gone".to_owned(),
                    |rig| format!("the rig {}", rig.name),
                );
                QuestionText {
                    heading: "Change the Camera Rig?".to_owned(),
                    message: format!(
                        "The photos of this window were prepared for {earlier}. With {name} the prepared photos with your brush marks, the calibration and the fit go. The zones and the chosen photo files stay."
                    ),
                    accept: "Change Rig",
                    keep: "Cancel",
                }
            }
            Self::TakeLocate(_) => QuestionText {
                heading: "Use the New Alignment?".to_owned(),
                message: "The rig or the alignment in the Locate window changed. With it the prepared photos with your brush marks, the calibration and the fit of this window go. The zones and the chosen photo files stay.".to_owned(),
                accept: "Use New Alignment",
                keep: "Keep This Work",
            },
            Self::ReplaceStored(conflict) => {
                let found = match conflict.kind {
                    ConflictKind::NotLoaded => {
                        "This saved plan already holds a rough color that this window did not load."
                    }
                    ConflictKind::Changed => {
                        "The saved plan or its stored color changed since this window loaded it."
                    }
                };
                QuestionText {
                    heading: "Replace the Stored Color?".to_owned(),
                    message: format!(
                        "{found} Replace It stores the new fit with its zones and photos in its place. This cannot be undone."
                    ),
                    accept: "Replace It",
                    keep: "Cancel",
                }
            }
        }
    }
}

/// The question was answered with its action.
pub fn accepted(host: &Rc<Host>) {
    // Taken in a statement of its own, so that the borrow ends here.
    let question = host.state.borrow_mut().question.take();
    let Some(question) = question else {
        return;
    };
    match question {
        Question::ChangeRig { name } => host.state.borrow_mut().pick_rig(&name),
        Question::TakeLocate(facts) => host.state.borrow_mut().take_locate(*facts),
        Question::ReplaceStored(conflict) => actions::replace_stored(host, conflict),
    }
    view_model::push_all(host);
}

/// The question was answered with "keep": nothing is done.
pub fn kept(host: &Rc<Host>) {
    let question = host.state.borrow_mut().question.take();
    let Some(question) = question else {
        return;
    };
    view_model::push_all(host);
    if matches!(question, Question::ReplaceStored(_)) {
        set_error(host, "Nothing was stored: the plan keeps its stored color.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::rough_colour::wizard::test_fixtures::{
        Planner, context, fitted_state, two_view_rig, wizard,
    };
    use pleochroma_cut_ui_units::on_ui_thread;
    use pleochroma_vault::model::zoning::{ColourRevision, RoughColourRow};

    #[test]
    fn the_alignment_question_says_what_goes() {
        let question = Question::TakeLocate(Box::new(LocateFacts {
            rigs: Vec::new(),
            alignment: None,
        }));
        let text = question.text(&State::new());
        assert_eq!(text.heading, "Use the New Alignment?");
        assert_eq!(
            text.message,
            "The rig or the alignment in the Locate window changed. With it the prepared photos with your brush marks, the calibration and the fit of this window go. The zones and the chosen photo files stay."
        );
        assert_eq!(
            (text.accept, text.keep),
            ("Use New Alignment", "Keep This Work")
        );
    }

    #[test]
    fn the_replace_answer_takes_the_revision_it_asked_about() {
        on_ui_thread(|| {
            let planner = Planner::default();
            planner.context.replace(Some(context(1, Some(7))));
            let conflict = || StoredConflict {
                kind: ConflictKind::Changed,
                current: Box::new(ColourRevision {
                    colour: Some(RoughColourRow {
                        plan_id: 7,
                        zoned_json: "{}".into(),
                        fit_json: "{}".into(),
                        version: 1,
                        created: 5,
                    }),
                    ..ColourRevision::default()
                }),
            };
            let mut state = fitted_state();
            state.context = Some(context(1, Some(7)));
            state.colour_conflict = true;
            state.question = Some(Question::ReplaceStored(conflict()));
            let host = wizard(&planner, state);

            kept(&host);
            assert_eq!(
                host.window.get_error_text().as_str(),
                "Nothing was stored: the plan keeps its stored color."
            );
            assert!(host.window.get_reload_offered());
            assert!(host.state.borrow().loaded_colour.is_none());

            // Without a fit the Accept that follows stops at its own check.
            {
                let mut state = host.state.borrow_mut();
                state.fit = None;
                state.question = Some(Question::ReplaceStored(conflict()));
            }
            accepted(&host);
            let state = host.state.borrow();
            let created = state
                .loaded_colour
                .as_ref()
                .and_then(|loaded| loaded.revision.colour.as_ref())
                .map(|row| row.created);
            assert_eq!(created, Some(5));
            assert!(!state.colour_conflict);
            assert_eq!(
                host.window.get_error_text().as_str(),
                "Save the plan in the Rough Planner first, then accept."
            );
        });
    }

    #[test]
    fn the_rig_question_names_both_rigs_and_what_goes() {
        let mut state = State::new();
        let mut bench = two_view_rig();
        bench.name = "Bench".to_owned();
        state.rigs = vec![bench];
        state.rig_index = Some(0);
        let question = Question::ChangeRig {
            name: "Cube".to_owned(),
        };
        let text = question.text(&state);
        assert_eq!(text.heading, "Change the Camera Rig?");
        assert_eq!(
            text.message,
            "The photos of this window were prepared for the rig Bench. With Cube the prepared photos with your brush marks, the calibration and the fit go. The zones and the chosen photo files stay."
        );
        assert_eq!((text.accept, text.keep), ("Change Rig", "Cancel"));
        state.rig_index = None;
        assert!(question.text(&state).message.starts_with(
            "The photos of this window were prepared for a rig that is gone. With Cube"
        ));
    }
}
