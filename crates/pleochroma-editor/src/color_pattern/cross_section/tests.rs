//! Tests of the Cross-Section pictures and handles.

use super::*;
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::{
    material::pattern::{PatternAxis, PatternColor, TemplateId, ZoneColor, template},
    rough_plan::colour_fit::zones::ZoneParameter,
};
use std::f64::consts::FRAC_PI_2;

/// A 7 mm stone with no material at hand: the light path is 10 mm.
const STONE: SwatchStone<'static> = SwatchStone {
    path_mm: 10.0,
    width_mm: 7.0,
    host: None,
};

/// A watermelon with solved colors, so the swatches are not the sliders' fallback.
fn solved_watermelon() -> ColorPattern {
    let mut pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
    pattern.base.color = PatternColor::Single(ZoneColor::solved([55.0, 35.0, 140.0], Vec::new()));
    pattern.zones[0].color = PatternColor::Single(ZoneColor::solved(
        [60.0, 35.0, 0.0],
        vec![[560.0, 40.0, 1.0]],
    ));
    pattern
}

/// The six planes of the cube of edge 2 model units centered on the origin.
fn cube_planes() -> Vec<GpuFacetPlane> {
    [
        Vec3::X,
        Vec3::NEG_X,
        Vec3::Y,
        Vec3::NEG_Y,
        Vec3::Z,
        Vec3::NEG_Z,
    ]
    .into_iter()
    .map(|normal| GpuFacetPlane::try_new(normal, -1.0).expect("a valid cube face"))
    .collect()
}

#[test]
fn the_center_of_a_watermelon_is_the_core_and_the_corner_is_the_rim() {
    let pattern = solved_watermelon();
    let scene = scene(&pattern, &STONE);
    let (core, rim) = (scene.swatches[1], scene.swatches[0]);
    assert_ne!(core, rim);
    assert_eq!(scene.color_at(0.0, 0.0, 0.0), core);
    assert_eq!(scene.color_at(3.0, 0.0, 3.0), rim);
}

/// A pattern that follows the Crystal Axis is cut in the frame of the stone's axis (its `+Y`
/// carried onto the axis), so the stone's outline is that of the tilted stone; a pattern with
/// its own axis ignores the stone's axis.
#[test]
fn a_following_pattern_is_cut_in_the_frame_of_the_stones_axis() {
    let follows = template(TemplateId::Bicolor, PatternAxis::FollowsCrystalAxis);
    let own = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    let tilted = scene_oriented(&follows, &STONE, Some(Vec3::X));
    assert_ne!(tilted.frame, ZoneFrame::IDENTITY);
    let carried = tilted.frame.direction(DVec3::Y);
    // The axis is a line: either sign of it is the same frame.
    assert!(
        (carried.dot(DVec3::X).abs() - 1.0).abs() < 1e-9,
        "{carried:?}"
    );
    assert_eq!(
        scene_oriented(&follows, &STONE, Some(Vec3::Y)).frame,
        ZoneFrame::IDENTITY,
        "an axis through the table is the identity"
    );
    assert_eq!(
        scene_oriented(&follows, &STONE, None).frame,
        ZoneFrame::IDENTITY
    );
    assert_eq!(
        scene_oriented(&own, &STONE, Some(Vec3::X)).frame,
        own.axis.frame()
    );
}

/// An independent reference: a two-zone half-space pattern follows a c axis tilted 30 degrees in
/// the YZ plane, `n = (0, cos 30, sin 30)`. The zone of a probe point is the side of the plane
/// through the origin normal to the axis, probed in the stone frame (analytic). The cut through
/// the center of a cube of edge 2 by the plane through its center with unit normal `n` is a
/// polygon of area `4 / max(|n_i|) = 4 / cos 30` (analytic); the identity frame gives 4.
#[test]
fn the_tilted_cross_section_matches_an_analytic_reference() {
    let tilt = 30.0_f32.to_radians();
    let axis = Vec3::new(0.0, tilt.cos(), tilt.sin());
    let mut follows = template(TemplateId::Bicolor, PatternAxis::FollowsCrystalAxis);
    follows.base.color = PatternColor::Single(ZoneColor::solved([55.0, 35.0, 140.0], Vec::new()));
    follows.zones[0].color = PatternColor::Single(ZoneColor::solved(
        [60.0, 35.0, 0.0],
        vec![[560.0, 40.0, 1.0]],
    ));
    let tilted = scene_oriented(&follows, &STONE, Some(axis));
    // Probe points of the stone frame: the upper half is the side `q . n > 0` of the plane
    // through the origin with the tilted axis `n` as its normal (analytic, no kernel).
    let n = DVec3::new(0.0, f64::from(tilt.cos()), f64::from(tilt.sin()));
    for q in [
        DVec3::new(0.5, 0.3, 0.2),
        DVec3::new(-0.4, 1.2, 0.9),
        DVec3::new(0.5, -0.3, -0.2),
        DVec3::new(0.2, 0.1, -0.9),
        DVec3::new(0.2, -0.1, 0.9),
        DVec3::new(-0.3, -1.2, -0.9),
    ] {
        assert!(q.dot(n).abs() > 0.05, "{q:?} is off the plane");
        let p = tilted.frame.inverse_point(q);
        assert_eq!(
            tilted.index_at(p.x, p.y, p.z),
            usize::from(q.dot(n) > 0.0),
            "{q:?}"
        );
    }
    let planes = cube_planes();
    let area = |scene: &SliceScene| {
        let polygon = outline_from_planes(&planes, &scene.frame, 1.0, 0.0, 10.0).expect("a cut");
        polygon
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let b = polygon[(i + 1) % polygon.len()];
                a.0.mul_add(b.1, -(b.0 * a.1))
            })
            .sum::<f64>()
            .abs()
            / 2.0
    };
    let expected = 4.0 / f64::from(tilt.cos());
    assert!(
        (area(&tilted) - expected).abs() < 1e-5,
        "{} vs {expected}",
        area(&tilted)
    );
    let upright = scene_oriented(&follows, &STONE, None);
    assert!(
        (area(&upright) - 4.0).abs() < 1e-6,
        "an axis through the table cuts a square"
    );
}

#[test]
fn the_outline_comes_from_the_given_planes() {
    let pattern = solved_watermelon();
    let scene = scene(&pattern, &STONE);
    let outline = stone_outline_mm(&scene, &cube_planes(), 0.5).expect("the middle is cut");
    assert_eq!(
        outline.len(),
        4,
        "a cube cut through its middle is a square"
    );
    // The cube is two model units wide and the scene's stone is 7 mm wide: the square is 7 mm
    // across, its corners 3.5 mm from the middle.
    let span = |mut values: Vec<f64>| {
        values.sort_by(f64::total_cmp);
        (values[0], values[values.len() - 1])
    };
    let (low_x, high_x) = span(outline.iter().map(|p| p.0).collect());
    let (low_z, high_z) = span(outline.iter().map(|p| p.1).collect());
    assert!((high_x - low_x - 7.0).abs() < 1e-9, "{low_x} {high_x}");
    assert!((high_z - low_z - 7.0).abs() < 1e-9, "{low_z} {high_z}");
    for &(x, z) in &outline {
        assert!(
            (x.abs() - 3.5).abs() < 1e-9 && (z.abs() - 3.5).abs() < 1e-9,
            "{x} {z}"
        );
    }
    // Without planes there is no outline to measure.
    assert!(stone_outline_mm(&scene, &[], 0.5).is_none());
}

#[test]
fn the_slice_picture_has_the_core_in_the_middle() {
    let pattern = solved_watermelon();
    let scene = scene(&pattern, &STONE);
    let plain = SliceStyle {
        selected: None,
        outline: None,
    };
    let image = render_slice_styled(&scene, 0.5, 120, 90, &plain);
    let middle = image.pixel(60, 45);
    assert_eq!(&middle[..3], &scene.swatches[1][..]);
    assert_eq!(image.width, 120);
    assert_eq!(image.height, 90);
}

#[test]
fn a_pattern_without_zones_is_one_color() {
    let mut pattern = template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL);
    pattern.base.color = PatternColor::Single(ZoneColor::solved([50.0, 30.0, 60.0], Vec::new()));
    let scene = scene(&pattern, &STONE);
    assert_eq!(scene.color_at(1.0, 2.0, 3.0), scene.swatches[0]);
    let rod = render_rod(&scene, 100, 100);
    assert_eq!(rod.width, 100);
}

#[test]
fn the_prism_handle_sits_on_its_apothem_and_a_drag_sets_the_radius() {
    let pattern = solved_watermelon();
    let handles = handles_for(1, &pattern.zones[0], true, 7.0);
    assert_eq!(handles.len(), 1);
    let handle = handles[0];
    assert_eq!(handle.parameter, ZoneParameter::ROut);
    // The watermelon core's apothem is 0.2 of the stone width (cut-core's
    // `WATERMELON_CORE_APOTHEM`).
    let apothem_mm = 0.2 * 7.0;
    assert!((handle.x_mm - apothem_mm).abs() < 1e-9);
    assert!(handle.z_mm.abs() < 1e-9);
    let value = dragged_value(&handle, &pattern.zones[0], 0.5 * 7.0, 0.0, true, 7.0).unwrap();
    assert!((value - 0.5).abs() < 1e-9);
}

#[test]
fn a_plane_in_the_cutting_plane_has_an_offset_handle_and_a_plane_across_it_has_none() {
    let split = template(TemplateId::Split, PatternAxis::TABLE_NORMAL);
    let handles = handles_for(1, &split.zones[0], true, 7.0);
    assert_eq!(handles.len(), 1);
    let moved = dragged_value(&handles[0], &split.zones[0], 1.4, 5.0, true, 7.0).unwrap();
    assert!((moved - 0.2).abs() < 1e-9);
    let bicolor = template(TemplateId::Bicolor, PatternAxis::TABLE_NORMAL);
    assert_eq!(handles_for(1, &bicolor.zones[0], true, 7.0).len(), 0);
}

#[test]
fn a_wedge_has_two_rotate_handles_and_the_angle_follows_the_pointer() {
    let sectors = template(TemplateId::Sectors, PatternAxis::TABLE_NORMAL);
    let handles = handles_for(1, &sectors.zones[0], true, 7.0);
    assert_eq!(handles.len(), 2);
    assert!(handles.iter().all(|h| h.kind == 2));
    // The pointer straight up the picture (negative z) is a quarter turn counter-clockwise.
    let angle = dragged_value(&handles[1], &sectors.zones[0], 0.0, -2.0, true, 7.0).unwrap();
    assert!((angle - FRAC_PI_2).abs() < 1e-9, "{angle}");
}

#[test]
fn the_nearest_handle_within_reach_is_picked() {
    let pattern = solved_watermelon();
    let handles = handles_for(1, &pattern.zones[0], true, 7.0);
    let view = View::new(300, 300, 7.0);
    let (fx, fy) = view.to_fraction(handles[0].x_mm, handles[0].z_mm);
    assert_eq!(pick_handle(&handles, view, fx, fy), Some(0));
    assert_eq!(pick_handle(&handles, view, fx + 0.2, fy), None);
}

/// An octagonal prism, 2 model units across the flats and 2 high, as closed planes.
fn octagonal_prism() -> Vec<GpuFacetPlane> {
    let mut planes: Vec<GpuFacetPlane> = (0..8_u8)
        .map(|k| {
            let angle = f32::from(k) * std::f32::consts::FRAC_PI_4;
            GpuFacetPlane::try_new(glam::Vec3::new(angle.cos(), 0.0, angle.sin()), -1.0)
                .expect("a valid prism face")
        })
        .collect();
    planes.push(GpuFacetPlane::try_new(glam::Vec3::Y, -1.0).expect("a valid cap"));
    planes.push(GpuFacetPlane::try_new(glam::Vec3::NEG_Y, -1.0).expect("a valid cap"));
    planes
}

#[test]
fn the_outline_of_an_octagon_is_a_closed_convex_polygon_of_the_stone_width() {
    // One model unit is 3.5 mm, so the stone is 7 mm across the flats.
    let outline = outline_from_planes(&octagonal_prism(), &ZoneFrame::IDENTITY, 3.5, 0.0, 20.0)
        .expect("the middle of the prism is cut");
    assert_eq!(outline.len(), 8);
    let signs: Vec<bool> = (0..outline.len())
        .map(|i| {
            let (first, second, third) = (outline[i], outline[(i + 1) % 8], outline[(i + 2) % 8]);
            let cross = (second.0 - first.0).mul_add(
                third.1 - second.1,
                -((second.1 - first.1) * (third.0 - second.0)),
            );
            cross > 0.0
        })
        .collect();
    assert!(signs.iter().all(|s| *s == signs[0]), "turns one way only");
    let (lowest, highest) = outline.iter().fold((f64::MAX, f64::MIN), |(lo, hi), p| {
        (lo.min(p.0), hi.max(p.0))
    });
    assert!((highest - lowest - 7.0).abs() < 1e-3, "{lowest} {highest}");
    // A frame that moves the pattern origin by 1 mm along x moves the stone the other way.
    let moved = ZoneFrame {
        translation: DVec3::X,
        ..ZoneFrame::IDENTITY
    };
    let shifted = outline_from_planes(&octagonal_prism(), &moved, 3.5, 0.0, 20.0).unwrap();
    let low = shifted.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    assert!((low - (lowest - 1.0)).abs() < 1e-3, "{low}");
}

#[test]
fn a_cut_beyond_the_stone_has_no_outline() {
    // The prism is 7 mm high: a cut 4 mm from the middle misses it.
    assert!(
        outline_from_planes(&octagonal_prism(), &ZoneFrame::IDENTITY, 3.5, 4.0, 20.0).is_none()
    );
    assert!(
        outline_from_planes(&octagonal_prism(), &ZoneFrame::IDENTITY, 3.5, 3.0, 20.0).is_some()
    );
}

#[test]
fn a_picture_point_names_its_zone_and_outside_the_picture_none() {
    let scene = scene(&solved_watermelon(), &STONE);
    let view = View::new(120, 90, 7.0);
    assert_eq!(zone_at(&scene, &view, 0.5, 60.0, 45.0), Some(1));
    assert_eq!(zone_at(&scene, &view, 0.5, 8.0, 6.0), Some(0));
    assert_eq!(zone_at(&scene, &view, 0.5, -1.0, 45.0), None);
    assert_eq!(zone_at(&scene, &view, 0.5, 120.0, 45.0), None);
    assert_eq!(zone_at(&scene, &view, 0.5, 60.0, 90.5), None);
}

#[test]
fn the_styled_slice_keeps_the_selected_zone_and_dims_the_others() {
    let scene = scene(&solved_watermelon(), &STONE);
    let plain = SliceStyle {
        selected: None,
        outline: None,
    };
    let selected = SliceStyle {
        selected: Some(1),
        outline: None,
    };
    let before = render_slice_styled(&scene, 0.5, 120, 90, &plain);
    let after = render_slice_styled(&scene, 0.5, 120, 90, &selected);
    // The core in the middle is untouched; the rim 3 mm to the right got darker.
    assert_eq!(after.pixel(60, 45), before.pixel(60, 45));
    let sum = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
    assert!(sum(after.pixel(86, 45)) < sum(before.pixel(86, 45)));
    // The core's flat side stands 1.4 mm right of the middle (pixel 72): it is drawn in cyan.
    assert!(
        (70..=74).any(|x| {
            let p = after.pixel(x, 45);
            p[0] < 120 && p[1] > 150 && p[2] > 200
        }),
        "the core's edge shows in cyan"
    );
}

#[test]
fn the_styled_slice_dims_outside_the_given_outline() {
    let scene = scene(&solved_watermelon(), &STONE);
    let square = [(-3.0, -3.0), (3.0, -3.0), (3.0, 3.0), (-3.0, 3.0)];
    let style = SliceStyle {
        selected: None,
        outline: Some(&square),
    };
    let image = render_slice_styled(&scene, 0.5, 120, 90, &style);
    let sum = |p: [u8; 4]| u32::from(p[0]) + u32::from(p[1]) + u32::from(p[2]);
    // Both points are in the rim, 2.3 mm above the middle row: x = 60 is inside the square,
    // x = 5 (6.4 mm left) is far outside it.
    assert!(sum(image.pixel(5, 25)) < sum(image.pixel(60, 25)));
    assert_eq!((image.width, image.height), (120, 90));
}

#[test]
fn the_disc_is_transparent_outside_the_stone() {
    let scene = scene(&solved_watermelon(), &STONE);
    let disc = render_slice_disc(&scene, 0.5, 64);
    assert_eq!(disc.pixel(0, 0)[3], 0);
    assert_eq!(disc.pixel(32, 32)[3], 255);
}

#[test]
fn a_handle_says_what_it_sets_and_its_value() {
    let pattern = solved_watermelon();
    let core = &pattern.zones[0];
    let handle = handles_for(1, core, true, 7.0)[0];
    assert_eq!(handle_label(&handle, core, true, 7.0), "Radius 20 %");
    let mut fixed = core.clone();
    if let ZoneShape::CoaxialPrism { r_out, .. } = &mut fixed.shape {
        *r_out = 2.4;
    }
    assert_eq!(handle_label(&handle, &fixed, false, 7.0), "Radius 2.4 mm");

    let mut split = template(TemplateId::Split, PatternAxis::TABLE_NORMAL)
        .zones
        .remove(0);
    if let ZoneShape::HalfSpace { offset, .. } = &mut split.shape {
        *offset = 0.03;
    }
    // A plane has no radius: the rod's handle reads nothing on it.
    assert_eq!(handle_label(&handle, &split, true, 7.0), "");
    let plane = handles_for(1, &split, true, 7.0)[0];
    assert_eq!(handle_label(&plane, &split, true, 7.0), "Offset X 3 %");

    let sectors = template(TemplateId::Sectors, PatternAxis::TABLE_NORMAL);
    let wedge = handles_for(1, &sectors.zones[0], true, 7.0);
    assert_eq!(
        handle_label(&wedge[0], &sectors.zones[0], true, 7.0),
        "Start Angle 0\u{b0}"
    );
    assert_eq!(
        handle_label(&wedge[1], &sectors.zones[0], true, 7.0),
        "End Angle 120\u{b0}"
    );
}

#[test]
fn the_view_maps_pixels_and_fractions_back_and_forth() {
    let view = View::new(200, 100, 6.0);
    let (fx, fy) = view.to_fraction(1.5, -0.5);
    let (x, z) = view.at_fraction(fx, fy);
    assert!((x - 1.5).abs() < 1e-9 && (z + 0.5).abs() < 1e-9);
}
