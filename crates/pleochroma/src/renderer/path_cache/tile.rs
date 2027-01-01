//! Phase A for one tile: [`TileBuilder`] and the entry point [`build_tile`].
//!
//! A tile is row-major and clipped at the frame's right and bottom edge, like the adaptive
//! sampling tiles, so both work on the same pixel sets. Tiles are independent and deterministic:
//! a caller may build them on any number of threads and gets byte-identical buffers.

use super::{
    build::TraceKit,
    eligibility::PathCacheOff,
    layout::{TileCache, tile_count, tile_rect},
    positions::{BuildSettings, build_pixel_with_rule},
    record::f32_to_f16_bits,
};
use crate::{
    color::{HighlightRule, highlight_rule},
    optics::raytracer::transport::PreparedMaterial,
    renderer::{frame_scene::FrameScene, scene_admission::validate_plane_arena},
    simd::PlanesSoA32,
};

/// Builds the caches of one frame's tiles. Construct once; call [`Self::build_tile`] per tile.
pub struct TileBuilder<'s, 'a> {
    scene: &'s FrameScene<'a>,
    kit: TraceKit<'s, 'a>,
    settings: BuildSettings,
    highlight_rule: HighlightRule,
}

impl<'s, 'a> TileBuilder<'s, 'a> {
    /// Prepares the eight hero contexts of the scene's material.
    ///
    /// `plane_soa` must be the intersection arena of `scene.planes`, and `prepared` the prepared
    /// form of `scene.material`. Whether the rest of the scene may use a cache (polished, convex)
    /// is the caller's decision; the material is checked here ([`TraceKit::new`]).
    ///
    /// # Errors
    ///
    /// Returns the reason when the material is one the cache does not trace.
    pub fn new(
        scene: &'s FrameScene<'a>,
        prepared: &PreparedMaterial<'a>,
        plane_soa: &'s PlanesSoA32,
        settings: BuildSettings,
    ) -> Result<Self, PathCacheOff> {
        validate_plane_arena(scene, plane_soa).map_err(PathCacheOff::InvalidScene)?;
        if !std::ptr::eq(prepared.material(), scene.material) {
            return Err(PathCacheOff::SourceMismatch);
        }
        let settings = settings.sanitized();
        let kit = TraceKit::new(
            scene.planes,
            plane_soa,
            prepared,
            (scene.max_bounces, settings.cutoff),
            settings.dispersion_gate,
        )?;
        Ok(Self {
            scene,
            kit,
            settings,
            highlight_rule: highlight_rule(),
        })
    }

    /// The settings in force (after sanitizing).
    #[must_use]
    pub const fn settings(&self) -> &BuildSettings {
        &self.settings
    }

    #[cfg(feature = "path-cache-disk")]
    pub(super) const fn scene(&self) -> &FrameScene<'a> {
        self.scene
    }

    pub(super) const fn highlight_rule(&self) -> HighlightRule {
        self.highlight_rule
    }

    /// Number of tiles of the frame.
    #[must_use]
    pub const fn tile_count(&self) -> u32 {
        tile_count(self.scene.width, self.scene.height, self.settings.tile)
    }

    /// Phase A for the tile with this row-major index; an index past the last tile gives an
    /// empty cache.
    #[must_use]
    pub fn build_tile(&self, tile_index: u32) -> TileCache {
        let (width, height) = (self.scene.width, self.scene.height);
        let (x0, y0, x1, y1) = tile_rect(width, height, self.settings.tile, tile_index);
        let mut pixel_offsets = vec![0_u32];
        let mut position_offsets = vec![0_u32];
        let mut residual_bits = Vec::new();
        let mut records = Vec::new();
        if tile_index < self.tile_count() {
            for y in y0..y1 {
                for x in x0..x1 {
                    for position in build_pixel_with_rule(
                        &self.kit,
                        self.scene,
                        (x, y),
                        &self.settings,
                        self.highlight_rule,
                    ) {
                        records.extend_from_slice(&position.records);
                        position_offsets.push(u32::try_from(records.len()).unwrap_or(u32::MAX));
                        residual_bits.push(f32_to_f16_bits(position.residual));
                    }
                    pixel_offsets.push(u32::try_from(residual_bits.len()).unwrap_or(u32::MAX));
                }
            }
        }
        TileCache::from_parts(
            tile_index,
            &pixel_offsets,
            &position_offsets,
            &residual_bits,
            &records,
        )
    }
}

/// Phase A for one tile of a frame: the single entry point of the cache builders.
///
/// `plane_soa` is the intersection arena of `scene.planes` and `prepared` the prepared form of
/// `scene.material` (build both once per frame). To build many tiles, make one [`TileBuilder`]
/// instead, which shares the per-material set-up between them.
///
/// # Errors
///
/// Returns the reason when the material is one the cache does not trace.
pub fn build_tile<'a>(
    scene: &FrameScene<'a>,
    prepared: &PreparedMaterial<'a>,
    plane_soa: &PlanesSoA32,
    tile_index: u32,
    settings: &BuildSettings,
) -> Result<TileCache, PathCacheOff> {
    Ok(TileBuilder::new(scene, prepared, plane_soa, *settings)?.build_tile(tile_index))
}
