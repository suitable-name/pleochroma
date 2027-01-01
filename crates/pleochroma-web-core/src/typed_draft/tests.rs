//! Tests of the typed text that waits to be applied.

use super::*;
use pleochroma_cut_core::{MaterialSelection, templates::TEMPLATES};
use pleochroma_editor::{
    EditorSession,
    material::with_typed_index,
    trials::{TrialOrigin, hold_other},
};

/// One text typed for document 1 and what settling it in document `open` does.
struct IndexCase {
    text: &'static str,
    open: u64,
    answer: Result<(), String>,
    index: Option<f64>,
}

/// A row of the table of typed indices.
const fn index_case(
    text: &'static str,
    open: u64,
    answer: Result<(), String>,
    index: Option<f64>,
) -> IndexCase {
    IndexCase {
        text,
        open,
        answer,
        index,
    }
}

/// Fails when a typed index is not applied, a refused one is lost, or one of another document
/// is applied.
#[test]
fn a_typed_index_is_applied_or_explained() {
    let current = MaterialSelection {
        name: Some("Sapphire".into()),
        ..Default::default()
    };
    let too_small = "Refractive index override must be a finite number greater than 1.0.";
    let unreadable = with_typed_index(&current, "abc").expect_err("no number");
    let cases = [
        index_case("1.9", 1, Ok(()), Some(1.9)),
        index_case("1.7+0.1", 1, Ok(()), Some(1.8)),
        index_case("abc", 1, Err(unreadable), None),
        index_case("1.0", 1, Err(too_small.to_owned()), None),
        index_case("1.9", 2, Ok(()), None),
    ];
    for case in cases {
        let (text, open) = (case.text, case.open);
        let mut draft = TypedDraft::<u64>::default();
        draft.typed(1, text, "");
        let mut next = None;
        let settled = draft.settle(|epoch, typed| {
            if *epoch != open {
                return Ok(());
            }
            next = Some(with_typed_index(&current, typed)?);
            Ok(())
        });
        assert_eq!(settled, case.answer, "{text} in {open}");
        match (case.index, &next) {
            (Some(wanted), Some(selection)) => {
                let index = selection.refractive_index_override.expect(text);
                assert!((index - wanted).abs() < 1e-12, "{text}: {index}");
                assert_eq!(selection.name.as_deref(), Some("Sapphire"), "{text}");
            }
            (None, None) => {}
            _ => panic!("{text} in {open}: {next:?}"),
        }
        let held = case.answer.is_err().then_some(text);
        assert_eq!(draft.text_for(&1), held, "{text} in {open}");
        let reason = case.answer.err().unwrap_or_default();
        assert_eq!(draft.problem_for(&1), reason, "{text} in {open}");
    }
}

/// What the draft answers for the two owners the test uses.
fn answers(draft: &TypedDraft<u32>) -> (Option<&str>, Option<&str>, &str) {
    (draft.text_for(&7), draft.text_for(&8), draft.problem_for(&7))
}

/// Fails when a typed text is lost before it is applied, or stays after it was.
#[test]
fn a_typed_text_is_held_until_it_is_applied() {
    let mut draft = TypedDraft::<u32>::default();
    assert_eq!(draft.settle(|_, _| panic!("nothing is held")), Ok(()));
    assert_eq!(answers(&draft), (None, None, ""));

    draft.typed(7, "steeper", "");
    assert_eq!(answers(&draft), (Some("steeper"), None, ""));

    assert_eq!(
        draft.settle(|_, _| Err("No.".to_owned())),
        Err("No.".to_owned())
    );
    assert_eq!(answers(&draft), (Some("steeper"), None, "No."));
    assert_eq!(draft.problem_for(&8), "");

    draft.typed(7, "steep", "");
    assert_eq!(answers(&draft), (Some("steep"), None, ""));

    let mut seen = None;
    assert_eq!(
        draft.settle(|owner, text| {
            seen = Some((*owner, text.to_owned()));
            Ok(())
        }),
        Ok(())
    );
    assert_eq!(seen, Some((7, "steep".to_owned())));
    assert_eq!(answers(&draft), (None, None, ""));

    draft.typed(7, "a", "");
    draft.typed(7, "", "");
    assert_eq!(answers(&draft), (None, None, ""));

    draft.typed(7, "b", "");
    draft.discard();
    assert_eq!(answers(&draft), (None, None, ""));

    draft.typed(7, "c", "");
    draft.typed(8, "d", "");
    assert_eq!(answers(&draft), (None, Some("d"), ""));
}

/// A book with one trial, and that trial's number.
fn one_trial() -> (TrialBook, u32) {
    let spec = TEMPLATES[0].fresh_spec(TEMPLATES[0].default_material_selection());
    let design = EditorSession::from_template(spec, 1).design;
    let mut book = TrialBook::new();
    let held = hold_other(
        design,
        None,
        1,
        &|_| String::new(),
        TrialOrigin::Manual,
        None,
    );
    let number = book.push(held, None);
    (book, number)
}

/// The note the book holds for trial `number`.
fn note(book: &TrialBook, number: u32) -> Option<&str> {
    book.list.get(number).map(|trial| trial.note.as_str())
}

/// Fails when a note over the limit is cut instead of refused, or a refused text is lost.
#[test]
fn a_long_note_is_refused_and_kept() {
    let (mut book, number) = one_trial();
    for text in ["\u{e9}".repeat(199), "\u{e9}".repeat(200)] {
        let mut draft = TypedDraft::default();
        draft.typed(number, &text, "");
        assert_eq!(settle_trial_note(&mut draft, &mut book), Ok(true));
        assert_eq!(note(&book, number), Some(text.as_str()));
        assert_eq!(draft.text_for(&number), None);
    }

    let over = "\u{e9}".repeat(201);
    let sentence = "Use a shorter note: a trial note holds 200 characters, this one has 201.";
    let mut draft = TypedDraft::default();
    draft.typed(number, &over, "");
    assert_eq!(
        settle_trial_note(&mut draft, &mut book),
        Err(sentence.to_owned())
    );
    assert_eq!(note(&book, number), Some("\u{e9}".repeat(200).as_str()));
    assert_eq!(draft.text_for(&number), Some(over.as_str()));
    assert_eq!(draft.problem_for(&number), sentence);

    let mut draft = TypedDraft::default();
    draft.typed(number, "  steeper crown  ", "");
    assert_eq!(settle_trial_note(&mut draft, &mut book), Ok(true));
    assert_eq!(note(&book, number), Some("steeper crown"));
}

/// Fails when a note for a removed trial is kept, or reported as kept.
#[test]
fn a_note_for_a_trial_that_is_gone_is_dropped() {
    let (mut book, number) = one_trial();
    let mut draft = TypedDraft::default();
    draft.typed(number, "x", "");
    assert!(book.remove(number));
    assert_eq!(settle_trial_note(&mut draft, &mut book), Ok(false));
    assert_eq!(draft.text_for(&number), None);
    assert_eq!(settle_trial_note(&mut draft, &mut book), Ok(true));
}
