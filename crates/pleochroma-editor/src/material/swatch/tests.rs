//! A swatch shows the color the stone is drawn in.

use pleochroma::{
    color::body_color::{Illuminant, body_colors},
    geometry::cuts::StandardGemCuts,
    optics::materials::{GemMaterial, body_color::BODY_COLOR_PRESETS},
    render_setup::{MODEL_UNIT_FACE_UP_PATH, material_for_stone},
};
use pleochroma_cut_core::MaterialSelection;

use super::{display_rgb_for_stone, shown_swatch};

const YELLOW: [f32; 3] = BODY_COLOR_PRESETS[5].absorption_rgb;

#[test]
fn a_banded_color_is_drawn_from_its_rows() {
    let sapphire = GemMaterial::sapphire();
    let rows = vec![[460.0, 45.0, 0.25], [580.0, 60.0, 0.1]];
    let banded =
        MaterialSelection::none().with_body_color_bands(Some(YELLOW), Some(rows.clone()), None);
    let empty =
        MaterialSelection::none().with_body_color_bands(Some(YELLOW), Some(Vec::new()), None);
    for width in [5.0_f32, 10.87] {
        let dot = shown_swatch(&banded, width, Some(&sapphire)).expect("a dot");
        // Real planes: a color per millimeter keeps its scale when the stone cannot be measured.
        let stone = material_for_stone(
            sapphire.clone().with_body_color_bands(&rows, 1.0),
            width,
            &StandardGemCuts::standard_round_brilliant(),
        );
        let drawn = body_colors(
            &stone.absorption,
            f64::from(MODEL_UNIT_FACE_UP_PATH) * f64::from(stone.absorption_path_scale),
            Illuminant::D65,
        )
        .unpolarised
        .srgb;
        assert!(
            dot.iter().zip(drawn).all(|(a, b)| a.abs_diff(b) <= 1),
            "{width} mm: the dot is {dot:?}, the stone {drawn:?}"
        );
        assert_ne!(dot, display_rgb_for_stone(YELLOW, width));
        assert_eq!(shown_swatch(&banded, width, None), Some(dot));
        assert_eq!(
            shown_swatch(&empty, width, Some(&sapphire)),
            Some(display_rgb_for_stone(YELLOW, width))
        );
    }
}
