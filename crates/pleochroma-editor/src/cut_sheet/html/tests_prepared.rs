//! Count the actual solid work during exports. Build the reference pictures
//! separately from solved planes and tools, outside every export probe.

use super::{Renderings, build_html};
use crate::cut_sheet::{
    SHEET_VIEW_HEIGHT, SHEET_VIEW_WIDTH, SheetDetails, SheetError, SheetLayout, SheetMaterials,
    SizeData, StoneSummary, VECTOR_VIEW_HEIGHT, VECTOR_VIEW_WIDTH, cutting_sheet_document,
    cutting_sheet_html, cutting_sheet_html_with, cutting_sheet_pdf,
    diagram::{Stone, draw_cut_views, draw_vector_views},
    pdf::{
        sheet_pdf,
        test_reader::{all_texts, count, page_object, stream_bytes},
    },
    pdf_font::Typesetter,
    render_vector_cut_views,
    scale::{html_render_width_pt, html_view_scale},
    tests::round_brilliant_design,
    try_render_cut_diagram, try_render_cut_views,
};
use pleochroma::geometry::{
    meet_solver::{SolveStrategy, SolvedTier},
    stone_metrics::{
        SolidBuildCounts, SolidStatus, build_solid_mesh_geom_owned, count_solid_builds,
        measure_solid, mesh_volume,
    },
};
use pleochroma_cut_core::{
    AlignedMasts, Design,
    design::{ConcaveResolveError, ConcaveTierError},
};
use pleochroma_solid::{
    diagram2d::{VectorLine, view_to_svg},
    facet_map::FacetMap,
};

const FLAT: SolidBuildCounts = SolidBuildCounts {
    arrangements: 1,
    meshes: 1,
    measurements: 1,
    carves: 0,
    volumes: 0,
};

const GROOVED: SolidBuildCounts = SolidBuildCounts {
    carves: 1,
    volumes: 1,
    ..FLAT
};

fn groove() -> Design {
    let mut design = Design::concave_fixture();
    design.concave_tiers.truncate(1);
    design.material.specific_gravity_override = Some(4.0);
    design
}

/// Independent geometry and measurement calls used by the original exports.
/// An explicit gravity of 4 and the fixture's 6.5 mm width fix the weight.
fn reference(design: &Design, solved: &[SolvedTier]) -> (Stone, SheetLayout, String) {
    let planes = design.planes_from_solved(solved);
    let (tools, placements) = design
        .concave_tools_from_solved(solved)
        .expect("valid tools");
    let SolidStatus::Closed(mesh) =
        build_solid_mesh_geom_owned(&planes, &tools, design.preform.plane_count())
    else {
        panic!("the fixture closes");
    };
    let masts = AlignedMasts::new(design, solved).expect("aligned fixture");
    let facets = FacetMap::from_design_with_tools(design, &masts, &placements);
    let mut metrics = measure_solid(&planes).expect("measurable fixture");
    if !tools.is_empty() {
        let volume = mesh_volume(&mesh);
        assert!(volume < metrics.volume, "the groove removes material");
        metrics.volume = volume;
    }
    let scale = 6.5 / metrics.width_caliper;
    let carat = metrics.volume * scale.powi(3) * 4.0 / 200.0;
    let ratio = format!("{:.3}", metrics.volume / metrics.width_axis.powi(3));
    let sizes = SizeData::from_metrics(Some(&metrics));
    let summary = StoneSummary::build(
        design,
        solved,
        &sizes,
        Some(&metrics),
        Some(scale),
        1.54,
        Some(carat),
    );
    let layout = SheetLayout::build(
        design,
        solved,
        SheetMaterials::default(),
        &SheetDetails::from_design(design),
    )
    .expect("fixture layout");
    assert_eq!(
        layout.sheet,
        design.try_cutting_sheet(solved).expect("rows")
    );
    assert_eq!(layout.sizes, sizes);
    assert_eq!(layout.summary, summary);
    assert_eq!(layout.mm_per_unit, Some(scale));
    assert_eq!(layout.axis_width_mm, Some(scale * metrics.width_axis));
    (Stone { mesh, facets }, layout, ratio)
}

fn checked_html(design: &Design, solved: &[SolvedTier], expected: SolidBuildCounts) -> String {
    let planes = design.planes_from_solved(solved);
    let (result, counts) = count_solid_builds(&planes, || {
        cutting_sheet_document(design, solved, SheetMaterials::default())
    });
    let page = result.expect("full document");
    assert_eq!(counts, expected);
    assert_eq!(page.matches("<div class=\"cell\"").count(), 4);
    assert_eq!(page.matches("<svg ").count(), 4);
    assert_eq!(page.matches("data:image/png;base64,iVBORw0KGgo").count(), 4);
    let (stone, layout, ratio) = reference(design, solved);
    assert!(page.contains(&format!("V/W³</td><td class=\"split\">{ratio}</td>")));
    let carat = layout.summary.carat_weight.expect("weight at 6.5 mm");
    assert!(page.contains(&format!("{carat:.2} ct at 6.50 mm wide")));
    let vectors = draw_vector_views(
        design,
        &stone,
        VECTOR_VIEW_WIDTH,
        VECTOR_VIEW_HEIGHT,
        html_view_scale(),
    )
    .expect("direct line drawings");
    for view in &vectors {
        assert_ne!(view.lines, [] as [VectorLine; 0]);
        assert!(page.contains(&view_to_svg(view)));
    }
    let images = draw_cut_views(
        design,
        stone,
        SHEET_VIEW_WIDTH,
        SHEET_VIEW_HEIGHT,
        html_render_width_pt(),
    )
    .expect("direct renderings");
    let manual = build_html(&layout, Some(&vectors), Renderings::Four(&images)).expect("page");
    assert!(
        page == manual,
        "the full page differs from the direct drawings"
    );
    page
}

/// Changing only the tools preserves the solve and every plane. Both kinds
/// of picture must nevertheless show the new geometry, down to the bytes.
#[test]
fn one_export_measures_the_stone_in_one_place() {
    let mut design = groove();
    let solved = design.solve().expect("pinned depths");
    let carved = checked_html(&design, &solved, GROOVED);
    design.concave_tiers.clear();
    let flat = checked_html(&design, &solved, FLAT);
    for (marker, end) in [("<svg ", "</svg>"), ("data:image/png;base64,", "\"")] {
        assert!(
            pavilion(&carved, marker, end) != pavilion(&flat, marker, end),
            "stale pavilion {marker}"
        );
    }
}

fn pavilion<'a>(page: &'a str, marker: &str, end: &str) -> &'a str {
    let tail = page.rsplit_once(marker).expect("pavilion view").1;
    tail.split_once(end).expect("end of picture").0
}

fn checked_pdf(design: &Design, solved: &[SolvedTier], expected: SolidBuildCounts) -> usize {
    let planes = design.planes_from_solved(solved);
    let (result, counts) = count_solid_builds(&planes, || {
        cutting_sheet_pdf(design, solved, SheetMaterials::default())
    });
    let pdf = result.expect("full PDF");
    assert_eq!(counts, expected);
    let (stone, layout, ratio) = reference(design, solved);
    let texts = all_texts(&pdf.bytes);
    assert!(texts.contains(&ratio), "finished V/W³ is {ratio}");
    let mut lines = 0;
    let (manual, _) = sheet_pdf(
        &layout,
        |scale| {
            let views =
                draw_vector_views(design, &stone, VECTOR_VIEW_WIDTH, VECTOR_VIEW_HEIGHT, scale)?;
            for view in &views {
                assert_ne!(view.lines, [] as [VectorLine; 0]);
                lines += view.lines.len();
            }
            Ok(views)
        },
        Typesetter::new().expect("fonts"),
    )
    .expect("PDF from direct views");
    assert!(pdf.bytes == manual, "PDF differs from the direct drawings");
    let stream = stream_bytes(&pdf.bytes, page_object(0) + 1);
    assert!(lines > 0 && count(stream, b" l\n") >= lines);
    lines
}

#[test]
fn the_pdf_draws_the_current_stone_from_one_measurement() {
    let mut design = groove();
    let solved = design.solve().expect("pinned depths");
    let carved = checked_pdf(&design, &solved, GROOVED);
    design.concave_tiers.clear();
    let flat = checked_pdf(&design, &solved, FLAT);
    assert!(carved > flat, "the extra lines draw the groove walls");
}

/// A positive control for the probe. Requesting the same stone separately
/// for the raster and vector paths must count twice even if both draw it well.
#[test]
fn standalone_diagrams_prepare_once_and_separate_calls_build_twice() {
    let design = groove();
    let solved = design.solve().expect("pinned depths");
    let planes = design.planes_from_solved(&solved);
    let (png, counts) = count_solid_builds(&planes, || {
        try_render_cut_diagram(&design, &solved, 600, 240, 450.0)
    });
    let image = png.expect("three panels");
    assert_eq!(counts, GROOVED);
    let pixels = image::load_from_memory(&image.png_bytes)
        .expect("RGBA PNG")
        .to_rgba8();
    assert_eq!(pixels.dimensions(), (600, 240));
    assert!(pixels.pixels().any(|pixel| pixel != pixels.get_pixel(0, 0)));

    let ((raster, vector), counts) = count_solid_builds(&planes, || {
        let raster = try_render_cut_views(&design, &solved, 400, 320, 270.0);
        let vector = render_vector_cut_views(
            &design,
            &solved,
            VECTOR_VIEW_WIDTH,
            VECTOR_VIEW_HEIGHT,
            html_view_scale(),
        );
        (
            raster.expect("four shaded views"),
            vector.expect("four line drawings"),
        )
    });
    assert_eq!(
        counts,
        SolidBuildCounts {
            arrangements: 2,
            meshes: 2,
            measurements: 2,
            carves: 2,
            volumes: 2,
        }
    );
    let (stone, _, _) = reference(&design, &solved);
    let lines = draw_vector_views(
        &design,
        &stone,
        VECTOR_VIEW_WIDTH,
        VECTOR_VIEW_HEIGHT,
        html_view_scale(),
    )
    .expect("direct line drawings");
    for (actual, direct) in vector.iter().zip(&lines) {
        assert_eq!(view_to_svg(actual), view_to_svg(direct));
    }
    let shaded = draw_cut_views(&design, stone, 400, 320, 270.0).expect("direct renderings");
    assert_eq!(raster, shaded);
}

fn assert_unavailable(html: &str) {
    assert!(html.contains("<p class=\"diagram-missing\">Diagram unavailable:"));
    assert!(html.contains("<th>Girdle width</th><td>6.50 mm</td>"));
    assert!(html.contains("V/W³</td><td class=\"split\">-</td>"));
    for forbidden in [
        "<svg ",
        "<img ",
        "data:image/png",
        "Carat weight (estimate)",
        "% of width",
    ] {
        assert!(!html.contains(forbidden), "unexpected {forbidden}");
    }
}

#[test]
fn a_failed_cut_keeps_its_cause_without_rebuilding_the_flat_stone() {
    let mut design = groove();
    let solved = design.solve().expect("pinned depths");
    let planes = design.planes_from_solved(&solved);
    assert!(measure_solid(&planes).is_some(), "usable flat control");
    design.tiers[0].name = "Clash".into();
    design.concave_tiers[0].name = "Clash".into();
    let materials = SheetMaterials::default();
    let (html, counts) = count_solid_builds(&planes, || {
        cutting_sheet_document(&design, &solved, materials)
    });
    assert_eq!(counts, FLAT);
    let page = html.expect("notice and rows");
    assert_unavailable(&page);
    assert!(page.contains("name &quot;Clash&quot; is already a flat tier"));
    let (pdf, counts) =
        count_solid_builds(&planes, || cutting_sheet_pdf(&design, &solved, materials));
    assert_eq!(counts, FLAT);
    assert_eq!(
        pdf.expect_err("the invalid groove cannot be printed"),
        SheetError::Concave(ConcaveResolveError::Invalid {
            tier: 0,
            error: ConcaveTierError::NameClash {
                name: "Clash".into()
            },
        })
    );
}

#[test]
fn an_open_stone_drops_pictures_from_an_earlier_export() {
    let mut design = round_brilliant_design();
    design.tiers.truncate(1);
    design.girdle_diameter_mm = Some(6.5);
    let solved = design.solve().expect("pinned table");
    let pictures = try_render_cut_views(&design, &solved, 400, 320, 270.0).expect("closed rough");
    // Put the entire rough above the table.
    design.preform_y_offset = solved[0].mast + design.preform.depth;
    let solved = design.solve().expect("the table is still pinned");
    let planes = design.planes_from_solved(&solved);
    assert!(measure_solid(&planes).is_none());
    let materials = SheetMaterials::default();
    let single = cutting_sheet_html(&design, &solved, Some(&pictures.top), materials)
        .expect("notice in place of a supplied picture");
    assert_unavailable(&single);
    let four = cutting_sheet_html_with(
        &design,
        &solved,
        Some(&pictures),
        materials,
        &SheetDetails::default(),
    )
    .expect("notice in place of supplied renderings");
    assert_unavailable(&four);
    assert_eq!(
        cutting_sheet_pdf(&design, &solved, materials),
        Err(SheetError::NotClosed)
    );
}

#[test]
fn a_failed_mast_rejects_the_export_before_preparation() {
    let design = groove();
    let mut solved = design.solve().expect("pinned depths");
    let planes = design.planes_from_solved(&solved);
    solved[0].strategy = SolveStrategy::Failed;
    let materials = SheetMaterials::default();
    let ((), counts) = count_solid_builds(&planes, || {
        assert_eq!(
            cutting_sheet_document(&design, &solved, materials),
            Err(SheetError::Unresolved)
        );
        assert_eq!(
            cutting_sheet_pdf(&design, &solved, materials),
            Err(SheetError::Unresolved)
        );
    });
    assert_eq!(counts, SolidBuildCounts::default());
}
