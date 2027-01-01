//! The Generate steps form: [`LadderForm`], which ladder runs, and the note the result
//! gives.

use super::*;

/// The template the ladder lessons start from: gallery card 4, the Simple Teaching Design.
fn step_cut_session() -> EditorSession {
    EditorSession::from_template(crate::guide::lesson_start_spec(4), 4)
}

fn tier_index(session: &EditorSession, name: &str) -> usize {
    session
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == name)
        .unwrap_or_else(|| panic!("a tier named {name}"))
}

#[test]
fn a_ladder_says_what_it_did() {
    let form = LadderForm {
        name_prefix: "Step",
        start_angle: "30",
        angle_step: "4",
        count: "3",
        indices: "0:12:96",
        anchor: "",
        linked: true,
    };
    let mut session = step_cut_session();
    let linked = session
        .generate_ladder(&form)
        .expect("the linked ladder generates");
    assert!(linked.linked, "the rungs after the first follow the first");
    assert_eq!(linked.added, 3);
    assert_eq!(linked.message(), "Generated 3 tiers, linked to the first.");
    assert!(!session.is_driven(tier_index(&session, "Step1")));
    assert!(session.is_driven(tier_index(&session, "Step2")));
    assert!(session.is_driven(tier_index(&session, "Step3")));

    let mut plain_session = step_cut_session();
    let plain = plain_session
        .generate_ladder(&LadderForm {
            linked: false,
            ..form
        })
        .expect("the plain ladder generates");
    assert!(!plain.linked);
    assert_eq!(plain.added, 3);
    assert_eq!(plain.message(), "Generated 3 tiers.");
    for name in ["Step2", "Step3"] {
        assert!(!plain_session.is_driven(tier_index(&plain_session, name)));
    }

    for linked_choice in [true, false] {
        let mut single_session = step_cut_session();
        let single = single_session
            .generate_ladder(&LadderForm {
                count: "1",
                linked: linked_choice,
                ..form
            })
            .expect("a one-tier ladder generates");
        assert_eq!(single.added, 1);
        assert!(!single.linked, "a ladder of one tier links nothing");
        assert_eq!(single.message(), "Generated 1 tier.");
    }
}

/// A linked ladder whose second rung reaches 90 degrees is refused
/// whole, leaving no tier and no relation behind.
#[test]
fn a_refused_ladder_changes_nothing() {
    let mut session = step_cut_session();
    let tiers = session.design.tiers.len();
    let generation = session.current_generation();
    let refused = session.generate_ladder(&LadderForm {
        name_prefix: "Step",
        start_angle: "86",
        angle_step: "4",
        count: "2",
        indices: "0:12:96",
        anchor: "",
        linked: true,
    });
    assert!(refused.is_err());
    assert_eq!(session.design.tiers.len(), tiers);
    assert_eq!(session.current_generation(), generation);
}

#[test]
fn a_blank_name_gives_block_names() {
    let mut form = LadderForm {
        name_prefix: "",
        start_angle: "30",
        angle_step: "2",
        count: "2",
        indices: "0",
        anchor: "",
        linked: false,
    };
    for linked in [false, true] {
        form.linked = linked;
        let mut session = session_with_two_tiers();
        session.generate_ladder(&form).expect("the ladder generates");
        assert_eq!(tier_names(&session), ["C1", "P1", "C2", "C3"], "{linked}");

        let generation = session.current_generation();
        let refused = session.generate_ladder(&LadderForm { count: "", ..form });
        assert_eq!(
            refused.map(|series| series.added),
            Err(format!(
                "Tier count is empty. Enter a whole number from 1 to {}.",
                ConstraintTier::MAX_STEP_SERIES
            ))
        );
        assert_eq!(session.current_generation(), generation);
    }
}
