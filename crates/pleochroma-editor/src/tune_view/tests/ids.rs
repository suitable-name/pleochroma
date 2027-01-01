//! Tiers named by their stable ID: the cutter's order through every change of the tier list, and
//! which tier can be tuned.

use super::round_brilliant;
use crate::{
    EditorSession,
    session::InlineAngle,
    tune_view::order::{
        apply_custom_order, order_ids, positions_of, tier_infos, tunable_at, tuning_order,
    },
};
use pleochroma_cut_core::{Design, Edit, History, TierId};

/// The names of the first two tiers listed when the order kept by `ids` is applied to `design`.
fn first_two(design: &Design, ids: &[TierId]) -> Vec<String> {
    let infos = tier_infos(design);
    let order = apply_custom_order(&tuning_order(&infos), &positions_of(ids, design));
    order
        .iter()
        .take(2)
        .filter_map(|&tier| infos.iter().find(|info| info.index == tier))
        .map(|info| info.name.clone())
        .collect()
}

#[test]
fn the_cutters_order_follows_its_tiers_through_every_change_of_the_list() {
    let mut design = round_brilliant();
    let ids = order_ids(&[2, 5], &tier_infos(&design));
    let mains = ["Crown Main".to_owned(), "Pavilion Main".to_owned()];

    let mut extra = design.tiers[1].clone();
    extra.name = "Extra".to_owned();
    design
        .apply_edit(Edit::AddTier {
            index: 0,
            tier: extra,
        })
        .expect("the tier is added");
    assert_eq!(first_two(&design, &ids), mains);
    let listed = tier_infos(&design);
    assert!(listed.iter().any(|info| info.name == "Extra"));

    design
        .apply_edit(Edit::MoveTier { from: 3, to: 6 })
        .expect("Crown Main moves");
    assert_eq!(first_two(&design, &ids), mains);

    let back = design
        .apply_edit(Edit::RemoveTier { index: 6 })
        .expect("Crown Main is removed");
    let without = first_two(&design, &ids);
    assert_eq!(without[0], "Pavilion Main");
    assert!(!without.contains(&"Crown Main".to_owned()));

    design.apply_edit(back).expect("the removal is undone");
    assert_eq!(first_two(&design, &ids), mains);
}

#[test]
fn orders_and_ids_translate_and_skip_what_is_not_there() {
    let design = round_brilliant();
    let mut infos = tier_infos(&design);
    let id = design.tier_id_at(5).expect("an id");
    assert_eq!(order_ids(&[], &infos), [] as [TierId; 0]);
    assert_eq!(order_ids(&[0, 5, 42], &infos), vec![id]);
    infos[4].id = None;
    assert_eq!(order_ids(&[0, 5, 42], &infos), [] as [TierId; 0]);
    assert_eq!(positions_of(&[], &design), [] as [usize; 0]);
    assert_eq!(positions_of(&[TierId(9_999), id], &design), vec![5]);
}

#[test]
fn a_listed_tier_carries_its_id() {
    let mut design = round_brilliant();
    let infos = tier_infos(&design);
    assert_eq!(infos.len(), 6);
    for info in &infos {
        assert!(info.id.is_some());
        assert_eq!(info.id, design.tier_id_at(info.index));
    }
    design.tier_ids.clear();
    let infos = tier_infos(&design);
    assert_eq!(infos.len(), 6);
    assert!(infos.iter().all(|info| info.id.is_none()));
}

#[test]
fn a_tier_can_be_tuned_only_when_it_is_free_and_not_vertical() {
    let design = round_brilliant();
    assert!(tunable_at(&design, 5));
    assert!(tunable_at(&design, 2));
    for tier in [4, 0, 7, 8] {
        assert!(!tunable_at(&design, tier), "tier {tier}");
    }
    let mut session = EditorSession::with_history(design, History::new());
    let applied = session.set_tier_angle_from_text(6, "=[Pavilion Main] + 1");
    assert!(
        matches!(applied, Ok(InlineAngle::Applied(_))),
        "{applied:?}"
    );
    assert!(!tunable_at(&session.design, 6), "a driven tier");
    for info in tier_infos(&session.design) {
        assert_eq!(tunable_at(&session.design, info.index), info.tunable());
    }
}
