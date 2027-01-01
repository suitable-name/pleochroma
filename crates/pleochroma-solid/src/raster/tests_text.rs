//! The texts of the Solid raster: a label is drawn where its measured box says, at the
//! size of the display scale, not at all when it would overhang its facet, and a second frame
//! with the same texts shapes and rasterizes nothing.

use super::{
    SolidRasterizer, SolidStyle,
    shading::{MIN_LABEL_LUMA_STEP, luma},
    tests::{two_quads_camera, two_quads_mesh, unit_box_mesh},
    tests_exact::no_marker,
    tests_rules::labeled_quads,
};
use crate::{
    ceil_to_i32, floor_to_i32,
    text::{TextRole, Typesetter, centred_pen, drawn_box},
};
use glam::Vec3;
use pleochroma::optics::raytracer::Camera;

/// The pixels (`x`, `y`) at which two frames of one size differ.
fn changed_pixels(a: &SolidRasterizer, b: &SolidRasterizer) -> Vec<(u32, u32)> {
    assert_eq!((a.width(), a.height()), (b.width(), b.height()));
    let width = a.width() as usize;
    a.color()
        .as_chunks::<4>()
        .0
        .iter()
        .zip(b.color().as_chunks::<4>().0.iter())
        .enumerate()
        .filter(|(_, (left, right))| left != right)
        .map(|(index, _)| {
            (
                u32::try_from(index % width).expect("a pixel column"),
                u32::try_from(index / width).expect("a pixel row"),
            )
        })
        .collect()
}

/// A `400 x 400` frame of the two quads, the near one labelled `label`, at `display_scale`.
fn near_label_at(label: &str, display_scale: f32) -> SolidRasterizer {
    let style = SolidStyle {
        facet_labels: vec![label.to_string(), String::new()],
        display_scale,
        ..no_marker()
    };
    let mut raster = SolidRasterizer::new(400, 400);
    raster.render(&two_quads_mesh(), &two_quads_camera(), &style);
    raster
}

/// A Cyrillic label (letters the old 5 x 7 font did not have) is drawn, and every pixel it
/// changes lies inside the measured box of its run placed at the facet's centre (plus one
/// pixel for the centroid's rounding).
///
/// Fails when the label is not drawn (nothing changes), is drawn as a placeholder in another
/// place, or is placed from a box other than the one the shaper measured.
#[test]
fn a_cyrillic_facet_label_draws_inside_its_measured_box() {
    let blank = labeled_quads(400, ["", ""]);
    let labelled = labeled_quads(400, ["Грань", ""]);
    let mut text = Typesetter::new().expect("the fonts open");
    let run = text.shape("Грань", TextRole::FacetLabel, 1.0);
    let pen = centred_pen(&run, 200.0, 200.0);
    let local = drawn_box(&run);
    let (left, top) = (pen.0 + local.left, pen.1 + local.top);
    let (right, bottom) = (pen.0 + local.right, pen.1 + local.bottom);
    let changed = changed_pixels(&blank, &labelled);
    assert!(
        changed.len() > 10,
        "the label is drawn: {} px changed",
        changed.len()
    );
    for (x, y) in changed {
        let (x, y) = (x.cast_signed(), y.cast_signed());
        assert!(
            (floor_to_i32(left) - 1..=ceil_to_i32(right) + 1).contains(&x)
                && (floor_to_i32(top) - 1..=ceil_to_i32(bottom) + 1).contains(&y),
            "pixel ({x}, {y}) is outside the box ({left}, {top}) to ({right}, {bottom})"
        );
    }
}

/// The ink of a label is as tall as the capitals of the role at the display scale: at 1.0,
/// 1.5 and 2.0 the rows an `H` changes number the table's cap height within a pixel (the
/// anti-aliased edge rows may add one more), and never fewer than 7.
///
/// Fails when the scale does not reach the label (the span stays that of scale 1), or the floor
/// of 7 pixels is lost.
#[test]
fn a_facet_label_follows_the_display_scale() {
    let metrics = Typesetter::new().expect("the fonts open").metrics();
    let mut spans = Vec::new();
    for scale in [1.0_f32, 1.5, 2.0] {
        let changed = changed_pixels(&near_label_at("", scale), &near_label_at("H", scale));
        let top = changed
            .iter()
            .map(|&(_, y)| y)
            .min()
            .expect("an H is drawn");
        let bottom = changed
            .iter()
            .map(|&(_, y)| y)
            .max()
            .expect("an H is drawn");
        let rows = (bottom - top + 1) as f32;
        let cap = metrics.cap_height_px(TextRole::FacetLabel, scale);
        assert!(
            rows >= cap - 1.0 && rows <= cap + 2.0,
            "scale {scale}: {rows} rows against a cap height of {cap}"
        );
        assert!(rows >= 7.0, "scale {scale}: {rows} rows is under 7");
        spans.push(rows);
    }
    assert!(
        spans[2] > spans[0] + 3.0,
        "twice the scale has a clearly taller H: {spans:?}"
    );
}

/// A label wider than its facet is left out: the frame is the blank frame's, byte for byte,
/// while a label that fits is drawn (the control).
///
/// Fails when the text is drawn over the facet's edge (the overhang rule is dropped) or when the
/// control is not drawn (the test would pass on a frame that never draws labels).
#[test]
fn a_label_wider_than_its_facet_is_left_out() {
    let fov_tan = two_quads_camera().fov_tan;
    let span = 400.0 * 0.5 / (5.0 * fov_tan);
    let mut text = Typesetter::new().expect("the fonts open");
    let wide = (1..=200)
        .map(|count| "M".repeat(count))
        .find(|label| drawn_box(&text.shape(label, TextRole::FacetLabel, 1.0)).width() > span * 1.1)
        .expect("some run of capitals is wider than the facet");
    let blank = labeled_quads(400, ["", ""]);
    assert!(
        !changed_pixels(&blank, &labeled_quads(400, ["M", ""])).is_empty(),
        "control: a label that fits is drawn"
    );
    assert_eq!(
        blank.color(),
        labeled_quads(400, [&wide, ""]).color(),
        "{} letters are wider than the facet and are left out",
        wide.len()
    );
}

/// A second frame with the same texts shapes nothing and rasterizes no glyph, nor does one drawn
/// after a resize (the typesetter outlives the buffers); the status of a frame whose fonts
/// opened is empty.
///
/// Fails when the typesetter is rebuilt per frame or lost by a resize (the counters grow), and
/// when a frame that drew its texts reports an error or skipped glyphs.
#[test]
fn a_second_frame_shapes_nothing() {
    let style = SolidStyle {
        facet_labels: vec!["P1".to_string(), "Ä2".to_string()],
        gear_teeth: 96,
        ..SolidStyle::default()
    };
    let camera: Camera = two_quads_camera();
    let mesh = two_quads_mesh();
    let mut raster = SolidRasterizer::new(400, 400);
    assert_eq!(raster.text_stats().shaped_runs, 0, "no text before a frame");
    raster.render(&mesh, &camera, &style);
    let first = raster.text_stats();
    assert!(
        first.shaped_runs >= 3 && first.rasterized_glyphs > 0,
        "the first frame shaped its texts: {first:?}"
    );
    assert_eq!(raster.text_status(), super::TextStatus::default());
    raster.render(&mesh, &camera, &style);
    assert_eq!(raster.text_stats(), first, "the second frame");
    raster.resize(380, 380).expect("a small size");
    raster.render(&mesh, &camera, &style);
    assert_eq!(raster.text_stats(), first, "the frame after a resize");
    assert_eq!(raster.text_status(), super::TextStatus::default());
    // A copy of the rasterizer starts without the typesetter: it shapes its own.
    let mut copy = raster.clone();
    assert_eq!(copy.text_stats().shaped_runs, 0, "a copy has no typesetter");
    copy.render(&unit_box_mesh(), &camera, &style);
    assert!(copy.text_stats().shaped_runs > 0);
}

/// Turned through the light, the near facet takes every shade from dark to light, and on each
/// the label's most contrasting pixel (the middle of a stem, drawn in the full label color at
/// three times the scale) differs from the fill under it by at least
/// [`MIN_LABEL_LUMA_STEP`] in luminance.
///
/// Fails when the label color stops following the fill (a fixed color keeps no contrast on the
/// shades near its own), and when the angles do not reach both a dark and a light fill (the
/// test would then not turn the facet through the shades).
#[test]
fn a_label_keeps_its_contrast_on_every_shade_the_light_gives_the_facet() {
    let mut fills = Vec::new();
    for step in 0..=9_u8 {
        let degrees = f32::from(step) * 20.0;
        let angle = degrees.to_radians();
        let style = SolidStyle {
            facet_labels: vec!["H".to_string(), String::new()],
            display_scale: 3.0,
            key_light_dir: Vec3::new(angle.sin(), 0.0, angle.cos()),
            ambient: 0.05,
            diffuse: 0.95,
            rim_strength: 0.0,
            ..no_marker()
        };
        let mut labelled = SolidRasterizer::new(400, 400);
        labelled.render(&two_quads_mesh(), &two_quads_camera(), &style);
        let mut blank = SolidRasterizer::new(400, 400);
        let bare = SolidStyle {
            facet_labels: Vec::new(),
            ..style
        };
        blank.render(&two_quads_mesh(), &two_quads_camera(), &bare);
        let width = 400_usize;
        let rgb = |raster: &SolidRasterizer, index: usize| {
            let at = index * 4;
            [
                raster.color()[at],
                raster.color()[at + 1],
                raster.color()[at + 2],
            ]
        };
        let (mut best, mut fill) = (0.0_f32, rgb(&blank, 200 * width + 200));
        for index in 0..width * width {
            let (label, under) = (rgb(&labelled, index), rgb(&blank, index));
            let step = (luma(label) - luma(under)).abs();
            if step > best {
                (best, fill) = (step, under);
            }
        }
        assert!(
            best >= MIN_LABEL_LUMA_STEP,
            "light at {degrees} degrees: fill {fill:?}, the label steps only {best}"
        );
        fills.push(luma(fill));
    }
    let (low, high) = fills.iter().fold((f32::MAX, f32::MIN), |(low, high), &l| {
        (low.min(l), high.max(l))
    });
    assert!(
        low < 60.0 && high > 150.0,
        "the light turns the fill through the shades: {low} to {high}"
    );
}
