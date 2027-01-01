//! Tests of the selection hint of a newly selected facet and of the scaled handle hit radius.

use super::{
    HintChange, SelectionContext, driven_hint_due, hint_change, selection_hint_due,
    selection_hint_text,
};
use crate::manipulate::{
    HANDLE_HIT_RADIUS_PX, HandleAvailability, HandleKind, HandleLayout, ScreenPoint,
    handle_hit_radius, hit_test, text,
};

/// A free and a driven selection, each handled twice, the free one also
/// provisional before it is committed. The free hint needs Larger Handles, the driven
/// explanation does not, and neither repeats while nothing changes. Fails when a second
/// frame words the line again, or a provisional tier is explained.
#[test]
fn a_selection_is_explained_once_until_its_context_changes() {
    let context = |provisional, driven: Option<&str>, large_handles| SelectionContext {
        key: (2, provisional),
        label: "P2".to_owned(),
        driven_by: driven.map(str::to_owned),
        large_handles,
        shown: HandleAvailability::ALL,
    };
    let free_hint = "P2 selected. Drag A to tilt it, D to move it in or out, or I to turn it \
                     around the index wheel.";
    let driven_hint = "P2 follows a relation (P2 = P1 - 2), so it has no angle handle. Tilt \
                       the tier it follows, or edit the relation in the Tier form.";
    let shown = |text: &str| HintChange::Show(text.to_owned());

    let provisional = context(true, None, true);
    assert_eq!(hint_change(None, &provisional), HintChange::Clear);
    let committed = context(false, None, true);
    assert_eq!(
        hint_change(Some(&provisional), &committed),
        shown(free_hint)
    );
    assert_eq!(hint_change(Some(&committed), &committed), HintChange::Keep);
    let small = context(false, None, false);
    assert_eq!(hint_change(None, &small), HintChange::Clear);
    assert_eq!(hint_change(Some(&small), &small), HintChange::Keep);

    for large_handles in [false, true] {
        let driven = context(false, Some("P1 - 2"), large_handles);
        assert_eq!(hint_change(None, &driven), shown(driven_hint));
        assert_eq!(hint_change(Some(&driven), &driven), HintChange::Keep);
        let provisional = context(true, Some("P1 - 2"), large_handles);
        assert_eq!(hint_change(None, &provisional), HintChange::Clear);
    }
}

/// The angle tip sits 60 px above the anchor. A press 18 px above the tip
/// misses the normal 12 px radius and grabs it at the large 19.2 px one; 21 px misses both.
/// Fails when the large radius is not 1.6 times the normal one.
#[test]
fn a_press_that_misses_a_normal_handle_still_grabs_a_larger_one() {
    let layout = HandleLayout {
        anchor: ScreenPoint::new(100.0, 100.0),
        angle_tip: ScreenPoint::new(100.0, 40.0),
        depth_tip: ScreenPoint::new(160.0, 100.0),
        index_tip: ScreenPoint::new(40.0, 100.0),
        angle_dir: (0.0, -1.0),
        depth_dir: (1.0, 0.0),
        index_dir: (-1.0, 0.0),
        pixels_per_degree: 2.0,
        pixels_per_mast_unit: 100.0,
        pixels_per_tooth: 10.0,
        index_turns: true,
        fitted: false,
    };
    let near = ScreenPoint::new(100.0, 22.0);
    assert_eq!(hit_test(&layout, near, handle_hit_radius(1.0)), None);
    assert_eq!(
        hit_test(&layout, near, handle_hit_radius(1.6)),
        Some(HandleKind::Angle)
    );
    let far = ScreenPoint::new(100.0, 19.0);
    assert_eq!(hit_test(&layout, far, handle_hit_radius(1.6)), None);
}

#[test]
fn the_selection_hint_shows_for_a_new_committed_selection_with_large_handles() {
    // Nothing was selected before, then tier 3.
    assert!(selection_hint_due(true, None, (3, false)));
    // Another tier selected.
    assert!(selection_hint_due(true, Some((2, false)), (3, false)));
    // Coming back from the provisional slice tier to a committed one.
    assert!(selection_hint_due(true, Some((3, true)), (3, false)));
}

#[test]
fn the_selection_hint_stays_quiet_otherwise() {
    // Normal handles have hover; they never need it.
    assert!(!selection_hint_due(false, None, (3, false)));
    // The same selection re-placed by the next frame (an orbit makes dozens a second).
    assert!(!selection_hint_due(true, Some((3, false)), (3, false)));
    // The provisional slice tier brings its own hint.
    assert!(!selection_hint_due(true, None, (3, true)));
    assert!(!selection_hint_due(true, Some((2, false)), (3, true)));
}

#[test]
fn the_why_hint_is_due_once_per_new_selection_and_never_for_the_slice_tier() {
    assert!(driven_hint_due(None, (3, false)));
    assert!(driven_hint_due(Some((2, false)), (3, false)));
    assert!(!driven_hint_due(Some((3, false)), (3, false)), "same frame");
    assert!(!driven_hint_due(None, (3, true)), "the provisional tier");
}

#[test]
fn a_driven_tier_says_why_whatever_the_handle_size_and_others_keep_the_old_rule() {
    let driven =
        |large, previous| selection_hint_text("P2", Some("P1 - 2"), large, previous, (1, false));
    let expected = text::angle_follows_relation_hint("P2", "P1 - 2");
    assert_eq!(driven(false, None), Some(expected.clone()));
    assert_eq!(driven(true, None), Some(expected));
    assert_eq!(driven(true, Some((1, false))), None, "already announced");

    let free = |large, previous| selection_hint_text("P1", None, large, previous, (0, false));
    assert_eq!(free(true, None), Some(text::handle_select_hint("P1")));
    assert_eq!(free(false, None), None, "only with Larger Handles");
    assert_eq!(free(true, Some((0, false))), None);
}

#[test]
fn the_hit_radius_grows_with_the_handle_scale() {
    assert_eq!(handle_hit_radius(1.0), HANDLE_HIT_RADIUS_PX);
    assert_eq!(handle_hit_radius(1.6), HANDLE_HIT_RADIUS_PX * 1.6);
}
