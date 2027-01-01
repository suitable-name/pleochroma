//! The relation a driven tier's row shows: its text, the Angle field's seed and the note.

use crate::{
    EditorSession,
    session::LadderForm,
    view_model::rows::{tier_items, tier_items_stale},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{ConstraintTier, Design, Edit};

/// The tier table's link badge and the inspector note read `relation_text`: empty for a
/// free tier, the relation as a cutter reads it for a driven one, and gone again once the
/// relation is cleared. The concave rows never carry one.
#[test]
fn a_driven_tier_row_carries_its_relation_text() {
    let mut state = EditorSession::fresh();
    for (index, (name, angle)) in [("P1", -41.0), ("P2", -39.0)].into_iter().enumerate() {
        state
            .apply(Edit::AddTier {
                index,
                tier: ConstraintTier {
                    angle_deg: angle,
                    name: name.to_string(),
                    indices: vec![0.0, 24.0],
                    constraint: MeetConstraint::ScaleReference(0.65),
                    imported_meet: None,
                    original_notes: None,
                    detached: Vec::new(),
                },
            })
            .unwrap();
    }
    let n_d = state.design.effective_refractive_index();
    let rows = tier_items_stale(&state.design, n_d);
    assert!(rows.iter().all(|row| row.relation_text.is_empty()));

    state.set_tier_relation(1, "=P1 - 2").unwrap();
    let rows = tier_items_stale(&state.design, n_d);
    assert_eq!(rows[0].relation_text, "");
    assert_eq!(rows[1].relation_text, "P1 - 2");
    assert_eq!(rows[1].angle_deg.as_str(), "39.00", "the value still shows");

    state.clear_tier_relation(1).unwrap();
    let rows = tier_items_stale(&state.design, n_d);
    assert_eq!(rows[1].relation_text, "");

    let concave = Design::concave_fixture();
    let rows = tier_items(&concave, concave.effective_refractive_index());
    assert!(rows.iter().all(|row| row.relation_text.is_empty()));
}

/// The Tier form's relation banner and the Angle field's seed come from the row: a driven
/// tier seeds with "=" and its relation and says the angle it now has, while a free tier
/// seeds from its full angle with no note, and concave rows carry neither.
#[test]
fn a_driven_row_seeds_its_relation_and_says_so() {
    let mut state = EditorSession::from_template(crate::guide::lesson_start_spec(4), 4);
    state
        .generate_ladder(&LadderForm {
            name_prefix: "Step",
            start_angle: "30",
            angle_step: "4",
            count: "3",
            indices: "0:12:96",
            anchor: "",
            linked: true,
        })
        .expect("the ladder generates");
    let n_d = state.design.effective_refractive_index();
    let rows = tier_items_stale(&state.design, n_d);
    let row = |name: &str| {
        rows.iter()
            .find(|row| row.name == name)
            .unwrap_or_else(|| panic!("a row named {name}"))
    };
    let step2 = row("Step2");
    assert_ne!(step2.relation_text.len(), 0);
    assert_eq!(step2.angle_seed, format!("={}", step2.relation_text));
    assert_eq!(step2.angle_deg, "34.00");
    assert_eq!(
        step2.relation_note,
        format!(
            "Follows a relation. The angle is now {}\u{b0}.",
            step2.angle_deg
        )
    );
    let step1 = row("Step1");
    assert_eq!(step1.angle_seed, step1.angle_full);
    assert_eq!(step1.angle_seed, "30");
    assert_eq!(step1.relation_note.len(), 0);

    let concave = Design::concave_fixture();
    let concave_rows = tier_items(&concave, concave.effective_refractive_index());
    assert!(
        concave_rows
            .iter()
            .filter(|row| row.kind == crate::view_model::TierRowKind::Concave)
            .all(|row| row.angle_seed.is_empty() && row.relation_note.is_empty())
    );
}
