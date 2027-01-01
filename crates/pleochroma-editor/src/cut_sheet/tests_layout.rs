//! Tests for the printed layout, first half: the header block, Facet Data, Size Data, Design
//! Data, comments and the Pavilion/Crown split. The mast table, the Stone summary, the four
//! views, [`SheetDetails`] and the text sheet are in `tests_layout_sheet`.
//!
//! Every expected number is worked out by hand from the fixtures' own tier tables.

use super::{
    SheetDetails, SheetLayout, SheetMaterials, cutting_sheet_html, cutting_sheet_html_with,
    cutting_sheet_text_with,
    layout::carat_number,
    ri_range_text,
    tests::{round_brilliant_design, section_html},
};
use crate::ri_range::{RiSource, RiStatement};
use pleochroma_cut_core::{
    Design, MaterialSelection, PreformSpec, ScheduleMeta,
    native::{DesignMetadata, RiRangeChoice},
};

mod screen;

/// Byte positions of `needles` in `haystack`, each searched after the previous one, so the
/// result is ascending exactly when the needles appear in that order.
pub(super) fn positions_in_order(haystack: &str, needles: &[&str]) -> Vec<usize> {
    let mut from = 0;
    needles
        .iter()
        .map(|needle| {
            let at = from
                + haystack[from..]
                    .find(needle)
                    .unwrap_or_else(|| panic!("{needle:?} missing or out of order"));
            from = at + needle.len();
            at
        })
        .collect()
}

// ---- Facet Data ----------------------------------------------------------------------

/// The Standard Round Brilliant of the fixture, counted by hand. Pavilion: Pavilion Main 8 +
/// Lower Girdle 16 + Culet 1 (an empty index list is one facet) = 25 facets in 3 tiers.
/// Girdle: 16 facets in 1 tier. Crown: Star 8 + Crown Main 8 + Upper Girdle 16 = 32 facets in
/// 3 tiers, plus the table (1 facet, 1 tier). Totals: 3 + 1 + 3 + 1 = 8 tiers and
/// 25 + 16 + 32 + 1 = 74 facets.
#[test]
fn facet_data_of_the_standard_round_brilliant_is_counted_by_hand() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let facets = layout.facets;
    assert_eq!((facets.pavilion.tiers, facets.pavilion.facets), (3, 25));
    assert_eq!((facets.girdle.tiers, facets.girdle.facets), (1, 16));
    assert_eq!((facets.crown.tiers, facets.crown.facets), (3, 32));
    assert_eq!((facets.table.tiers, facets.table.facets), (1, 1));
    assert_eq!(facets.total_tiers(), 8);
    assert_eq!(facets.total_facets(), 74);
}

/// The crown reads `N+1` when the design has a table: its facets plus the table. The template
/// prints facets on the left half and tiers on the right.
#[test]
fn the_crown_reads_n_plus_one_when_there_is_a_table() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    assert_eq!(layout.facets.crown_facets_text(), "32+1");
    assert_eq!(layout.facets.crown_tiers_text(), "3+1");

    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    for row in [
        "<tr><td>Pavilion facets</td><td class=\"split\">25</td><td>Pavilion tiers</td><td>3</td></tr>",
        "<tr><td>Girdle facets</td><td class=\"split\">16</td><td>Girdle tiers</td><td>1</td></tr>",
        "<tr><td>Crown facets</td><td class=\"split\">32+1</td><td>Crown tiers</td><td>3+1</td></tr>",
        "<tr><td>Total facets</td><td class=\"split\">74</td><td>Total tiers</td><td>8</td></tr>",
    ] {
        assert!(html.contains(row), "{row}\n{html}");
    }
}

/// The concave fixture has no table, so the crown prints a plain count. Pavilion: flat -42
/// (4) + flat -38 (4) + the groove's 8 placements = 16 facets in 3 tiers. Girdle: 4 facets in
/// 1 tier. Crown: flat 32 (4) + flat 40 (4) + the dimple's 4 placements = 12 facets in 3
/// tiers. Totals: 7 tiers and 16 + 4 + 12 = 32 facets.
#[test]
fn facet_data_of_the_concave_fixture_counts_each_tool_by_its_placements() {
    let design = Design::concave_fixture();
    let solved = design.solve().expect("the fixture's flat tiers solve");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let facets = layout.facets;
    assert_eq!((facets.pavilion.tiers, facets.pavilion.facets), (3, 16));
    assert_eq!((facets.girdle.tiers, facets.girdle.facets), (1, 4));
    assert_eq!((facets.crown.tiers, facets.crown.facets), (3, 12));
    assert_eq!((facets.table.tiers, facets.table.facets), (0, 0));
    assert_eq!(facets.total_tiers(), 7);
    assert_eq!(facets.total_facets(), 32);
    assert_eq!(facets.crown_facets_text(), "12", "no table, no +1");
    assert_eq!(facets.crown_tiers_text(), "3");
}

// ---- Size Data -----------------------------------------------------------------------

/// The six ratios are the editor's own: length, crown and pavilion from
/// `Design::stone_proportions`, volume and height from the measured `SolidMetrics` that
/// `SizeData::measure` reads from `Design::measure_from_solved_geom`, and P/C is `(P/W) / (C/W)`.
/// The test compares the ratios against the same figures from `Design::measure`.
#[test]
fn size_data_matches_the_existing_proportion_functions() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let sizes = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier")
    .sizes;
    let proportions = design
        .stone_proportions(&solved)
        .expect("the round brilliant closes");
    let metrics = design
        .measure()
        .expect("solves")
        .expect("the round brilliant measures");
    let width = metrics.width_axis;
    let close = |a: Option<f64>, b: f64| {
        let a = a.expect("measured");
        assert!((a - b).abs() < 1e-12, "{a} vs {b}");
    };
    close(sizes.length_to_width, proportions.length_to_width.unwrap());
    close(sizes.height_to_width, metrics.total_height / width);
    close(
        sizes.volume_to_width_cubed,
        metrics.volume / (width * width * width),
    );
    close(
        sizes.pavilion_to_width,
        proportions.pavilion_to_width_percent.unwrap() / 100.0,
    );
    close(
        sizes.crown_to_width,
        proportions.crown_to_width_percent.unwrap() / 100.0,
    );
    close(
        sizes.pavilion_to_crown,
        proportions.pavilion_depth.unwrap() / proportions.crown_height.unwrap(),
    );
    // A round stone: length over width is 1.000 (the cut-core proportions test pins 1e-6).
    assert_eq!(sizes.cells()[0], ("L/W", "1.000".to_string()));
}

/// The cells are in print order, three decimals, and the HTML prints L/W, H/W, V/W³ on the left
/// half and P/W, C/W, P/C on the right.
#[test]
fn size_data_prints_six_cells_with_three_decimals() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let cells = layout.sizes.cells();
    let labels: Vec<&str> = cells.iter().map(|(label, _)| *label).collect();
    assert_eq!(labels, ["L/W", "H/W", "V/W\u{b3}", "P/W", "C/W", "P/C"]);
    for (label, value) in &cells {
        let decimals = value
            .split('.')
            .nth(1)
            .unwrap_or_else(|| panic!("{label}: {value}"));
        assert_eq!(decimals.len(), 3, "{label} {value}");
    }
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    let row = format!(
        "<tr><td>V/W\u{b3}</td><td class=\"split\">{}</td><td>P/C</td><td>{}</td></tr>",
        cells[2].1, cells[5].1
    );
    assert!(html.contains(&row), "{row}\n{html}");
}

/// A design that does not measure shows a dash in every cell.
#[test]
fn size_data_is_dashes_when_the_design_does_not_measure() {
    let design = Design::new(
        PreformSpec::block(1.0, 1.0, 1.0),
        ScheduleMeta::default(),
        Vec::new(),
    );
    let solved = design.solve().expect("no tiers to solve");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    assert!(layout.sizes.cells().iter().all(|(_, value)| value == "-"));
}

// ---- Design Data ---------------------------------------------------------------------

/// Without the optional fields: the template's five rows, the RI range row giving the design's
/// own index with its material, a dash for the size range and the shape (nothing invented),
/// the symmetry and the index gear.
#[test]
fn design_data_without_the_optional_fields() {
    let mut design = round_brilliant_design();
    design.material = MaterialSelection {
        name: Some("Sapphire".to_string()),
        specific_gravity_override: None,
        refractive_index_override: Some(1.76),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let rows: Vec<(&str, &str)> = layout
        .design_data
        .iter()
        .map(|(label, value)| (label.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("RI range", "1.760 (Sapphire)"),
            ("Size range", "-"),
            ("Symmetry", "8-fold, mirror"),
            ("Index gear", "96 Index"),
            ("Shape", "-"),
        ]
    );
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    assert!(
        html.contains("<tr><td class=\"split\">RI range</td><td>1.760 (Sapphire)</td></tr>"),
        "{html}"
    );
    assert!(
        html.contains("<tr><td class=\"split\">Index gear</td><td>96 Index</td></tr>"),
        "{html}"
    );
}

/// The round brilliant on a Sapphire of index 1.768, the material the RI range rows keep.
fn sapphire_design() -> Design {
    let mut design = round_brilliant_design();
    design.material = MaterialSelection {
        name: Some("Sapphire".to_string()),
        specific_gravity_override: None,
        refractive_index_override: Some(1.768),
        body_color_override: None,
        body_color_bands_override: None,
        absorption_path_scale_override: None,
        color_pattern_override: None,
        color_variant_override: None,
    };
    design
}

/// The "RI range" value of `design` under `ri_range`, as the layout prints it.
fn ri_row(design: &Design, ri_range: Option<RiStatement>) -> String {
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        ri_range,
        ..SheetDetails::default()
    };
    let layout = SheetLayout::build(design, &solved, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    assert_eq!(layout.design_data[0].0, "RI range");
    layout.design_data[0].1.clone()
}

fn statement(low: f64, high: Option<f64>, source: RiSource) -> RiStatement {
    RiStatement { low, high, source }
}

/// The four source forms of the "RI range" row: whoever stated the range decides how it prints,
/// and the material always stays on the row, on a second line once a range is stated.
#[test]
fn the_ri_range_row_follows_its_source_and_keeps_the_material() {
    let design = sapphire_design();
    // Off: the design's own index, as before, on one line.
    assert_eq!(ri_row(&design, None), "1.768 (Sapphire)");
    assert_eq!(ri_range_text(&design, 1.768, None), ri_row(&design, None));
    // A typed index names no species.
    let mut typed = design.clone();
    typed.material = MaterialSelection {
        refractive_index_override: Some(1.54),
        ..MaterialSelection::default()
    };
    assert_eq!(ri_range_text(&typed, 1.54, None), "1.540");
    // The designer's own range, from the file or typed: the material is kept in brackets.
    assert_eq!(
        ri_row(
            &design,
            Some(statement(1.70, Some(2.15), RiSource::Designer))
        ),
        "1.70 to 2.15\n(Sapphire 1.768)"
    );
    assert_eq!(
        ri_row(&design, Some(statement(1.63, None, RiSource::Designer))),
        "1.63 and up\n(Sapphire 1.768)"
    );
    // The estimate says so on the second line, with the material.
    assert_eq!(
        ri_row(&design, Some(statement(1.63, None, RiSource::Estimate))),
        "1.63 and up\n(Pleochroma estimate; Sapphire 1.768)"
    );
    // The high end shows only when the statement carries it (the calibrated form).
    assert_eq!(
        ri_row(
            &design,
            Some(statement(1.63, Some(2.31), RiSource::Estimate))
        ),
        "1.63 to 2.31\n(Pleochroma estimate; Sapphire 1.768)"
    );
}

/// A material that is only a guess keeps its question mark, and a design with none still states
/// its own index on the second line.
#[test]
fn the_second_line_of_the_ri_range_row_never_invents_a_material() {
    let mut design = round_brilliant_design();
    design.material = MaterialSelection::default();
    let guessed = ri_row(&design, Some(statement(1.5, None, RiSource::Estimate)));
    let (first, second) = guessed.split_once('\n').expect("two lines");
    assert_eq!(first, "1.50 and up");
    assert!(
        second.starts_with("(Pleochroma estimate; ") && second.ends_with(" 1.540)"),
        "{second}"
    );

    // Near a built-in the guess keeps its question mark; near none the index stands alone.
    for (index, own) in [(1.76, "Sapphire? 1.760"), (1.90, "1.900")] {
        design.meta.refractive_index = index;
        let stated = Some(statement(1.5, None, RiSource::Estimate));
        assert_eq!(
            ri_range_text(&design, index, stated),
            format!("1.50 and up\n(Pleochroma estimate; {own})")
        );
    }
}

/// The HTML sheet breaks the two lines with a `<br>`, the text sheet puts the second line under
/// the first, past the label.
#[test]
fn the_two_lines_print_in_the_html_and_text_sheets() {
    let design = sapphire_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        ri_range: Some(statement(1.63, None, RiSource::Estimate)),
        ..SheetDetails::default()
    };
    let html = cutting_sheet_html_with(&design, &solved, None, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    assert!(
        html.contains(
            "<tr><td class=\"split\">RI range</td><td>1.63 and up<br>(Pleochroma estimate; \
             Sapphire 1.768)</td></tr>"
        ),
        "{html}"
    );
    let text = cutting_sheet_text_with(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    let indent = " ".repeat("RI range".len() + 4);
    assert!(
        text.contains(&format!(
            "  RI range: 1.63 and up\n{indent}(Pleochroma estimate; Sapphire 1.768)\n"
        )),
        "{text}"
    );
    // Without a statement it stays one line.
    let plain = cutting_sheet_text_with(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    assert!(plain.contains("  RI range: 1.768 (Sapphire)\n"), "{plain}");
}

/// A native file's stated range reaches the sheet as the designer's own; the other two choices
/// state nothing here (an estimate is traced when the sheet is written).
#[test]
fn from_metadata_carries_the_designers_range_only() {
    let design = round_brilliant_design();
    let mut metadata = DesignMetadata::default();
    assert_eq!(
        SheetDetails::from_metadata(&design, &metadata, "").ri_range,
        None
    );
    metadata.set_ri_range_choice(RiRangeChoice::Designer {
        low: 1.7,
        high: Some(2.15),
    });
    assert_eq!(
        SheetDetails::from_metadata(&design, &metadata, "").ri_range,
        Some(statement(1.7, Some(2.15), RiSource::Designer))
    );
    metadata.set_ri_range_choice(RiRangeChoice::Estimate);
    assert_eq!(
        SheetDetails::from_metadata(&design, &metadata, "").ri_range,
        None
    );
}

/// With every optional field: the RI range reads "low to high" with its material under it, the
/// Size range row gives the design's own girdle width, the shape comes last, and a design
/// without mirror symmetry reads "4-fold".
#[test]
fn design_data_with_the_optional_fields() {
    let mut design = sapphire_design();
    design.meta.symmetry_order = 4;
    design.meta.mirror = false;
    design.girdle_diameter_mm = Some(6.5);
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        shape: "Round".to_string(),
        ri_range: Some(statement(1.54, Some(1.76), RiSource::Designer)),
        ..SheetDetails::default()
    };
    let layout = SheetLayout::build(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    let rows: Vec<(&str, &str)> = layout
        .design_data
        .iter()
        .map(|(label, value)| (label.as_str(), value.as_str()))
        .collect();
    assert_eq!(
        rows,
        [
            ("RI range", "1.54 to 1.76\n(Sapphire 1.768)"),
            ("Size range", "6.50 mm"),
            ("Symmetry", "4-fold"),
            ("Index gear", "96 Index"),
            ("Shape", "Round"),
        ]
    );
    let html = cutting_sheet_html_with(&design, &solved, None, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    for row in [
        "<tr><td class=\"split\">RI range</td><td>1.54 to 1.76<br>(Sapphire 1.768)</td></tr>",
        "<tr><td class=\"split\">Size range</td><td>6.50 mm</td></tr>",
        "<tr><td class=\"split\">Shape</td><td>Round</td></tr>",
    ] {
        assert!(html.contains(row), "{row}\n{html}");
    }
}

/// The Size range row gives the design's own size, its girdle width, with two decimals, and
/// never a range made up from it.
#[test]
fn the_size_range_is_the_girdle_diameter() {
    let mut design = round_brilliant_design();
    design.girdle_diameter_mm = Some(6.5);
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    assert_eq!(
        layout.design_data[1],
        ("Size range".to_string(), "6.50 mm".to_string())
    );
}

/// The size in millimetres and the carat estimate are in the Stone summary of the additional
/// information, after the template's Design Data; the text sheet keeps its girdle width and
/// carat lines after Design Data.
#[test]
fn the_size_and_carat_lines_follow_design_data() {
    let mut design = round_brilliant_design();
    design.girdle_diameter_mm = Some(6.5);
    design.material.name = Some("Diamond".to_string());
    let solved = design.solve().expect("every tier is pinned");
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    positions_in_order(
        &html,
        &[
            "Design Data",
            "<h2 class=\"extra\">Additional information</h2>",
            "<h3>Stone summary</h3>",
            "<tr><th>Size (W \u{d7} L \u{d7} D)</th>",
            "<tr><th>Carat weight (estimate)</th>",
        ],
    );
    let text = cutting_sheet_text_with(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    positions_in_order(
        &text,
        &[
            "\nDesign Data\n",
            "  Girdle width: 6.50 mm\n",
            "  Carat weight (estimate): ",
        ],
    );
}

/// The layout's scale and its carat line are the yield report's own figures, for a planar and
/// a concave design.
#[test]
fn the_layouts_scale_and_carat_are_the_yield_reports() {
    for mut design in [round_brilliant_design(), Design::concave_fixture()] {
        design.girdle_diameter_mm = Some(6.5);
        design.material.name = Some("Diamond".to_string());
        let solved = design.solve().expect("the fixture solves");
        let report = design.yield_report(&solved);
        let carat = report.carat_weight.expect("a carat estimate");
        let layout = SheetLayout::build(
            &design,
            &solved,
            SheetMaterials::default(),
            &SheetDetails::default(),
        )
        .expect("the solve has one entry per tier");
        assert_eq!(
            layout.mm_per_unit.map(f64::to_bits),
            report.mm_per_unit.map(f64::to_bits)
        );
        let line = layout
            .extras
            .iter()
            .find(|(label, _)| label == "Carat weight (estimate)")
            .expect("the carat line");
        assert!(
            line.1.starts_with(&format!("{} ct", carat_number(carat))),
            "{line:?}"
        );
    }
}

// ---- Header, comments, order ---------------------------------------------------------

/// Title as the heading, then the subtitle, then Author | Month and year (no "by": the template
/// labels the cell by its place), each in its own line of the template.
#[test]
fn the_header_prints_title_subtitle_author_and_date_in_order() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        title: "Starfire & Co".to_string(),
        subtitle: "Suite No. 3".to_string(),
        author: "A. Cutter".to_string(),
        date_text: "October 2026".to_string(),
        ..SheetDetails::default()
    };
    let html = cutting_sheet_html_with(&design, &solved, None, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    positions_in_order(
        &html,
        &[
            "<h1 class=\"title\">Starfire &amp; Co</h1>",
            "<div class=\"rule-thick\"></div>",
            "<p class=\"subtitle\">Suite No. 3</p>",
            "<div class=\"rule-thin\"></div>",
            "<p class=\"author\">A. Cutter</p><p class=\"date\">October 2026</p>",
            "<h2 class=\"block\">Facet Data</h2>",
        ],
    );
    assert!(html.contains("<title>Starfire &amp; Co</title>"));
}

/// No title: the heading is "Cutting instructions"; empty subtitle, author and date keep their
/// lines of the template, blank.
#[test]
fn an_empty_header_keeps_the_default_heading_and_blank_lines() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let html = cutting_sheet_html_with(
        &design,
        &solved,
        None,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    assert!(html.contains("<h1 class=\"title\">Cutting instructions</h1>"));
    assert!(html.contains("<title>Cutting instructions</title>"));
    for class in ["subtitle", "author", "date"] {
        assert!(
            html.contains(&format!("<p class=\"{class}\">&nbsp;</p>")),
            "{class}"
        );
    }
    assert!(
        !html.contains("<h2 class=\"block\">Comments</h2>"),
        "no comments, no block"
    );
}

/// The blocks follow the template: the left column (title, Facet Data, Size Data, Design Data),
/// the views, Comments, Pavilion, Crown, then the additional information -- in the HTML and,
/// without the views, in the text sheet.
#[test]
fn the_blocks_follow_the_template_order() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        title: "Order".to_string(),
        comments: vec!["Polish on a tin lap.".to_string()],
        ..SheetDetails::default()
    };
    let html = cutting_sheet_html_with(&design, &solved, None, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    positions_in_order(
        &html,
        &[
            "<header class=\"screen-bar\">",
            "<main class=\"template\">",
            "<h1 class=\"title\">Order</h1>",
            "<h2 class=\"block\">Facet Data</h2>",
            "<h2 class=\"block\">Size Data</h2>",
            "<h2 class=\"block\">Design Data</h2>",
            "<div class=\"views\">",
            "<h2 class=\"block\">Comments</h2>",
            "<h2 class=\"section\">Pavilion</h2>",
            "<h2 class=\"section\">Crown</h2>",
            "</main>",
            "<h2 class=\"extra\">Additional information</h2>",
            "<h3>Stone summary</h3>",
            "<h3>Masts</h3>",
        ],
    );
    // The comment is in the template's Comments only: the additional information repeats no note.
    assert_eq!(html.matches("Polish on a tin lap.").count(), 1);

    let text = cutting_sheet_text_with(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    positions_in_order(
        &text,
        &[
            "Order\n",
            "\nFacet Data\n",
            "\nSize Data\n",
            "\nDesign Data\n",
            "\nComments\n",
            "\nPavilion\n",
            "\nCrown\n",
        ],
    );
}

/// Every comment line is printed, escaped, centred under the Comments heading.
#[test]
fn every_comment_line_is_printed() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        comments: vec!["First <b>".to_string(), "Second".to_string()],
        ..SheetDetails::default()
    };
    let html = cutting_sheet_html_with(&design, &solved, None, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    assert!(html.contains("<p>First &lt;b&gt;</p>"), "{html}");
    assert!(html.contains("<p>Second</p>"), "{html}");
    let text = cutting_sheet_text_with(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    assert!(text.contains("  First <b>\n  Second\n"), "{text}");
}

// ---- Sections ------------------------------------------------------------------------

/// The girdle rows are in the Pavilion section, the table is the last row of the Crown
/// section, and the step numbers run on across both.
#[test]
fn the_sections_split_by_block_with_the_girdle_in_the_pavilion_and_the_table_last() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let pavilion: Vec<&str> = layout
        .pavilion_rows()
        .iter()
        .map(|(row, _)| row.label())
        .collect();
    let crown: Vec<&str> = layout
        .crown_rows()
        .iter()
        .map(|(row, _)| row.label())
        .collect();
    assert_eq!(pavilion, ["G1", "P1", "P2", "Culet"]);
    assert_eq!(crown, ["C1", "C2", "C3", "T"]);
    let steps: Vec<usize> = layout
        .pavilion_rows()
        .iter()
        .chain(&layout.crown_rows())
        .map(|(row, _)| row.sequence)
        .collect();
    assert_eq!(steps, [1, 2, 3, 4, 5, 6, 7, 8]);

    let text = layout.to_text();
    let girdle_at = text.find(" G1 ").expect("G1 row in the text sheet");
    let crown_at = text.find("\nCrown\n").expect("Crown heading");
    assert!(
        girdle_at < crown_at,
        "G1 is printed before the Crown heading"
    );
}

/// The section tables have the template's four columns -- code, angle, index list,
/// instruction -- and nothing else: no step number, no block, no mast.
#[test]
fn the_section_tables_have_the_template_columns() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    assert_eq!(
        html.matches(
            "<colgroup><col class=\"code\"><col class=\"angle\"><col class=\"indices\">\
             <col class=\"instruction\"></colgroup>"
        )
        .count(),
        2,
        "one per section"
    );
    for section in [
        section_html(&html, "Pavilion"),
        section_html(&html, "Crown"),
    ] {
        assert!(!section.contains("<th"), "no header row: {section}");
        for row in section.split("<tr").skip(1) {
            assert_eq!(row.matches("<td").count(), 4, "{row}");
        }
    }
}

/// The section lines carry the template's columns: code, `40.00°`, the index list and the
/// instruction, banded from the first tier, the table reading `Table`.
#[test]
fn the_section_lines_are_the_template_columns() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let crown = layout.crown_lines();
    let table = crown.last().expect("the table is the last crown line");
    assert_eq!(table.code, "T");
    assert_eq!(table.angle, "0.00\u{b0}");
    assert_eq!(table.indices, "Table");
    assert!(!table.tool);
    let shading: Vec<bool> = layout
        .pavilion_lines()
        .iter()
        .map(|line| line.shaded)
        .collect();
    assert_eq!(shading, [true, false, true, false]);
}
