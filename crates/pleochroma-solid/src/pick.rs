//! The per-pixel facet-picking buffer of a finished frame, shared by the solid raster, the
//! Diagram frame and the apps (`pleochroma_solid::preview` re-exports it).

/// A finished frame's per-pixel facet-picking buffer, alongside the size needed to
/// index it (`pick[y * width + x]`, mirroring
/// [`crate::raster::SolidRasterizer::pick_at`]).
///
/// Kept by a caller so hover/click can be resolved against the LAST rendered
/// frame without holding the rasterizer itself.
#[derive(Debug, Clone, Default)]
pub struct PickBuffer {
    width: u32,
    height: u32,
    /// `facet_id + 1` per pixel, `0` for background; always `width * height` long.
    pick: Vec<u32>,
}

/// The pick data handed to [`PickBuffer::new`] does not match the size it was given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PickBufferError {
    /// The requested width in pixels.
    pub width: u32,
    /// The requested height in pixels.
    pub height: u32,
    /// The length of the vector that was given.
    pub len: usize,
}

impl std::fmt::Display for PickBufferError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "a {} x {} pick buffer needs one entry per pixel, got {}",
            self.width, self.height, self.len
        )
    }
}

impl std::error::Error for PickBufferError {}

impl PickBuffer {
    /// A pick buffer of `width x height` over `pick` (`facet_id + 1` per pixel, row-major,
    /// `0` for background).
    ///
    /// # Errors
    ///
    /// [`PickBufferError`] when `pick` does not hold exactly `width * height` entries, so a
    /// lookup can never run past the data.
    pub fn new(width: u32, height: u32, pick: Vec<u32>) -> Result<Self, PickBufferError> {
        if (width as usize).checked_mul(height as usize) != Some(pick.len()) {
            return Err(PickBufferError {
                width,
                height,
                len: pick.len(),
            });
        }
        Ok(Self {
            width,
            height,
            pick,
        })
    }

    /// The raw buffer, consumed: what a caller that no longer reads the frame hands back
    /// ([`crate::preview::WorkerMemory::recycle_pick`]) so the next frame reuses it.
    #[must_use]
    pub fn into_pick(self) -> Vec<u32> {
        self.pick
    }

    /// Buffer width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// Buffer height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }

    /// The raw buffer: `facet_id + 1` per pixel, `0` for background, row-major.
    #[must_use]
    pub fn pick(&self) -> &[u32] {
        &self.pick
    }

    /// Same contract as [`crate::raster::SolidRasterizer::pick_at`].
    #[must_use]
    pub fn facet_at(&self, x: u32, y: u32) -> Option<u32> {
        let index = crate::stroke::pixel_index(self.width, self.height, x, y)?;
        self.pick.get(index)?.checked_sub(1)
    }
}
