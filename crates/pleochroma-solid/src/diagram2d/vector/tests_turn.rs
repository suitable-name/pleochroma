//! The end view of the printed views is the profile of the stone turned in the projection, and
//! it equals the one drawn from a turned copy of the mesh.

use super::{
    tests::{config, print, style_of},
    *,
};
use crate::diagram2d::render::turned_quarter;
use glam::DVec3;
use pleochroma::geometry::stone_metrics::{SolidStatus, build_solid_mesh};

/// A box whose three extents differ (1.0 along x, 0.6 along y, 0.3 along z) with one tilted
/// facet, so that a quarter turn about `+Y` changes the picture and a wrong turn shows.
fn lopsided_box() -> SolidMesh {
    let tilt = DVec3::new(0.6, 0.8, 0.0);
    match build_solid_mesh(&[
        (DVec3::X, 1.0),
        (DVec3::NEG_X, 1.0),
        (DVec3::Y, 0.6),
        (DVec3::NEG_Y, 0.6),
        (DVec3::Z, 0.3),
        (DVec3::NEG_Z, 0.3),
        (tilt, 0.85),
    ]) {
        SolidStatus::Closed(mesh) => mesh,
        other => panic!("the lopsided box closes: {other:?}"),
    }
}

/// The END view of `render_vector_views` (turned in the projection) is, line for line and label
/// for label, the profile drawing of `turned_quarter(mesh)`, the way it was drawn before.
///
/// Fails when the turn is applied to the points but not to the normals (a wrong set of facets
/// faces the viewer), or to the picture but not to the layout's reach (the drawing is scaled
/// for the unturned stone), or when the turn runs the wrong way.
#[test]
fn the_end_view_turned_in_the_projection_equals_the_view_of_a_turned_copy() {
    let mesh = lopsided_box();
    let (config, print) = (config(), print());
    let style = style_of(&[]);
    let views = render_vector_views(&mesh, &config, &style, &print).expect("the views draw");
    let inputs = Inputs::new(&config, &style, &print).expect("the font opens");
    let turned = turned_quarter(&mesh);
    let reference = draw_view(&turned, &inputs, PanelKind::Profile, "END").expect("it draws");
    assert!(!views[2].lines.is_empty(), "the end view draws lines");
    assert_eq!(views[2].lines, reference.view.lines);
    assert_eq!(views[2].labels, reference.view.labels);
    assert_ne!(
        views[2].lines, views[1].lines,
        "the end view differs from the profile, so the turn is in effect"
    );
}
