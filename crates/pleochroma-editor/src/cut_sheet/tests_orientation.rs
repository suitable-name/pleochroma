//! The gear reference belongs to the design even when the axis has no azimuth.

use super::{
    AxisDiagram, SheetDetails, SheetLayout, SheetMaterials, axis_diagram, cutting_sheet_html,
    tests::round_brilliant_design,
};
use crate::cutting_mode::{axis_picture::AxisPicture, build_plan};

fn render_axis(
    offset: f64,
    tilt: f64,
    expected_index: Option<f64>,
) -> (AxisDiagram, AxisPicture, String) {
    let mut design = round_brilliant_design();
    design.meta.gear_index_offset = offset;
    design.material.name = Some("Sapphire".to_owned());
    design.render_effects.c_axis_override_enabled = true;
    design.render_effects.c_axis_tilt_deg = tilt;
    design.render_effects.c_axis_azimuth_deg = 90.0;
    let solved = design.solve().expect("the pinned tiers solve");
    let details = SheetDetails::from_design(&design);
    let layout = SheetLayout::build(&design, &solved, SheetMaterials::default(), &details)
        .expect("a cutting sheet");
    let block = layout.sheet.orientation.as_ref().expect("a sapphire axis");
    assert_eq!(block.azimuth_index, expected_index);
    let diagram = axis_diagram(block);

    let plan = build_plan(&design, &solved, &[]).expect("a cutting plan");
    let picture = AxisPicture::new(plan.orientation.as_ref().expect("a sapphire axis"));
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the HTML sheet");
    let (_, section) = html
        .split_once("<section class=\"orientation\">")
        .expect("Orientation");
    let (words, drawing) = section.split_once("<svg ").expect("orientation diagram");
    let (svg, _) = drawing.split_once("</svg>").expect("closed diagram");

    let mut figures = format!("Crystal axis: {tilt:.1}° from the table normal");
    if let Some(index) = expected_index {
        use std::fmt::Write as _;
        write!(figures, ", azimuth 90.0° (index {index} of 96)").expect("write to string");
    }
    assert!(layout.to_text().lines().any(|line| line.trim() == figures));
    assert!(words.contains(&format!("<li>{figures}</li>")), "{words}");
    (diagram, picture, svg.to_owned())
}

/// In the 380 by 190 drawing, the mark starts at (95, 98) and reaches 78 units.
/// Both renderers round to tenths. Use the expected angle in the crown view
/// independently of the sheet's axis index and of the diagram's endpoints.
fn assert_mark(diagram: &AxisDiagram, picture: &AxisPicture, svg: &str, degrees: f64) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let (dx, dy) = diagram.index_mark.direction;
    assert!(
        (dx - sin).abs() < 1e-9 && (dy + cos).abs() < 1e-9,
        "expected {degrees} degrees clockwise from up, got ({dx}, {dy})"
    );
    assert_eq!(diagram.index_label, 96);

    let x = 78.0_f64.mul_add(sin, 95.0);
    let y = (-78.0_f64).mul_add(cos, 98.0);
    let mark = format!(r#"<line x1="95.0" y1="98.0" x2="{x:.1}" y2="{y:.1}""#);
    let label = format!(r#"<text x="{x:.1}" y="{:.1}""#, y - 4.0);
    assert!(
        svg.split("/>")
            .any(|tag| tag.contains(&mark) && tag.contains("stroke-dasharray")),
        "{svg}"
    );
    assert!(
        svg.split("</text>")
            .any(|tag| tag.contains(&label) && tag.ends_with(">96")),
        "{svg}"
    );
    let segment = format!("M 95.0 98.0 L {x:.1} {y:.1} ");
    assert!(picture.frame.contains(&segment), "{}", picture.frame);
}

#[test]
fn a_through_table_axis_keeps_the_gear_reference_in_both_pictures() {
    // Four teeth on a 96 gear turn index zero 15 degrees clockwise from up.
    for (offset, degrees) in [(4.0, 15.0), (0.0, 0.0), (-4.0, -15.0)] {
        let (diagram, picture, svg) = render_axis(offset, 0.0, None);
        assert_mark(&diagram, &picture, &svg, degrees);
        assert!(diagram.top_axis.is_none());
        assert_eq!(svg.matches("<line ").count(), 2, "mark and side axis only");
        assert!(
            svg.contains(r#"<circle cx="95.0" cy="98.0" r="2""#),
            "{svg}"
        );
        assert_eq!(picture.axis.matches('L').count(), 1, "side axis only");
        assert!(picture.axis.contains("A 6.0 6.0"), "{}", picture.axis);
        assert!(
            picture.axis_dots.contains("M 93.0 98.0 A 2.0 2.0"),
            "{}",
            picture.axis_dots
        );
    }
}

#[test]
fn a_leaning_axis_keeps_its_azimuth_as_the_gear_reference_moves() {
    // East is tooth 24 before applying the offset. At 30 degrees of tilt,
    // the projected axis extends 63 * sin(30 degrees) = 31.5 units each way.
    for (offset, degrees, index) in [(4.0, 15.0, 20.0), (0.0, 0.0, 24.0), (-4.0, -15.0, 28.0)] {
        let (diagram, picture, svg) = render_axis(offset, 30.0, Some(index));
        assert_mark(&diagram, &picture, &svg, degrees);
        let (dx, dy) = diagram.top_axis.expect("a leaning axis").direction;
        assert!((dx - 0.5).abs() < 1e-9 && dy.abs() < 1e-9);
        let line = r#"<line x1="63.5" y1="98.0" x2="126.5" y2="98.0""#;
        assert!(svg.contains(line), "{svg}");
        assert!(picture.axis.starts_with("M 63.5 98.0 L 126.5 98.0 "));
    }
}
