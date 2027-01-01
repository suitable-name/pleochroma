//! A failed concave tier must never turn a carved stone into a flat one on paper.

use super::{drawn_at, groove_and_flat, html_view_scale, stroke_count};
use crate::cut_sheet::{
    CutViews, SheetDetails, SheetError, SheetLayout, SheetMaterials, VECTOR_VIEW_HEIGHT,
    VECTOR_VIEW_WIDTH, cutting_sheet_document, cutting_sheet_html, cutting_sheet_html_with,
    cutting_sheet_pdf, diagram_export_png, render_cut_diagram, render_cut_views,
    render_vector_cut_views, try_diagram_export_png, try_render_cut_diagram, try_render_cut_views,
};
use pleochroma::geometry::{
    meet_solver::SolvedTier,
    stone_metrics::{SolidStatus, build_solid_mesh_owned},
};
use pleochroma_cut_core::{
    Design,
    design::{ConcaveResolveError, ConcaveTierError},
};

const CLASH: &str = "<G&1>";

/// Read the physical mast column separately from the model-unit masts and authored width.
fn physical_masts(html: &str) -> Vec<&str> {
    let table = html
        .split_once("<table class=\"masts\">")
        .expect("mast table")
        .1
        .split_once("</table>")
        .expect("end of mast table")
        .0;
    assert!(table.contains("<th>Mast (mm)</th>"));
    let cells: Vec<_> = table
        .split("<tr><td>")
        .skip(1)
        .map(|row| {
            row.split("</td><td>")
                .nth(3)
                .expect("physical mast cell")
                .split("</td>")
                .next()
                .expect("cell value")
        })
        .collect();
    assert_ne!(cells, [] as [&str; 0]);
    cells
}

/// Compare the same flat planes with and without the groove. Keep the genuine flat
/// pictures to exercise both HTML entry points that accept caller-supplied renderings.
fn controls(groove: &Design, flat: &Design, solved: &[SolvedTier]) -> CutViews {
    let scale = html_view_scale();
    let carved = drawn_at(groove, solved, scale);
    let plain = drawn_at(flat, solved, scale);
    assert!(stroke_count(&plain) > 0);
    assert!(stroke_count(&carved) > stroke_count(&plain), "groove walls");

    let views = |design: &Design| {
        let pdf = cutting_sheet_pdf(design, solved, SheetMaterials::default()).expect("valid PDF");
        assert!(pdf.bytes.starts_with(b"%PDF-"));
        let png = diagram_export_png(design, solved).expect("valid diagram");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let images = try_render_cut_views(design, solved, 400, 320, 270.0).expect("shaded views");
        let page = cutting_sheet_html_with(
            design,
            solved,
            Some(&images),
            SheetMaterials::default(),
            &SheetDetails::default(),
        )
        .expect("valid page");
        assert_eq!(page.matches("<div class=\"cell\"").count(), 4);
        assert_eq!(page.matches("data:image/png;base64,").count(), 4);
        assert!(page.contains("Carat weight (estimate)"));
        assert!(page.contains("% of width"));
        assert!(
            physical_masts(&page)
                .iter()
                .any(|cell| cell.parse::<f64>().is_ok())
        );
        images
    };
    let flat_images = views(flat);
    let grooved_images = views(groove);
    assert!(grooved_images.bottom.png_bytes != flat_images.bottom.png_bytes);
    flat_images
}

fn assert_notice(page: &str) {
    assert!(page.contains(
        "Diagram unavailable: the concave tiers cannot be cut: concave tier 1: \
         name &quot;&lt;G&amp;1&gt;&quot; is already a flat tier."
    ));
    for forbidden in [
        CLASH,
        "<div class=\"cell\"",
        "<svg ",
        "<img ",
        "data:image/png",
        "Carat weight (estimate)",
        "% of width",
        "mm) (D = ",
    ] {
        assert!(!page.contains(forbidden), "unexpected {forbidden}");
    }
    assert!(page.contains("<th>Girdle width</th><td>6.50 mm</td>"));
    assert!(physical_masts(page).iter().all(|&cell| cell == "-"));
}

#[test]
fn concave_tiers_that_do_not_resolve_are_named_and_not_drawn_flat() {
    let (mut groove, mut flat) = groove_and_flat();
    groove.tiers[0].name = CLASH.into();
    flat.tiers[0].name = CLASH.into();
    let mut invalid = groove.clone();
    invalid.concave_tiers[0].name = CLASH.into();
    let solved = invalid.solve().expect("the flat tiers are pinned");
    let planes = invalid.planes_from_solved(&solved);
    assert!(matches!(
        build_solid_mesh_owned(&planes, invalid.preform.plane_count()),
        SolidStatus::Closed(_)
    ));
    let cause = ConcaveResolveError::Invalid {
        tier: 0,
        error: ConcaveTierError::NameClash { name: CLASH.into() },
    };
    assert_eq!(
        invalid.concave_tools_from_solved(&solved).err().as_ref(),
        Some(&cause)
    );

    let flat_images = controls(&groove, &flat, &solved);
    let expected = SheetError::Concave(cause);
    let materials = SheetMaterials::default();
    let details = SheetDetails::default();
    let vectors = render_vector_cut_views(
        &invalid,
        &solved,
        VECTOR_VIEW_WIDTH,
        VECTOR_VIEW_HEIGHT,
        html_view_scale(),
    );
    assert_eq!(vectors.expect_err("no flat drawing"), expected);
    let diagram = try_render_cut_diagram(&invalid, &solved, 900, 360, 540.0);
    assert_eq!(diagram.expect_err("no flat diagram"), expected);
    let images = try_render_cut_views(&invalid, &solved, 400, 320, 270.0);
    assert_eq!(images.expect_err("no flat renderings"), expected);
    assert!(render_cut_diagram(&invalid, &solved, 900, 360, 540.0).is_none());
    assert!(render_cut_views(&invalid, &solved, 400, 320, 270.0).is_none());
    let layout = SheetLayout::build(&invalid, &solved, materials, &details);
    assert_eq!(layout.err().as_ref(), Some(&expected));
    let pdf = cutting_sheet_pdf(&invalid, &solved, materials);
    assert_eq!(pdf.expect_err("no flat PDF"), expected);
    let png = try_diagram_export_png(&invalid, &solved);
    assert_eq!(png.expect_err("no flat PNG"), expected);
    assert_eq!(
        diagram_export_png(&invalid, &solved).expect_err("no flat PNG"),
        "the concave tiers cannot be cut: concave tier 1: name \"<G&1>\" is already a flat tier"
    );

    let document = cutting_sheet_document(&invalid, &solved, materials);
    assert_notice(&document.expect("a page with an explanation"));
    let single = cutting_sheet_html(&invalid, &solved, Some(&flat_images.top), materials);
    assert_notice(&single.expect("a page without the supplied picture"));
    let four = cutting_sheet_html_with(&invalid, &solved, Some(&flat_images), materials, &details);
    assert_notice(&four.expect("a page without the supplied renderings"));
}
