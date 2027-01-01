//! The profile panel's two handles: the directions their projected levers point and where
//! their tips can land.

use super::*;

#[test]
fn profile_levers_point_at_least_a_right_angle_apart() {
    let layout = layout();
    let profile = layout.panel(PanelKind::Profile).expect("the profile");
    let mut carried = 0_usize;
    for angle in [10.0_f64, 45.0, 80.0] {
        for tooth in 0..TEETH {
            let facet = tier(angle, &[f64::from(tooth)]);
            let frame = frame_at(&layout, &facet, f64_to_f32(f64::from(tooth)), 0.3);
            let Some(handles) = panel_handles(&frame, profile) else {
                continue;
            };
            carried += 1;
            let l = handles.layout;
            let dot = l
                .angle_dir
                .0
                .mul_add(l.depth_dir.0, l.angle_dir.1 * l.depth_dir.1);
            assert!(
                dot <= 1e-6,
                "{angle} deg at index {tooth}: levers {dot} apart"
            );
            // Azimuth 0 and 180 degrees (teeth 0 and 48) put the facet normal in the
            // projection plane, so the levers are perpendicular there.
            if tooth == 0 || tooth == 48 {
                assert!(
                    dot.abs() <= 1e-4,
                    "{angle} deg at index {tooth}: the levers are perpendicular, got {dot}"
                );
            }
            // The quarter-turn azimuths face the viewer, with the levers opposite.
            if angle == 10.0 && (tooth == 24 || tooth == 72) {
                assert!(
                    dot < -0.9,
                    "index {tooth} at 10 degrees has opposite levers, got {dot}"
                );
            }
        }
    }
    assert!(carried > 0, "the profile carries some of the tested facets");
}

#[test]
fn profile_tips_can_coincide_when_the_levers_are_opposite() {
    let layout = small_layout();
    let profile = layout.panel(PanelKind::Profile).expect("the profile");
    let facet = tier(10.0, &[24.0]);
    let frame = frame_at_radius(&layout, &facet, Some(24.0), 0.5, 0.175);
    let handles = panel_handles(&frame, profile).expect("the profile carries the facet");
    assert!(handles.available.angle && handles.available.depth);
    let l = handles.layout;
    let dot = l
        .angle_dir
        .0
        .mul_add(l.depth_dir.0, l.angle_dir.1 * l.depth_dir.1);
    assert!(dot < -0.9, "the levers are opposite: {dot}");
    let gap = (l.angle_tip.x - l.depth_tip.x).hypot(l.angle_tip.y - l.depth_tip.y);
    assert!(
        gap < 1e-3,
        "opposite levers land on one pixel: {:?} and {:?}",
        l.angle_tip,
        l.depth_tip
    );
}
