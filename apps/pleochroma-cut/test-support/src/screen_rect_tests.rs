//! Tests of [`crate::screen_rect`]: the rectangle and the arithmetic of scroll areas.

use crate::screen_rect::{
    NestedTurn, Rect, Turn, in_place, next_nested_discovery_turn, next_nested_turn, next_turn,
    outer_turn_at_inner_limit,
    scroll_need, shown_part,
};

const fn rect(x: f32, y: f32, w: f32, h: f32) -> Rect {
    Rect { x, y, w, h }
}

/// A scroll area: top 100, bottom 1000.
const AREA: Rect = rect(1400.0, 100.0, 500.0, 900.0);

#[test]
fn a_crop_never_leaves_its_scroll_area() {
    let cases = [
        (
            rect(1400.0, 300.0, 500.0, 1400.0),
            Some(rect(1400.0, 300.0, 500.0, 700.0)),
        ),
        (
            rect(1400.0, 50.0, 500.0, 200.0),
            Some(rect(1400.0, 100.0, 500.0, 150.0)),
        ),
        (
            rect(1500.0, 200.0, 100.0, 100.0),
            Some(rect(1500.0, 200.0, 100.0, 100.0)),
        ),
        (rect(1400.0, 1000.0, 500.0, 50.0), None),
        (rect(0.0, 300.0, 100.0, 100.0), None),
    ];
    for (other, common) in cases {
        assert_eq!(AREA.common(other), common, "{other:?}");
    }
}

#[test]
fn the_moved_rectangle_math_is_unchanged() {
    let a = rect(10.0, 20.0, 30.0, 40.0);
    let b = rect(0.0, 50.0, 20.0, 30.0);
    assert_eq!((a.right(), a.bottom()), (40.0, 60.0));
    assert_eq!(a.center(), (25.0, 40.0));
    assert_eq!(a.union(b), rect(0.0, 20.0, 40.0, 60.0));
    assert_eq!(a.grow(5.0), rect(5.0, 15.0, 40.0, 50.0));
    for (other, held) in [
        (rect(9.0, 19.0, 32.0, 42.0), true),
        (rect(8.9, 20.0, 10.0, 10.0), false),
        (rect(10.0, 20.0, 31.1, 10.0), false),
    ] {
        assert_eq!(a.holds(other), held, "{other:?}");
    }
}

#[test]
fn the_wheel_turns_until_the_element_stands_at_the_top() {
    for (top, need) in [
        (500.0, Some(392.0)),
        (108.5, None),
        (109.0, None),
        (50.0, Some(-58.0)),
    ] {
        assert_eq!(scroll_need(top, 100.0, 8.0), need, "{top}");
    }
    let at = |y: f32| Some(rect(1400.0, y, 500.0, 22.0));
    let cases = [
        (None, None, Turn::Wheel(720.0)),
        (at(500.0), None, Turn::Wheel(392.0)),
        (at(500.0), Some(900.0), Turn::Wheel(392.0)),
        (at(500.0), Some(500.5), Turn::Stop),
        (at(108.0), Some(500.0), Turn::Stop),
        (at(50.0), None, Turn::Wheel(-58.0)),
    ];
    for (seen, last_top, turn) in cases {
        assert_eq!(
            next_turn(AREA, seen, last_top, 8.0),
            turn,
            "{seen:?} {last_top:?}"
        );
    }
}

#[test]
fn nested_scrolling_reveals_only_the_needed_band_of_the_outer_pane() {
    let outer = rect(0.0, 100.0, 640.0, 200.0);
    let inner = |y| rect(16.0, y, 600.0, 160.0);
    let group = |y| rect(24.0, y, 580.0, 72.0);
    assert_eq!(
        next_nested_turn(outer, inner(270.0), group(410.0)),
        Ok(NestedTurn::Outer(42.0)),
    );
    let visible = rect(16.0, 200.0, 600.0, 100.0);
    assert_eq!(
        next_nested_turn(outer, inner(200.0), group(270.0)),
        Ok(NestedTurn::Inner { down: 42.0, visible }),
    );
    assert_eq!(
        next_nested_turn(outer, inner(200.0), group(228.0)),
        Ok(NestedTurn::Shown),
    );
    assert_eq!(
        next_nested_turn(outer, inner(-30.0), group(20.0)),
        Ok(NestedTurn::Outer(-42.0)),
    );
    assert_eq!(
        next_nested_turn(outer, inner(170.0), group(122.0)),
        Ok(NestedTurn::Inner {
            down: -48.0,
            visible: rect(16.0, 170.0, 600.0, 130.0),
        }),
    );
    assert_eq!(
        next_nested_turn(outer, inner(150.0), rect(24.0, 190.0, 580.0, 180.0)),
        Err("the figures cannot fit in both scroll areas"),
    );
    assert_eq!(
        next_nested_turn(outer, inner(150.0), rect(24.0, 190.0, 620.0, 72.0)),
        Err("the figures are clipped sideways"),
    );
}

#[test]
fn discovery_limits_the_inner_wheel_to_the_visible_band_and_requires_the_rows() {
    let outer = rect(0.0, 100.0, 640.0, 200.0);
    let hidden = rect(16.0, 340.0, 600.0, 160.0);
    let clipped = rect(16.0, 210.0, 600.0, 160.0);
    let visible = rect(16.0, 210.0, 600.0, 90.0);
    let title = |y| Some(rect(24.0, y, 580.0, 18.0));

    assert_eq!(
        next_nested_discovery_turn(outer, hidden, None, 72.0, true),
        Ok(NestedTurn::Outer(112.0)),
    );
    for (forward, down) in [(true, 45.0), (false, -45.0)] {
        assert_eq!(
            next_nested_discovery_turn(outer, clipped, None, 72.0, forward),
            Ok(NestedTurn::Inner { down, visible }),
        );
    }
    assert_eq!(
        next_nested_discovery_turn(outer, clipped, title(270.0), 72.0, true),
        Ok(NestedTurn::Inner { down: 42.0, visible }),
    );
    assert_eq!(
        next_nested_discovery_turn(outer, clipped, title(202.0), 72.0, false),
        Ok(NestedTurn::Inner { down: -8.0, visible }),
    );
    assert_eq!(
        next_nested_discovery_turn(outer, clipped, title(225.0), 72.0, true),
        Err("the tilt caption is in view but its three rows are not"),
    );
    assert_eq!(
        next_nested_discovery_turn(outer, clipped, None, 180.0, true),
        Err("the figures cannot fit in both scroll areas"),
    );
}

#[test]
fn an_inner_pane_at_its_limit_releases_the_remaining_scroll_to_the_outer_pane() {
    let outer = rect(0.0, 100.0, 640.0, 200.0);
    let inner = rect(16.0, 200.0, 600.0, 160.0);
    let group = rect(24.0, 260.0, 580.0, 72.0);
    assert_eq!(
        next_nested_turn(outer, inner, group),
        Ok(NestedTurn::Inner {
            down: 32.0,
            visible: rect(16.0, 200.0, 600.0, 100.0),
        }),
    );
    assert_eq!(outer_turn_at_inner_limit(outer, inner, group), Some(32.0));
    assert_eq!(
        next_nested_turn(
            outer,
            rect(16.0, 168.0, 600.0, 160.0),
            rect(24.0, 228.0, 580.0, 72.0),
        ),
        Ok(NestedTurn::Shown),
    );
    let inner = rect(16.0, 50.0, 600.0, 160.0);
    let group = rect(24.0, 80.0, 580.0, 72.0);
    assert_eq!(outer_turn_at_inner_limit(outer, inner, group), Some(-20.0));
    assert_eq!(
        outer_turn_at_inner_limit(outer, inner, rect(24.0, 20.0, 580.0, 72.0)),
        None,
    );
    assert_eq!(
        outer_turn_at_inner_limit(outer, inner, rect(24.0, 105.0, 580.0, 72.0)),
        None,
    );
}

#[test]
fn an_element_is_in_place_whole_or_filling_the_area() {
    let what = "the RESULTS heading";
    let at = |y: f32, h: f32| Some(rect(1400.0, y, 500.0, h));
    let refused = || Err("the RESULTS heading does not come into view".to_owned());
    for (seen, placed) in [
        (None, false),
        (at(108.0, 22.0), true),
        (at(108.0, 1400.0), true),
        (at(300.0, 1400.0), false),
        (at(60.0, 22.0), false),
        (at(979.0, 22.0), true),
    ] {
        let expected = match seen {
            Some(element) if placed => Ok(element),
            _ => refused(),
        };
        assert_eq!(in_place(what, seen, AREA, 8.0), expected, "{seen:?}");
    }

    let shown = |y: f32| shown_part("the inspector", rect(1400.0, y, 500.0, 1400.0), AREA, 150.0);
    assert_eq!(shown(108.0), Ok(rect(1400.0, 108.0, 500.0, 892.0)));
    assert_eq!(shown(850.0), Ok(rect(1400.0, 850.0, 500.0, 150.0)));
    assert_eq!(
        shown(851.0),
        Err("the inspector shows 149 px of its height, less than 150".to_owned())
    );
    assert_eq!(
        shown(1200.0),
        Err("the inspector shows 0 px of its height, less than 150".to_owned())
    );
}

#[test]
fn rectangles_share_an_area_only_when_they_overlap() {
    let r = rect(10.0, 20.0, 30.0, 40.0);
    for (at, inside) in [
        ((10.0, 20.0), true),
        ((39.9, 59.9), true),
        ((40.0, 30.0), false),
        ((20.0, 60.0), false),
        ((9.9, 30.0), false),
        ((20.0, 19.9), false),
    ] {
        assert_eq!(r.contains(at), inside, "{at:?}");
    }
    for (other, shared) in [
        (r, true),
        (rect(39.0, 59.0, 5.0, 5.0), true),
        (rect(40.0, 20.0, 5.0, 5.0), false),
        (rect(10.0, 60.0, 5.0, 5.0), false),
        (rect(0.0, 20.0, 10.0, 5.0), false),
        (rect(10.0, 0.0, 5.0, 20.0), false),
    ] {
        assert_eq!(r.overlaps(other), shared, "{other:?}");
        assert_eq!(other.overlaps(r), shared, "{other:?}");
    }
}
