//! Tests of the page builder's own pieces: the note under the views about tiers no view labels.

use super::{Renderings, build_html};
use crate::cut_sheet::{
    SheetDetails, SheetLayout, SheetMaterials, VECTOR_VIEW_HEIGHT, VECTOR_VIEW_WIDTH,
    render_vector_cut_views, tests::round_brilliant_design,
};

/// A design with a tier no view has room to label gets the note line under the views, naming
/// the tier code, and a sheet whose tiers are all labelled gets none.
#[test]
fn the_page_names_the_unlabelled_tiers_in_a_note_under_the_views() {
    let design = round_brilliant_design();
    let solved = design.solve().expect("every tier is pinned");
    let layout = SheetLayout::build(
        &design,
        &solved,
        SheetMaterials::default(),
        &SheetDetails::default(),
    )
    .expect("the solve has one entry per tier");
    // A scale far too small for any label: every tier goes unlabelled.
    let mut views = render_vector_cut_views(
        &design,
        &solved,
        VECTOR_VIEW_WIDTH,
        VECTOR_VIEW_HEIGHT,
        0.01,
    )
    .expect("the stone closes");
    let code = views
        .iter()
        .find_map(|view| view.unlabelled.first())
        .expect("a tier is unlabelled")
        .clone();

    let html = build_html(&layout, Some(&views), Renderings::Missing).expect("the font opens");
    let start = html
        .find("<p class=\"views-note\">")
        .expect("the note line is on the page");
    let line = &html[start
        ..html[start..]
            .find("</p>")
            .map_or(html.len(), |end| start + end)];
    assert!(line.contains("Not labelled in the drawings"), "{line}");
    assert!(line.contains(&code), "{line}");
    // It sits under the grid of views and before the Comments and sections.
    assert!(html.find("<div class=\"views\">").expect("views") < start);
    assert!(start < html.find("<h2 class=\"section\">").expect("a section"));

    // Every tier labelled: no note.
    for view in &mut views {
        view.unlabelled.clear();
    }
    let html = build_html(&layout, Some(&views), Renderings::Missing).expect("the font opens");
    assert!(!html.contains("<p class=\"views-note\">"));
}
