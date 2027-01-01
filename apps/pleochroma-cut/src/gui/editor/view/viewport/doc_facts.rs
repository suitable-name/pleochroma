//! Doc-facts tests of the viewport module: a doc that names another function must name one
//! that exists and must say what the code does.

/// The doc of `scaled_viewport_size` says solid picking maps the logical pointer through the
/// transform of the frame on screen (`contain_pick_transform`) and does not claim a plain
/// multiplication by the scale factor; the Diagram path is said to map through the drawn
/// frame's size (`ShownDiagram::hit_at`), not to scale.
///
/// Fails when the doc goes back to "multiplied by the same factor" for the tier actions, says
/// the Diagram "still scales", or when `contain_pick_transform` or `hit_at` is renamed
/// and the doc keeps naming it.
#[test]
fn the_scaled_size_doc_names_the_pick_transform_not_a_plain_multiplication() {
    let source = include_str!("../viewport.rs");
    let doc: String = source
        .lines()
        .skip_while(|line| !line.contains("PHYSICAL pixels, for a raster"))
        .take_while(|line| line.starts_with("///"))
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        doc.contains("solid_picking::contain_pick_transform"),
        "the doc names the transform solid picking uses"
    );
    assert!(
        !doc.contains("multiplied by the same factor"),
        "the doc no longer claims the pointer is multiplied by the factor"
    );
    assert!(
        doc.contains("diagram_wiring")
            && doc.contains("ShownDiagram::hit_at")
            && !doc.contains("still scales"),
        "the Diagram path is said to map through the drawn frame's size"
    );
    let wiring = include_str!("../../../solid_preview/diagram_wiring.rs");
    assert!(
        wiring.contains("fn hit_at("),
        "the function the doc names exists"
    );
    let picking = include_str!("../../callbacks/tier_actions/solid_picking.rs");
    assert!(
        picking.contains("fn contain_pick_transform("),
        "the function the doc names exists"
    );
}
