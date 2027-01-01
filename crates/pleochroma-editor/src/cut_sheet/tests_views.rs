//! Tests for the sheet's line drawings: concave tools in the printed
//! views, one scale source per template, and the note about unlabelled tiers.

mod concave;

use super::{
    SheetDetails, SheetLayout, SheetMaterials, VECTOR_VIEW_HEIGHT, VECTOR_VIEW_WIDTH,
    diagram::{closed_stone, diagram_config, diagram_style},
    html::{html_vector_views, views_block},
    pdf::{
        placed_scale, sheet_pdf,
        test_reader::{dict, font_object, pdf_ops},
        view_scale,
    },
    pdf_font::Typesetter,
    render_vector_cut_views,
    scale::{html_view_scale, unlabelled_note},
    tests::round_brilliant_design,
};
use crate::loading::design_from_asc_text;
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{SolidMesh, SolidStatus, build_solid_mesh_owned},
};
use pleochroma_cut_core::{AlignedMasts, Design};
use pleochroma_solid::{
    diagram2d::{
        LineWeight, MIN_PRINT_PT, PrintSettings, VectorView, VectorViewError, render_vector_views,
    },
    facet_map::FacetMap,
};
use pleochroma_vault::test_designs::{self, TestDesign};

/// A rounding allowance for sizes in points.
const EPS: f32 = 1e-3;

fn drawn_at(design: &Design, solved: &[SolvedTier], scale: f32) -> [VectorView; 4] {
    render_vector_cut_views(design, solved, VECTOR_VIEW_WIDTH, VECTOR_VIEW_HEIGHT, scale)
        .expect("the stone closes")
}

/// The groove fixture with only its first concave tier, and the same stone without it.
fn groove_and_flat() -> (Design, Design) {
    let mut groove = Design::concave_fixture();
    groove.concave_tiers.truncate(1);
    let mut flat = groove.clone();
    flat.concave_tiers.clear();
    (groove, flat)
}

fn stroke_count(views: &[VectorView; 4]) -> usize {
    views
        .iter()
        .flat_map(|view| view.lines.iter())
        .filter(|line| matches!(line.weight, LineWeight::Outline | LineWeight::Edge))
        .count()
}

/// The printed views draw the finished stone with its concave tools: a groove's walls are
/// stroked in some view and its tier code labels a facet or is reported as unlabelled.
#[test]
fn a_one_groove_sheet_draws_the_groove_walls() {
    let (groove, flat) = groove_and_flat();
    let solved = groove.solve().expect("every tier is pinned");
    let flat_solved = flat.solve().expect("every tier is pinned");
    let scale = html_view_scale();
    let with_groove = drawn_at(&groove, &solved, scale);
    let without = drawn_at(&flat, &flat_solved, scale);
    assert!(
        stroke_count(&with_groove) > stroke_count(&without),
        "{} strokes with the groove, {} without",
        stroke_count(&with_groove),
        stroke_count(&without)
    );
    // The groove's tier code is on a facet of some view, or reported as unlabelled.
    let code = groove.tier_codes().concave[0].code.clone();
    let named = with_groove.iter().any(|view| {
        view.labels.iter().any(|label| label.text == code) || view.unlabelled.contains(&code)
    });
    assert!(named, "{code} appears in no view");
}

/// A design without tools draws as the flat stone: the mesh and the facet map are the flat
/// ones.
#[test]
fn a_flat_design_draws_as_before() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let views = drawn_at(&design, &solved, html_view_scale());
    for view in &views {
        assert!(!view.lines.is_empty(), "{}", view.caption);
        assert!((view.points_per_unit - html_view_scale()).abs() < EPS);
    }
    let crown_ticks = views[0]
        .lines
        .iter()
        .filter(|line| line.weight == LineWeight::Tick)
        .count();
    assert_eq!(crown_ticks, 96, "one tick per tooth");
}

/// The views of `mesh` and its `facets` without the tools' seam flags: labels cut down to the
/// tier code, one tier per facet.
fn views_of(design: &Design, mesh: &SolidMesh, facets: &FacetMap, scale: f32) -> [VectorView; 4] {
    let config = diagram_config(design, VECTOR_VIEW_WIDTH, VECTOR_VIEW_HEIGHT);
    let mut style = diagram_style(facets);
    for label in &mut style.facet_labels {
        *label = label
            .split_whitespace()
            .next()
            .unwrap_or_default()
            .to_string();
    }
    let print = PrintSettings {
        points_per_unit: scale,
        facet_tiers: (0..facets.facet_count())
            .map(|id| facets.tier_of(id))
            .collect(),
    };
    render_vector_views(mesh, &config, &style, &print).expect("the drawing is finite")
}

/// Whether two sets of views stroke the same lines, in the same order and weights.
fn same_strokes(a: &[VectorView; 4], b: &[VectorView; 4]) -> bool {
    a.iter().zip(b).all(|(x, y)| {
        x.lines.len() == y.lines.len()
            && x.lines
                .iter()
                .zip(&y.lines)
                .all(|(p, q)| p.from == q.from && p.to == q.to && p.weight == q.weight)
    })
}

/// a design without tools has the flat-only stone: the same mesh as the flat planes build
/// (rings, corners, facet ids, no piece normals, no edge flags), the same facets and no tool
/// facet, and the same strokes in every view.
fn assert_flat_stone_unchanged(design: &Design) {
    let solved = design.solve().expect("the design solves");
    let stone = closed_stone(design, &solved).expect("the stone closes");
    let planes = design.planes_from_solved(&solved);
    let SolidStatus::Closed(old) = build_solid_mesh_owned(&planes, design.preform.plane_count())
    else {
        panic!("the flat planes close");
    };
    assert_eq!(stone.mesh.rings, old.rings);
    assert_eq!(stone.mesh.positions, old.positions);
    assert_eq!(stone.mesh.facet_id, old.facet_id);
    assert!(stone.mesh.piece_normals.is_none() && stone.mesh.edge_visible.is_none());

    let masts = AlignedMasts::new(design, &solved).expect("one mast per tier");
    let flat = FacetMap::from_design(design, &masts);
    assert_eq!(stone.facets.facet_count(), flat.facet_count());
    assert!(stone.facets.tool_facet_blocks().iter().all(Option::is_none));
    for id in 0..flat.facet_count() {
        assert_eq!(stone.facets.tier_of(id), flat.tier_of(id), "facet {id}");
        assert_eq!(stone.facets.facet_label(id), flat.facet_label(id));
    }

    let scale = html_view_scale();
    assert!(same_strokes(
        &drawn_at(design, &solved, scale),
        &views_of(design, &old, &flat, scale)
    ));
}

#[test]
fn a_flat_round_brilliant_sheet_is_unchanged() {
    assert_flat_stone_unchanged(&round_brilliant_design());
}

/// The same for a flat design of the library; skipped, with the reason reported, when the
/// library is missing.
#[test]
fn a_flat_library_design_sheet_is_unchanged() {
    let Some(asc) = test_designs::asc(TestDesign::RoundTrichecker12) else {
        return;
    };
    let design = design_from_asc_text("fixture.asc", &asc, None)
        .expect("the library file parses")
        .design;
    if design.solve().is_err() {
        test_designs::report_skip(
            "a_flat_library_design_sheet_is_unchanged: the library design does not solve on its \
             own",
        );
        return;
    }
    assert_flat_stone_unchanged(&design);
}

/// the groove sheet strokes no seam. Its views are the solid crate's own drawing of the
/// carved mesh with its edge flags: every stroke is an edge the crate flags visible. The same
/// mesh without the flags strokes more lines, and the difference is the seams between the
/// pieces of one facet, so the sheet is not drawing those.
#[test]
fn the_groove_sheet_strokes_no_seam_between_the_pieces_of_a_facet() {
    let (groove, _) = groove_and_flat();
    let solved = groove.solve().expect("every tier is pinned");
    let stone = closed_stone(&groove, &solved).expect("the grooved stone closes");
    let flags = stone
        .mesh
        .edge_visible
        .as_ref()
        .expect("a carved mesh has edge flags");
    assert!(
        flags.iter().flatten().any(|&visible| !visible),
        "premise: the mesh has hidden seam runs"
    );
    let mut pieces = std::collections::BTreeMap::new();
    for (facet, _) in &stone.mesh.rings {
        *pieces.entry(*facet).or_insert(0_usize) += 1;
    }
    assert!(
        pieces.values().any(|&count| count > 1),
        "premise: a facet is drawn in several pieces"
    );

    let scale = html_view_scale();
    let sheet = html_vector_views(&groove, &stone).expect("the groove draws");
    let honoring = views_of(&groove, &stone.mesh, &stone.facets, scale);
    assert!(
        same_strokes(&sheet, &honoring),
        "the sheet draws what the solid crate draws from the flags"
    );
    let mut seamed = stone.mesh.clone();
    seamed.edge_visible = None;
    let with_seams = views_of(&groove, &seamed, &stone.facets, scale);
    assert!(
        stroke_count(&with_seams) > stroke_count(&sheet),
        "{} strokes with the seams, {} on the sheet",
        stroke_count(&with_seams),
        stroke_count(&sheet)
    );
}

/// the scale a PDF drawing is made for is the scale the page places it at, and so no text
/// is smaller on paper than the print minimum.
#[test]
fn the_pdf_places_its_views_at_the_scale_they_were_drawn_for() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let scale = view_scale(&layout).expect("the fonts open");
    assert!(scale > 0.0);
    let views = drawn_at(&design, &solved, scale);
    for view in &views {
        assert!(
            (view.points_per_unit - scale).abs() < EPS,
            "{}",
            view.caption
        );
        let placed = placed_scale(&layout, view).expect("the fonts open");
        assert!(
            (placed - scale).abs() < EPS,
            "{}: placed at {placed}, drawn for {scale}",
            view.caption
        );
        for label in &view.labels {
            assert!(
                label.size * placed >= MIN_PRINT_PT - EPS,
                "{}: {} is {} pt",
                view.caption,
                label.text,
                label.size * placed
            );
        }
    }
}

/// the HTML's drawings are made for the scale its stylesheet places them at: the width
/// of the narrower grid cell inside its borders and inset, over the drawing's width.
#[test]
fn the_html_draws_its_views_for_its_stylesheet_scale() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let stone = closed_stone(&design, &solved).expect("the stone closes");
    let views = html_vector_views(&design, &stone).expect("the stone draws");
    let scale = html_view_scale();
    for view in &views {
        assert!(
            (view.points_per_unit - scale).abs() < EPS,
            "{}",
            view.caption
        );
    }
    let block = views_block(Some(&views));
    assert_eq!(block.matches("<div class=\"cell\"").count(), 4);
    // The stylesheet of the page: what a browser lays out is worked out from its text alone (the
    // page's width and padding, the grid's share and border, the cell's inset and aspect), and
    // it is the scale the views were drawn for. Fails when a measure of the page is changed
    // without the constants (or the other way round), because nothing is retyped here.
    let html = super::cutting_sheet_document(&design, &solved, SheetMaterials::default())
        .expect("the solve fits");
    let laid_out = css_layout(&html);
    assert!(
        (laid_out.column_pt - 554.4).abs() < EPS,
        "the column of the page is {} pt",
        laid_out.column_pt
    );
    assert!(
        (laid_out.scale - scale).abs() < EPS,
        "the stylesheet places the drawings at {} pt per unit, they are made for {scale}",
        laid_out.scale
    );
    assert!(
        // The aspect is written to three decimals, so the heights agree to about 0.001 pt.
        laid_out.cell_height_pt >= laid_out.drawing_height_pt - 0.01,
        "a cell {} pt tall holds a drawing {} pt tall",
        laid_out.cell_height_pt,
        laid_out.drawing_height_pt
    );
}

/// What the stylesheet of a page lays out for the views grid, worked out from its text.
struct CssLayout {
    /// The template's column: the page's width less its padding, in points.
    column_pt: f32,
    /// Points per drawing unit of the narrower cell's drawing at the cell's width.
    scale: f32,
    /// The height of a first-row cell the `aspect-ratio` gives, in points.
    cell_height_pt: f32,
    /// The height that drawing needs: its units at `scale`, the inset twice and the border.
    drawing_height_pt: f32,
}

/// The number that follows `marker` in `text`.
fn number_after(text: &str, marker: &str) -> f32 {
    let start = text
        .find(marker)
        .unwrap_or_else(|| panic!("{marker:?} is in the page"))
        + marker.len();
    text[start..]
        .chars()
        .take_while(|letter| letter.is_ascii_digit() || *letter == '.')
        .collect::<String>()
        .parse()
        .unwrap_or_else(|_| panic!("a number follows {marker:?}"))
}

/// The text of `html` from the first `rule`.
fn from_rule<'a>(html: &'a str, rule: &str) -> &'a str {
    &html[html
        .find(rule)
        .unwrap_or_else(|| panic!("{rule:?} is in the page"))..]
}

/// [`CssLayout`] of the stylesheet of `html`.
fn css_layout(html: &str) -> CssLayout {
    let page = from_rule(html, "main.template, section.extra {");
    let column_pt =
        72.0 * number_after(page, "padding: ").mul_add(-2.0, number_after(page, "width: "));
    let grid = from_rule(html, "  .views {");
    let share = number_after(grid, "width: ") / 100.0;
    let border = number_after(grid, "border: ");
    let cell = from_rule(html, ".views .cell {");
    let aspect = number_after(cell, "aspect-ratio: ") / number_after(cell, " / ");
    let inset = number_after(from_rule(html, ".views .cell svg {"), "left: ");
    let cell_width = border.mul_add(-2.0, column_pt * share) / 2.0;
    let (view_width, view_height) = super::scale::view_units();
    let scale = inset.mul_add(-2.0, cell_width - border) / view_width;
    CssLayout {
        column_pt,
        scale,
        cell_height_pt: cell_width / aspect,
        drawing_height_pt: view_height.mul_add(scale, inset.mul_add(2.0, border)),
    }
}

/// the sheet keeps the reason the views of a closed stone cannot be drawn. A stone with a
/// coordinate that is not finite gives the drawing's own error and sentence, not the
/// not-closed one. Fails when the error is thrown away (`.ok()`) and the not-closed sentence
/// is printed in its place.
#[test]
fn a_stone_that_cannot_be_drawn_reports_why_and_not_that_it_does_not_close() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let mut stone = closed_stone(&design, &solved).expect("the stone closes");
    // Every ring gets the bad corner: which ring the drawing reads first depends on the
    // order the solid builds its faces in, and a ring no view draws would hide the check.
    for ring in &mut stone.mesh.rings {
        ring.1[0] = glam::DVec3::new(f64::NAN, 0.0, 0.0);
    }
    let failed = super::diagram::draw_vector_views(
        &design,
        &stone,
        VECTOR_VIEW_WIDTH,
        VECTOR_VIEW_HEIGHT,
        html_view_scale(),
    );
    let Err(error) = failed else {
        panic!("a coordinate that is not finite cannot be drawn");
    };
    assert_eq!(
        error,
        super::SheetError::Drawing(pleochroma_solid::diagram2d::VectorViewError::NotFinite)
    );
    let sentence = error.to_string();
    assert!(!sentence.contains("does not currently close"), "{sentence}");
    assert!(sentence.contains("cannot be drawn"), "{sentence}");
}

/// A scale that is not a positive number is reported as a bad scale through the public entry
/// point, never as an open stone: the error is the drawing's own `BadScale`, and its sentence
/// names the scale and not "does not currently close". Fails when the error is thrown away and
/// the not-closed outcome is returned in its place.
#[test]
fn a_bad_scale_is_reported_as_a_bad_scale_not_as_an_open_stone() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let failed =
        render_vector_cut_views(&design, &solved, VECTOR_VIEW_WIDTH, VECTOR_VIEW_HEIGHT, 0.0);
    let error = failed.expect_err("a scale of zero cannot be drawn");
    assert_eq!(error, super::SheetError::Drawing(VectorViewError::BadScale));
    let sentence = error.to_string();
    assert!(
        sentence.contains("the scale of the placement is not a positive finite number"),
        "{sentence}"
    );
    assert!(!sentence.contains("does not currently close"), "{sentence}");
}

/// a design whose planes do not close is `SheetError::NotClosed` from the PDF path and
/// the page of the HTML path prints its notice; the two are not mixed with a drawing failure.
#[test]
fn a_design_that_does_not_close_is_not_closed_in_the_pdf_and_a_notice_in_the_html() {
    // A table alone still closes with the block's sides and base.
    let mut design = round_brilliant_design();
    design.tiers.truncate(1);
    let solved = design.solve().expect("the one tier is pinned");
    assert!(closed_stone(&design, &solved).is_ok());
    // Move the entire block above the table. The pinned tier still solves,
    // but no point can be below the table and inside the rough.
    design.preform_y_offset = solved[0].mast + design.preform.depth;
    let solved = design.solve().expect("the table is still pinned");
    assert!(design.preform.depth.mul_add(-0.5, design.preform_y_offset) > solved[0].mast);
    assert!(matches!(
        closed_stone(&design, &solved),
        Err(super::SheetError::NotClosed)
    ));
    assert_eq!(
        super::cutting_sheet_pdf(&design, &solved, SheetMaterials::default()),
        Err(super::SheetError::NotClosed)
    );
    let html = super::cutting_sheet_document(&design, &solved, SheetMaterials::default())
        .expect("a page with a notice");
    assert!(
        html.contains(
            "<p class=\"diagram-missing\">Diagram unavailable: this design does not currently \
             close to a solid.</p>"
        ),
        "the notice"
    );
    assert_eq!(
        html.matches("<div class=\"cell\"").count(),
        0,
        "no drawing cells"
    );
    assert_eq!(html.matches("<svg ").count(), 0, "no drawings");
}

/// The codes of a note line as `unlabelled_note` writes them: the list between its prefix and
/// its closing full stop, split on `", "`.
fn note_codes(line: &str) -> Vec<&str> {
    line.strip_prefix("Not labelled in the drawings, too small: ")
        .and_then(|rest| rest.strip_suffix('.'))
        .unwrap_or_else(|| panic!("the note is the list line: {line}"))
        .split(", ")
        .collect()
}

/// a tier no view has room to label is named in one note line: the codes of all four
/// views' unlabelled tiers, in first-seen order, each once, compared as a list and not as
/// substrings (`P1` is not found in `P10`). At a scale far too small for any label, every tier
/// goes unlabelled.
#[test]
fn unlabelled_tiers_get_a_note_line() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let tiny = drawn_at(&design, &solved, 0.01);
    let line = unlabelled_note(&tiny).expect("no label fits at this scale");
    let mut expected: Vec<&str> = Vec::new();
    for code in tiny.iter().flat_map(|view| view.unlabelled.iter()) {
        if !expected.contains(&code.as_str()) {
            expected.push(code.as_str());
        }
    }
    assert!(!expected.is_empty(), "a tier is unlabelled");
    assert_eq!(note_codes(&line), expected, "{line}");

    // The PDF prints the line under the views, in the same embedded regular font as the rest of
    // the sheet's text: the same font object, whose name is the family's regular face.
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    let (pdf, _) = sheet_pdf(
        &layout,
        move |_| Ok(tiny),
        Typesetter::new().expect("the fonts open"),
    )
    .expect("the fonts are cut");
    let pages = pdf_ops(&pdf);
    let note = pages[0]
        .iter()
        .find(|op| op.text == line)
        .expect("the note line is printed whole");
    assert_eq!(note.font, 0, "the regular font, like the table text");
    assert!(dict(&pdf, font_object(note.font, 0)).contains("NotoSans-Regular"));
    assert!(
        pages[0].iter().any(|op| op.font == 0 && op.text == "Table"),
        "the table text is set in the same font object"
    );
}
