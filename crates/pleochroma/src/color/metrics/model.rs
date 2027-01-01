//! The constants of the figure model: the grids, thresholds and reference lengths every
//! optical figure is defined with.
//!
//! A value the renderers already define is named here by reference, never copied, so the
//! figures and the pictures cannot drift apart. Every module of the figures reads these
//! constants; changing one is a new [`FIGURE_MODEL_VERSION`].

use crate::{optics::raytracer::DEFAULT_HEAD_SHADOW_DEG, renderer::whitted};

/// The version of the definitions of the optical figures, stored and sent with them.
pub const FIGURE_MODEL_VERSION: u32 = 2;

/// The wavelength in nanometres (the sodium d-line) of every energy and area figure: the one
/// the refractive index `n_d` is read at.
pub const FIGURE_WAVELENGTH_NM: f32 = 589.3;

/// The shorter wavelength in nanometres of the pair the dispersion of a leaf is read at.
///
/// The published classes of the spread at the eye are stated for this pair.
pub const FIRE_BLUE_NM: f32 = 420.0;

/// The longer wavelength in nanometres of that pair.
pub const FIRE_RED_NM: f32 = 620.0;

/// The least share of a cell's light with which a leaf's spread is read for Fire.
pub const FIRE_LEAF_MIN: f32 = 0.05;

/// The width in millimetres at the eye of the fan of a leaf's two wavelengths from which its
/// flash starts to show a color: a narrower fan enters a small pupil whole.
pub const FIRE_SPREAD_LO_MM: f32 = 2.0;

/// The width in millimetres of that fan from which the flash is one color.
pub const FIRE_SPREAD_HI_MM: f32 = 6.4;

/// Cells across the sampling square for every shown, stored or transmitted pose figure.
///
/// One cell is about 1.7 arc-minutes of a 7 mm stone at [`REFERENCE_DISTANCE_MM`], close to
/// what the eye resolves in a pattern of low contrast.
pub const FACE_GRID: u16 = 48;

/// Cells across the sampling square inside search loops only.
pub const SCREEN_GRID: u16 = 24;

/// The grid the scale of the Contrast figure is fixed to, whatever grid was traced.
pub const CONTRAST_GRID: u16 = 48;

/// How far the sampling square reaches past the widest point of the silhouette: 1 %.
///
/// An `f64`, so that the product with a reach is narrowed to `f32` once.
pub const GRID_MARGIN: f64 = 1.01;

/// A facet whose outward normal has a `y` below this is a pavilion facet: light that leaves
/// through it leaves through the back of the stone.
pub const DOWN_FACING_Y: f32 = -0.05;

/// The head-shadow half-angles, in degrees, at which Brilliance and Glare are also read.
///
/// The rungs follow from one head, 172 mm wide, at several distances;
/// [`STANDARD_HEAD_DEG`] is the rung at [`REFERENCE_DISTANCE_MM`].
pub const HEAD_LADDER_DEG: [f32; 5] = [0.0, 10.0, 16.0, 23.0, 30.0];

/// The share of white at which the light through the stone is middle gray (CIE lightness
/// 49.5): a spot below it is extinct.
pub const DARK_LUMINANCE_FACTOR: f32 = 0.18;

/// The share of a spot's light that leaves through the back of the stone at which the spot
/// is a window.
pub const WINDOW_LEAK_SHARE: f32 = 0.5;

/// The viewing distance of the model in millimetres (reading distance).
pub const REFERENCE_DISTANCE_MM: f32 = 300.0;

/// The girdle width in millimetres of the reference stone, for a design that sets none.
pub const REFERENCE_WIDTH_MM: f32 = 7.0;

/// What a sky is anchored to when the stone is tilted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// The sky turns with the stone: the viewer walks around it.
    Stone,
    /// The sky stays with the viewer: the stone is rocked under it.
    Viewer,
}

/// The anchor of the sky of the rated standard: the rocked stone.
pub const STANDARD_ANCHOR: Anchor = Anchor::Viewer;

/// The half-angle in degrees of the cone through which the smallest lamps of a rig are read.
pub const RIG_ACCEPTANCE_DEG: f32 = 3.0;

/// The angle in degrees of the rock of Scintillation and of the rock difference, about two
/// axes of the view.
pub const ROCK_DEG: f32 = 3.0;

/// A branch of a chain below this weight is not followed: the cutoff of the Ray-Traced
/// engine.
pub const CHAIN_CUTOFF: f32 = whitted::CUTOFF;

/// The most internal segments of one chain: the depth limit of the Ray-Traced engine.
pub const CHAIN_MAX_SEGMENTS: u32 = whitted::MAX_DEPTH;

/// The most re-entry branches of a concave stone that wait at one time: the work list of the
/// Ray-Traced engine.
pub const WORKLIST_CAPACITY: usize = whitted::WORKLIST_CAPACITY;

/// The most surfaces the light of one cell meets.
///
/// Counted from inside and from outside, all its rays and branches together: the bound on the
/// work of a cell of a concave stone, where light can be reflected from surface to surface
/// outside the stone.
pub const CHAIN_MAX_SURFACE_EVENTS: u32 = 4096;

/// The head-shadow half-angle of the rated standard, in degrees: the renderer's default.
pub const STANDARD_HEAD_DEG: f32 = DEFAULT_HEAD_SHADOW_DEG;

/// How far past a hit the next segment of a chain starts, as a share of the girdle
/// half-width, so that an enlarged stone is traced like the original.
pub const RESTART_SHARE: f32 = 1.0e-4;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{color::metrics::pattern_grid_half_extent, geometry::plane::GpuFacetPlane};
    use glam::Vec3;

    fn same(value: f32, expected: f32) {
        assert_eq!(
            value.to_bits(),
            expected.to_bits(),
            "{value} against {expected}"
        );
    }

    /// Fails when any constant of the figure model differs from its published value (the
    /// numbers are the table of the model's definition, written out here).
    #[test]
    fn the_figure_model_keeps_its_published_constants() {
        assert_eq!(FIGURE_MODEL_VERSION, 2);
        assert_eq!([FACE_GRID, SCREEN_GRID, CONTRAST_GRID], [48, 24, 48]);
        assert_eq!(GRID_MARGIN.to_bits(), 1.01_f64.to_bits());
        same(DOWN_FACING_Y, -0.05);
        for (rung, expected) in HEAD_LADDER_DEG
            .into_iter()
            .zip([0.0, 10.0, 16.0, 23.0, 30.0])
        {
            same(rung, expected);
        }
        same(DARK_LUMINANCE_FACTOR, 0.18);
        same(FIRE_BLUE_NM, 420.0);
        same(FIRE_RED_NM, 620.0);
        same(FIRE_LEAF_MIN, 0.05);
        same(FIRE_SPREAD_LO_MM, 2.0);
        same(FIRE_SPREAD_HI_MM, 6.4);
        same(WINDOW_LEAK_SHARE, 0.5);
        same(REFERENCE_DISTANCE_MM, 300.0);
        same(REFERENCE_WIDTH_MM, 7.0);
        assert_eq!(STANDARD_ANCHOR, Anchor::Viewer);
        same(RIG_ACCEPTANCE_DEG, 3.0);
        same(ROCK_DEG, 3.0);
        same(CHAIN_CUTOFF, 1.0e-3);
        assert_eq!(CHAIN_MAX_SEGMENTS, 128);
        assert_eq!(WORKLIST_CAPACITY, 4);
        assert_eq!(CHAIN_MAX_SURFACE_EVENTS, 4096);
        same(STANDARD_HEAD_DEG, 16.0);
        same(RESTART_SHARE, 1.0e-4);
        assert!(
            HEAD_LADDER_DEG
                .iter()
                .any(|rung| rung.to_bits() == STANDARD_HEAD_DEG.to_bits())
        );
    }

    /// Fails when a cutoff, depth or work-list limit stops being the renderer's, when an angle
    /// is given in radians, or when the wavelength or a grid changes.
    #[test]
    fn ledger_constants_keep_renderer_units() {
        same(CHAIN_CUTOFF, whitted::CUTOFF);
        assert_eq!(CHAIN_MAX_SEGMENTS, whitted::MAX_DEPTH);
        assert_eq!(WORKLIST_CAPACITY, whitted::WORKLIST_CAPACITY);
        same(STANDARD_HEAD_DEG, DEFAULT_HEAD_SHADOW_DEG);
        // Degrees: in radians these three would be below 1.
        same(STANDARD_HEAD_DEG, 16.0);
        same(RIG_ACCEPTANCE_DEG, 3.0);
        same(ROCK_DEG, 3.0);
        same(FIGURE_WAVELENGTH_NM, 589.3);
        assert_eq!([FACE_GRID, SCREEN_GRID, CONTRAST_GRID], [48, 24, 48]);
    }

    /// Fails when the margin is narrowed to `f32` before the product with the reach.
    ///
    /// A box of half width 7 has a reach of exactly 7. In `f64`, `7 * 1.01` narrows to the
    /// `f32` nearest 7.07 (`0x40e2_3d71`). With the margin as an `f32` the product lies half
    /// way between two `f32` values and rounds to the one below (`0x40e2_3d70`).
    #[test]
    fn the_grid_margin_is_narrowed_once() {
        let half = 7.0_f32;
        let planes: Vec<GpuFacetPlane> = [
            Vec3::X,
            Vec3::NEG_X,
            Vec3::Y,
            Vec3::NEG_Y,
            Vec3::Z,
            Vec3::NEG_Z,
        ]
        .into_iter()
        .map(|normal| GpuFacetPlane::new(normal, -half))
        .collect();
        let reach = pattern_grid_half_extent(&planes).expect("a box measures");
        assert_eq!(reach.to_bits(), 0x40e2_3d71, "{reach}");
        assert_ne!(reach.to_bits(), (half * 1.01_f32).to_bits());
    }
}
