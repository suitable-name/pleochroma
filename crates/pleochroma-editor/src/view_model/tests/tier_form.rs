//! The Tier form's fields of a row (`tier_form_fields`): the tier table's rows and the Next
//! recipes' Tier form come from the same source, so a row and the form it opens agree field for
//! field, a driven tier shows its relation, and an edit recipe starts from what the form shows.

use crate::{
    EditorSession,
    guide::{TierEntry, resolve_tier},
    view_model::{row_format::*, rows::*},
};
use pleochroma_cut_core::{Edit, TierTarget};

/// Every field the Tier form shows a picked row comes from `tier_form_fields`, the same source
/// the row builders read: a row with a depth target and a legacy-labelled tier agree with the
/// form field for field.
#[test]
fn a_row_and_the_form_show_the_same_fields() {
    let mut state = EditorSession::from_template(crate::guide::lesson_start_spec(5), 5);
    let depth_row = state
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Pavilion Main")
        .expect("the lesson design has a pavilion main");
    state
        .apply(Edit::SetTierTarget {
            index: depth_row,
            target: Some(TierTarget::DepthMm(2.2)),
        })
        .expect("the target applies");
    let legacy_row = state
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Crown Main")
        .expect("the lesson design has a crown main");
    state.design.tiers[legacy_row].name = "2".to_owned();
    let n_d = state.design.effective_refractive_index();
    let rows = tier_items_stale(&state.design, n_d);
    assert!(rows.len() >= state.design.tiers.len());
    for (index, row) in rows.iter().take(state.design.tiers.len()).enumerate() {
        let form = tier_form_fields(&state.design, index).expect("the tier has a form");
        assert_eq!(form.index, row.index, "row {index}");
        assert_eq!(form.name, row.name, "row {index}");
        assert_eq!(form.indices, row.indices_full, "row {index}");
        assert_eq!(form.constraint_kind, row.constraint_kind, "row {index}");
        assert_eq!(form.constraint_text, row.constraint_text, "row {index}");
        if state.design.relation_text(index).is_none() {
            assert_eq!(form.angle, row.angle_full, "row {index}");
        }
    }
    let depth_row = tier_form_fields(&state.design, depth_row).expect("the target row has a form");
    assert_eq!(depth_row.constraint_kind, 3);
    assert_eq!(depth_row.constraint_text, "2.2");
    assert!(
        tier_form_fields(&state.design, state.design.tiers.len()).is_none(),
        "a row past the end has no form"
    );
}

/// The rows, the Tier form and `full_angle_text` write an angle the same way.
#[test]
fn full_angle_text_is_the_text_of_the_tier_form() {
    let state = EditorSession::from_template(crate::guide::lesson_start_spec(5), 5);
    let rows = tier_items_stale(&state.design, state.design.effective_refractive_index());
    for (index, tier) in state.design.tiers.iter().enumerate() {
        let text = full_angle_text(tier.angle_deg);
        let form = tier_form_fields(&state.design, index).expect("the tier has a form");
        assert_eq!(text, rows[index].angle_full, "row {index}");
        if state.design.relation_text(index).is_none() {
            assert_eq!(text, form.angle, "row {index}");
        }
    }
    assert_eq!(full_angle_text(-34.700_000_002_980_23), "34.7");
    assert_eq!(full_angle_text(-0.0), "0");
}

/// A driven tier's form shows its relation with `=` first, and resubmitting that form unchanged
/// keeps the tier driven: the edit recipe starts from the form's own fields.
#[test]
fn a_driven_tier_shows_its_relation_in_the_form() {
    let mut state = EditorSession::from_template(crate::guide::lesson_start_spec(4), 4);
    state
        .generate_step_series_linked("Step", "30", "4", 3, "0:12:96", "")
        .expect("the ladder generates");
    let driven = state
        .design
        .tiers
        .iter()
        .position(|tier| tier.name == "Step2")
        .expect("the ladder made Step2");
    let relation = state
        .design
        .relation_text(driven)
        .expect("Step2 follows Step1");
    let form = tier_form_fields(&state.design, driven).expect("the driven tier has a form");
    assert_eq!(form.angle, format!("={relation}"));
    assert_eq!(form.name, "Step2");
    let unchanged = resolve_tier(&state.design, &TierEntry::of("Step2"))
        .expect("the row resolves as the form shows it");
    assert_eq!(unchanged.angle, form.angle);
    let renamed = resolve_tier(&state.design, &TierEntry::of("Step2").rename("Rung2"))
        .expect("the rename resolves as the form shows it");
    assert_eq!(renamed.angle, form.angle);
    assert_eq!(renamed.name, "Rung2");
    let row = usize::try_from(renamed.index).expect("a small row index");
    let changed = state
        .set_tier_relation(row, &renamed.angle)
        .expect("the relation reads");
    assert!(
        changed.is_none(),
        "resubmitting the form's relation changes nothing"
    );
    assert!(state.is_driven(row), "Step2 stays driven");
}
