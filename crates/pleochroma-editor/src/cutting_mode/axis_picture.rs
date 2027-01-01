//! The small top and side picture of the crystal axis on the first page of Cutting Mode.
//!
//! The geometry is the cutting sheet's own ([`crate::cut_sheet::axis_diagram`]: the stone seen
//! from above the table as the crown view shows it with the index mark, and from the side with
//! the table up). This module only writes it as SVG path commands, in its 380 x 190 units, so
//! the picture scales with the room it is given.

use crate::cut_sheet::{AxisDiagram, AxisLine, axis_diagram};
use pleochroma_cut_core::SheetOrientation;
use std::fmt::Write as _;

/// What the desktop's axis picture draws.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisPicture {
    /// The picture's width in path units.
    pub width: f32,
    /// The picture's height in path units.
    pub height: f32,
    /// The outlines: the girdle in the top view, the index 0 mark, and the side view's outline.
    pub frame: String,
    /// The crystal axis in both views, drawn as a line and not filled; a ring where the axis
    /// points at the viewer.
    pub axis: String,
    /// The filled dots of the axis, without a line: at the leaning end, and in the middle of the
    /// ring.
    pub axis_dots: String,
    /// The two optic axes of a biaxial stone in both views, as short dashes (a dashed ring where
    /// one points at the viewer); empty for a uniaxial stone.
    pub optic: String,
    /// What the picture shows, in words, for a screen reader.
    pub description: String,
    /// The label of the index mark: the gear's tooth count, as the sheet writes index 0 (`0` for
    /// a gear without teeth).
    pub index_label: String,
    /// The middle of that label, as a fraction of the picture's width.
    pub index_label_x: f32,
    /// The middle of that label, as a fraction of the picture's height.
    pub index_label_y: f32,
}

/// Dashes along one optic axis.
const DASHES: u32 = 9;

/// `line` as [`DASHES`] dashes with gaps of the same length between them.
fn dashed_line(out: &mut String, line: AxisLine) {
    let (from, to) = line.ends();
    let steps = f64::from(2 * DASHES - 1);
    let at = |t: f64| {
        (
            (to.0 - from.0).mul_add(t, from.0),
            (to.1 - from.1).mul_add(t, from.1),
        )
    };
    for dash in 0..DASHES {
        let start = at(f64::from(2 * dash) / steps);
        let end = at(f64::from(2 * dash + 1) / steps);
        let _ = write!(
            out,
            "M {:.1} {:.1} L {:.1} {:.1} ",
            start.0, start.1, end.0, end.1
        );
    }
}

/// The path commands of `diagram`'s optic axes, empty for a uniaxial stone.
fn optic_of(diagram: &AxisDiagram) -> String {
    let mut out = String::new();
    for lines in diagram.optic.into_iter().flatten() {
        match lines.top {
            Some(line) => dashed_line(&mut out, line),
            // Pointing at the viewer: a ring, larger than the Crystal Axis's.
            None => circle(&mut out, diagram.top_centre, 10.0),
        }
        dashed_line(&mut out, lines.side);
    }
    out.trim_end().to_owned()
}

/// A circle as path commands: two half arcs, so it closes without a seam.
fn circle(out: &mut String, (cx, cy): (f64, f64), radius: f64) {
    let _ = write!(
        out,
        "M {:.1} {:.1} A {r:.1} {r:.1} 0 1 1 {:.1} {:.1} A {r:.1} {r:.1} 0 1 1 {:.1} {:.1} Z ",
        cx - radius,
        cy,
        cx + radius,
        cy,
        cx - radius,
        cy,
        r = radius,
    );
}

/// The axis line into `strokes`, and the dot at its positive end into `dots`.
fn line_with_dot(strokes: &mut String, dots: &mut String, line: AxisLine) {
    let (from, to) = line.ends();
    let _ = write!(
        strokes,
        "M {:.1} {:.1} L {:.1} {:.1} ",
        from.0, from.1, to.0, to.1
    );
    circle(dots, to, 4.0);
}

/// The path commands of `diagram`'s outlines.
fn frame_of(diagram: &AxisDiagram) -> String {
    let mut out = String::new();
    circle(&mut out, diagram.top_centre, diagram.top_radius);
    // The index 0 mark: from the middle to just past the girdle, along its own direction.
    let (cx, cy) = diagram.top_centre;
    let (_, mark_end) = diagram.index_mark.ends();
    let _ = write!(
        out,
        "M {cx:.1} {cy:.1} L {:.1} {:.1} ",
        mark_end.0, mark_end.1
    );
    let outline = diagram.side_outline();
    for (index, (x, y)) in outline.iter().enumerate() {
        let command = if index == 0 { 'M' } else { 'L' };
        let _ = write!(out, "{command} {x:.1} {y:.1} ");
    }
    out.push('Z');
    out
}

/// The path commands of `diagram`'s axis in both views: the lines, then the filled dots.
fn axis_of(diagram: &AxisDiagram) -> (String, String) {
    let mut strokes = String::new();
    let mut dots = String::new();
    if let Some(line) = diagram.top_axis {
        line_with_dot(&mut strokes, &mut dots, line);
    } else {
        // Through the table: the axis points at the viewer, a ring around a dot.
        circle(&mut strokes, diagram.top_centre, 6.0);
        circle(&mut dots, diagram.top_centre, 2.0);
    }
    line_with_dot(&mut strokes, &mut dots, diagram.side_axis);
    (
        strokes.trim_end().to_owned(),
        dots.trim_end().to_owned(),
    )
}

/// How far past the end of the index mark the middle of its label stands, in path units.
const LABEL_GAP: f64 = 10.0;

/// The middle of the index mark's label as fractions of the picture's width and height: on the
/// mark's own line, [`LABEL_GAP`] past its end.
fn index_label_place(diagram: &AxisDiagram) -> (f32, f32) {
    let (_, end) = diagram.index_mark.ends();
    let (dx, dy) = diagram.index_mark.direction;
    (
        pleochroma::cast::f64_to_f32(dx.mul_add(LABEL_GAP, end.0) / diagram.size.0),
        pleochroma::cast::f64_to_f32(dy.mul_add(LABEL_GAP, end.1) / diagram.size.1),
    )
}

impl AxisPicture {
    /// The picture of the stone's crystal axis described by `block`.
    #[must_use]
    pub fn new(block: &SheetOrientation) -> Self {
        let diagram = axis_diagram(block);
        let (width, height) = (
            pleochroma::cast::f64_to_f32(diagram.size.0),
            pleochroma::cast::f64_to_f32(diagram.size.1),
        );
        let optic = optic_of(&diagram);
        let description = if optic.is_empty() {
            "The crystal axis in the stone, from above as the crown view shows it with the index \
             mark, and from the side with the table up."
        } else {
            "The crystal axis in the stone, with the two optic axes dashed, from above as the \
             crown view shows it with the index mark, and from the side with the table up."
        };
        let (axis, axis_dots) = axis_of(&diagram);
        let (index_label_x, index_label_y) = index_label_place(&diagram);
        Self {
            width,
            height,
            frame: frame_of(&diagram),
            axis,
            axis_dots,
            optic,
            description: description.to_owned(),
            index_label: diagram.index_label.to_string(),
            index_label_x,
            index_label_y,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cut_sheet::test_block;
    use pleochroma_cut_core::CrystalOrientation;

    #[test]
    fn the_index_mark_carries_the_tooth_count_where_the_mark_ends() {
        for (teeth, offset, label, x, y) in [
            (96, 0.0, "96", 95.0 / 380.0, 10.0 / 190.0),
            (96, 4.0, "96", 0.309_937, 0.068_413_3),
            (96, 24.0, "96", 183.0 / 380.0, 98.0 / 190.0),
            (96, 48.0, "96", 0.25, 186.0 / 190.0),
            (0, 0.0, "0", 0.25, 10.0 / 190.0),
        ] {
            let orientation = CrystalOrientation::from_angles(40.0, 90.0, None);
            let block = SheetOrientation::new(orientation, false, teeth, offset);
            let picture = AxisPicture::new(&block);
            assert_eq!(picture.index_label, label, "{teeth} {offset}");
            let (got_x, got_y) = (
                f64::from(picture.index_label_x),
                f64::from(picture.index_label_y),
            );
            assert!(
                (got_x - x).abs() < 1e-6 && (got_y - y).abs() < 1e-6,
                "{teeth} {offset}: {got_x} {got_y}"
            );
            assert!((0.0..=1.0).contains(&got_x) && (0.0..=1.0).contains(&got_y));
        }
    }

    #[test]
    fn the_picture_has_the_sheets_size_and_is_deterministic() {
        let picture = AxisPicture::new(&test_block(40.0, 90.0));
        assert!((picture.width - 380.0).abs() < f32::EPSILON);
        assert!((picture.height - 190.0).abs() < f32::EPSILON);
        assert_eq!(picture, AxisPicture::new(&test_block(40.0, 90.0)));
        assert_ne!(
            picture.axis,
            AxisPicture::new(&test_block(40.0, 10.0)).axis,
            "the azimuth moves the line in the top view"
        );
        assert!(
            picture.frame.starts_with("M 25.0 98.0 A 70.0 70.0"),
            "{}",
            picture.frame
        );
        assert!(
            picture.frame.contains("L 95.0 20.0"),
            "the index mark points up as in the crown view: {}",
            picture.frame
        );
        assert!(picture.frame.ends_with('Z'));
    }

    #[test]
    fn an_axis_through_the_table_is_a_ring_and_a_dot_in_the_top_view() {
        let upright = AxisPicture::new(&test_block(0.0, 0.0));
        // The strokes are the ring and the side view's line, the dots are filled apart.
        assert_eq!(upright.axis.matches('L').count(), 1, "{}", upright.axis);
        assert!(
            upright.axis.starts_with("M 89.0 98.0 A 6.0 6.0"),
            "{}",
            upright.axis
        );
        for dot in ["A 2.0 2.0", "A 4.0 4.0"] {
            assert!(!upright.axis.contains(dot), "{}", upright.axis);
        }
        assert!(
            upright.axis_dots.starts_with("M 93.0 98.0 A 2.0 2.0"),
            "{}",
            upright.axis_dots
        );
        assert!(
            upright.axis_dots.contains("M 281.0 18.0 A 4.0 4.0"),
            "{}",
            upright.axis_dots
        );
        assert!(!upright.axis_dots.contains('L'), "{}", upright.axis_dots);

        let leaning = AxisPicture::new(&test_block(40.0, 90.0));
        assert_eq!(leaning.axis.matches('L').count(), 2, "{}", leaning.axis);
        assert!(!leaning.axis.contains('A'), "{}", leaning.axis);
        for dot in ["M 131.5 98.0 A 4.0 4.0", "M 332.4 36.7 A 4.0 4.0"] {
            assert!(leaning.axis_dots.contains(dot), "{}", leaning.axis_dots);
        }
        assert!(!leaning.axis_dots.contains("A 2.0 2.0"), "{}", leaning.axis_dots);
        assert!(!leaning.axis_dots.contains('L'), "{}", leaning.axis_dots);
    }

    #[test]
    fn a_biaxial_stone_draws_two_dashed_optic_axes_and_a_uniaxial_one_none() {
        let uniaxial = AxisPicture::new(&test_block(40.0, 90.0));
        assert_eq!(uniaxial.optic, "");
        let mut biaxial = test_block(40.0, 90.0);
        biaxial.biaxial = true;
        biaxial.optic_angle_deg = Some(30.0);
        let picture = AxisPicture::new(&biaxial);
        // Two axes, each dashed in both views (unless one points at the viewer).
        let dashes = usize::try_from(DASHES).expect("a small count");
        assert_eq!(
            picture.optic.matches('L').count(),
            4 * dashes,
            "{}",
            picture.optic
        );
        assert!(picture.description.contains("optic axes"));
    }

    #[test]
    fn the_axis_ends_are_the_sheets_ends() {
        let block = test_block(40.0, 90.0);
        let diagram = axis_diagram(&block);
        let (_, to) = diagram.side_axis.ends();
        let picture = AxisPicture::new(&block);
        assert!(
            picture.axis.contains(&format!("L {:.1} {:.1}", to.0, to.1)),
            "{}",
            picture.axis
        );
    }
}
