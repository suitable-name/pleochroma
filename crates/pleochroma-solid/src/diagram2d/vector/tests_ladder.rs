//! The leader fallback ladder of the printed views: when the tidiest rung finds no
//! spot, the next rung is taken, down to a label on the stone.
//!
//! The fixtures fill the view with text boxes (the blockers) and leave exactly the room that
//! one rung allows, so each rung's refusal and the next rung's acceptance are certain.

use super::{
    leaders::{LeaderSpace, Request, Strictness, Taken, place_leader_labels},
    pieces::{LabelSpot, label_spots, push_facet_lines},
    shapes::Hull,
    sizes::{Measurer, TextSizes},
    tests::{empty_view, layout_of, square, style_of},
    *,
};
use crate::diagram2d::geometry::TextBox;

/// The box `x0..x1` by `y0..y1`.
pub(super) fn rect(x0: f32, y0: f32, x1: f32, y1: f32) -> TextBox {
    TextBox {
        centre: (f32::midpoint(x0, x1), f32::midpoint(y0, y1)),
        half: ((x1 - x0) / 2.0, (y1 - y0) / 2.0),
    }
}

/// The blockers that leave only the stone's own rectangle (`180..380` by `200..400`) free in a
/// `560 x 600` view.
fn all_but_the_stone() -> Vec<TextBox> {
    vec![
        rect(0.0, 0.0, 560.0, 200.0),
        rect(0.0, 400.0, 560.0, 600.0),
        rect(0.0, 200.0, 180.0, 400.0),
        rect(380.0, 200.0, 560.0, 400.0),
    ]
}

/// The blockers that leave only the stone's rectangle and a corridor straight above it,
/// `240..320` wide and `120..200` tall.
fn all_but_the_stone_and_a_corridor() -> Vec<TextBox> {
    vec![
        rect(0.0, 0.0, 240.0, 200.0),
        rect(320.0, 0.0, 560.0, 200.0),
        rect(240.0, 0.0, 320.0, 120.0),
        rect(0.0, 200.0, 180.0, 400.0),
        rect(380.0, 200.0, 560.0, 400.0),
        rect(0.0, 400.0, 560.0, 600.0),
    ]
}

/// A blocker as a label of the view (what `Taken::of` reads the boxes from).
pub(super) fn blocker_label(area: TextBox) -> VectorLabel {
    VectorLabel {
        text: String::new(),
        weight: Weight::Regular,
        x: area.centre.0,
        y: area.centre.1,
        size: 1.0,
        advance: 0.0,
        baseline_drop: 0.0,
        box_width: area.half.0 * 2.0,
        box_height: area.half.1 * 2.0,
    }
}

/// The leader space of the fixtures: the stone's hull, no ticks (a side view), labels at the
/// size of `sizes`.
pub(super) fn space_of(pieces: &[Piece], sizes: TextSizes) -> LeaderSpace {
    LeaderSpace {
        width: 560.0,
        height: 600.0,
        centre: (280.0, 300.0),
        hull: Hull::of(pieces),
        ticks: None,
        size: sizes.shrunk,
    }
}

/// The text sizes of the empty test view.
pub(super) fn sizes_of_the_view() -> TextSizes {
    let view = empty_view();
    TextSizes::new(view.width, view.height, view.points_per_unit)
}

/// The spot of facet `facet_id` among `spots`.
pub(super) fn spot_of<'a, 'b>(spots: &'a [LabelSpot<'b>], facet_id: usize) -> &'a LabelSpot<'b> {
    spots
        .iter()
        .find(|spot| spot.facet_id == facet_id)
        .expect("the facet has a spot")
}

/// With every spot off the stone taken by other text, a label is refused at the first
/// three rungs (`Clear`, `CrossLeaders`, `OverTicks`: all keep off the stone) and taken at
/// `OverStone`, on the facet's own point, where it covers the start of its leader (no leader
/// line); the three levels after it take it the same way.
///
/// Fails when a tidier rung accepts a spot on the stone, or `OverStone` finds none.
#[test]
fn a_label_that_finds_room_only_on_the_stone_is_refused_until_the_overstone_rung() {
    let pieces = [square(0, 180.0, 200.0, 200.0)];
    let style = style_of(&["A"]);
    let sizes = sizes_of_the_view();
    let mut measurer = Measurer::new().expect("the font opens");
    let spots = label_spots(&pieces, &style, &[Some(0)], 0.06, &mut measurer, sizes);
    let spot = spot_of(&spots, 0);
    let space = space_of(&pieces, sizes);
    let expected_placed = [false, false, false, true, true, true, true];
    for (strictness, placed) in Strictness::ALL.into_iter().zip(expected_placed) {
        let mut taken = Taken::new(560.0, 600.0);
        for area in all_but_the_stone() {
            taken.add_box(area);
        }
        let leader = space.place(&mut taken, spot, strictness);
        assert_eq!(leader.is_some(), placed, "{strictness:?}");
        if let Some(leader) = leader {
            assert!(
                (leader.label.x - spot.centre.0).abs() < 0.01
                    && (leader.label.y - spot.centre.1).abs() < 0.01,
                "{strictness:?}: the label sits on the facet's point: {:?}",
                leader.label
            );
            assert!(
                leader.line.is_none(),
                "{strictness:?}: the label covers the start"
            );
        }
    }
}

/// The whole placement takes the `OverStone` rung when the tier would otherwise go
/// unlabelled: a tier whose only facet has no label inside it and no room off the stone still
/// gets a leader label (on the stone), and is not left among the unlabelled tiers.
///
/// Fails when the ladder stops before `OverStone`: the result is then empty.
#[test]
fn a_tier_with_room_only_on_the_stone_still_gets_its_leader_label() {
    let pieces = [square(0, 180.0, 200.0, 200.0)];
    let style = style_of(&["A"]);
    let sizes = sizes_of_the_view();
    let mut view = empty_view();
    push_facet_lines(&mut view, &pieces);
    view.labels
        .extend(all_but_the_stone().into_iter().map(blocker_label));
    let mut measurer = Measurer::new().expect("the font opens");
    let spots = label_spots(&pieces, &style, &[Some(0)], 0.06, &mut measurer, sizes);
    let leaders = place_leader_labels(&Request {
        view: &view,
        layout: &layout_of(PanelKind::Profile),
        pieces: &pieces,
        spots: &spots,
        fitted: &[false],
        sizes,
    });
    assert_eq!(leaders.len(), 1, "{leaders:?}");
    assert_eq!(leaders[0].facet_id, 0);
    assert_eq!(leaders[0].tier, TierKey::Id(0));
    assert!(leaders[0].line.is_none());
}

/// When every free spot needs a leader across another leader, `Clear` refuses and
/// `CrossLeaders` takes the spot: the new leader starts on its facet, ends in the only room
/// there is (above the stone) and crosses the earlier leader.
///
/// Fails when `Clear` accepts a crossing, or `CrossLeaders` finds no spot.
#[test]
fn a_leader_that_must_cross_another_is_refused_at_clear_and_taken_at_crossleaders() {
    let pieces = [
        square(0, 180.0, 200.0, 200.0),
        square(1, 270.0, 250.0, 20.0),
    ];
    let style = style_of(&["BIG", "A"]);
    let sizes = sizes_of_the_view();
    let mut measurer = Measurer::new().expect("the font opens");
    let spots = label_spots(
        &pieces,
        &style,
        &[Some(0), Some(1)],
        0.06,
        &mut measurer,
        sizes,
    );
    let spot = spot_of(&spots, 1);
    let space = space_of(&pieces, sizes);
    let earlier = ((260.0, 230.0), (300.0, 230.0));
    let mut results = Vec::new();
    for strictness in [Strictness::Clear, Strictness::CrossLeaders] {
        let mut taken = Taken::new(560.0, 600.0);
        for area in all_but_the_stone_and_a_corridor() {
            taken.add_box(area);
        }
        taken.leaders = vec![earlier];
        results.push(space.place(&mut taken, spot, strictness));
    }
    assert!(
        results[0].is_none(),
        "Clear took a crossing leader: {:?}",
        results[0]
    );
    let leader = results[1]
        .as_ref()
        .expect("CrossLeaders finds the corridor");
    assert!(leader.label.y < 200.0, "{:?}", leader.label);
    assert!(
        (240.0..=320.0).contains(&leader.label.x),
        "{:?}",
        leader.label
    );
    let line = leader.line.expect("a leader line");
    assert!(line.from.1 > 230.0 && line.to.1 < 230.0, "{line:?}");
    let t = (line.from.1 - 230.0) / (line.from.1 - line.to.1);
    let x = t.mul_add(line.to.0 - line.from.0, line.from.0);
    assert!(
        (260.0..=300.0).contains(&x),
        "the leader crosses the earlier one at {x}"
    );
}
