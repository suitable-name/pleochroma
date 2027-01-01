//! The orientation marker's tip caption names the gear's own tooth 0: `96` on a
//! 96 gear, not a fixed `0`.

use super::{SolidRasterizer, SolidStyle, overlays::TipLabel, project, tests::unit_box_mesh};
use crate::{mesh_cache::CachedMesh, stroke::round_to_i32};
use glam::DVec3;
use pleochroma::optics::raytracer::Camera;

#[test]
fn the_tip_caption_is_the_gears_tooth_count_and_zero_when_unknown() {
    let gear = SolidStyle {
        gear_teeth: 96,
        ..SolidStyle::default()
    };
    let mut tip = TipLabel::default();
    assert_eq!(tip.text(&gear), "96");
    let other = SolidStyle {
        gear_teeth: 80,
        ..SolidStyle::default()
    };
    assert_eq!(tip.text(&other), "80");
    assert_eq!(
        tip.text(&SolidStyle::default()),
        "0",
        "no gear: the fallback"
    );
}

/// The tip text is kept: for the same gear a frame builds no string (the same buffer, at the
/// same address, with the same capacity), and the gear's change writes it again. Fails when
/// the text is built anew on every call.
#[test]
fn the_tip_text_is_written_once_per_gear() {
    let gear = SolidStyle {
        gear_teeth: 96,
        ..SolidStyle::default()
    };
    let mut tip = TipLabel::default();
    let first = tip.text(&gear).as_ptr();
    for _ in 0..3 {
        assert_eq!(tip.text(&gear).as_ptr(), first, "the text was rebuilt");
    }
    let other = SolidStyle {
        gear_teeth: 80,
        ..SolidStyle::default()
    };
    assert_eq!(tip.text(&other), "80");
    assert_eq!(tip.text(&gear), "96");
}

/// The orientation tick is an overlay: it is drawn over the stone, never depth-tested against
/// it. Seen from `-X` (yaw -90 degrees) the tick toward `+X` runs through the box and lies
/// behind its `-X` face; the pixel at the middle of the tick is the box's, and in the marker
/// color all the same. Fails when the tick is depth-tested (the face hides it), or loses its
/// color. The high-contrast marker color must differ from the default's, or the style would
/// change nothing.
#[test]
fn the_marker_tick_shows_through_the_stone_in_the_marker_color() {
    const SIZE: u32 = 128;
    assert_ne!(
        SolidStyle::default().marker_color,
        SolidStyle::high_contrast().marker_color,
        "the high-contrast style has its own marker color"
    );
    let camera = Camera::new(-std::f32::consts::FRAC_PI_2, 0.3, 5.0, 42.0)
        .expect("a fixed pose is a valid camera");
    let mesh = unit_box_mesh();
    let radius = CachedMesh::from_mesh(unit_box_mesh())
        .expect("a test mesh is tiny")
        .marker_radius();
    let size = f32::from(u16::try_from(SIZE).expect("small"));
    let middle = project(&camera, DVec3::new(radius * 0.625, 0.0, 0.0), size, size)
        .expect("the middle of the tick is in front");
    let render = |style: &SolidStyle| {
        let mut rasterizer = SolidRasterizer::new(SIZE, SIZE);
        rasterizer.render(&mesh, &camera, style);
        rasterizer
    };
    let marker = [1, 250, 2];
    let with = render(&SolidStyle {
        marker_color: marker,
        ..SolidStyle::default()
    });
    let without = render(&SolidStyle {
        show_orientation_marker: false,
        ..SolidStyle::default()
    });
    let (x, y) = (round_to_i32(middle.0), round_to_i32(middle.1));
    let mut shown = 0;
    for (dx, dy) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
        let (px, py) = (
            u32::try_from(x + dx).expect("inside the frame"),
            u32::try_from(y + dy).expect("inside the frame"),
        );
        let at = |rasterizer: &SolidRasterizer| {
            let start = (py as usize * SIZE as usize + px as usize) * 4;
            rasterizer.color()[start..start + 3].to_vec()
        };
        if at(&with) == marker {
            shown += 1;
            assert_ne!(
                at(&without),
                marker,
                "the stone's own pixel is not marker colored"
            );
            assert!(
                without.pick_at(px, py).is_some(),
                "({px}, {py}) lies on the stone, in front of the tick"
            );
        }
    }
    assert!(
        shown > 0,
        "no marker colored pixel at the middle of the tick"
    );
}

#[test]
fn the_drawn_marker_differs_between_a_96_gear_and_the_fallback() {
    let mesh = unit_box_mesh();
    let camera = Camera::new(0.5, 0.4, 5.0, 42.0).expect("a fixed pose is a valid camera");
    let draw = |gear_teeth: u32| {
        let style = SolidStyle {
            show_orientation_marker: true,
            gear_teeth,
            ..SolidStyle::default()
        };
        let mut rasterizer = SolidRasterizer::new(160, 160);
        rasterizer.render(&mesh, &camera, &style);
        rasterizer.color().to_vec()
    };
    assert_ne!(draw(96), draw(0), "the caption reads 96, not 0");
    assert_eq!(draw(96), draw(96), "and it is repeatable");
}
