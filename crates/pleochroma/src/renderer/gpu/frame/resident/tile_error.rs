//! The tile-error check of resident runs: the uniform block of `adaptive_tile_error.wgsl` and
//! the description of one convergence check.

use bytemuck::{Pod, Zeroable};

#[cfg(not(target_arch = "wasm32"))]
use crate::{
    color::{
        ColorSpace, HighlightRule,
        gamut::{KEEP_COLOR_KNEE, KEEP_COLOR_WHITE},
        highlight_rule,
    },
    renderer::adaptive::{LiveTiles, NoiseMetric, metric::L_FLOOR},
};

/// `adaptive_tile_error.wgsl`'s uniform parameter struct (binding 0 there), 128 bytes.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, Pod, Zeroable)]
pub struct GpuTileErrorParams {
    /// Frame width in pixels.
    pub(crate) width: u32,
    /// Frame height in pixels.
    pub(crate) height: u32,
    /// Tile edge in pixels.
    pub(crate) tile: u32,
    /// Tiles per row.
    pub(crate) tiles_x: u32,
    /// Live tiles to measure.
    pub(crate) num_tiles: u32,
    /// Samples per live pixel.
    pub(crate) n_total: u32,
    /// How many of them had an odd absolute index.
    pub(crate) n_odd: u32,
    /// `0` relative `L*`, `1` absolute Delta E.
    pub(crate) metric: u32,
    /// `1` for `HighlightRule::KeepColor`, `0` for `Whiten`.
    pub(crate) keep_color: u32,
    /// Always zero: pads the integer block to 48 bytes.
    pub(crate) pad: [u32; 3],
    /// Display multiplier applied to the means before the tone-map.
    pub(crate) scale: f32,
    /// The relative metric's lightness floor.
    pub(crate) l_floor: f32,
    /// `KEEP_COLOR_KNEE`.
    pub(crate) knee: f32,
    /// `KEEP_COLOR_WHITE`.
    pub(crate) white_level: f32,
    /// First row of the sRGB XYZ-to-linear matrix (the last lane is unused).
    pub(crate) rgb_r: [f32; 4],
    /// Second row.
    pub(crate) rgb_g: [f32; 4],
    /// Third row.
    pub(crate) rgb_b: [f32; 4],
    /// The sRGB white point's `x` and `y` (the last two lanes are unused).
    pub(crate) white_xy: [f32; 4],
}

/// What one GPU convergence check measures (native only: the web build runs no resident checks).
#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy, Debug)]
pub struct ResidentCheck<'a> {
    /// The live tiles to measure.
    pub live: &'a LiveTiles,
    /// Samples per pixel every live pixel holds.
    pub samples: u32,
    /// How many of them had an odd absolute index.
    pub odd_samples: u32,
    /// Display multiplier applied to the means before the tone-map.
    pub scale: f32,
    /// Which noise measure to report.
    pub metric: NoiseMetric,
}

/// The uniform block of the tile-error kernel for `check`.
///
/// Every constant the CPU metric takes from a shared name is read from that name here (the
/// matrix and white point of `ColorSpace::Srgb`, the keep-color knee and white level, the
/// lightness floor, the process's highlight rule), so the kernel cannot drift from the CPU.
#[cfg(not(target_arch = "wasm32"))]
#[must_use]
pub fn tile_error_params(check: &ResidentCheck<'_>) -> GpuTileErrorParams {
    let space = ColorSpace::Srgb;
    let matrix = space.xyz_to_rgb_matrix();
    let (white_x, white_y) = space.white_point_xy();
    let row = |r: usize| [matrix[r][0], matrix[r][1], matrix[r][2], 0.0];
    let live = check.live;
    GpuTileErrorParams {
        width: live.width(),
        height: live.height(),
        tile: live.tile(),
        tiles_x: live.tiles_x(),
        num_tiles: u32::try_from(live.indices().len()).unwrap_or(u32::MAX),
        n_total: check.samples,
        n_odd: check.odd_samples,
        metric: match check.metric {
            NoiseMetric::RelativeLstar => 0,
            NoiseMetric::AbsoluteDeltaE => 1,
        },
        keep_color: u32::from(highlight_rule() == HighlightRule::KeepColor),
        pad: [0; 3],
        scale: check.scale,
        l_floor: L_FLOOR,
        knee: KEEP_COLOR_KNEE,
        white_level: KEEP_COLOR_WHITE,
        rgb_r: row(0),
        rgb_g: row(1),
        rgb_b: row(2),
        white_xy: [white_x, white_y, 0.0, 0.0],
    }
}
