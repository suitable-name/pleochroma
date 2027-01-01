//! A session with an absent side, and the two palettes of the pattern maps.

use super::*;

#[test]
fn a_one_sided_session_has_no_strip() {
    let side = |design| Some(CompareSide::build(input(design)));
    for (before, after) in [(side(round_brilliant()), None), (None, None)] {
        let session = CompareSession::assemble(before, after, CompareOrigin::Optimize, POSE);
        let mut metrics = SessionMetrics::measure(&session);
        assert!(metrics.begin_tilt(&session).is_none());
        assert!(metrics.begin_pattern(&session).is_none());
        assert_eq!(metrics.strip(90), StripText::default());
    }

    // A side that is there and does not solve keeps its note.
    let session = CompareSession::assemble(
        side(round_brilliant()),
        side(unsolvable()),
        CompareOrigin::Optimize,
        POSE,
    );
    let mut metrics = SessionMetrics::measure(&session);
    assert!(metrics.begin_tilt(&session).is_none());
    assert!(metrics.begin_pattern(&session).is_none());
    assert_eq!(
        metrics.strip(90).note,
        "The after side does not solve into a closed stone, so there are no optical figures to compare."
    );
}

#[test]
fn a_rated_side_holds_both_palettes() {
    let stack = mixed_stack();
    let maps = PaletteMaps::of(&stack);
    let bytes = (MAP_SIZE * MAP_SIZE * 4) as usize;
    for high_contrast in [false, true] {
        let (static_map, reflection_map) = pattern_maps(&stack, high_contrast);
        let shown = maps.shown(high_contrast);
        assert_eq!(shown.static_map.rgba, static_map);
        assert_eq!(shown.reflection_map.rgba, reflection_map);
        assert_eq!(shown.static_map.rgba.len(), bytes);
        assert_eq!(shown.reflection_map.rgba.len(), bytes);
    }
    assert_ne!(maps.standard, maps.high_contrast);
}
