//! A frame size the diagram refuses is an error of the entry point, not a blank frame.

use super::{
    DiagramConfig, DiagramError, DiagramFrame, DiagramStyle, PanelKind, try_render_diagram,
    try_render_diagram_end_view, try_render_diagram_end_view_prepared, try_render_diagram_prepared,
    try_render_diagram_single_panel, try_render_diagram_single_panel_prepared,
};
use crate::{mesh_cache::CachedMesh, raster::FrameSizeError};
use pleochroma::geometry::stone_metrics::SolidMesh;

/// A size over the limit (`20000 x 20000` is `4e8` pixels, the limit is `2^28`).
fn oversize() -> DiagramConfig {
    DiagramConfig {
        width: 20_000,
        height: 20_000,
        gear_teeth: 96,
        gear_index_offset: 0.0,
        symmetry_order: 1,
        mirror: false,
    }
}

/// Every entry point returns the typed size error for a size over the limit, and a frame of an
/// allowed size.
///
/// Fails when an entry point answers with an empty frame instead of the error, reports a size
/// other than the one asked for, or refuses a frame it can draw.
#[test]
fn a_refused_size_is_the_error_of_every_entry_point() {
    let config = oversize();
    let (mesh, style) = (SolidMesh::default(), DiagramStyle::default());
    let cached = CachedMesh::from_mesh(mesh.clone()).expect("an empty mesh caches");
    let refused = FrameSizeError {
        width: 20_000,
        height: 20_000,
    };
    let entry_points: [&dyn Fn() -> Result<DiagramFrame, DiagramError>; 6] = [
        &|| try_render_diagram(&mesh, &config, &style),
        &|| try_render_diagram_single_panel(&mesh, &config, &style, PanelKind::Crown),
        &|| try_render_diagram_end_view(&mesh, &config, &style),
        &|| Ok(try_render_diagram_prepared(&cached, &config, &style)?),
        &|| {
            Ok(try_render_diagram_single_panel_prepared(
                &cached,
                &config,
                &style,
                PanelKind::Profile,
            )?)
        },
        &|| {
            Ok(try_render_diagram_end_view_prepared(
                &cached, &config, &style,
            )?)
        },
    ];
    for (which, entry_point) in entry_points.iter().enumerate() {
        assert_eq!(
            entry_point().err(),
            Some(DiagramError::FrameSize(refused)),
            "entry point {which}"
        );
    }
    let small = DiagramConfig {
        width: 64,
        height: 48,
        ..config
    };
    let drawn = try_render_diagram(&mesh, &small, &style).expect("a small frame");
    assert_eq!(drawn.size_refused(), None);
}

/// A refused frame that is drawn into again at an allowed size is a good frame: the refusal
/// does not stick.
///
/// Fails when the refusal is kept after a successful reset.
#[test]
fn a_frame_reset_to_an_allowed_size_forgets_its_refusal() {
    let mut frame = DiagramFrame::default();
    assert!(frame.reset(20_000, 20_000, [0; 4]).is_err());
    assert!(frame.size_refused().is_some());
    frame.reset(8, 8, [0; 4]).expect("a small size");
    assert_eq!(frame.size_refused(), None);
    assert_eq!((frame.width(), frame.height()), (8, 8));
}
