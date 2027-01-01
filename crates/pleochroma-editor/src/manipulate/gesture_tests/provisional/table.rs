//! Horizontal slice planning and edits at the table boundary.

use super::*;
use pleochroma_cut_core::expected_orbit;

/// A table slice out of a level camera: a screen-horizontal line through the frame's
/// middle row spans a horizontal plane, and cutting the left side keeps its normal upward
/// (`+0.0`, the crown side).
fn table_slice() -> ProvisionalSlice {
    let line = SliceLine {
        a: ScreenPoint::new(200.0, 300.0),
        b: ScreenPoint::new(600.0, 300.0),
        size: ScreenSize::new(800.0, 600.0),
        pose: pleochroma_solid::preview::CameraPose {
            yaw: 0.5,
            pitch: 0.0,
            roll: 0.0,
            distance: 4.0,
            pan: [0.0, 0.0],
        },
    };
    ProvisionalSlice::build(
        line,
        SliceSide::Left,
        corners(),
        &committed_design(),
        7,
        true,
    )
    .expect("a long horizontal line has a plane")
}

#[test]
fn no_table_slice_name_can_preserve_a_stored_table_reference() {
    let control = table_slice();
    let tier = control.tier().unwrap();
    assert_eq!(tier.angle_deg.to_bits(), 0.0_f64.to_bits());
    assert_eq!(tier.indices, [] as [f64; 0]);
    let line = control.line;
    let mut design = committed_design();
    design.tiers[0].imported_meet = Some(named(&["Table"]));
    let before = design.clone();
    let inputs = design.meet_tier_inputs();
    assert_eq!(
        MeetNameResolver::new(&inputs).resolve_token("Table"),
        TokenResolution::Unresolved
    );
    assert!(plan_slice(&line, SliceSide::Left, &corners(), &design, true).is_none());
    let slice = ProvisionalSlice::build(line, SliceSide::Left, corners(), &design, 7, true);
    assert!(slice.is_none());
    assert_eq!(design, before);
    assert_eq!(design.tier_ids, before.tier_ids);
    assert_eq!(design.next_tier_id, before.next_tier_id);
}

#[test]
fn nudging_a_table_slice_off_zero_brings_its_orbit_back() {
    let mut slice = table_slice();
    let tier = slice.tier().expect("the provisional tier");
    assert_eq!(tier.angle_deg.to_bits(), 0.0_f64.to_bits());
    assert!(tier.indices.is_empty(), "a table has no index positions");
    let hint = slice.hint(text::InputStyle::Pointer);
    assert!(
        hint.contains("1 facet at 0.0 deg.") && !hint.contains("index "),
        "{hint}"
    );
    let index = slice.snapped.index;
    assert!(
        slice.apply_step(Step::Teeth(1)).is_none(),
        "a table has no index positions to turn"
    );
    assert_eq!(slice.snapped.index, index);
    assert!(slice.apply_step(Step::Angle(0.5)).is_some());
    let tier = slice.tier().expect("the provisional tier");
    assert_eq!(tier.angle_deg, 0.5);
    assert_eq!(tier.indices, expected_orbit(index, 8, true, 96));
    assert!(
        slice.hint(text::InputStyle::Pointer).contains("index "),
        "{}",
        slice.hint(text::InputStyle::Pointer)
    );
}
