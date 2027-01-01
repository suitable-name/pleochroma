//! Tests of the browser's material-pick rule.

use super::pick_edit_for;
use pleochroma_cut_core::{Edit, MaterialSelection};
use pleochroma_editor::EditorSession;

/// A browser pick of Precious Opal (White) on a Diamond design turns the play-of-color on in
/// the same undo step as the material: the edit is the material and the render effects, and
/// one undo restores Diamond and the old effects.
#[test]
fn a_browser_pick_of_precious_opal_turns_the_structure_on() {
    let mut session = EditorSession::fresh();
    session.design.material.name = Some("Diamond".to_string());
    let original_effects = session.design.render_effects;
    let selection = MaterialSelection {
        name: Some("Precious Opal (White)".to_string()),
        ..session.design.material.clone()
    };
    let edit = pick_edit_for(&session.design, selection);
    let Edit::Batch(steps) = &edit else {
        panic!("the pick carries the material and its look: {edit:?}");
    };
    assert_eq!(steps.len(), 2, "{edit:?}");
    session.apply(edit).expect("the pick applies");
    assert_eq!(
        session.design.material.name.as_deref(),
        Some("Precious Opal (White)")
    );
    assert!(
        session.design.render_effects.structure.is_some(),
        "the play-of-color is on"
    );
    session.undo().expect("undoes").expect("something to undo");
    assert_eq!(session.design.material.name.as_deref(), Some("Diamond"));
    assert_eq!(session.design.render_effects, original_effects);
}
