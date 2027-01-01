//! Tests for the place of each highlight target in the desktop's Design place.

use super::{GuideStep, HIGHLIGHT_TARGETS, staged_step};
use crate::guide::{SidePanelTab, TargetPlace, target_place};

#[test]
fn every_highlight_target_has_a_place() {
    for &target in HIGHLIGHT_TARGETS {
        let place = target_place(target);
        assert!(place.is_some(), "{target:?} has no place");
        let stage = staged_step(GuideStep::new("Highlight", "").highlight(target));
        let tab = match stage.parameters_tab {
            Some("stone") => Some(SidePanelTab::Stone),
            Some("lighting") => Some(SidePanelTab::Lighting),
            Some("render_output") => Some(SidePanelTab::Render),
            _ if stage.inspector_tab.is_some() || stage.expand_tier_table => {
                Some(SidePanelTab::Tiers)
            }
            _ => None,
        };
        if let Some(tab) = tab {
            assert_eq!(place, Some(TargetPlace::SidePanel(tab)), "{target:?}");
        }
    }
    assert_eq!(target_place("no_such_target"), None);
}

#[test]
fn the_places_of_the_targets_that_had_none() {
    let picture = TargetPlace::Picture;
    let tiers = TargetPlace::SidePanel(SidePanelTab::Tiers);
    let stone = TargetPlace::SidePanel(SidePanelTab::Stone);
    let elsewhere = TargetPlace::Elsewhere;
    for (target, place) in [
        ("snap_pill", picture),
        ("slice_pill", picture),
        ("crystal_axis_toggle", picture),
        ("render_export_button", picture),
        ("keep_trial_button", picture),
        ("solid_viewport", picture),
        ("pattern_add_button", stone),
        ("design_settings", stone),
        ("paths_mode", tiers),
        ("paths_explore_button", tiers),
        ("solve_button", tiers),
        ("new_design_dialog", TargetPlace::StartCardsOrTiers),
        ("", elsewhere),
        ("verdict_badge", elsewhere),
        ("paths_gallery", elsewhere),
        ("library_search", elsewhere),
        ("render_jobs_chip", elsewhere),
    ] {
        assert_eq!(target_place(target), Some(place), "{target:?}");
    }
    assert_eq!(
        [
            SidePanelTab::Tiers,
            SidePanelTab::Stone,
            SidePanelTab::Lighting,
            SidePanelTab::Render,
        ]
        .map(SidePanelTab::index),
        [0, 1, 2, 3]
    );
}
