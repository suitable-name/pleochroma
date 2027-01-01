//! The replace questions of the Rough Planner: their buttons give an answer and write no flag.

use pleochroma_cut_ui_units::{
    AccessibleRole, Calls, PlannerQuestionsUnit, RoughPlanModel, click, exists, find,
    on_ui_thread, pump,
};
use slint::ComponentHandle;

/// Which question a row opens.
#[derive(Clone, Copy, Debug)]
enum Question {
    Replace,
    Overwrite,
}

fn set_open(model: &RoughPlanModel<'_>, question: Question, open: bool) {
    match question {
        Question::Replace => model.set_confirm_replace_open(open),
        Question::Overwrite => model.set_confirm_overwrite_open(open),
    }
}

fn is_open(model: &RoughPlanModel<'_>, question: Question) -> bool {
    match question {
        Question::Replace => model.get_confirm_replace_open(),
        Question::Overwrite => model.get_confirm_overwrite_open(),
    }
}

/// Sets the callback of `question` to note the answer and to leave the flag at `reopen`, as
/// Rust does when it asks again or closes the row.
fn answer_with(ui: &PlannerQuestionsUnit, question: Question, answers: &Calls<bool>, reopen: bool) {
    let weak = ui.as_weak();
    let sink = answers.sink();
    let handler = move |answer: bool| {
        sink(answer);
        if let Some(ui) = weak.upgrade() {
            set_open(&ui.global::<RoughPlanModel>(), question, reopen);
        }
    };
    let model = ui.global::<RoughPlanModel>();
    match question {
        Question::Replace => model.on_confirm_replace(handler),
        Question::Overwrite => model.on_confirm_overwrite(handler),
    }
}

#[test]
fn the_replace_question_shows_the_sentence_of_the_program() {
    on_ui_thread(|| {
        let ui = PlannerQuestionsUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        model.set_confirm_overwrite_name("Aqua".into());
        model.set_confirm_overwrite_detail("D.".into());
        let answers = Calls::<bool>::default();
        answer_with(&ui, Question::Overwrite, &answers, false);
        for label in ["Replace", "Cancel"] {
            set_open(&model, Question::Overwrite, true);
            pump(0);
            assert!(exists(&ui, "D."), "{label}");
            assert!(
                !exists(
                    &ui,
                    "A saved plan called \"Aqua\" already exists. Saving replaces it with these layouts.D."
                ),
                "{label}"
            );
            click(&find(&ui, AccessibleRole::Button, label));
            pump(600);
            assert!(!is_open(&model, Question::Overwrite), "{label}");
        }
        assert_eq!(answers.take(), [true, false]);
    });
}

#[test]
fn a_question_that_rust_opens_again_stays_open() {
    on_ui_thread(|| {
        let ui = PlannerQuestionsUnit::new().expect("the unit is built");
        let model = ui.global::<RoughPlanModel>();
        let rows = [
            (Question::Replace, "Replace", true),
            (Question::Replace, "Keep", false),
            (Question::Overwrite, "Replace", true),
            (Question::Overwrite, "Cancel", false),
        ];
        for (question, label, expected) in rows {
            let answers = Calls::<bool>::default();
            answer_with(&ui, question, &answers, true);
            set_open(&model, question, true);
            pump(0);
            click(&find(&ui, AccessibleRole::Button, label));
            pump(600);
            assert_eq!(answers.take(), [expected], "{question:?} {label}");
            assert!(is_open(&model, question), "{question:?} {label}");
            assert!(exists(&ui, label), "{question:?} {label}");
            set_open(&model, question, false);
            pump(0);
        }

        let answers = Calls::<bool>::default();
        answer_with(&ui, Question::Replace, &answers, false);
        set_open(&model, Question::Replace, true);
        pump(0);
        click(&find(&ui, AccessibleRole::Button, "Keep"));
        pump(600);
        assert_eq!(answers.take(), [false]);
        assert!(!is_open(&model, Question::Replace));
        assert!(!exists(&ui, "Keep"));
    });
}
