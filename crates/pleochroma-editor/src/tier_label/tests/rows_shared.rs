//! The complete tier table shares one label computation with meet text, Retarget, forms and
//! adoption.

use super::*;
use crate::{
    EditorSession,
    adoption::{AdoptionBaseline, kept_pinned, refusal},
    test_support::{imported, named, tier_with_indices},
};
use pleochroma::geometry::meet_solver::MeetConstraint;
use pleochroma_cut_core::{Design, Edit, PreformSpec};
use std::collections::BTreeSet;

/// Six pavilion tiers in stored order: a nameless first, an old-style number, three rows
/// meeting that old-style tier by name, and a last row whose real name is the first row's
/// code. Their codes are `P1` to `P6`.
fn shared_design() -> Design {
    let mut session = EditorSession::fresh();
    let specs: [(&str, f64, MeetConstraint); 6] = [
        ("", -40.0, MeetConstraint::ScaleReference(0.5)),
        ("2", -41.0, MeetConstraint::ScaleReference(0.5)),
        ("Alpha", -42.0, named(&["2"])),
        ("Delta", -43.0, named(&["2"])),
        ("Gamma", -44.0, named(&["2"])),
        ("P1", -45.0, MeetConstraint::ScaleReference(0.5)),
    ];
    for (index, (name, angle, constraint)) in specs.into_iter().enumerate() {
        let tier = tier_with_indices(name, angle, &[0.0, 24.0], constraint);
        session.apply(Edit::AddTier { index, tier }).unwrap();
    }
    session.design
}

fn rows_share_one_computation_and_show_the_same_names() {
    let design = shared_design();
    let n_d = design.effective_refractive_index();
    let codes: Vec<String> = design
        .tier_codes()
        .flat
        .into_iter()
        .map(|label| label.code)
        .collect();
    assert_eq!(codes, ["P1", "P2", "P3", "P4", "P5", "P6"]);
    let (rows, computed) =
        probe::count_computations(|| crate::view_model::rows::tier_items_stale(&design, n_d));
    assert_eq!(computed, 1, "one code list per complete row list");
    let names: Vec<&str> = rows.iter().map(|row| row.name.as_str()).collect();
    assert_eq!(names, ["P1", "P2", "Alpha", "Delta", "Gamma", "P1"]);
    assert_eq!(rows[5].code, "P6");
    for row in &rows[2..=4] {
        assert_eq!(row.constraint_text, "P2");
        assert_eq!(row.meet_partners_text, "meets tier 2 (P2)");
    }
    // The last row's real name wins over its displayed code and keeps the tier reachable
    // by that name, not by its code.
    assert_eq!(crate::tier_save::tier_shown_as(&design, "P1"), None);
    assert_eq!(crate::tier_save::tier_shown_as(&design, "P2"), Some(1));
    assert_eq!(
        crate::tier_save::tier_shown_as(&design, "P6"),
        None,
        "its real name replaces the code it would be shown by"
    );
    let (planned, computed) =
        probe::count_computations(|| crate::retarget::plan::tier_display_names(&design));
    assert_eq!(planned, names);
    assert_eq!(computed, 1);
}

fn forms_and_messages_follow_the_same_rule() {
    let design = shared_design();
    let rows =
        crate::view_model::rows::tier_items_stale(&design, design.effective_refractive_index());
    assert_eq!(
        crate::tier_save::meets_as_shown(&design, &named(&["2"])),
        Some(named(&["P2"]))
    );
    assert_eq!(
        crate::tier_save::meets_as_shown(&design, &named(&["P2"])),
        None
    );
    // The tier form shows P2 for the old-style "2" tier and hands the old-style name back.
    let mut shown = design.tiers[1].clone();
    shown.name = rows[1].name.clone();
    assert_eq!(shown.name, "P2");
    assert_eq!(
        crate::tier_save::as_stored(&design, 1, shown),
        design.tiers[1]
    );
    assert_eq!(
        crate::tier_save::unnaming_blocked_message(&design, 1, ""),
        Some(
            "Cannot clear the name 'P2': Alpha, Delta, Gamma meet it by name. Change those tiers \
             first."
                .to_string()
        )
    );
    assert_eq!(
        crate::tier_label::numbered_tier_label(&design, 1),
        "tier 2 (P2)"
    );
    assert_eq!(
        crate::tier_label::message_tier_label(&design, 1),
        "tier 2 (P2)"
    );
    assert_eq!(crate::tier_label::message_tier_label(&design, 2), "Alpha");
}

fn adoption_uses_the_same_rule() {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    let legacy = imported(
        tier_with_indices(
            "2",
            -43.0,
            &[0.0, 24.0, 48.0, 72.0],
            MeetConstraint::ScaleReference(1.0),
        ),
        MeetConstraint::MeetExisting,
    );
    let girdle = imported(
        tier_with_indices(
            "",
            90.0,
            &[0.0, 24.0, 48.0, 72.0],
            MeetConstraint::ScaleReference(1.0),
        ),
        MeetConstraint::MeetExisting,
    );
    design.tiers = vec![legacy, girdle];
    let both = refusal(&design, &kept_pinned(&design, None)).expect("both blocks keep a depth");
    assert_eq!(
        both.to_string(),
        "Nothing is adopted: tier 1 (P1) and tier 2 (G1) are the only fixed depths of their \
         blocks, and every block needs one."
    );
    let mut reported = design;
    reported.tiers[0].imported_meet = Some(MeetConstraint::ScaleReference(0.9));
    let baseline = AdoptionBaseline::capture(&reported, Some(&BTreeSet::from([0])));
    reported.tiers[0].constraint = MeetConstraint::ScaleReference(0.9);
    let report = baseline
        .report(&reported, &[])
        .expect("the adopted tier is compared");
    assert_eq!(report.shifts[0].label, "tier 1 (P1)");
    assert_eq!(
        report.sentence(),
        "tier 1 (P1)'s meet lands 0.1000 in mast units deeper than its pinned depth."
    );
}

#[test]
fn complete_rows_share_one_label_computation_with_real_meet_references() {
    rows_share_one_computation_and_show_the_same_names();
    forms_and_messages_follow_the_same_rule();
    adoption_uses_the_same_rule();
}
