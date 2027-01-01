//! Opening a variant: one undo step, the words in the history, relations and the gear rule.

use super::{
    changed_everywhere, linked_brilliant, round_brilliant, session_of, steeper_crown,
};
use pleochroma_cut_core::{
    Design, Edit,
    design::{ConcaveTier, ConcaveTool, ToolMotion},
};
use pleochroma_editor::variants::{
    ReplacementSource, open_label, replacement_edit, texts::refusal_text,
};

// --- opening a variant ---------------------------------------------------------------------

#[test]
fn the_same_design_needs_no_edit() {
    assert_eq!(
        replacement_edit(&round_brilliant(), &round_brilliant()),
        Ok(None)
    );
}

#[test]
fn opening_a_variant_is_one_undo_step_and_undo_puts_everything_back() {
    let current = round_brilliant();
    let variant = steeper_crown();
    let edit = replacement_edit(&current, &variant)
        .expect("the variant can be put in place")
        .expect("the designs differ");
    let mut session = session_of(current.clone());
    session.try_apply(edit).expect("the session takes the edit");
    assert_eq!(session.design, variant);
    assert_eq!(session.history_entries().len(), 1, "one step");
    assert_eq!(session.history_position(), 1);

    session
        .undo()
        .expect("undo works")
        .expect("a step was undone");
    assert_eq!(session.design, current, "undo is exact");
    assert_eq!(session.history_position(), 0);

    session
        .redo()
        .expect("redo works")
        .expect("a step was redone");
    assert_eq!(session.design, variant, "redo is exact");
}

#[test]
fn a_variant_that_differs_in_rough_material_and_girdle_is_still_one_step() {
    let current = round_brilliant();
    let variant = changed_everywhere();
    let edit = replacement_edit(&current, &variant)
        .expect("the variant can be put in place")
        .expect("the designs differ");
    let mut session = session_of(current.clone());
    session.try_apply(edit).expect("the session takes the edit");
    assert_eq!(session.design, variant);
    assert_eq!(session.history_entries().len(), 1, "one step");
    session
        .undo()
        .expect("undo works")
        .expect("a step was undone");
    assert_eq!(session.design, current);
}

/// The history says what the cutter did, not what the edit is made of: a plain variant is a
/// `ReplaceSchedule` ("Edit instructions as text"), one that also changes the material or
/// the rough is a batch ("N combined edits").
#[test]
fn opening_a_variant_is_worded_as_that_in_the_history() {
    assert_eq!(
        open_label("Steeper crown"),
        "Open variant \"Steeper crown\""
    );
    assert_eq!(open_label("  Padded "), "Open variant \"Padded\"");

    for (variant, name) in [
        (steeper_crown(), "Steeper crown"),
        (changed_everywhere(), "Everything"),
    ] {
        let current = round_brilliant();
        let edit = replacement_edit(&current, &variant)
            .expect("the variant can be put in place")
            .expect("the designs differ");
        let mut session = session_of(current.clone());
        session
            .try_apply_mapped(edit, Some(&open_label(name)))
            .expect("the session takes the edit");
        let words = open_label(name);
        let entries = session.history_entries();
        assert_eq!(entries.len(), 1, "one step");
        assert_eq!(entries[0].label, words);
        assert_eq!(
            session.history().description_log(),
            std::slice::from_ref(&words)
        );
        assert_eq!(session.undo_hint(), words, "the Undo hint says so too");

        // The words survive undo and redo.
        session.undo().expect("undo works").expect("undone");
        assert_eq!(session.design, current);
        assert_eq!(session.history_entries()[0].label, words);
        assert_eq!(session.redo_hint(), words);
        session.redo().expect("redo works").expect("redone");
        assert_eq!(session.design, variant);
        assert_eq!(session.history_entries()[0].label, words);
    }
}

#[test]
fn opening_a_variant_after_other_edits_keeps_the_earlier_history() {
    let base = round_brilliant();
    let mut session = session_of(base.clone());
    let first = replacement_edit(&base, &steeper_crown())
        .expect("accepted")
        .expect("differs");
    session.try_apply(first).expect("applied");
    let second = replacement_edit(&session.design, &changed_everywhere())
        .expect("accepted")
        .expect("differs");
    session.try_apply(second).expect("applied");
    assert_eq!(session.history_entries().len(), 2);
    session.undo().expect("undo").expect("undone");
    assert_eq!(session.design, steeper_crown());
    session.undo().expect("undo").expect("undone");
    assert_eq!(session.design, base);
}

/// A variant is opened as one undo step, and the open design equals it afterwards, undo and
/// redo included.
fn assert_opens_exactly(current: &Design, variant: &Design) {
    let edit = replacement_edit(current, variant)
        .expect("the variant can be put in place")
        .expect("the designs differ");
    let mut session = session_of(current.clone());
    session
        .try_apply(edit)
        .expect("a variant brings its own relations, so none of the open design's blocks it");
    assert_eq!(&session.design, variant);
    assert_eq!(session.history_entries().len(), 1, "one step");
    session
        .undo()
        .expect("undo works")
        .expect("a step was undone");
    assert_eq!(&session.design, current, "undo is exact");
    session
        .redo()
        .expect("redo works")
        .expect("a step was redone");
    assert_eq!(&session.design, variant, "redo is exact");
}

#[test]
fn a_variant_that_moves_a_tier_following_a_relation_opens_with_its_relations() {
    // The open design and the variant both have Upper Girdle = Crown Main + 6.5, at other
    // angles: the variant moves a driven tier.
    let open = linked_brilliant(34.5);
    let variant = linked_brilliant(37.0);
    assert_eq!(variant.tiers[3].angle_deg, 43.5);
    assert_opens_exactly(&open, &variant);
}

#[test]
fn a_variant_may_drop_or_bring_a_relation() {
    let open = linked_brilliant(34.5);
    // The same tier is free in the variant, at an angle of its own.
    let mut free = steeper_crown();
    free.tiers[3].angle_deg = 45.0;
    assert_opens_exactly(&open, &free);
    // And the other way round: the open design has none, the variant has one.
    assert_opens_exactly(&free, &open);
    assert_opens_exactly(&round_brilliant(), &linked_brilliant(37.0));
}

#[test]
fn a_variant_with_a_different_relation_on_the_same_tier_opens_with_that_one() {
    let open = linked_brilliant(34.5);
    let mut variant = linked_brilliant(34.5);
    let relation = variant
        .parse_relation("[Crown Main] + 8")
        .expect("the relation reads");
    let id = variant.tier_ids[3];
    variant.tier_relations.insert(id, relation);
    variant.tiers[3].angle_deg = 42.5;
    assert_opens_exactly(&open, &variant);
}

#[test]
fn a_variant_whose_relations_cannot_hold_is_refused_and_changes_nothing() {
    let open = linked_brilliant(34.5);
    let mut variant = linked_brilliant(34.5);
    // Crown Main + 60 would be 94.5 degrees.
    let relation = variant
        .parse_relation("[Crown Main] + 60")
        .expect("the relation reads");
    let id = variant.tier_ids[3];
    variant.tier_relations.insert(id, relation);
    variant.tiers[3].angle_deg = 41.0;

    // The variant's relation gives an angle no facet has, so the file writer refuses the variant
    // while the edit is being made; a variant that gets past that is refused when it is applied.
    let mut session = session_of(open.clone());
    let text = match replacement_edit(&open, &variant) {
        Err(refusal) => refusal.sentence(ReplacementSource::Variant),
        Ok(edit) => {
            let edit = edit.expect("the designs differ");
            refusal_text(&session.try_apply(edit).unwrap_err())
        }
    };
    assert!(
        text.starts_with("The design cannot take this variant. "),
        "{text}"
    );
    assert_eq!(session.design, open, "nothing changed");
    assert_eq!(session.history_entries().len(), 0);
}

/// [`round_brilliant`] with one concave tier, `Groove`, holding `indices`.
fn grooved_brilliant(indices: &[f64]) -> Design {
    let mut design = round_brilliant();
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: ConcaveTier {
                name: "Groove".to_owned(),
                angle_deg: -40.0,
                indices: indices.to_vec(),
                instructions: String::new(),
                tool: ConcaveTool::Cylinder,
                tool_azimuth_deg: 0.0,
                displacement: [0.0, 0.0, 0.1],
                diameter_ratio: 0.5,
                tool_angle_deg: None,
                motion: ToolMotion::Reciprocating,
            },
        })
        .expect("the groove adds");
    design
}

/// A variant on a smaller gear is one `ReplaceSchedule` when its concave tiers are the open
/// design's own, and that edit obeys the gear rule: it opens when the concave indices fit the
/// smaller wheel. A variant file never holds a concave index off its own wheel (it does not
/// load), but if one did, the edit refuses it instead of writing a design that will not reopen.
#[test]
fn a_variant_on_a_smaller_gear_needs_its_concave_indices_to_fit_the_wheel() {
    let open = grooved_brilliant(&[0.0, 50.0]);
    let mut smaller = open.clone();
    smaller.meta.gear_teeth = 64;
    assert_opens_exactly(&open, &smaller);

    let open = grooved_brilliant(&[0.0, 80.0]);
    let mut smaller = open.clone();
    smaller.meta.gear_teeth = 64;
    let text = replacement_edit(&open, &smaller)
        .expect_err("80 is off a 64-tooth gear")
        .sentence(ReplacementSource::Variant);
    assert!(
        text.starts_with("The design cannot take this variant. "),
        "{text}"
    );
}
