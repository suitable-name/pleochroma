//! A row names its tier by identity; the list highlights the design tier the selection holds.

use super::{Pick, pick, selectable};
use crate::{
    EditorModel, MainWindow, TuneModel,
    gui::editor::{
        state::EditorState,
        trials::test_support::brilliant,
        tune_panel::{actions::wire, present::tier_row},
    },
};
use pleochroma_cut_core::{Edit, History, TierId};
use pleochroma_editor::{
    EditorSession,
    tune_view::{ListInput, Side, TierInfo, listed_tier, next_untuned, tier_row_views},
};
use slint::ComponentHandle;
use std::{collections::BTreeSet, sync::atomic::Ordering};

#[test]
fn a_pick_says_whether_another_tier_was_picked() {
    for (selected, wanted, expected) in [
        (1, None, Pick::Refused),
        (-1, None, Pick::Refused),
        (1, Some(1), Pick::Same),
        (1, Some(5), Pick::Moved(5)),
        (-1, Some(0), Pick::Moved(0)),
    ] {
        assert_eq!(pick(selected, wanted), expected, "{selected} {wanted:?}");
    }
}

#[test]
fn a_step_without_a_window_answers_no() {
    pleochroma_cut_ui_units::on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        // No setup: the hub has no handles.
        wire(&ui);
        let before = ui.global::<EditorModel>().get_selected_tier_index();
        assert!(!ui.global::<TuneModel>().invoke_step_tier("id-1".into(), 1));
        assert_eq!(
            ui.global::<EditorModel>().get_selected_tier_index(),
            before
        );
    });
}

fn state() -> EditorState {
    EditorState::fresh_from_session(EditorSession::with_history(brilliant(), History::new()))
}

fn infos() -> Vec<TierInfo> {
    [
        (1, Side::Crown, false),
        (4, Side::Girdle, false),
        (5, Side::Pavilion, false),
        (7, Side::Crown, true),
    ]
    .into_iter()
    .map(|(index, side, driven)| TierInfo {
        index,
        id: u64::try_from(index).ok().map(TierId),
        code: index.to_string(),
        name: format!("Tier {index}"),
        angle_deg: if side == Side::Girdle { 90.0 } else { 40.0 },
        side,
        driven,
        relation: driven.then(|| "C1".into()),
    })
    .collect()
}

#[test]
fn a_facet_pick_highlights_its_design_tier_in_a_reordered_list() {
    let infos = infos();
    let selected = listed_tier(&infos, 1);
    let rows: Vec<_> = tier_row_views(&ListInput {
        infos: &infos,
        order: &[5, 7, 1, 4],
        baseline: &[],
        accepted: &BTreeSet::new(),
        selected,
    })
    .into_iter()
    .map(|row| tier_row(row, 3))
    .collect();
    assert!(rows[2].selected);
    assert_eq!(rows[2].tier, 1);
    assert!(!rows[0].selected);
    assert_eq!(rows[0].id.as_str(), "3:flat:5");
}

#[test]
fn a_non_tunable_facet_selects_its_row_without_enabling_a_tune_request() {
    let infos = infos();
    let state = state();
    for tier in [4, 7] {
        assert_eq!(listed_tier(&infos, tier), usize::try_from(tier).ok());
        let row = state.tier_form_identity(usize::try_from(tier).expect("a position"));
        assert_eq!(selectable(&state, &row), None);
    }
    // Deselect, omitted table/culet and out-of-range rows clear the Tune choice.
    for tier in [-1, 0, 9, i32::MAX] {
        assert_eq!(listed_tier(&infos, tier), None);
    }
}

#[test]
fn a_stale_row_cannot_select_the_tier_that_replaced_its_old_position() {
    let mut state = state();
    let row = state.tier_form_identity(5);
    let girdle = state.tier_form_identity(4);
    assert_eq!(selectable(&state, &row), Some(5));

    state
        .apply(Edit::MoveTier { from: 5, to: 1 })
        .expect("the tier moves");
    assert_eq!(selectable(&state, &row), Some(1));

    state
        .apply(Edit::RemoveTier { index: 1 })
        .expect("the tier is removed");
    assert_eq!(selectable(&state, &row), None);

    let epoch = state.design_epoch.load(Ordering::Relaxed);
    let other_design = format!("{}:flat:3", epoch + 7);
    assert_eq!(selectable(&state, &other_design), None);
    assert_eq!(selectable(&state, ""), None);
    assert_eq!(selectable(&state, &girdle), None);
}

#[test]
fn next_uses_the_next_tier_identity_rather_than_the_list_position() {
    let infos = infos();
    let next = next_untuned(
        &[5, 7, 1, 4],
        Some(5),
        &|tier| {
            infos
                .iter()
                .any(|info| info.index == tier && info.tunable())
        },
        &BTreeSet::new(),
    )
    .expect("another tunable tier");
    assert_eq!(next, 1);
    assert_eq!(
        listed_tier(&infos, i32::try_from(next).expect("tier fits")),
        Some(1)
    );
}
