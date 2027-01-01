//! Tests for one figure, one format: a millimetre or carat figure prints with the same digits
//! in the text sheet, the HTML sheet and the Stone summary, and a girdle width that is not a
//! size prints a dash.

use super::{
    SheetDetails, SheetLayout, SheetMaterials, cutting_sheet_html, cutting_sheet_text_with,
    tests::round_brilliant_design,
};

/// The text sheet, the HTML sheet and the Stone summary print one millimetre figure one way,
/// two decimals with its unit, and the carat figure of the text extras is the one the Stone
/// summary prints. Fails when the text sheet trims the millimetres (`6.5 mm`), prints the
/// girdle width with three decimals (`6.500 mm`), or the carat with a third decimal.
#[test]
fn the_text_and_html_sheets_print_one_figure_one_way() {
    let mut design = round_brilliant_design();
    design.girdle_diameter_mm = Some(6.5);
    design.material.name = Some("Diamond".to_string());
    let solved = design.solve().expect("every tier is pinned");
    let text = cutting_sheet_text_with(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    assert!(text.contains("  Size range: 6.50 mm\n"), "{text}");
    assert!(text.contains("  Girdle width: 6.50 mm\n"), "{text}");

    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let carat_line = layout
        .extras
        .iter()
        .find(|(label, _)| label == "Carat weight (estimate)")
        .expect("the carat line");
    let printed = carat_line
        .1
        .split_whitespace()
        .next()
        .expect("a carat figure");
    let summary = layout.summary.carat_text().expect("a carat estimate");
    assert_eq!(
        printed,
        summary.split_whitespace().next().expect("a carat figure"),
        "the text sheet and the Stone summary print the same carat figure"
    );

    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    assert!(
        html.contains("<tr><td class=\"split\">Size range</td><td>6.50 mm</td></tr>"),
        "{html}"
    );
    assert!(
        html.contains(&format!("{summary} <span class=\"note\">")),
        "{html}"
    );
}

/// A girdle width that is not a finite positive number is not a size: the Size range row
/// prints a dash, never `NaN mm` or a negative figure, and neither the text extras nor the
/// Stone summary print a girdle width or a carat figure from it. Fails when the row formats
/// the raw value or an extra prints the raw width.
#[test]
fn a_girdle_diameter_that_is_not_a_size_prints_a_dash() {
    for width in [f64::NAN, f64::INFINITY, -2.0, 0.0] {
        let mut design = round_brilliant_design();
        design.girdle_diameter_mm = Some(width);
        design.material.name = Some("Diamond".to_string());
        let solved = design.solve().expect("the width does not change the solve");
        let layout = SheetLayout::build(
            &design,
            &solved,
            SheetMaterials::default(),
            &SheetDetails::default(),
        )
        .expect("the solve has one entry per tier");
        assert_eq!(
            layout.design_data[1],
            ("Size range".to_string(), "-".to_string()),
            "girdle width {width}"
        );
        assert!(
            layout.extras.is_empty(),
            "no girdle width or carat line from {width}: {:?}",
            layout.extras
        );
        assert_eq!(
            layout.summary.girdle_diameter_mm, None,
            "girdle width {width}"
        );
        assert_eq!(
            layout.summary.carat_weight, None,
            "carat at girdle width {width}"
        );
    }
}
