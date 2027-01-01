//! The leader labels of the extra facets and the work a tier without room costs: one
//! facet without room does not end the leader labels of the other tiers, and a tier with no room
//! is not searched once per strictness level.

use super::{
    leaders::{Request, Strictness, Taken, place_leader_labels},
    pieces::label_spots,
    sizes::Measurer,
    tests::{empty_view, layout_of, square, style_of},
    tests_ladder::{blocker_label, rect, sizes_of_the_view, space_of},
    *,
};

/// Two tiers, each labelled inside its big facet and each with a small facet that needs a
/// leader label. The small facet of tier A is the outermost, so it is served first, and it is
/// boxed in: the only free room is a window above the stone that its leader could reach only
/// across other text. The small facet of tier B has free room straight above it.
///
/// The first facet to find no clear spot ends the extra labels of its own tier only: tier B still
/// gets its leader label. Fails when that failure stops the second phase of the whole view (no
/// leader label at all).
#[test]
fn a_facet_without_room_does_not_stop_the_leader_labels_of_the_other_tiers() {
    let pieces = [
        square(0, 100.0, 200.0, 150.0),
        square(1, 105.0, 205.0, 6.0),
        square(2, 310.0, 200.0, 150.0),
        square(3, 330.0, 205.0, 6.0),
    ];
    let style = style_of(&["A", "A", "B", "B"]);
    let sizes = sizes_of_the_view();
    let mut measurer = Measurer::new().expect("the font opens");
    let spots = label_spots(
        &pieces,
        &style,
        &[Some(0), Some(0), Some(1), Some(1)],
        0.06,
        &mut measurer,
        sizes,
    );
    // The window `295..380` by `100..200` above the stone is the only room off the stone; the
    // text on its left lies between it and the small facet of tier A.
    let mut view = empty_view();
    view.labels.extend(
        [
            rect(0.0, 0.0, 295.0, 200.0),
            rect(295.0, 0.0, 380.0, 100.0),
            rect(380.0, 0.0, 560.0, 600.0),
            rect(0.0, 200.0, 100.0, 600.0),
            rect(0.0, 350.0, 560.0, 600.0),
        ]
        .into_iter()
        .map(blocker_label),
    );
    let leaders = place_leader_labels(&Request {
        view: &view,
        layout: &layout_of(PanelKind::Profile),
        pieces: &pieces,
        spots: &spots,
        // Both big facets hold their label; both tiers are labelled already.
        fitted: &[true, false, true, false],
        sizes,
    });
    assert_eq!(leaders.len(), 1, "{leaders:?}");
    assert_eq!(leaders[0].facet_id, 3, "{leaders:?}");
    assert_eq!(leaders[0].label.text, "B");
    assert!(
        leaders[0].label.y < 200.0 && (295.0..=380.0).contains(&leaders[0].label.x),
        "the label sits in the window: {:?}",
        leaders[0].label
    );
}

/// A tier of three small facets with no room at all (text covers the whole view) is not
/// searched once per facet and strictness level. A search that finds no box at all under some
/// box rules is not repeated at the levels with the same box rules: on a side view there are two
/// sets of them (off the stone, and anywhere), so the tier costs `3 x 2` searches, not
/// `3 x 7`.
///
/// Fails when `place_tier` walks every level for every facet: it then counts 21 searches.
#[test]
fn a_tier_with_no_room_is_searched_once_per_facet_and_set_of_box_rules() {
    let pieces = [
        square(0, 250.0, 250.0, 6.0),
        square(1, 290.0, 250.0, 6.0),
        square(2, 330.0, 250.0, 6.0),
    ];
    let style = style_of(&["A", "B", "C"]);
    let sizes = sizes_of_the_view();
    let mut measurer = Measurer::new().expect("the font opens");
    let spots = label_spots(
        &pieces,
        &style,
        &[Some(1), Some(1), Some(1)],
        0.06,
        &mut measurer,
        sizes,
    );
    assert_eq!(spots.len(), 3);
    let waiting: Vec<_> = spots.iter().collect();
    let space = space_of(&pieces, sizes);
    let mut taken = Taken::new(560.0, 600.0);
    taken.add_box(rect(0.0, 0.0, 560.0, 600.0));
    let placed = space.place_tier(&mut taken, &waiting, &TierKey::Id(1));
    assert!(placed.is_none(), "{:?}", placed.map(|(_, leader)| leader));
    assert_eq!(taken.searches, 3 * 2);
    assert!(taken.searches < 3 * Strictness::ALL.len());
}
