//! The question "Custom RI...": when a pick asks, what a typed index answers, and when the
//! question ends.

use pleochroma_cut_core::{Edit, MaterialSelection};

use super::{CustomRiQuestion, typed_index_selection};
use crate::{EditorSession, material::design_material_options};

/// A fresh design that names Diamond as its material.
fn diamond_session() -> EditorSession {
    let mut session = EditorSession::fresh();
    session.design.material.name = Some("Diamond".to_string());
    session
}

/// The name and the typed index of an answered selection.
fn answered(
    answer: Result<Option<MaterialSelection>, String>,
) -> (Option<String>, Option<f64>) {
    let material = answer.expect("an index").expect("a selection");
    (material.name, material.refractive_index_override)
}

#[test]
fn custom_ri_asks_and_answers_in_one_step() {
    let session = diamond_session();
    let design = &session.design;
    let options = design_material_options(&[]);
    let last = i32::try_from(options.len() - 1).expect("a short list");
    let now = session.current_design_id();
    let question = CustomRiQuestion::default();

    assert!(question.note_pick(design, &now, last, &options));
    assert!(question.is_open_for(&now));
    assert_eq!(typed_index_selection(design, true, ""), Ok(None));
    assert_eq!(typed_index_selection(design, true, "  "), Ok(None));
    assert_eq!(
        answered(typed_index_selection(design, true, "1.66")),
        (None, Some(1.66))
    );
    assert_eq!(
        typed_index_selection(design, true, "0.9"),
        Err("Refractive index override must be a finite number greater than 1.0.".to_string())
    );
    let diamond = Some("Diamond".to_string());
    assert_eq!(
        answered(typed_index_selection(design, false, "1.66")),
        (diamond.clone(), Some(1.66))
    );
    assert_eq!(
        answered(typed_index_selection(design, false, "")),
        (diamond, None)
    );

    assert!(!question.note_pick(design, &now, 1, &options));
    assert!(!question.is_open_for(&now), "another row ends the question");
    assert!(!question.note_pick(design, &now, -1, &options));
    assert!(!question.note_pick(design, &now, 0, &[]));

    let mut custom = diamond_session();
    custom.design.material = MaterialSelection {
        refractive_index_override: Some(1.66),
        ..MaterialSelection::default()
    };
    let now = custom.current_design_id();
    assert!(question.note_pick(&custom.design, &now, last, &options));
    assert!(
        !question.is_open_for(&now),
        "the design has its index already"
    );
}

#[test]
fn the_question_ends_when_the_design_moves() {
    let mut session = diamond_session();
    let before = session.current_design_id();
    let mut material = session.design.material.clone();
    material.name = Some("Quartz".to_string());
    session
        .apply(Edit::SetMaterial {
            material: Box::new(material),
        })
        .expect("the material applies");
    let after = session.current_design_id();

    let question = CustomRiQuestion::default();
    question.ask(before.clone());
    assert!(question.is_open_for(&before));
    assert!(!question.is_open_for(&after));
    assert!(!question.is_open_for(&before), "an Undo does not ask again");

    question.ask(before.clone());
    question.withdraw();
    assert!(!question.is_open_for(&before));
    assert!(!CustomRiQuestion::default().is_open_for(&before));
}
