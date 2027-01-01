//! The state one connection keeps between its live passes: the two frame buffers, the stone's
//! measured extent and the last decoded live tile set.

use glam::Vec3;
use pleochroma::{
    geometry::GpuFacetPlane,
    optics::materials::GemMaterial,
    renderer::{adaptive::LiveTiles, gpu_backend::InteriorExtent},
};
use std::sync::{
    Mutex,
    atomic::{AtomicU64, AtomicUsize, Ordering},
};

/// The two full-frame buffers a GPU live pass adds into (`sum` and the odd-sample `half_b`). The
/// backend contract wants the whole frame's length while only the live tiles are read back, so a
/// 4K pass would otherwise allocate and zero about 200 MB each time.
///
/// Between passes the buffers are all zero: [`ConnectionFrames::give_back`] clears the live
/// pixels the pass wrote (the only ones it touches).
pub(in crate::render_core) struct FrameBuffers {
    pub(in crate::render_core) sum: Vec<Vec3>,
    pub(in crate::render_core) half_b: Vec<Vec3>,
}

/// The pair of frame buffers one connection keeps between its live passes. The connection's
/// `RequestContext` owns it, so the passes of one
/// connection reuse the same buffers (a different frame size is a new pair), two connections
/// never share them, and they are freed when the connection ends.
pub struct ConnectionFrames {
    /// The connection's identity in the resident tile store (`live_cache`): the scenes its
    /// passes kept there are released when it ends.
    id: u64,
    pub(super) kept: Mutex<Option<FrameBuffers>>,
    /// How many pairs were allocated, for the tests.
    pub(super) allocations: AtomicUsize,
    /// The planes last measured and their extent, so the passes of one stone measure once.
    extent: Mutex<Option<InteriorExtent>>,
    /// The tile set the last pass named with the frame it was decoded for, and the tiles it
    /// decoded to: the next pass of an equal set reuses the same [`LiveTiles`] (a clone shares
    /// its pixel list, so the GPU's pixel plan is built once for them).
    last_set: Mutex<Option<DecodedSet>>,
    /// How many sets were decoded, for the tests.
    pub(super) decodes: AtomicUsize,
}

/// A [`pleochroma_net::messages::LiveTileSet`] decoded for a frame size.
struct DecodedSet {
    set: pleochroma_net::messages::LiveTileSet,
    size: (u32, u32),
    tiles: LiveTiles,
}

impl Default for ConnectionFrames {
    fn default() -> Self {
        /// The next connection identity.
        static NEXT_ID: AtomicU64 = AtomicU64::new(1);
        Self {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            kept: Mutex::new(None),
            allocations: AtomicUsize::new(0),
            extent: Mutex::new(None),
            last_set: Mutex::new(None),
            decodes: AtomicUsize::new(0),
        }
    }
}

impl Drop for ConnectionFrames {
    /// The end of the connection releases the resident tiles no other connection uses.
    fn drop(&mut self) {
        crate::render_core::live_cache::release_connection(self.id);
    }
}

impl ConnectionFrames {
    /// This connection's identity in the resident tile store.
    pub(in crate::render_core) const fn id(&self) -> u64 {
        self.id
    }

    /// The live tiles `request` names: the tiles of the previous pass when its set and
    /// frame size are equal, a new decode otherwise. Checked as
    /// `LivePassRequest::live_tiles` checks them.
    ///
    /// # Errors
    ///
    /// The `LivePassError` of a request with no samples, a bad set, or too many live pixels. A
    /// refused set is not kept.
    pub(crate) fn live_tiles(
        &self,
        request: &pleochroma_net::messages::LivePassRequest,
    ) -> Result<LiveTiles, pleochroma_net::messages::LivePassError> {
        let size = (request.scene.width, request.scene.height);
        let mut last = crate::blocks::lock::lock(&self.last_set);
        if let Some(kept) = last
            .as_ref()
            .filter(|kept| kept.size == size && kept.set == request.live)
        {
            if request.samples == 0 {
                return Err(pleochroma_net::messages::LivePassError::NoSamples);
            }
            return Ok(kept.tiles.clone());
        }
        self.decodes.fetch_add(1, Ordering::Relaxed);
        let tiles = request.live_tiles()?;
        *last = Some(DecodedSet {
            set: request.live.clone(),
            size,
            tiles: tiles.clone(),
        });
        drop(last);
        Ok(tiles)
    }

    /// The extent of `planes` for a material with a play-of-color structure, `None` for any other
    /// material (no check measures it). Measures only when `planes` differ from the last call.
    pub(in crate::render_core) fn interior_extent(
        &self,
        planes: &[GpuFacetPlane],
        material: &GemMaterial,
    ) -> Option<InteriorExtent> {
        material
            .oriented_inclusions()
            .and_then(|inclusions| inclusions.structure())?;
        let mut last = crate::blocks::lock::lock(&self.extent);
        if let Some(extent) = last.as_ref().filter(|extent| extent.matches(planes)) {
            return Some(extent.clone());
        }
        let extent = InteriorExtent::measure(planes);
        *last = Some(extent.clone());
        drop(last);
        Some(extent)
    }

    /// A pair of all-zero buffers of `pixels` entries: the kept one when its size fits, else a
    /// new one.
    pub(in crate::render_core) fn lease(&self, pixels: usize) -> FrameBuffers {
        let kept = crate::blocks::lock::lock(&self.kept).take();
        if let Some(kept) = kept.filter(|kept| kept.sum.len() == pixels) {
            return kept;
        }
        self.allocations.fetch_add(1, Ordering::Relaxed);
        FrameBuffers {
            sum: vec![Vec3::ZERO; pixels],
            half_b: vec![Vec3::ZERO; pixels],
        }
    }

    /// Takes `buffers` back after a pass over `live` (`width` pixels per row): the live pixels
    /// are cleared, so the next pass starts from zero.
    pub(in crate::render_core) fn give_back(
        &self,
        mut buffers: FrameBuffers,
        live: &LiveTiles,
        width: u32,
    ) {
        for &tile in live.indices() {
            let (x0, y0, x1, y1) = live.tile_rect(tile);
            for y in y0..y1 {
                let row = y as usize * width as usize;
                let span = row + x0 as usize..row + x1 as usize;
                for buffer in [&mut buffers.sum, &mut buffers.half_b] {
                    if let Some(pixels) = buffer.get_mut(span.clone()) {
                        pixels.fill(Vec3::ZERO);
                    }
                }
            }
        }
        *crate::blocks::lock::lock(&self.kept) = Some(buffers);
    }
}
