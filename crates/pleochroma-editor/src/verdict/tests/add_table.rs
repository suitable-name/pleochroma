//! The Add Table fix and the editor rules for its generated row.

use super::{
    brilliant, brilliant_keeping,
    fixes::{apply, position_of, session_of},
};
use crate::{
    retarget::validity::analyze,
    verdict::{
        FixAction, QUICK_ADD_TABLE_MAST, SolveFacts, fix::table::table_width_at, gather, plan_fix,
    },
};
use pleochroma::{
    geometry::{
        meet_solver::{MeetConstraint, MeetNameResolver, TokenResolution},
        stone_metrics::measure_solid,
    },
    render_setup::anchor_width_of,
};
use pleochroma_cut_core::{Design, Edit, TierId, mm_per_unit};

fn without_table() -> Design {
    brilliant_keeping(&[
        "Star",
        "Crown Main",
        "Upper Girdle",
        "Girdle",
        "Pavilion Main",
        "Lower Girdle",
        "Culet",
    ])
}

#[test]
fn a_crown_without_a_table_is_found() {
    let without = without_table();
    let solved = without.solve().expect("every tier is pinned");
    let inputs = gather(&without, Some(&solved), 1.54, None);
    assert!(inputs.missing_table);
    assert_eq!(inputs.solve, SolveFacts::Closed);
    let with_table = brilliant();
    let solved = with_table.solve().expect("every tier is pinned");
    assert!(!gather(&with_table, Some(&solved), 1.54, None).missing_table);
}

#[test]
fn adding_a_table_uses_the_quick_add_height_and_is_one_undo_step() {
    let design = without_table();
    let count = design.tiers.len();
    let solved = design.solve().expect("every tier is pinned");
    assert!(gather(&design, Some(&solved), 1.54, None).missing_table);
    // The quick-add height's table is near the 56 % target, so that height is kept.
    let original = analyze(&design, false).expect("the stone closes");
    let quick = table_width_at(&design, &original, "Table", QUICK_ADD_TABLE_MAST)
        .expect("the quick-add height gives a plausible table");
    assert!(
        (quick - 56.0).abs() <= 10.0,
        "the quick-add table is {quick:.1} % of the stone's width"
    );

    let plan = plan_fix(&design, &FixAction::AddTable, 1.54).expect("plans");
    let Edit::AddTier { index, tier } = &plan.edit else {
        panic!("a table is one AddTier: {:?}", plan.edit);
    };
    assert_eq!(*index, count);
    assert_eq!(tier.name, "Table");
    assert!(tier.angle_deg.abs() < f64::EPSILON && tier.indices.is_empty());
    assert_eq!(
        tier.constraint,
        MeetConstraint::ScaleReference(QUICK_ADD_TABLE_MAST)
    );
    assert_eq!(plan.select, Some(count));

    let mut session = session_of(design);
    apply(&mut session, plan.edit);
    assert_eq!(session.design.tiers.len(), count + 1);
    assert_eq!(session.history.len_undo(), 1, "one undo step");
    // The verdict, recomputed from the new solve, no longer misses a table.
    let solved = session.design.solve().expect("still solves");
    let after = gather(&session.design, Some(&solved), 1.54, None);
    assert!(!after.missing_table);
    assert_eq!(after.solve, SolveFacts::Closed);
    session.undo().expect("undoes");
    assert_eq!(session.design.tiers.len(), count);
}

#[test]
fn a_design_that_has_a_table_gets_none_added() {
    let refusal = plan_fix(&brilliant(), &FixAction::AddTable, 1.54).expect_err("has a table");
    assert!(refusal.contains("already has a table"), "{refusal}");
}

#[test]
fn a_taken_table_name_gets_a_number() {
    let expect_name = |design: &Design, expected| {
        let plan = plan_fix(design, &FixAction::AddTable, 1.54).expect("plans a free name");
        let Edit::AddTier { tier, .. } = plan.edit else {
            panic!("a table is one insertion");
        };
        assert_eq!(tier.name, expected);
    };
    let mut design = without_table();
    expect_name(&design, "Table");
    design.tiers[0].name = "Table".to_owned();
    expect_name(&design, "Table 2");
    design.tiers[1].name = "table 2".to_owned();
    expect_name(&design, "Table 3");
}

#[test]
fn adding_a_table_reserves_aliases_concave_names_and_prior_meet_references() {
    let mut design = without_table();
    design.tiers[0].name = "Star / tAbLe  ".to_owned();
    design.tiers[1].name = "Crown Main / TABLE 2 ".to_owned();
    let mut concave = Design::concave_fixture()
        .concave_tiers
        .into_iter()
        .next()
        .expect("fixture has a concave tier");
    concave.name = "  Table 3  ".to_owned();
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 0,
            tier: concave.clone(),
        })
        .expect("the fixture concave tier can be added");
    concave.name = "Table 5 / Groove".to_owned();
    design
        .apply_edit(Edit::AddConcaveTier {
            index: 1,
            tier: concave,
        })
        .expect("a concave slash name is literal");

    let references = ["Girdle", "Table 4", "Girdle-Table 4"];
    design.tiers[0].imported_meet = Some(MeetConstraint::MeetNamed(
        references.iter().map(|name| (*name).to_owned()).collect(),
    ));
    let before_inputs = design.meet_tier_inputs();
    let before = MeetNameResolver::new(&before_inputs);
    assert_eq!(before.resolve_token("Table 4"), TokenResolution::Unresolved);
    assert!(matches!(
        before.resolve_token("Girdle"),
        TokenResolution::Tiers(_)
    ));

    let plan = plan_fix(&design, &FixAction::AddTable, 1.54).expect("plans a free name");
    let Edit::AddTier { tier, .. } = &plan.edit else {
        panic!("a table is one insertion");
    };
    assert_eq!(tier.name, "Table 5");

    let mut session = session_of(design.clone());
    apply(&mut session, plan.edit);
    assert_eq!(session.history.len_undo(), 1);
    let after_inputs = session.design.meet_tier_inputs();
    let after = MeetNameResolver::new(&after_inputs);
    for reference in references {
        assert_eq!(
            before.resolve_token(reference),
            after.resolve_token(reference),
            "{reference}"
        );
    }
    let solved = session
        .design
        .solve()
        .expect("the design with the table solves");
    assert_eq!(
        gather(&session.design, Some(&solved), 1.54, None).solve,
        SolveFacts::Closed
    );
    session.undo().expect("undo");

    assert_eq!(session.design.tiers, design.tiers);
    assert_eq!(session.design.tier_ids, design.tier_ids);
    assert_eq!(session.design.concave_tiers, design.concave_tiers);
    assert_eq!(session.history.len_undo(), 0);
}

#[test]
fn adding_a_table_checks_names_past_the_old_number_limit() {
    let mut design = without_table();
    // A steep tier already named "Table" reserves that spelling. A dormant reference to the
    // bare word would not do: with no table in the design it resolves to the table added, so
    // the binding check rightly refuses the fix.
    design.tiers[1].name = "Table".to_owned();
    // Dormant references reserve spelling without adding facets to the fixture.
    design.tiers[0].imported_meet = Some(MeetConstraint::MeetNamed(
        std::iter::once("Table (new)".to_owned())
            .chain((2..1000).map(|number| format!("Table {number}")))
            .collect(),
    ));

    let plan = plan_fix(&design, &FixAction::AddTable, 1.54).expect("plans beyond Table 999");
    let Edit::AddTier { tier, .. } = plan.edit else {
        panic!("a table is one insertion");
    };
    assert_eq!(tier.name, "Table 1000");
}

#[test]
fn adding_a_table_uses_the_last_tier_id_and_reports_exhaustion() {
    let mut design = without_table();
    design.next_tier_id = u64::MAX - 1;
    let original = design.clone();
    let plan = plan_fix(&design, &FixAction::AddTable, 1.54).expect("one tier identity remains");
    assert_eq!(design, original);

    let index = design.tiers.len();
    let mut session = session_of(design);
    apply(&mut session, plan.edit);
    assert_eq!(session.design.tier_id_at(index), Some(TierId(u64::MAX - 1)));
    assert_eq!(session.design.next_tier_id, u64::MAX);
    assert_eq!(session.history.len_undo(), 1);
    session.undo().expect("undo");
    assert_eq!(session.design.tiers, original.tiers);
    assert_eq!(session.design.tier_ids, original.tier_ids);

    let mut exhausted = original;
    exhausted.next_tier_id = u64::MAX;
    let before = exhausted.clone();
    let refusal = plan_fix(&exhausted, &FixAction::AddTable, 1.54)
        .expect_err("the scratch addition cannot allocate an identity");
    assert!(
        refusal.contains("Cannot allocate tier identities safely."),
        "{refusal}"
    );
    assert_eq!(exhausted, before);
}

/// The brilliant without its table and with the Star and Crown Main masts raised: at the
/// quick-add height 0.32 the table is bounded by the crown mains, far wider than 56 % of the
/// stone's width, while the star facets keep a live ring below the table.
fn wide_quick_table() -> Design {
    let mut design = brilliant_keeping(&[
        "Star",
        "Crown Main",
        "Girdle",
        "Pavilion Main",
        "Lower Girdle",
        "Culet",
    ]);
    let star = position_of(&design, "Star");
    let crown = position_of(&design, "Crown Main");
    // Star 15 degrees, Crown Main 34.5 degrees (the standard angles), with higher masts.
    design.tiers[star].constraint = MeetConstraint::ScaleReference(0.51);
    design.tiers[crown].constraint = MeetConstraint::ScaleReference(0.70);
    design
}

#[test]
fn a_quick_add_table_far_from_the_target_width_gives_way_to_the_nearest_height() {
    let design = wide_quick_table();
    let original = analyze(&design, false).expect("the stone closes");
    let quick = table_width_at(&design, &original, "Table", QUICK_ADD_TABLE_MAST)
        .expect("the quick-add height gives a plausible table");
    assert!(
        quick > 66.0,
        "the quick-add table is {quick:.1} % of the stone's width"
    );

    let plan = plan_fix(&design, &FixAction::AddTable, 1.54).expect("plans the nearest height");
    let Edit::AddTier { tier, .. } = &plan.edit else {
        panic!("a table is one insertion: {:?}", plan.edit);
    };
    let MeetConstraint::ScaleReference(height) = &tier.constraint else {
        panic!("the table is pinned at a height: {:?}", tier.constraint);
    };
    assert_ne!(
        *height, QUICK_ADD_TABLE_MAST,
        "the quick-add height is too far from 56 %"
    );
    let chosen = table_width_at(&design, &original, &tier.name, *height)
        .expect("the planned height gives a plausible table");
    assert!(
        (chosen - 56.0).abs() < (quick - 56.0).abs(),
        "chosen {chosen:.1} % is nearer 56 % than the quick {quick:.1} %"
    );
    assert!(
        plan.message
            .contains(&format!("{chosen:.0} % of the stone's width")),
        "{}",
        plan.message
    );
}

#[test]
fn adding_a_table_reports_the_width_and_the_height_in_millimetres() {
    let mut design = without_table();
    design.girdle_diameter_mm = Some(10.0);
    let original = analyze(&design, false).expect("the stone closes");
    let plan = plan_fix(&design, &FixAction::AddTable, 1.54).expect("plans");
    let Edit::AddTier { tier, .. } = &plan.edit else {
        panic!("a table is one insertion: {:?}", plan.edit);
    };
    let MeetConstraint::ScaleReference(height) = &tier.constraint else {
        panic!("the table is pinned at a height: {:?}", tier.constraint);
    };
    let percent = table_width_at(&design, &original, &tier.name, *height)
        .expect("the planned height gives a plausible table");
    let width = measure_solid(&original.planes)
        .as_ref()
        .and_then(anchor_width_of);
    let scale = design
        .girdle_diameter_mm
        .zip(width)
        .and_then(|(mm, caliper)| mm_per_unit(mm, caliper))
        .expect("the girdle width gives millimetres");
    let band_top = original
        .girdle_band
        .expect("the brilliant has a girdle band")
        .1;
    let expected = format!(
        "Added a table {percent:.0} % of the stone's width, {:.2} mm above the girdle.",
        (*height - band_top) * scale
    );
    assert_eq!(plan.message, expected);
    assert!(!plan.message.contains("height 0."), "{}", plan.message);
}
