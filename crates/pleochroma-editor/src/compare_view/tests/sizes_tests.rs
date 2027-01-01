use crate::compare_view::sizes::{
    TRACED_MAX_EDGE, pixel_size, placeholder_rgba, solid_style, traced_size,
};
use pleochroma_solid::raster::SolidStyle;

#[test]
fn traced_size_caps_the_long_edge_and_keeps_the_aspect() {
    assert_eq!(traced_size((200, 100)), (200, 100));
    assert_eq!(traced_size((0, 0)), (1, 1));
    let (width, height) = traced_size((1000, 500));
    assert_eq!(width, TRACED_MAX_EDGE);
    assert_eq!(height, TRACED_MAX_EDGE / 2);
}

#[test]
fn pixel_size_scales_rounds_and_rejects_nonsense() {
    assert_eq!(pixel_size(100.0, 50.0, 1.5), (150, 75));
    assert_eq!(pixel_size(-5.0, f32::NAN, 1.0), (0, 0));
    assert_eq!(pixel_size(1.0e6, 10.0, 1.0), (4096, 10));
}

#[test]
fn the_placeholder_fills_the_whole_frame() {
    assert_eq!(placeholder_rgba((12, 7)).len(), 12 * 7 * 4);
}

/// The theme flag picks the high-contrast style; the default keeps the viewport style.
///
/// The leading preform planes are marked and the background stays the comparison's own
/// opaque color.
#[test]
fn the_solid_style_follows_the_theme_and_marks_the_preform_planes() {
    let high = solid_style(3, true);
    assert_eq!(high.edge_color, SolidStyle::high_contrast().edge_color);
    assert_eq!(
        high.selected_color,
        SolidStyle::high_contrast().selected_color
    );
    assert_eq!(high.background, [0x12, 0x14, 0x1c, 0xff]);
    assert_eq!(high.preform_facets, [true; 3]);
    let default = solid_style(3, false);
    assert_eq!(default.edge_color, SolidStyle::viewport().edge_color);
    assert_eq!(default.base_color, SolidStyle::viewport().base_color);
}
