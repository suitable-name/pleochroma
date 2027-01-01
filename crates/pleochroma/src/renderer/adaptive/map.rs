//! The per-tile convergence state of an adaptive render.
//!
//! A tile **converges** when it has at least `min_spp` samples, its error is at most the target
//! and all eight neighbours' errors are at most twice the target (one-tile dilation, against
//! isolated fireflies at tile borders). A converged tile keeps the error it had when it stopped
//! and never reopens.

use super::{AdaptiveSettingsError, LiveTiles};

/// Convergence state of one tile.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileState {
    /// `true` while the tile still receives samples.
    pub live: bool,
    /// Samples per pixel the tile has received.
    pub spp: u32,
    /// The tile's last measured error, in the unit of the noise metric; infinite until measured.
    pub error: f32,
}

/// The state of every tile of a frame, one stored state per tile in row-major tile order.
#[derive(Clone, Debug, PartialEq)]
pub struct ConvergenceMap {
    /// The frame geometry and the tiles live now, kept in step with `states`: rebuilt when a tile
    /// stops, handed out as clones ([`Self::live_tiles`]) so the pixel list built for a pass is
    /// reused by every pass over the same tile set.
    frame: LiveTiles,
    states: Vec<TileState>,
}

impl ConvergenceMap {
    /// A map of a `width` x `height` frame cut into `tile`-pixel tiles, every tile live.
    ///
    /// # Panics
    ///
    /// Panics if the dense grid cannot be allocated. Use [`Self::try_new`] for input sizes.
    #[must_use]
    pub fn new(width: u32, height: u32, tile: u32) -> Self {
        Self::try_new(width, height, tile).expect("a dense adaptive tile grid")
    }

    /// Reserves one state per tile only after the dense layout is validated.
    ///
    /// # Errors
    ///
    /// Returns the frame validation or capacity error if the requested grid cannot be built.
    pub fn try_new(width: u32, height: u32, tile: u32) -> Result<Self, AdaptiveSettingsError> {
        let frame = LiveTiles::try_all(width, height, tile)?;
        let count = frame.indices().len();
        let mut states = Vec::new();
        states
            .try_reserve_exact(count)
            .map_err(|_| AdaptiveSettingsError::TileCapacity)?;
        states.resize(
            count,
            TileState {
                live: true,
                spp: 0,
                error: f32::INFINITY,
            },
        );
        Ok(Self { frame, states })
    }

    /// Tiles per row.
    #[must_use]
    pub const fn tiles_x(&self) -> u32 {
        self.frame.tiles_x()
    }

    /// Tile rows.
    #[must_use]
    pub const fn tiles_y(&self) -> u32 {
        self.frame.tiles_y()
    }

    /// The tile states in row-major order (use [`Self::state`] for a tile by index).
    #[must_use]
    pub fn states(&self) -> &[TileState] {
        &self.states
    }

    /// The state of tile `index`, or `None` outside the frame.
    #[must_use]
    pub fn state(&self, index: u32) -> Option<&TileState> {
        self.states.get(index as usize)
    }

    /// Pixel rectangle `(x0, y0, x1, y1)` (end-exclusive, clipped to the frame) of tile `index`.
    #[must_use]
    pub fn tile_rect(&self, index: u32) -> (u32, u32, u32, u32) {
        self.frame.tile_rect(index)
    }

    /// Number of tiles still live.
    #[must_use]
    pub fn live_count(&self) -> usize {
        self.states.iter().filter(|state| state.live).count()
    }

    /// `true` when no tile is live.
    #[must_use]
    pub fn is_done(&self) -> bool {
        self.live_count() == 0
    }

    /// The live tiles, row-major, for the next pass.
    ///
    /// A clone of the kept set: while no tile stops, every call returns the same tiles and they
    /// share one pixel list (`LiveTiles::pixel_list_with`, with the `gpu` feature) instead of making it
    /// again.
    #[must_use]
    pub fn live_tiles(&self) -> LiveTiles {
        self.frame.clone()
    }

    /// Makes the kept live set match `states` after tiles stopped.
    fn refresh_live(&mut self) {
        let indices = self
            .states
            .iter()
            .enumerate()
            .filter(|(_, state)| state.live)
            .map(|(slot, _)| u32::try_from(slot).unwrap_or(u32::MAX))
            .collect();
        self.frame = LiveTiles::from_indices(
            self.frame.width(),
            self.frame.height(),
            self.frame.tile(),
            indices,
        );
    }

    /// Records that every live tile received `spp` more samples per pixel.
    pub fn add_samples(&mut self, spp: u32) {
        for state in self.states.iter_mut().filter(|state| state.live) {
            state.spp = state.spp.saturating_add(spp);
        }
    }

    /// Stores measured errors for tiles; converged tiles keep the error they stopped with.
    pub fn record_errors(&mut self, errors: &[(u32, f32)]) {
        for &(index, error) in errors {
            if let Some(state) = self.states.get_mut(index as usize)
                && state.live
            {
                state.error = error;
            }
        }
    }

    /// Stops every live tile that meets the convergence rule and returns how many stopped.
    ///
    /// The decision reads one snapshot of the errors, so it does not depend on tile order. A
    /// tile stops only with `spp >= min_spp`, `error <= target` and every in-frame neighbour's
    /// error `<= 2 * target`; a `NaN` error never satisfies the rule.
    pub fn converge(&mut self, min_spp: u32, target: f32) -> usize {
        let tiles_x = u64::from(self.tiles_x());
        let tiles_y = u64::from(self.tiles_y());
        let neighbour_limit = 2.0 * target;
        // One snapshot decides: the slots to stop are collected before any is stopped.
        let mut to_stop = Vec::new();
        for (slot, state) in self.states.iter().enumerate() {
            if !state.live || state.spp < min_spp || state.error.is_nan() || state.error > target {
                continue;
            }
            let index = slot as u64;
            let tx = index % tiles_x;
            let ty = index / tiles_x;
            let mut calm = true;
            for ny in ty.saturating_sub(1)..=(ty + 1).min(tiles_y - 1) {
                for nx in tx.saturating_sub(1)..=(tx + 1).min(tiles_x - 1) {
                    if (nx, ny) != (tx, ty) {
                        let error = usize::try_from(ny * tiles_x + nx)
                            .ok()
                            .and_then(|neighbour| self.states.get(neighbour))
                            .map_or(0.0, |neighbour| neighbour.error);
                        calm &= error <= neighbour_limit;
                    }
                }
            }
            if calm {
                to_stop.push(slot);
            }
        }
        for &slot in &to_stop {
            if let Some(state) = self.states.get_mut(slot) {
                state.live = false;
            }
        }
        if !to_stop.is_empty() {
            self.refresh_live();
        }
        to_stop.len()
    }

    /// Samples per pixel the pixel `(x, y)` has received; `0` outside the frame.
    #[must_use]
    pub fn pixel_spp(&self, x: u32, y: u32) -> u32 {
        if x >= self.frame.width() || y >= self.frame.height() {
            return 0;
        }
        let tile = self.frame.tile();
        let index = (y / tile) * self.frame.tiles_x() + x / tile;
        self.state(index).map_or(0, |state| state.spp)
    }

    /// Total samples traced so far: every tile's `spp` times its pixel count.
    #[must_use]
    pub fn samples_traced(&self) -> u64 {
        self.states
            .iter()
            .enumerate()
            .map(|(slot, state)| {
                let (x0, y0, x1, y1) = self
                    .frame
                    .tile_rect(u32::try_from(slot).unwrap_or(u32::MAX));
                u64::from(state.spp) * u64::from(x1 - x0) * u64::from(y1 - y0)
            })
            .sum()
    }
}
