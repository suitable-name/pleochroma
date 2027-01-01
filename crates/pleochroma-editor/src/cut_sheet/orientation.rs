//! The Orientation block of the printed cutting sheet: the lines of
//! [`SheetOrientation`] and a small top and side diagram of the crystal axis in the stone.
//!
//! The diagram is an inline SVG built from the angles alone, so it is deterministic and the
//! sheet stays one self-contained file. The block's look comes from the sheet's stylesheet
//! (`section.orientation`), so it reads like the other blocks of the additional information:
//! its heading over a thick rule, the lines beside the diagram, the sheet's font.

use super::html::html_escape;
use pleochroma_cut_core::SheetOrientation;
use pleochroma_text::FAMILY;
use std::fmt::Write as _;

/// Ink of the stone outline and the labels.
const INK: &str = "#333333";
/// Ink of the crystal axis (it must read on a black and white print too, so it is also thick).
const AXIS_INK: &str = "#b91c1c";
/// The diagram's size in SVG units.
const WIDTH: f64 = 380.0;
/// See [`WIDTH`].
const HEIGHT: f64 = 190.0;

/// One number as the diagram writes it: a decimal with one place.
fn n(value: f64) -> String {
    format!("{value:.1}")
}

/// A line through `centre` along `direction`, reaching `reach` each way, in the diagram's units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisLine {
    /// Where the line crosses the stone's middle.
    pub centre: (f64, f64),
    /// The unit direction (SVG axes: x to the right, y down).
    pub direction: (f64, f64),
    /// How far the line reaches either way from the centre.
    pub reach: f64,
}

impl AxisLine {
    /// The two ends: first the one at `-reach`, then the one at `+reach` (the dotted end).
    #[must_use]
    pub fn ends(&self) -> ((f64, f64), (f64, f64)) {
        let (cx, cy) = self.centre;
        let (dx, dy) = self.direction;
        (
            (dx.mul_add(-self.reach, cx), dy.mul_add(-self.reach, cy)),
            (dx.mul_add(self.reach, cx), dy.mul_add(self.reach, cy)),
        )
    }
}

/// The geometry of the crystal axis diagram, as data: the cutting sheet draws it as an SVG
/// ([`orientation_svg`]) and desktop Cutting Mode draws it with the same numbers.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AxisDiagram {
    /// The picture's size.
    pub size: (f64, f64),
    /// The middle of the top view (the stone seen from above the table).
    pub top_centre: (f64, f64),
    /// The radius of the girdle outline in the top view.
    pub top_radius: f64,
    /// The axis projected onto the table; `None` for an axis through the table (it then points at
    /// the viewer).
    pub top_axis: Option<AxisLine>,
    /// The dashed mark of index 0 in the top view: from the top centre out past the girdle.
    pub index_mark: AxisLine,
    /// The label of the index 0 mark: the gear's tooth count, as the sheet writes index 0 (`96`;
    /// `0` for a gear without teeth).
    pub index_label: u32,
    /// The middle of the side view (the stone seen from the side, table up).
    pub side_centre: (f64, f64),
    /// The axis in the vertical plane of the axis, leaning right by its tilt.
    pub side_axis: AxisLine,
    /// The two optic axes of a biaxial stone, drawn dashed; `None` for a uniaxial stone.
    pub optic: Option<[OpticLines; 2]>,
}

/// One optic axis in both views of the diagram.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpticLines {
    /// Its projection onto the table; `None` when it points at the viewer.
    pub top: Option<AxisLine>,
    /// Its projection onto the side view's plane (the vertical plane of the Crystal Axis).
    pub side: AxisLine,
}

/// A line shorter than this, in direction units, is drawn as a point at the viewer.
const POINT_AT_VIEWER: f64 = 0.01;

/// `direction` (model frame, any sign) in both views, seen with the side view's plane at
/// `azimuth_deg`. Lines are foreshortened like the top view's Crystal Axis.
fn optic_lines(direction: glam::DVec3, azimuth_deg: f64, diagram: &AxisDiagram) -> OpticLines {
    let d = if direction.y < 0.0 {
        -direction
    } else {
        direction
    };
    let (sin_p, cos_p) = azimuth_deg.to_radians().sin_cos();
    let along = d.x.mul_add(cos_p, d.z * sin_p);
    OpticLines {
        top: (d.x.hypot(d.z) > POINT_AT_VIEWER).then_some(AxisLine {
            centre: diagram.top_centre,
            direction: top_view(d.x, d.z),
            reach: diagram.top_radius * 0.9,
        }),
        side: AxisLine {
            centre: diagram.side_centre,
            direction: (along, -d.y),
            reach: diagram.side_axis.reach,
        },
    }
}

impl AxisDiagram {
    /// The corners of the side view's outline: crown, girdle and pavilion.
    #[must_use]
    pub fn side_outline(&self) -> [(f64, f64); 6] {
        let (x, y) = self.side_centre;
        [
            (x - 60.0, y),
            (x - 40.0, y - 28.0),
            (x + 40.0, y - 28.0),
            (x + 60.0, y),
            (x, y + 62.0),
            (x - 60.0, y),
        ]
    }
}

/// `(world_x, world_z)` as an SVG direction in the top view, drawn in the crown view's frame
/// (`pleochroma_solid::diagram2d`'s crown projection): azimuth 0 straight up, azimuth growing
/// clockwise, so screen right is world z and screen up is world x.
fn top_view(world_x: f64, world_z: f64) -> (f64, f64) {
    (world_z, -world_x)
}

/// The geometry of the axis diagram of `block`, for the top view and the side view.
///
/// The top view shows the stone as the crown view does: azimuth 0 up, clockwise; the dashed
/// mark is index 0, labelled with the tooth count. The side view shows the axis in the
/// vertical plane of the axis.
#[must_use]
pub fn axis_diagram(block: &SheetOrientation) -> AxisDiagram {
    let axis = &block.orientation.axis;
    let (sin_t, cos_t) = axis.tilt_deg().to_radians().sin_cos();
    let (sin_p, cos_p) = axis.azimuth_deg().to_radians().sin_cos();
    let (sin_z0, cos_z0) = block
        .index_zero_azimuth_deg()
        .unwrap_or(0.0)
        .to_radians()
        .sin_cos();
    let top_centre = (95.0, 98.0);
    let top_radius = 70.0;
    let mut diagram = AxisDiagram {
        size: (WIDTH, HEIGHT),
        top_centre,
        top_radius,
        top_axis: (axis.tilt_deg() > 0.5).then_some(AxisLine {
            centre: top_centre,
            direction: top_view(sin_t * cos_p, sin_t * sin_p),
            reach: top_radius * 0.9,
        }),
        index_mark: AxisLine {
            centre: top_centre,
            direction: top_view(cos_z0, sin_z0),
            reach: top_radius + 8.0,
        },
        index_label: block.gear_teeth,
        side_centre: (285.0, 98.0),
        side_axis: AxisLine {
            centre: (285.0, 98.0),
            direction: (sin_t, -cos_t),
            reach: 80.0,
        },
        optic: None,
    };
    diagram.optic = block
        .optic_axes()
        .map(|axes| axes.map(|direction| optic_lines(direction, axis.azimuth_deg(), &diagram)));
    diagram
}

/// Ink of the optic axes: thinner and dashed, so they read apart from the Crystal Axis in print.
const OPTIC_INK: &str = "#1d4ed8";

/// The dashed optic axes of `geometry` in both views, and their legend.
fn optic_axes_svg(out: &mut String, geometry: &AxisDiagram) {
    let Some(optic) = geometry.optic else {
        return;
    };
    let dashed = |out: &mut String, line: AxisLine| {
        let (from, to) = line.ends();
        let _ = write!(
            out,
            "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{OPTIC_INK}\" \
             stroke-width=\"1.5\" stroke-dasharray=\"5 4\"/>",
            n(from.0),
            n(from.1),
            n(to.0),
            n(to.1),
        );
    };
    for lines in optic {
        if let Some(line) = lines.top {
            dashed(out, line);
        } else {
            let (cx, cy) = geometry.top_centre;
            let _ = write!(
                out,
                "<circle cx=\"{}\" cy=\"{}\" r=\"10\" fill=\"none\" stroke=\"{OPTIC_INK}\" \
                 stroke-width=\"1.5\" stroke-dasharray=\"4 3\"/>",
                n(cx),
                n(cy),
            );
        }
        dashed(out, lines.side);
    }
    let _ = write!(
        out,
        "<text x=\"4\" y=\"12\" text-anchor=\"start\" font-size=\"11\" fill=\"{OPTIC_INK}\" \
         font-family=\"{FAMILY}, sans-serif\">Dashed: optic axes</text>"
    );
}

/// The axis line with a dot at the positive end.
fn axis_line(out: &mut String, line: AxisLine) {
    let (from, to) = line.ends();
    let _ = write!(
        out,
        "<line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{AXIS_INK}\" stroke-width=\"3\" \
         stroke-linecap=\"round\"/>\
         <circle cx=\"{}\" cy=\"{}\" r=\"4\" fill=\"{AXIS_INK}\"/>",
        n(from.0),
        n(from.1),
        n(to.0),
        n(to.1),
        n(to.0),
        n(to.1),
    );
}

/// A text label.
fn label(out: &mut String, at: (f64, f64), anchor: &str, text: &str) {
    let _ = write!(
        out,
        "<text x=\"{}\" y=\"{}\" text-anchor=\"{anchor}\" font-size=\"11\" fill=\"{INK}\" \
         font-family=\"{FAMILY}, sans-serif\">{}</text>",
        n(at.0),
        n(at.1),
        html_escape(text)
    );
}

/// The axis diagram of `block` as inline SVG: the top view on the left, the side view on the
/// right.
#[must_use]
pub(super) fn orientation_svg(block: &SheetOrientation) -> String {
    let geometry = axis_diagram(block);
    let mut out = String::new();
    let _ = write!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{}\" height=\"{}\" viewBox=\"0 0 {} {}\" \
         role=\"img\" aria-label=\"The crystal axis in the stone, from above and from the side\">",
        n(geometry.size.0),
        n(geometry.size.1),
        n(geometry.size.0),
        n(geometry.size.1)
    );

    // Top view: the girdle outline, the index 0 mark, the axis projected onto the table.
    let top = geometry.top_centre;
    let radius = geometry.top_radius;
    let (dx, dy) = geometry.index_mark.direction;
    let (_, mark_end) = geometry.index_mark.ends();
    let _ = write!(
        out,
        "<circle cx=\"{}\" cy=\"{}\" r=\"{}\" fill=\"none\" stroke=\"{INK}\" stroke-width=\"1.5\"/>\
         <line x1=\"{}\" y1=\"{}\" x2=\"{}\" y2=\"{}\" stroke=\"{INK}\" stroke-width=\"1\" \
         stroke-dasharray=\"3 3\"/>",
        n(top.0),
        n(top.1),
        n(radius),
        n(top.0),
        n(top.1),
        n(mark_end.0),
        n(mark_end.1),
    );
    // The label sits just past the mark: beyond a sideways mark, above or beside an upright one.
    let (anchor, at) = if dx > 0.3 {
        ("start", (mark_end.0 + 4.0, mark_end.1 + 4.0))
    } else if dx < -0.3 {
        ("end", (mark_end.0 - 4.0, mark_end.1 + 4.0))
    } else if dy < 0.0 {
        ("middle", (mark_end.0, mark_end.1 - 4.0))
    } else {
        ("end", (mark_end.0 - 6.0, mark_end.1 + 4.0))
    };
    label(&mut out, at, anchor, &geometry.index_label.to_string());
    if let Some(line) = geometry.top_axis {
        axis_line(&mut out, line);
    } else {
        // Through the table: the axis points at the viewer.
        let _ = write!(
            out,
            "<circle cx=\"{}\" cy=\"{}\" r=\"6\" fill=\"none\" stroke=\"{AXIS_INK}\" \
             stroke-width=\"3\"/><circle cx=\"{}\" cy=\"{}\" r=\"2\" fill=\"{AXIS_INK}\"/>",
            n(top.0),
            n(top.1),
            n(top.0),
            n(top.1)
        );
    }
    label(
        &mut out,
        (top.0, 184.0),
        "middle",
        "Top view (as the crown view)",
    );

    // Side view: crown, girdle and pavilion outline; the axis leans by its tilt.
    let side = geometry.side_centre;
    let corners = geometry
        .side_outline()
        .map(|corner| format!("{},{}", n(corner.0), n(corner.1)))
        .join(" ");
    let _ = write!(
        out,
        "<polygon points=\"{corners}\" fill=\"none\" stroke=\"{INK}\" \
         stroke-width=\"1.5\" stroke-linejoin=\"round\"/>",
    );
    axis_line(&mut out, geometry.side_axis);
    optic_axes_svg(&mut out, &geometry);
    label(&mut out, (side.0, 184.0), "middle", "Side view (table up)");
    out.push_str("</svg>");
    out
}

/// Appends the Orientation block of `block` to the page: the heading, the lines and the diagram.
pub(super) fn push_orientation(out: &mut String, block: &SheetOrientation) {
    out.push_str(
        "<section class=\"orientation\">\n<h2>Orientation</h2>\n\
         <div class=\"orientation-body\">\n<ul>\n",
    );
    // The first line is the text sheet's heading; the page has its own.
    for line in block.lines().iter().skip(1) {
        let _ = writeln!(out, "<li>{}</li>", html_escape(line));
    }
    out.push_str("</ul>\n");
    out.push_str(&orientation_svg(block));
    out.push_str("\n</div>\n</section>\n");
}

/// A sheet orientation on a 96-tooth gear: the crystal axis at `tilt` and `azimuth`, centred,
/// on a uniaxial stone. The tests' axis fixture, shared with cutting mode's axis picture.
#[cfg(test)]
pub fn test_block(tilt: f64, azimuth: f64) -> SheetOrientation {
    SheetOrientation::new(
        pleochroma_cut_core::CrystalOrientation::from_angles(tilt, azimuth, None),
        false,
        96,
        0.0,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::CrystalOrientation;

    #[test]
    fn the_diagram_is_deterministic() {
        assert_eq!(
            orientation_svg(&test_block(40.0, 90.0)),
            orientation_svg(&test_block(40.0, 90.0))
        );
        assert_ne!(
            orientation_svg(&test_block(40.0, 90.0)),
            orientation_svg(&test_block(40.0, 10.0))
        );
    }

    #[test]
    fn an_axis_through_the_table_is_a_dot_in_the_top_view() {
        let svg = orientation_svg(&test_block(0.0, 0.0));
        assert!(svg.contains("Top view"));
        assert!(svg.contains("Side view"));
        // No line in the top view: only the dashed index mark and the side view's axis.
        assert_eq!(svg.matches("<line ").count(), 2);
    }

    #[test]
    fn a_leaning_axis_is_a_line_in_each_view() {
        let svg = orientation_svg(&test_block(40.0, 90.0));
        assert_eq!(svg.matches("<line ").count(), 3);
    }

    #[test]
    fn the_diagram_data_is_what_the_svg_draws() {
        let leaning = axis_diagram(&test_block(40.0, 90.0));
        let top = leaning
            .top_axis
            .expect("a leaning axis shows in the top view");
        // Azimuth 90 runs straight to the right in the top view, as in the crown view.
        assert!(top.direction.0 > 0.0 && top.direction.1.abs() < 1e-9);
        let (from, to) = top.ends();
        assert!((from.0 - leaning.top_centre.0).abs() > 1.0);
        assert!(
            (-2.0f64).mul_add(leaning.top_centre.0, to.0 + from.0).abs() < 1e-9,
            "centred"
        );
        let svg = orientation_svg(&test_block(40.0, 90.0));
        assert!(svg.contains(&format!("x2=\"{}\"", n(to.0))));
        assert!(svg.contains(&format!("y2=\"{}\"", n(to.1))));
        // The side view leans right by the tilt; the outline closes on its first corner.
        assert!(leaning.side_axis.direction.0 > 0.0);
        let outline = leaning.side_outline();
        assert_eq!(outline[0], outline[5]);
        // Through the table the top view has no line, only the dot.
        assert!(axis_diagram(&test_block(0.0, 0.0)).top_axis.is_none());
    }

    #[test]
    fn the_block_lists_every_line_but_the_heading() {
        let block = test_block(40.0, 90.0);
        let mut page = String::new();
        push_orientation(&mut page, &block);
        assert!(page.contains("<h2>Orientation</h2>"));
        assert!(page.contains("Orient the rough so the crystal axis (c-axis) leans 40"));
        assert!(page.contains("(index 24)"));
        assert!(page.contains("<svg "));
        assert_eq!(
            page.matches("<li>").count(),
            block.lines().len() - 1,
            "one item per line, without the heading"
        );
    }

    /// The top view is drawn in the crown view's frame: azimuth 0 straight up, growing
    /// clockwise. The index 0 mark is labelled with the gear's tooth count as the sheet writes
    /// it, and sits where the gear's reference puts index 0.
    #[test]
    fn the_top_view_is_turned_like_the_crown_view() {
        let up = axis_diagram(&test_block(40.0, 0.0))
            .top_axis
            .expect("a leaning axis shows in the top view");
        assert!(
            up.direction.0.abs() < 1e-9 && up.direction.1 < 0.0,
            "{:?}",
            up.direction
        );
        let right = axis_diagram(&test_block(40.0, 90.0))
            .top_axis
            .expect("a leaning axis shows in the top view");
        assert!(
            right.direction.0 > 0.0 && right.direction.1.abs() < 1e-9,
            "{:?}",
            right.direction
        );
        let upright = axis_diagram(&test_block(0.0, 0.0));
        assert_eq!(upright.index_mark.direction, (0.0, -1.0));
        assert_eq!(upright.index_label, 96);
        let svg = orientation_svg(&test_block(0.0, 0.0));
        assert!(svg.contains(">96</text>"), "{svg}");
        assert!(svg.contains("Top view (as the crown view)"), "{svg}");
        // Four teeth of offset on a 96 gear put index 0 15 degrees clockwise of the top.
        let shifted = SheetOrientation::new(
            CrystalOrientation::from_angles(40.0, 90.0, None),
            false,
            96,
            4.0,
        );
        let mark = axis_diagram(&shifted).index_mark.direction;
        let (sin, cos) = 15.0_f64.to_radians().sin_cos();
        assert!(
            (mark.0 - sin).abs() < 1e-9 && (mark.1 + cos).abs() < 1e-9,
            "{mark:?}"
        );
    }

    #[test]
    fn the_side_outline_is_drawn_corner_for_corner() {
        let svg = orientation_svg(&test_block(40.0, 90.0));
        assert!(
            svg.contains(
                "points=\"225.0,98.0 245.0,70.0 325.0,70.0 345.0,98.0 285.0,160.0 225.0,98.0\""
            ),
            "{svg}"
        );
    }
}
