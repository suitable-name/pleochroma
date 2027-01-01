//! The diagram entry points report what they cannot do instead of returning an empty picture
//! or an empty pick buffer.

use super::{DiagramConfig, DiagramFrame, DiagramStyle, render_diagram};
use crate::pick::PickBufferError;
use pleochroma::geometry::stone_metrics::SolidMesh;

/// A small allowed frame.
fn small() -> DiagramConfig {
    DiagramConfig {
        width: 64,
        height: 48,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    }
}

/// A frame whose pick buffer does not hold `width * height` entries is refused by
/// `into_pick_buffers` with the typed error and its sizes; a whole frame lifts into three buffers
/// of the frame's size.
///
/// Fails while the mismatch becomes `PickBuffer::default()` (an empty pick buffer, no error).
#[test]
fn a_frame_with_an_inconsistent_pick_buffer_is_refused_by_into_pick_buffers() {
    let whole = render_diagram(&SolidMesh::default(), &small(), &DiagramStyle::default());
    let picks = whole
        .clone()
        .into_pick_buffers()
        .expect("a drawn frame is consistent");
    for buffer in [&picks.facet, &picks.tooth, &picks.panel] {
        assert_eq!((buffer.width(), buffer.height()), (64, 48));
        assert_eq!(buffer.pick().len(), 64 * 48);
    }
    let mut broken: DiagramFrame = whole;
    broken.pick.pop();
    assert_eq!(
        broken.into_pick_buffers().err(),
        Some(PickBufferError {
            width: 64,
            height: 48,
            len: 64 * 48 - 1
        })
    );
}

/// The entry points that take a bare mesh return the typed error for a mesh with
/// more facets than an id can number (a synthetic facet id stands in for the count), and a frame
/// for any other mesh; no entry point answers with a blank frame.
///
/// Fails while a bare-mesh entry point answers a mesh it cannot draw with a blank frame.
#[cfg(target_pointer_width = "64")]
#[test]
fn the_bare_mesh_entry_points_return_the_typed_facet_count_error() {
    use super::{
        PanelKind, try_render_diagram, try_render_diagram_end_view, try_render_diagram_single_panel,
    };
    use crate::mesh_cache::FacetCountError;

    let mut mesh = SolidMesh::default();
    let last_id = usize::try_from(u32::MAX).expect("a 64 bit usize holds a u32");
    mesh.rings.push((last_id, Vec::new()));
    let (config, style) = (small(), DiagramStyle::default());
    let expected = super::DiagramError::FacetCount(FacetCountError {
        facets: last_id + 1,
    });
    assert_eq!(
        try_render_diagram(&mesh, &config, &style).err(),
        Some(expected)
    );
    assert_eq!(
        try_render_diagram_single_panel(&mesh, &config, &style, PanelKind::Crown).err(),
        Some(expected)
    );
    assert_eq!(
        try_render_diagram_end_view(&mesh, &config, &style).err(),
        Some(expected)
    );
    let drawn =
        try_render_diagram(&SolidMesh::default(), &config, &style).expect("an empty mesh is drawn");
    assert_eq!((drawn.width(), drawn.height()), (64, 48));
}
