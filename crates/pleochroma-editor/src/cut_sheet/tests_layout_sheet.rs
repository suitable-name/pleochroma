//! Tests for the printed layout, second half: the mast table, the Stone summary, the four views,
//! [`SheetDetails`] and the text sheet. (The first half is in `tests_layout`; the split keeps
//! both files under the file length limit.)
//!
//! Every expected number is worked out by hand from the fixtures' own tier tables.

use super::{
    CutViews, SheetDetails, SheetError, SheetLayout, SheetMaterials, VECTOR_VIEW_HEIGHT,
    VECTOR_VIEW_WIDTH,
    cutting_sheet_document, cutting_sheet_document_with, cutting_sheet_html,
    cutting_sheet_html_with, cutting_sheet_text_with, month_year_text, render_cut_views,
    render_vector_cut_views,
    summary::smaller_round_sizes,
    tests::{label_cells, round_brilliant_design, section_html, turned_square_design},
    tests_layout::positions_in_order,
};
use pleochroma_cut_core::native::DesignMetadata;
use pleochroma_solid::diagram2d::{LineWeight, view_to_svg};

/// The mast table has the template's look: a rule under the header, the grey bands of the
/// Pavilion and Crown lines from the first row, the figures right-aligned. Its rows keep their
/// plain cells.
#[test]
fn the_mast_table_has_the_template_bands() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    for rule in [
        "table.masts tbody tr:nth-child(odd) td { background: #d9d9d9; }",
        "padding: 0 6pt 2pt; border-bottom: 1pt solid #000000;",
        "table.masts th:nth-child(n+3), table.masts td:nth-child(n+3) {\n    text-align: right;",
    ] {
        assert!(html.contains(rule), "{rule}");
    }
    assert!(html.contains("<table class=\"masts\">\n<thead><tr><th>Code</th><th>Tier</th>"));
}

/// The round brilliant fixture in diamond at a 6.5 mm girdle: the Stone summary gives the size
/// in millimetres (the girdle width times 1, L/W and H/W), the proportions, the material and
/// the carat estimate at 6.5 mm with its cube-of-width scaling to 5 and 4 mm, the caveat under it.
#[test]
fn the_stone_summary_gives_the_size_in_mm_and_the_carat_scaling() {
    let mut design = round_brilliant_design();
    design.girdle_diameter_mm = Some(6.5);
    design.material.name = Some("Diamond".to_string());
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");

    // Width x length x total depth: a round stone is as long as it is wide.
    let length = 6.5 * layout.sizes.length_to_width.expect("measured");
    let depth = 6.5 * layout.sizes.height_to_width.expect("measured");
    assert_eq!(format!("{length:.2}"), "6.50");
    let size_row = format!(
        "<tr><th>Size (W \u{d7} L \u{d7} D)</th><td>6.50 \u{d7} 6.50 \u{d7} {depth:.2} mm</td></tr>"
    );
    assert!(html.contains(&size_row), "{size_row}\n{html}");

    // The proportions, as percentages of the width.
    let proportions = design
        .stone_proportions(&solved)
        .expect("the round brilliant closes");
    let table = proportions.table_percent.expect("the fixture has a table");
    let crown = 100.0 * layout.sizes.crown_to_width.expect("measured");
    for row in [
        format!("<tr><th>Table</th><td>{table:.1}% of width</td></tr>"),
        format!("<tr><th>Crown height</th><td>{crown:.1}% of width</td></tr>"),
        "<tr><th>Material</th><td>Diamond</td></tr>".to_string(),
    ] {
        assert!(html.contains(&row), "{row}\n{html}");
    }

    // The carat line: the estimate at 6.50 mm, then at 5 and 4 mm by the cube of the width, two
    // decimals (three under a tenth of a carat), the caveat under it.
    let carat = design
        .yield_report(&solved)
        .carat_weight
        .expect("a diamond with a girdle width has a weight");
    let printed = |value: f64| {
        if value < 0.1 {
            format!("{value:.3}")
        } else {
            format!("{value:.2}")
        }
    };
    let weight_at = |mm: f64| carat * (mm / 6.5).powi(3);
    let carat_row = format!(
        "<tr><th>Carat weight (estimate)</th><td>{} ct at 6.50 mm wide; scales with the cube of \
         the width: {} ct at 5 mm, {} ct at 4 mm <span class=\"note\">Assumes the authored \
         facets reach the preform&#39;s own walls.</span></td></tr>",
        printed(carat),
        printed(weight_at(5.0)),
        printed(weight_at(4.0))
    );
    assert!(html.contains(&carat_row), "{carat_row}\n{html}");

    // Nothing random and no date: the same design gives the same page.
    assert_eq!(
        html,
        cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
            .expect("the solve has one entry per tier")
    );
}

/// On a stone turned off the axes the Stone summary's size is what a caliper measures: the
/// caliper width, length and total depth times the millimetre scale. The square girdle stands
/// on its corners, so the axis width of Size Data is about 1.41 times the caliper width; the
/// axis convention would print the depth about 29 % too small. Fails on the axis-width size.
#[test]
fn the_stone_summary_size_is_what_a_caliper_measures() {
    let design = turned_square_design();
    let solved = design.solve().expect("the turned fixture solves");
    let metrics = design
        .measure_from_solved_geom(&solved)
        .expect("resolves")
        .expect("closed stone");
    assert!(
        metrics.width_caliper / metrics.width_axis < 0.75,
        "the square girdle must stand on its corners: {} into {}",
        metrics.width_caliper,
        metrics.width_axis
    );
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let mm_per_unit = layout.mm_per_unit.expect("a scale");
    let outline = layout.summary.outline_mm.expect("the stone measures");
    let expected = [
        metrics.width_caliper,
        metrics.length_caliper,
        metrics.total_height,
    ]
    .map(|length| length * mm_per_unit);
    for (got, want) in outline.into_iter().zip(expected) {
        assert!((got - want).abs() < 1e-9, "{got} against {want}");
    }
    let girdle = design
        .girdle_diameter_mm
        .expect("the fixture states a girdle width");
    assert!(
        (outline[0] - girdle).abs() < 1e-9,
        "the measured width is the girdle width: {} against {girdle}",
        outline[0]
    );
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    let size_row = format!(
        "<tr><th>Size (W \u{d7} L \u{d7} D)</th><td>{:.2} \u{d7} {:.2} \u{d7} {:.2} mm</td></tr>",
        expected[0], expected[1], expected[2]
    );
    assert!(html.contains(&size_row), "{size_row}\n{html}");
    let carat = format!("at {girdle:.2} mm wide");
    assert!(html.contains(&carat), "{carat}\n{html}");
}

/// Without a girdle width the summary has no millimetres and no weight, and invents none: it
/// still gives the proportions, the material and the refractive index.
#[test]
fn without_a_girdle_diameter_the_summary_has_no_millimetres() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    assert!(html.contains("<h3>Stone summary</h3>\n<table class=\"summary\">\n"));
    assert!(!html.contains("<tr><th>Size (W"));
    assert!(!html.contains("<tr><th>Girdle width</th>"));
    assert!(!html.contains("Carat weight"));
    assert!(html.contains("<tr><th>Pavilion depth</th><td>"));
    assert!(html.contains("<tr><th>Material</th><td>"));
    assert!(html.contains("<tr><th>Refractive index</th><td>1.540</td></tr>"));
}

/// The carat estimate is scaled to two smaller round widths: about four fifths and three fifths
/// of the width, in whole millimetres (half millimetres under 4 mm), each smaller than the last.
#[test]
fn the_carat_scaling_uses_two_smaller_round_sizes() {
    assert_eq!(smaller_round_sizes(10.0), [8.0, 6.0]);
    assert_eq!(smaller_round_sizes(6.5), [5.0, 4.0]);
    assert_eq!(smaller_round_sizes(12.0), [10.0, 7.0]);
    assert_eq!(smaller_round_sizes(3.5), [3.0, 2.0]);
    assert_eq!(smaller_round_sizes(1.0), [0.5]);
    assert_eq!(smaller_round_sizes(0.5), [] as [f64; 0]);
    assert_eq!(smaller_round_sizes(f64::NAN), [] as [f64; 0]);
}

/// Building the layout runs no rough-fit check. `layout.rs` takes the scale
/// and the carat from `Design::scale_and_carat_from_solved`; a return to `yield_report` runs one
/// `exceeds_preform` check per build and moves the counter. Fails on the old call.
#[test]
fn building_the_layout_runs_no_rough_fit_check() {
    for mut design in [
        round_brilliant_design(),
        pleochroma_cut_core::Design::concave_fixture(),
    ] {
        design.girdle_diameter_mm = Some(6.5);
        design.material.name = Some("Diamond".to_string());
        let solved = design.solve().expect("the fixture solves");
        let before = pleochroma_cut_core::yield_metrics::fit_checks_run();
        let layout = SheetLayout::build(
            &design,
            &solved,
            SheetMaterials::default(),
            &SheetDetails::default(),
        )
        .expect("the solve has one entry per tier");
        assert!(layout.mm_per_unit.is_some(), "the build did measure");
        assert_eq!(
            pleochroma_cut_core::yield_metrics::fit_checks_run(),
            before,
            "the layout needs the scale and the carat only, not the rough fit"
        );
        // The report itself does check, so the counter really sees a return to it.
        let _ = design.yield_report(&solved);
        assert_eq!(
            pleochroma_cut_core::yield_metrics::fit_checks_run(),
            before + 1
        );
    }
}

// ---- Views ---------------------------------------------------------------------------

/// The four shaded views of the sheet prepare the stone's mesh once, not once per view, and the
/// three-panel picture prepares it once.
///
/// Fails when a view is drawn through the bare-mesh entry points again (each copies the mesh and
/// rebuilds its rings: four builds instead of one).
#[test]
fn the_four_sheet_views_build_the_mesh_cache_once() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let before = pleochroma_solid::mesh_cache::cached_meshes_built();
    let views = render_cut_views(&design, &solved, 120, 100, 90.0);
    let after_views = pleochroma_solid::mesh_cache::cached_meshes_built();
    assert!(views.is_some(), "the stone closes");
    assert_eq!(after_views - before, 1, "four views, one prepared mesh");
    let diagram = super::diagram::render_cut_diagram(&design, &solved, 120, 100, 90.0);
    assert!(diagram.is_some(), "the stone closes");
    assert_eq!(
        pleochroma_solid::mesh_cache::cached_meshes_built() - after_views,
        1,
        "the three-panel picture prepares its mesh once"
    );
}

/// Both raster entry points report the refused dimensions. Their compatibility wrappers
/// return no picture, so a refused frame never becomes an empty image.
#[test]
fn a_picture_size_over_the_frame_limit_gives_no_picture() {
    use pleochroma_solid::{diagram2d::DiagramError, raster::FrameSizeError};

    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let refused = super::SheetError::Raster(DiagramError::FrameSize(FrameSizeError {
        width: 20_000,
        height: 20_000,
    }));
    assert_eq!(
        super::try_render_cut_views(&design, &solved, 20_000, 20_000, 90.0)
            .expect_err("oversized views"),
        refused
    );
    assert_eq!(
        super::try_render_cut_diagram(&design, &solved, 20_000, 20_000, 90.0)
            .expect_err("oversized diagram"),
        refused
    );
    assert!(render_cut_views(&design, &solved, 20_000, 20_000, 90.0).is_none());
    assert!(super::diagram::render_cut_diagram(&design, &solved, 20_000, 20_000, 90.0).is_none());
}

/// The template's grid holds the four line drawings in the template's order; the shaded
/// renderings are in the additional information, each captioned with its name and direction.
#[test]
fn four_views_are_printed_with_their_labels() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let views: CutViews =
        render_cut_views(&design, &solved, 120, 100, 90.0).expect("the stone closes");
    for image in [&views.top, &views.side, &views.end, &views.bottom] {
        assert_eq!((image.width, image.height), (120, 100));
        assert_eq!(&image.png_bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    }
    let html = cutting_sheet_html_with(
        &design,
        &solved,
        Some(&views),
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    positions_in_order(
        &html,
        &[
            "<div class=\"cell\" title=\"view down +Z\"><svg ",
            "<div class=\"cell\" title=\"view down +X\"><svg ",
            "<div class=\"cell\" title=\"view down -Y\"><svg ",
            "<div class=\"cell\" title=\"view down -Z\"><svg ",
            "<h2 class=\"extra\">Additional information</h2>",
            "<h3>Renderings</h3>\n<div class=\"renders\">",
            "alt=\"Crown, view down +Z\"><figcaption><strong>Crown</strong>, view down +Z</figcaption>",
            "alt=\"Profile, view down +X\"><figcaption><strong>Profile</strong>, view down +X</figcaption>",
            "alt=\"End, view down -Y\"><figcaption><strong>End</strong>, view down -Y</figcaption>",
            "alt=\"Pavilion, view down -Z\"><figcaption><strong>Pavilion</strong>, view down -Z</figcaption>",
            "<h3>Stone summary</h3>",
        ],
    );
    assert_eq!(html.matches("<figure>").count(), 4);
    // The pictures link nowhere: the file stays self-contained.
    assert!(!html.contains("<a "));
    assert_eq!(html.matches("data:image/png;base64,").count(), 4);
    assert!(!html.contains("<p class=\"diagram-missing\">"));
}

/// Without renderings the additional information has none, and the template still has its
/// line drawings.
#[test]
fn without_renderings_the_template_keeps_its_line_drawings() {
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
    assert_eq!(html.matches("<figure>").count(), 0);
    assert!(!html.contains("data:image/png;base64,"));
    assert_eq!(html.matches("<div class=\"cell\"").count(), 4);
    assert!(!html.contains("<p class=\"diagram-missing\">"));
}

/// The document builder embeds the four line drawings and the four shaded renderings of a
/// closed design.
#[test]
fn the_document_embeds_the_four_views() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let html = cutting_sheet_document(&design, &solved, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    assert_eq!(html.matches("<figure>").count(), 4);
    assert_eq!(html.matches("<div class=\"cell\"").count(), 4);
}

/// The line drawings are lines and labels: every view has its outline and its edges, the crown
/// and pavilion their wheel, and the SVG names the tier codes on the facets.
#[test]
fn the_line_drawings_carry_lines_and_tier_codes() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let views = render_vector_cut_views(
        &design,
        &solved,
        VECTOR_VIEW_WIDTH,
        VECTOR_VIEW_HEIGHT,
        super::scale::html_view_scale(),
    )
    .expect("the stone closes");
    let captions: Vec<&str> = views.iter().map(|view| view.caption.as_str()).collect();
    assert_eq!(captions, ["CROWN", "PROFILE", "END", "PAVILION"]);
    for view in &views {
        let count = |weight: LineWeight| {
            view.lines
                .iter()
                .filter(|line| line.weight == weight)
                .count()
        };
        assert!(count(LineWeight::Outline) > 0, "{}", view.caption);
        assert!(count(LineWeight::Edge) > 0, "{}", view.caption);
    }
    let [crown, _, _, pavilion] = &views;
    assert_eq!(
        crown
            .lines
            .iter()
            .filter(|line| line.weight == LineWeight::Tick)
            .count(),
        96,
        "one tick per tooth"
    );
    // Codes alone, not `C1 0`: the crown carries the table and its crown tiers.
    let crown_labels: Vec<&str> = crown
        .labels
        .iter()
        .map(|label| label.text.as_str())
        .collect();
    assert!(crown_labels.contains(&"T"), "{crown_labels:?}");
    assert!(
        crown_labels.iter().any(|label| label.starts_with('C')),
        "{crown_labels:?}"
    );
    assert!(crown_labels.contains(&"96"), "tooth 0 is the tooth count");
    assert!(!crown_labels.contains(&"0"), "{crown_labels:?}");
    assert!(!crown_labels.iter().any(|label| label.contains(' ')));
    let pavilion_svg = view_to_svg(pavilion);
    assert!(pavilion_svg.contains("<path d=\"M"), "{pavilion_svg}");
    assert!(
        pavilion_svg.contains(">P"),
        "a pavilion code: {pavilion_svg}"
    );

    let html = cutting_sheet_html(&design, &solved, None, SheetMaterials::default())
        .expect("the solve has one entry per tier");
    assert!(html.contains(">T</text>"));
    assert!(html.contains(">CROWN</text>"));
}

// ---- SheetDetails --------------------------------------------------------------------

/// `cutting_sheet_document` is `cutting_sheet_document_with` with the design's own details.
#[test]
fn the_plain_document_equals_the_document_with_the_fallback_details() {
    let mut design = round_brilliant_design();
    design.meta.headers = vec!["Fallback Stone".to_string(), "by Someone".to_string()];
    let solved = design.solve().expect("every tier is pinned");
    let known = SheetDetails {
        title: "Fallback Stone".to_string(),
        author: "Someone".to_string(),
        ..SheetDetails::default()
    };

    let plain = cutting_sheet_document(&design, &solved, SheetMaterials::default())
        .expect("the plain document is built");
    let explicit =
        cutting_sheet_document_with(&design, &solved, SheetMaterials::default(), &known)
            .expect("the document with the known details is built");

    assert!(plain.contains("<h1 class=\"title\">Fallback Stone</h1>"));
    assert!(plain.contains("<title>Fallback Stone</title>"));
    assert!(plain.contains("<p class=\"author\">Someone</p>"));
    assert_eq!(plain, explicit);

    let untitled = SheetDetails {
        title: String::new(),
        ..known
    };
    let without_title =
        cutting_sheet_document_with(&design, &solved, SheetMaterials::default(), &untitled)
            .expect("the untitled document is built");
    assert!(without_title.contains("<h1 class=\"title\">Cutting instructions</h1>"));
    assert_ne!(plain, without_title);
}

/// Two equal errors are no document, so comparing the two calls alone would prove nothing.
#[test]
fn both_document_calls_refuse_masts_that_do_not_fit_the_design() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let short = &solved[..solved.len() - 1];

    let plain = cutting_sheet_document(&design, short, SheetMaterials::default());
    let explicit = cutting_sheet_document_with(
        &design,
        short,
        SheetMaterials::default(),
        &SheetDetails::from_design(&design),
    );

    assert!(matches!(plain, Err(SheetError::Solve(_))), "{plain:?}");
    assert_eq!(plain, explicit);
}

/// The fallback reads the `.asc` header and footnote lines and invents nothing.
#[test]
fn from_design_reads_the_asc_header_and_footnotes() {
    let mut design = round_brilliant_design();
    design.meta.headers = vec![
        "  ".to_string(),
        "Star Burst".to_string(),
        "BY Jane Doe".to_string(),
        "A third line".to_string(),
    ];
    design.meta.footnotes = vec![
        String::new(),
        "  Cut dry. ".to_string(),
        "Mind the table.".to_string(),
    ];
    let details = SheetDetails::from_design(&design);
    assert_eq!(details.title, "Star Burst");
    assert_eq!(details.author, "Jane Doe");
    assert_eq!(details.comments, ["Cut dry.", "Mind the table."]);
    assert_eq!(details.subtitle, "");
    assert_eq!(details.date_text, "");
    assert_eq!(details.shape, "");
    assert_eq!(details.ri_range, None);
}

/// A marker line in front of the headers is no title, and the "by" line stays the author.
#[test]
fn from_design_skips_markers() {
    const MARKER: &str = "RECONSTRUCTED -- mast distances are solved, not original -- x";
    let mut design = round_brilliant_design();
    design.meta.headers = [MARKER, "by Jane", "River Stone"]
        .map(str::to_owned)
        .to_vec();
    let details = SheetDetails::from_design(&design);
    assert_eq!(details.title, "River Stone");
    assert_eq!(details.author, "Jane");

    design.meta.headers.pop();
    let details = SheetDetails::from_design(&design);
    assert_eq!(details.title, "");
    assert_eq!(details.author, "Jane");
}

/// A design with no header lines gets an entirely empty fallback; a header that is only a
/// "by" line gives an author and no title.
#[test]
fn from_design_invents_nothing() {
    let design = round_brilliant_design();
    assert_eq!(SheetDetails::from_design(&design), SheetDetails::default());

    let mut by_only = round_brilliant_design();
    by_only.meta.headers = vec!["by Jane".to_string()];
    let details = SheetDetails::from_design(&by_only);
    assert_eq!(details.title, "");
    assert_eq!(details.author, "Jane");
}

/// The native file's title, designer and shape replace the fallback when not empty, its notes
/// are appended to the comments one line each, and the date is the caller's.
#[test]
fn from_metadata_layers_the_file_details_over_the_fallback() {
    let mut design = round_brilliant_design();
    design.meta.headers = vec!["Header Title".to_string(), "by Header Author".to_string()];
    design.meta.footnotes = vec!["From the footnote".to_string()];
    let metadata = DesignMetadata {
        title: " File Title ".to_string(),
        designer: "Rowe, Alma".to_string(),
        shape: "Round".to_string(),
        notes: "First note\n\n  Second note  \n".to_string(),
        ..DesignMetadata::default()
    };
    let details = SheetDetails::from_metadata(&design, &metadata, "October 2026");
    assert_eq!(details.title, "File Title");
    assert_eq!(details.author, "Rowe, Alma");
    assert_eq!(details.shape, "Round");
    assert_eq!(
        details.comments,
        ["From the footnote", "First note", "Second note"]
    );
    assert_eq!(details.date_text, "October 2026");

    // Empty file fields fall back to the header lines.
    let bare = SheetDetails::from_metadata(&design, &DesignMetadata::default(), "");
    assert_eq!(bare.title, "Header Title");
    assert_eq!(bare.author, "Header Author");
    assert_eq!(bare.shape, "");
    assert_eq!(bare.comments, ["From the footnote"]);
    assert_eq!(bare.date_text, "");
}

/// The date text is built from numbers the caller reads off its own clock.
#[test]
fn month_year_text_is_english() {
    assert_eq!(month_year_text(2026, 10), "October 2026");
    assert_eq!(month_year_text(1999, 1), "January 1999");
    assert_eq!(month_year_text(2026, 0), "");
    assert_eq!(month_year_text(2026, 13), "");
}

// ---- Text sheet ----------------------------------------------------------------------

/// The text sheet carries the same counts and rows as the HTML, and its index lists print
/// index 0 as the gear's tooth count as the template does.
#[test]
fn the_text_sheet_mirrors_the_html_blocks() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let details = SheetDetails {
        title: "Plain".to_string(),
        author: "A. Cutter".to_string(),
        date_text: "October 2026".to_string(),
        ..SheetDetails::default()
    };
    let text = cutting_sheet_text_with(&design, &solved, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    let mut lines = text.lines();
    assert_eq!(lines.next(), Some("Plain"));
    assert_eq!(lines.next(), Some("by A. Cutter"));
    assert_eq!(lines.next(), Some("October 2026"));
    assert!(text.contains("Crown     tiers 3+1   facets 32+1"), "{text}");
    assert!(text.contains("Total     tiers 8     facets 74"), "{text}");
    assert!(text.contains("L/W 1.000"), "{text}");
    assert!(text.contains("  RI range: 1.540"), "{text}");
    assert!(text.contains("  Symmetry: 8-fold, mirror\n"), "{text}");
    assert!(text.contains("  Index gear: 96 Index\n"), "{text}");
    assert!(text.contains("indices [96-12-24-36-48-60-72-84]"), "{text}");
    assert!(!text.contains("[00-"), "{text}");
    // One row line per tier, in the two sections.
    assert_eq!(text.matches(" angle ").count(), design.tiers.len());
    // The rows are the codes of the HTML, in the same order.
    let html = cutting_sheet_html_with(&design, &solved, None, SheetMaterials::default(), &details)
        .expect("the solve has one entry per tier");
    let mut from = 0;
    for label in label_cells(&html) {
        let at = text[from..]
            .find(&format!(". {label} "))
            .unwrap_or_else(|| panic!("{label} out of order in the text sheet"));
        from += at + 1;
    }
    assert_eq!(section_html(&html, "Pavilion").matches("<tr").count(), 4);
}

/// A custom material whose stored default is "Set, tilt 0" has the same baked axes as a plain
/// one, so only the stored default (passed by the caller) makes the sheet print the block; with
/// `None` the sheet is exactly the one `SheetLayout::build` gives.
#[test]
fn a_stored_default_of_tilt_zero_prints_the_orientation_block_and_none_changes_nothing() {
    use pleochroma::optics::materials::GemMaterial;
    use pleochroma_cut_core::CrystalOrientation;
    let mut material = GemMaterial::sapphire();
    material.name = "Blue Fan".to_owned();
    let mut design = round_brilliant_design();
    design.material.name = Some("Blue Fan".to_owned());
    let solved = design.solve().expect("every tier is pinned");
    let catalogue = [material];
    let materials = SheetMaterials {
        custom: &catalogue,
        specific_gravity: &[],
    };
    let details = SheetDetails::default();

    let plain = SheetLayout::build(&design, &solved, materials, &details)
        .expect("the solve has one entry per tier");
    assert!(plain.sheet.orientation.is_none());
    let none = SheetLayout::build_with_default(&design, &solved, materials, None, &details)
        .expect("the solve has one entry per tier");
    assert_eq!(none.sheet.header, plain.sheet.header);

    let stored = CrystalOrientation::from_angles(0.0, 0.0, None);
    let with = SheetLayout::build_with_default(&design, &solved, materials, Some(stored), &details)
        .expect("the solve has one entry per tier");
    let block = with
        .sheet
        .orientation
        .expect("a stored default is an axis that is set");
    assert_eq!(block.orientation, stored);
    assert!(with.sheet.header.len() > plain.sheet.header.len());
}
