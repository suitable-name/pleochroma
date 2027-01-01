//! The path cache of one frame: [`PathCacheFrame`] builds the tiles on demand and shades samples.
//!
//! A frame is built only for a stone that may use the cache (see [`check_eligibility`]): `new`
//! returns the reason otherwise and the caller keeps tracing with the path tracer, which is
//! byte-identical to a render with no cache at all. Tiles are built the first time a pixel of
//! them is shaded, by the deterministic [`TileBuilder`]; the same frame therefore gives the same
//! buffers whatever order its tiles are asked for in.
//!
//! The cache serves the CPU live pass and the CPU full-frame accumulation of
//! `renderer::cpu_frame` (`trace_live_tiles_surface_cached`,
//! `trace_pixels_interleaved_surface_cached`). The caller owns the placement; the frame enforces
//! [`CacheOptions::budget_bytes`] while it builds: once the admitted tiles exceed it, no further
//! tile is admitted and its pixels are traced. Admission is decided in ascending tile order (see
//! [`PathCacheFrame::tile`]), so the admitted set does not depend on the callers or their timing.

use std::{
    collections::BTreeMap,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
};

use glam::Vec3;

use super::{
    eligibility::{PathCacheOff, check_frame, check_frame_surface},
    key::{CacheKey, CacheKeyInputs, canonical_bytes_with_rule},
    layout::{TileCache, tile_rect},
    positions::BuildSettings,
    shade::{SampleParts, Shader},
    tile::TileBuilder,
};
use crate::{
    color::highlight_rule,
    optics::raytracer::{
        FieldSolveFailures, FrameSolveReport, PixelRotations, transport::PreparedMaterial,
    },
    renderer::{
        frame_scene::{FrameScene, StoneExtras},
        scene_admission::validate_plane_arena,
    },
    simd::PlanesSoA32,
};

/// Locks `mutex`; a panicked holder leaves nothing half-written here, so the data is used as is.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a [`PathCacheFrame`] is built with besides the scene.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CacheOptions {
    /// Tile size, position counts and the pruning of phase A.
    pub settings: BuildSettings,
    /// The most bytes the cache of the frame may hold, if the caller limits it. The frame builds no
    /// tile once its tiles exceed it (the tile that crosses the limit is kept).
    pub budget_bytes: Option<u64>,
}

/// The key of the scene a frame was built for, naming the optics-table mode `prepared` holds:
/// the mode the tiles are traced under, read once, not a second read of the process
/// default that a toggle in between could change.
#[cfg(test)]
pub(super) fn fingerprint_of(
    scene: &FrameScene<'_>,
    settings: &BuildSettings,
    prepared: &PreparedMaterial<'_>,
) -> CacheKey {
    CacheKey::new(
        &CacheKeyInputs::from_scene(scene, settings).with_optics_tables(prepared.optics_tables()),
    )
}

/// Exact canonical source of a frame's phase A tile records.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CacheSource {
    bytes: Arc<[u8]>,
    key: CacheKey,
    #[cfg(feature = "path-cache-disk")]
    size: (u32, u32),
    #[cfg(feature = "path-cache-disk")]
    tile: u32,
    #[cfg(feature = "path-cache-disk")]
    tile_count: u32,
}

/// Shared phase A tiles bound to the source used to build them.
#[derive(Clone)]
pub struct SharedTiles {
    source: CacheSource,
    tiles: BTreeMap<u32, Arc<TileCache>>,
}

impl SharedTiles {
    /// The source of all these tiles.
    #[must_use]
    pub const fn source(&self) -> &CacheSource {
        &self.source
    }

    /// The number of built tiles in this snapshot.
    #[must_use]
    pub fn len(&self) -> usize {
        self.tiles.len()
    }

    /// Whether this snapshot contains any built tiles.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tiles.is_empty()
    }

    /// Adds missing tiles from another snapshot of the same source.
    /// Returns false and leaves this snapshot intact if the sources differ.
    pub fn merge(&mut self, other: Self) -> bool {
        if self.source != other.source {
            return false;
        }
        for (index, tile) in other.tiles {
            self.tiles.entry(index).or_insert(tile);
        }
        true
    }
}

/// The built tiles of one frame, shared by every pass.
pub struct PathCacheFrame<'s, 'a> {
    builder: TileBuilder<'s, 'a>,
    shader: Shader<'s, 'a>,
    /// Shared tiles: a frame reads tiles another frame of the same scene built (see
    /// [`Self::preload`]) and hands out its own with [`Self::shared_tiles`].
    tiles: Vec<OnceLock<Arc<TileCache>>>,
    /// Tiles built under a byte limit and not yet admitted: a caller builds the tile it needs
    /// here, outside the admission lock, so tiles still build in parallel. A tile leaves this
    /// list when it is admitted into `tiles` or refused; it is never visible to a reader.
    staged: Vec<Mutex<Option<Arc<TileCache>>>>,
    /// The first tile whose admission is not decided yet (every lower index is in `tiles` or was
    /// preloaded). Held while the byte limit is applied, in ascending tile order.
    admission: Mutex<u32>,
    /// Set once a tile was refused: every tile not admitted by then stays unbuilt.
    closed: AtomicBool,
    /// Bytes of the tiles admitted or preloaded so far.
    held_bytes: AtomicUsize,
    /// Tiles this frame built and admitted itself.
    builds: AtomicUsize,
    size: (u32, u32),
    budget_bytes: Option<u64>,
    /// The canonical input bytes and their disk lookup key.
    source: CacheSource,
    /// The field solves lost by the host residual completions of this frame
    /// ([`Self::complete_residual`]) and by the finished cached graphics-card passes over it
    /// ([`Self::record_solve_report`]), until [`Self::take_solve_report`].
    residual_failures: Mutex<FrameSolveReport>,
}

impl<'s, 'a> PathCacheFrame<'s, 'a> {
    /// Builds the cache of a frame, or says why the stone may not use one.
    ///
    /// `plane_soa` is the intersection arena of `scene.planes`; `extras` is the same
    /// [`StoneExtras`] the CPU passes take, which the eligibility rules read.
    ///
    /// The tiles are traced under the process default of the optics tables, read here once
    /// through `PreparedMaterial::try_new`; the frame's key (`fingerprint`) names the mode that
    /// prepared material holds, so a change of the default between two reads cannot file tiles
    /// of one mode under the key of the other.
    ///
    /// # Errors
    ///
    /// Returns the first eligibility rule the stone breaks ([`PathCacheOff::message`] is the text
    /// to show).
    pub fn new(
        scene: &'s FrameScene<'a>,
        plane_soa: &'s PlanesSoA32,
        extras: StoneExtras<'_>,
        options: CacheOptions,
    ) -> Result<Self, PathCacheOff> {
        check_frame(scene, extras)?;
        let prepared = PreparedMaterial::try_new(scene.material)?;
        let builder = TileBuilder::new(scene, &prepared, plane_soa, options.settings)?;
        let mut tiles = Vec::new();
        let count = builder.tile_count() as usize;
        tiles
            .try_reserve_exact(count)
            .map_err(|_| PathCacheOff::TileAllocation)?;
        tiles.resize_with(count, OnceLock::new);
        let mut staged = Vec::new();
        staged
            .try_reserve_exact(count)
            .map_err(|_| PathCacheOff::TileAllocation)?;
        staged.resize_with(count, || Mutex::new(None));
        let inputs = CacheKeyInputs::from_scene(scene, builder.settings())
            .with_optics_tables(prepared.optics_tables());
        let bytes = canonical_bytes_with_rule(&inputs, builder.highlight_rule());
        let key = CacheKey::of_bytes(&bytes);
        Ok(Self {
            source: CacheSource {
                bytes: Arc::from(bytes),
                key,
                #[cfg(feature = "path-cache-disk")]
                size: (scene.width, scene.height),
                #[cfg(feature = "path-cache-disk")]
                tile: builder.settings().tile,
                #[cfg(feature = "path-cache-disk")]
                tile_count: builder.tile_count(),
            },
            builder,
            shader: Shader::new(scene, plane_soa, prepared),
            tiles,
            staged,
            admission: Mutex::new(0),
            residual_failures: Mutex::new(FrameSolveReport::default()),
            closed: AtomicBool::new(false),
            held_bytes: AtomicUsize::new(0),
            builds: AtomicUsize::new(0),
            size: (scene.width, scene.height),
            budget_bytes: options.budget_bytes,
        })
    }

    /// The shader of this frame's records under the lighting of `scene`, for a scene the cache
    /// still serves: the frame is built for the stone, material, camera and settings of `scene`
    /// (the exposure and the HDR rotation may differ), the stone is eligible with `extras`, and
    /// `plane_soa` is the arena of `scene.planes`. Every shading call takes this shader, so a
    /// relit scene is never shaded with the lighting the frame was built under.
    ///
    /// # Errors
    ///
    /// Returns why the cache does not serve `scene`: an ineligible stone, a bad arena, or a scene
    /// the records were not built for ([`PathCacheOff::SourceMismatch`]).
    pub fn current_shader<'v>(
        &'v self,
        scene: &FrameScene<'v>,
        plane_soa: &PlanesSoA32,
        extras: StoneExtras<'_>,
        prepared: &PreparedMaterial<'_>,
    ) -> Result<Shader<'v, 'v>, PathCacheOff> {
        check_frame(scene, extras)?;
        validate_plane_arena(scene, plane_soa).map_err(PathCacheOff::InvalidScene)?;
        self.shader_for_material(scene, prepared)
    }

    /// [`Self::current_shader`] with the prepared surface of the caller (the CPU passes prepare
    /// it once per frame).
    ///
    /// # Errors
    ///
    /// As [`Self::current_shader`].
    pub fn current_shader_with_surface<'v>(
        &'v self,
        scene: &FrameScene<'v>,
        extras: StoneExtras<'_>,
        surface: &crate::optics::raytracer::surface::PreparedSurface<'_, '_>,
        prepared: &PreparedMaterial<'_>,
    ) -> Result<Shader<'v, 'v>, PathCacheOff> {
        check_frame_surface(scene, extras, surface)?;
        self.shader_for_material(scene, prepared)
    }

    fn shader_for_material<'v>(
        &'v self,
        scene: &FrameScene<'v>,
        prepared: &PreparedMaterial<'_>,
    ) -> Result<Shader<'v, 'v>, PathCacheOff> {
        if !std::ptr::eq(prepared.material(), scene.material) {
            return Err(PathCacheOff::SourceMismatch);
        }
        self.lighting_shader(scene, prepared.optics_tables())
    }

    pub(super) fn lighting_shader<'v>(
        &'v self,
        scene: &FrameScene<'v>,
        optics_tables: crate::optics::tables::OpticsTables,
    ) -> Result<Shader<'v, 'v>, PathCacheOff> {
        let inputs =
            CacheKeyInputs::from_scene(scene, self.settings()).with_optics_tables(optics_tables);
        if canonical_bytes_with_rule(&inputs, highlight_rule()).as_slice()
            != self.source.bytes.as_ref()
        {
            return Err(PathCacheOff::SourceMismatch);
        }
        Ok(self.shader.with_lighting(scene.environment))
    }

    /// The key of the scene the frame was built for.
    ///
    /// The disk store uses this digest to locate a folder. Reuse checks the exact source.
    #[must_use]
    pub const fn fingerprint(&self) -> CacheKey {
        self.source.key
    }

    /// Exact phase A inputs of this frame.
    #[must_use]
    pub const fn source(&self) -> &CacheSource {
        &self.source
    }

    /// `true` when the cache was built for a frame of `width` x `height` pixels.
    #[must_use]
    pub const fn matches(&self, width: u32, height: u32) -> bool {
        self.size.0 == width && self.size.1 == height
    }

    /// The byte limit the caller gave, if any.
    #[must_use]
    pub const fn budget_bytes(&self) -> Option<u64> {
        self.budget_bytes
    }

    /// Sets the most bytes the frame may hold; see [`CacheOptions::budget_bytes`].
    ///
    /// Tiles built or preloaded stay; no further tile is admitted once the held bytes exceed it.
    #[must_use]
    pub const fn with_budget_bytes(mut self, budget_bytes: Option<u64>) -> Self {
        self.budget_bytes = budget_bytes;
        self
    }

    /// The phase A settings in force.
    #[must_use]
    pub const fn settings(&self) -> &BuildSettings {
        self.builder.settings()
    }

    /// Number of tiles of the frame.
    #[must_use]
    pub const fn tile_count(&self) -> usize {
        self.tiles.len()
    }

    /// Number of tiles built so far.
    #[must_use]
    pub fn built_tiles(&self) -> usize {
        self.tiles
            .iter()
            .filter(|tile| tile.get().is_some())
            .count()
    }

    /// Bytes of the tiles built so far.
    #[must_use]
    pub fn built_bytes(&self) -> usize {
        self.tiles
            .iter()
            .filter_map(OnceLock::get)
            .map(|tile| tile.byte_len())
            .sum()
    }

    /// The row-major index of the tile containing pixel `(x, y)`.
    #[must_use]
    pub const fn tile_of(&self, (x, y): (u32, u32)) -> u32 {
        let tile = self.builder.settings().tile;
        y / tile * self.size.0.div_ceil(tile) + x / tile
    }

    /// The cache of a tile, built on first use; `None` for an index past the last tile, and for a
    /// tile the byte limit does not admit.
    ///
    /// Without a limit a tile is built on first use. With a limit, tiles are ADMITTED in ascending
    /// index order: a tile is admitted when the bytes held by the lower admitted tiles and the
    /// preloaded ones do not exceed the limit, and the first tile that finds them over it closes
    /// the frame (the tile that crosses the limit is kept). The admitted set is therefore a
    /// function of the tile sizes and the limit alone, whatever the number of callers, their order
    /// or their timing. The overshoot is at most the one tile that crosses the limit. A caller
    /// builds the tile it asks for before its admission is decided, so at most one unadmitted tile
    /// per concurrent caller is held transiently and dropped when refused; a lower tile nobody has
    /// built yet is built by the caller that decides the order.
    #[must_use]
    pub fn tile(&self, index: u32) -> Option<&TileCache> {
        let slot = self.tiles.get(index as usize)?;
        if let Some(built) = slot.get() {
            return Some(built.as_ref());
        }
        let Some(limit) = self.budget_bytes else {
            return Some(
                slot.get_or_init(|| {
                    let tile = self.builder.build_tile(index);
                    self.held_bytes
                        .fetch_add(tile.byte_len(), Ordering::Relaxed);
                    self.builds.fetch_add(1, Ordering::Relaxed);
                    Arc::new(tile)
                })
                .as_ref(),
            );
        };
        if self.closed.load(Ordering::Acquire) {
            return None;
        }
        drop(self.staged_tile(index));
        self.admit_through(index, limit);
        if let Some(staged) = self.staged.get(index as usize) {
            *lock(staged) = None;
        }
        slot.get().map(AsRef::as_ref)
    }

    /// The tile `index` built into the staging list, built here when no caller did yet.
    fn staged_tile(&self, index: u32) -> Option<Arc<TileCache>> {
        let mut staged = lock(self.staged.get(index as usize)?);
        Some(Arc::clone(staged.get_or_insert_with(|| {
            Arc::new(self.builder.build_tile(index))
        })))
    }

    /// Decides the admission of every tile up to `index`, in ascending order, against `limit`.
    fn admit_through(&self, index: u32, limit: u64) {
        let mut next = lock(&self.admission);
        while *next <= index && !self.closed.load(Ordering::Acquire) {
            let current = *next;
            let Some(slot) = self.tiles.get(current as usize) else {
                break;
            };
            if slot.get().is_none() {
                if self.held_bytes.load(Ordering::Relaxed) as u64 > limit {
                    self.closed.store(true, Ordering::Release);
                    break;
                }
                let Some(tile) = self.staged_tile(current) else {
                    break;
                };
                let bytes = tile.byte_len();
                if slot.set(tile).is_ok() {
                    self.held_bytes.fetch_add(bytes, Ordering::Relaxed);
                    self.builds.fetch_add(1, Ordering::Relaxed);
                }
                if let Some(staged) = self.staged.get(current as usize) {
                    *lock(staged) = None;
                }
            }
            *next = current + 1;
        }
        drop(next);
    }

    /// Installs shared tiles from another pass of the same source.
    ///
    /// # Errors
    ///
    /// Returns [`PathCacheOff::SourceMismatch`] for a snapshot of another source.
    pub fn preload(&self, tiles: &SharedTiles) -> Result<usize, PathCacheOff> {
        if self.source != tiles.source {
            return Err(PathCacheOff::SourceMismatch);
        }
        Ok(self.install_tiles(tiles.tiles.values().cloned()))
    }

    fn install_tiles(&self, tiles: impl Iterator<Item = Arc<TileCache>>) -> usize {
        let mut taken = 0;
        for tile in tiles {
            let index = tile.header().tile_index as usize;
            if let Some(slot) = self.tiles.get(index) {
                let bytes = tile.byte_len();
                if slot.set(tile).is_ok() {
                    self.held_bytes.fetch_add(bytes, Ordering::Relaxed);
                    taken += 1;
                }
            }
        }
        taken
    }

    /// The built tiles so far, sharing their allocations with other passes of this source.
    #[must_use]
    pub fn shared_tiles(&self) -> SharedTiles {
        let tiles = self
            .tiles
            .iter()
            .filter_map(OnceLock::get)
            .map(|tile| (tile.header().tile_index, Arc::clone(tile)))
            .collect();
        SharedTiles {
            source: self.source.clone(),
            tiles,
        }
    }

    /// The persisted metadata bound to this frame's exact source.
    #[cfg(feature = "path-cache-disk")]
    #[must_use]
    pub fn disk_metadata(
        &self,
        compression: crate::renderer::accel::CacheCompression,
        now: u64,
    ) -> super::persist::CacheMeta {
        let inputs = CacheKeyInputs::from_scene(self.builder.scene(), self.settings());
        super::persist::CacheMeta::describe(&inputs, &self.source.key, compression, now)
            .with_source(&self.source.bytes)
    }

    /// Loads and installs the tiles from a finished disk cache of this source.
    ///
    /// Under [`CacheOptions::budget_bytes`] only the tiles the limit admits are decoded (the
    /// rule of [`Self::tile`]); [`Self::built_tiles`] then stays below [`Self::tile_count`].
    /// Tiles the frame already holds are not read again.
    ///
    /// # Errors
    ///
    /// Returns the reason the disk cache is missing or cannot be reused.
    #[cfg(feature = "path-cache-disk")]
    pub fn preload_from_disk(
        &self,
        root: &std::path::Path,
    ) -> Result<usize, super::persist::RebuildReason> {
        self.preload_from_disk_observed(root, &|_| {})
    }

    /// [`Self::preload_from_disk`], calling `decoded` with every tile read from disk.
    #[cfg(feature = "path-cache-disk")]
    pub(super) fn preload_from_disk_observed(
        &self,
        root: &std::path::Path,
        decoded: &(dyn Fn(&TileCache) + Sync),
    ) -> Result<usize, super::persist::RebuildReason> {
        // No tile is admitted beside the load, so the bytes it starts from stay true.
        let order = lock(&self.admission);
        let resident = |index: u32| {
            self.tiles
                .get(index as usize)
                .is_some_and(|slot| slot.get().is_some())
        };
        let admission = super::persist::Admission {
            held: self.held_bytes.load(Ordering::Relaxed) as u64,
            limit: self.budget_bytes,
            resident: &resident,
        };
        let (_, tiles) = load_cache_noting(root, self.source(), &admission, &mut || {}, decoded)?;
        let taken = self.install_tiles(tiles.into_iter().map(Arc::new));
        drop(order);
        Ok(taken)
    }

    /// How many tiles this frame built itself (tiles taken by [`Self::preload`] do not count).
    #[must_use]
    pub fn builds(&self) -> usize {
        self.builds.load(Ordering::Relaxed)
    }

    /// Shades sample `sample_num` of pixel `(x, y)` from the cache under `shader`, the frame's
    /// [`Self::current_shader`] for the scene being rendered (never the lighting the frame was
    /// built under).
    ///
    /// `None` when the pixel has no cached positions (it is not on the stone, or off the frame):
    /// the caller traces it.
    #[must_use]
    pub fn shade_sample(
        &self,
        shader: &Shader<'_, '_>,
        (x, y): (u32, u32),
        sample_num: u32,
        rot: &PixelRotations,
    ) -> Option<SampleParts> {
        if x >= self.size.0 || y >= self.size.1 {
            return None;
        }
        let index = self.tile_of((x, y));
        let tile = self.tile(index)?;
        let tile_size = self.builder.settings().tile;
        let (x0, y0, x1, _) = tile_rect(self.size.0, self.size.1, tile_size, index);
        let local = (y - y0) as usize * (x1 - x0) as usize + (x - x0) as usize;
        shader.shade_sample(tile, local, (x, y), sample_num, rot)
    }

    /// Completes the dropped energy of sample `sample_num` of pixel `(x, y)`, shaded at its
    /// cached position `position` (the index within the pixel), under `shader`: the frame's
    /// [`Self::current_shader`] for the scene being rendered.
    ///
    /// The GPU's phase B decides which samples trace their residual and reports them; the host
    /// finishes them here with the ordinary path tracer and the cover test. Zero for a pixel or
    /// position the cache does not have. A completion that lost light to a failed field solve
    /// records it for [`Self::take_solve_report`]; a pass that completes residuals takes that
    /// report when it ends.
    #[must_use]
    pub fn complete_residual(
        &self,
        shader: &Shader<'_, '_>,
        (x, y): (u32, u32),
        (sample_num, position): (u32, usize),
        rot: &PixelRotations,
    ) -> Vec3 {
        let (value, lost) =
            self.complete_residual_counted(shader, (x, y), (sample_num, position), rot);
        if !lost.is_clean() {
            lock(&self.residual_failures).record(y * self.size.0 + x, lost);
        }
        value
    }

    /// [`Self::complete_residual`] handing the lost solves to the caller instead of recording
    /// them: a pass that may still be discarded keeps them until it has finished.
    #[must_use]
    pub(crate) fn complete_residual_counted(
        &self,
        shader: &Shader<'_, '_>,
        (x, y): (u32, u32),
        (sample_num, position): (u32, usize),
        rot: &PixelRotations,
    ) -> (Vec3, FieldSolveFailures) {
        if x >= self.size.0 || y >= self.size.1 {
            return (Vec3::ZERO, FieldSolveFailures::NONE);
        }
        let index = self.tile_of((x, y));
        let Some(tile) = self.tile(index) else {
            return (Vec3::ZERO, FieldSolveFailures::NONE);
        };
        let tile_size = self.builder.settings().tile;
        let (x0, y0, x1, _) = tile_rect(self.size.0, self.size.1, tile_size, index);
        let local = (y - y0) as usize * (x1 - x0) as usize + (x - x0) as usize;
        shader.complete_residual_of_sample(tile, local, (x, y), (sample_num, position), rot)
    }

    /// Adds what a finished pass lost, by frame pixel, to the report of
    /// [`Self::take_solve_report`].
    pub(crate) fn record_solve_report(&self, report: FrameSolveReport) {
        if !report.is_clean() {
            lock(&self.residual_failures).merge(report);
        }
    }

    /// What the residual completions and the finished cached graphics-card passes since the
    /// last call lost to failed field solves: the frame pixels, with their failed solves.
    /// Clean for a frame whose solves all succeeded.
    #[must_use]
    pub fn take_solve_report(&self) -> FrameSolveReport {
        std::mem::take(&mut *lock(&self.residual_failures))
    }
}

/// Loads the tiles `admission` allows from the finished cache whose metadata and tile shapes
/// match the expected phase A source.
///
/// `stamped` is called once the use time is stamped, before any tile is read: the stamp comes
/// first so an eviction that runs while the tiles are read sees a cache in use
/// (`lru::evict_folder` keeps a folder used after its scan). `decoded` is called with every
/// tile read.
///
/// # Errors
///
/// Returns why the cache cannot be reused.
#[cfg(feature = "path-cache-disk")]
pub(super) fn load_cache_noting(
    root: &std::path::Path,
    source: &CacheSource,
    admission: &super::persist::Admission<'_>,
    stamped: &mut dyn FnMut(),
    decoded: &(dyn Fn(&TileCache) + Sync),
) -> Result<(super::persist::CacheMeta, Vec<TileCache>), super::persist::RebuildReason> {
    use super::persist::{KeyFolder, RebuildReason};
    let mut folder = KeyFolder::open(root, &source.key)?;
    let meta = folder.meta();
    if !meta.matches_source(&source.bytes)
        || (meta.width, meta.height) != source.size
        || meta.tile != source.tile
        || meta.tile_count != source.tile_count
    {
        return Err(RebuildReason::BadMeta);
    }
    if let Err(error) = folder.mark_used() {
        tracing::warn!(%error, "path cache: could not stamp the use time");
    }
    stamped();
    let tiles = folder.load_admitted(admission, decoded)?;
    for tile in &tiles {
        let index = tile.header().tile_index;
        let (x0, y0, x1, y1) = tile_rect(source.size.0, source.size.1, source.tile, index);
        if tile.header().pixel_count != (x1 - x0) * (y1 - y0) {
            return Err(RebuildReason::Corrupt {
                tile: index,
                detail: "the pixel count differs from the tile bounds".to_owned(),
            });
        }
    }
    Ok((folder.meta().clone(), tiles))
}
