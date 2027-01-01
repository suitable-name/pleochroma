//! The tiles of an adaptive CPU pass, shared by the export pass and the viewport pass.
//!
//! One set of scoped threads lives as long as the pass. Each takes the next live tile from an
//! atomic counter, traces it into its own buffer and sends the buffer through a bounded channel to
//! the calling thread, which adds it to the frame and drops it. The channel holds only the free
//! places: together with the tile in the hands of each thread and the one being merged, at most
//! [`TILES_PER_THREAD`] tile buffers per thread are alive, so the temporary storage scales with
//! the thread count, not with the frame. A full channel stops the tracing threads.
//!
//! Every pixel belongs to exactly one tile, so the result does not depend on the thread count, on
//! which thread got which tile or on the order in which the tiles arrive.

use crate::{bridge::solve_note::merge_report, gui::thread_start::start_scoped};
use glam::Vec3;
use pleochroma::{optics::raytracer::FrameSolveReport, renderer::adaptive::Pass};
use std::{
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
};

/// How many tile buffers per thread are alive at one time at most.
pub const TILES_PER_THREAD: usize = 4;

/// The `(pass sum, odd-sample sum)` of every pixel of one tile rectangle, row-major.
pub type TilePairs = Vec<(Vec3, Vec3)>;

/// The merged tiles a retaining gauge keeps alive.
#[cfg(test)]
type KeptTiles = Mutex<Vec<TileBuffer>>;

/// The account of one pass' tile buffers: it counts their live bytes in test builds only.
#[derive(Default)]
pub struct TileGauge {
    #[cfg(test)]
    bytes: std::sync::Arc<LiveBytes>,
    /// Set by [`Self::retaining`]: merged tiles are kept here instead of being dropped.
    #[cfg(test)]
    retained: Option<KeptTiles>,
}

#[cfg(test)]
impl TileGauge {
    /// The failing control of the memory bound: a gauge that keeps every merged tile alive.
    pub fn retaining() -> Self {
        Self {
            retained: Some(Mutex::default()),
            ..Self::default()
        }
    }

    /// The most tile bytes that were alive at one time.
    pub fn peak_bytes(&self) -> usize {
        self.bytes.peak.load(Ordering::SeqCst)
    }

    /// The tile bytes alive now.
    pub fn live_bytes(&self) -> usize {
        self.bytes.now.load(Ordering::SeqCst)
    }
}

/// The bytes of the live tile buffers and their highest value.
#[cfg(test)]
#[derive(Default)]
struct LiveBytes {
    now: AtomicUsize,
    peak: AtomicUsize,
}

/// One buffer's share of [`LiveBytes`], given back when the buffer is dropped.
#[cfg(test)]
struct HeldBytes {
    account: std::sync::Arc<LiveBytes>,
    bytes: usize,
}

#[cfg(test)]
impl Drop for HeldBytes {
    fn drop(&mut self) {
        self.account.now.fetch_sub(self.bytes, Ordering::SeqCst);
    }
}

/// The traced pairs of one tile, alive until it is merged.
pub struct TileBuffer {
    pairs: TilePairs,
    #[cfg(test)]
    _held: HeldBytes,
}

impl TileBuffer {
    /// The pairs, row-major over the tile's rectangle.
    pub const fn pairs(&self) -> &[(Vec3, Vec3)] {
        self.pairs.as_slice()
    }
}

/// Wraps the pairs of one traced tile.
#[cfg(not(test))]
const fn tile_buffer(_gauge: &TileGauge, pairs: TilePairs) -> TileBuffer {
    TileBuffer { pairs }
}

/// Wraps the pairs of one traced tile and counts their bytes.
#[cfg(test)]
fn tile_buffer(gauge: &TileGauge, pairs: TilePairs) -> TileBuffer {
    let bytes = pairs.capacity() * size_of::<(Vec3, Vec3)>();
    let now = gauge.bytes.now.fetch_add(bytes, Ordering::SeqCst) + bytes;
    gauge.bytes.peak.fetch_max(now, Ordering::SeqCst);
    TileBuffer {
        pairs,
        _held: HeldBytes {
            account: std::sync::Arc::clone(&gauge.bytes),
            bytes,
        },
    }
}

/// The end of a merged tile: its buffer is dropped.
#[cfg(not(test))]
fn release_tile(_gauge: &TileGauge, buffer: TileBuffer) {
    drop(buffer);
}

/// The end of a merged tile: its buffer is dropped, unless the gauge retains it.
#[cfg(test)]
fn release_tile(gauge: &TileGauge, buffer: TileBuffer) {
    if let Some(retained) = &gauge.retained {
        retained
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(buffer);
    }
}

/// How [`run_tiles`] ended.
pub enum TilesEnd {
    /// Every tile was merged; the report says which pixels lost light to failed field solves.
    Finished(FrameSolveReport),
    /// Not every tile was merged: `cancel` was raised or a tile came back as `None`. The tiles
    /// merged before that did reach `merge`.
    Cancelled,
}

/// What every tracing loop of one pass reads.
struct TileSource<'a, T> {
    tiles: &'a [u32],
    /// The position among `tiles` of the next tile to take.
    next: AtomicUsize,
    cancel: &'a AtomicBool,
    gauge: &'a TileGauge,
    trace_tile: T,
}

/// Traces `tiles` with `threads` threads and hands each tile, with its position among `tiles`,
/// to `merge` on the calling thread, in the order of arrival.
///
/// `trace_tile` returns a tile's pairs, or `None` when it saw `cancel` raised in the middle of
/// the tile. `cancel` is also read before every tile a thread takes and before every merge, so
/// nothing is merged after it was seen. When the system refuses every thread, the calling thread
/// traces the tiles itself.
pub fn run_tiles<T, M>(
    (tiles, threads): (&[u32], usize),
    (cancel, gauge): (&AtomicBool, &TileGauge),
    trace_tile: T,
    mut merge: M,
) -> TilesEnd
where
    T: Fn(u32, &mut FrameSolveReport) -> Option<TilePairs> + Sync,
    M: FnMut(usize, &TileBuffer),
{
    if tiles.is_empty() {
        return TilesEnd::Finished(FrameSolveReport::default());
    }
    let threads = threads.min(tiles.len()).max(1);
    let source = TileSource {
        tiles,
        next: AtomicUsize::new(0),
        cancel,
        gauge,
        trace_tile,
    };
    let report = Mutex::new(FrameSolveReport::default());
    let merged = thread::scope(|scope| {
        // The free places; each thread's tile and the one being merged are the others.
        let (sender, receiver) = mpsc::sync_channel(threads * TILES_PER_THREAD - threads - 1);
        let mut started = 0;
        while started < threads {
            let (source, report, sender) = (&source, &report, sender.clone());
            let helper = start_scoped("adaptive-tiles", scope, move || {
                let mut lost = FrameSolveReport::default();
                trace_until_done(source, &mut lost, |position, buffer| {
                    sender.send((position, buffer)).is_ok()
                });
                merge_report(report, lost);
            });
            if let Err(error) = helper {
                tracing::warn!(%error, started, "An adaptive tracing thread could not be created");
                break;
            }
            started += 1;
        }
        drop(sender);
        if started == 0 {
            trace_on_caller(&source, &report, &mut merge)
        } else {
            merge_arrivals(receiver, (cancel, gauge), &mut merge)
        }
    });
    if merged == tiles.len() {
        TilesEnd::Finished(report.into_inner().unwrap_or_else(PoisonError::into_inner))
    } else {
        TilesEnd::Cancelled
    }
}

/// Takes tiles until none is left, `cancel` is raised, a tile comes back as `None` or `deliver`
/// refuses one.
fn trace_until_done<T>(
    source: &TileSource<'_, T>,
    lost: &mut FrameSolveReport,
    mut deliver: impl FnMut(usize, TileBuffer) -> bool,
) where
    T: Fn(u32, &mut FrameSolveReport) -> Option<TilePairs>,
{
    while !source.cancel.load(Ordering::Relaxed) {
        let position = source.next.fetch_add(1, Ordering::Relaxed);
        let Some(&tile) = source.tiles.get(position) else {
            break;
        };
        let Some(pairs) = (source.trace_tile)(tile, lost) else {
            break;
        };
        if !deliver(position, tile_buffer(source.gauge, pairs)) {
            break;
        }
    }
}

/// The pass without a helper: the calling thread traces and merges one tile after the other.
/// Returns the number of merged tiles.
fn trace_on_caller<T>(
    source: &TileSource<'_, T>,
    report: &Mutex<FrameSolveReport>,
    merge: &mut impl FnMut(usize, &TileBuffer),
) -> usize
where
    T: Fn(u32, &mut FrameSolveReport) -> Option<TilePairs>,
{
    let mut merged = 0;
    let mut lost = FrameSolveReport::default();
    trace_until_done(source, &mut lost, |position, buffer| {
        if source.cancel.load(Ordering::Relaxed) {
            return false;
        }
        merge(position, &buffer);
        release_tile(source.gauge, buffer);
        merged += 1;
        true
    });
    merge_report(report, lost);
    merged
}

/// Merges every tile that arrives until `cancel` is raised or every sender is gone, and returns
/// the number of merged tiles.
///
/// The receiver is taken by value: it is gone when this returns or `merge` panics, so no thread
/// stays in `send`.
fn merge_arrivals(
    receiver: mpsc::Receiver<(usize, TileBuffer)>,
    (cancel, gauge): (&AtomicBool, &TileGauge),
    merge: &mut impl FnMut(usize, &TileBuffer),
) -> usize {
    let mut merged = 0;
    for (position, buffer) in receiver {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        merge(position, &buffer);
        release_tile(gauge, buffer);
        merged += 1;
    }
    merged
}

/// Adds the traced tile at `position` among the live tiles of `pass` into `sum` and `half_b`.
pub fn merge_tile(
    pass: &Pass,
    position: usize,
    buffer: &TileBuffer,
    (sum, half_b): (&mut [Vec3], &mut [Vec3]),
) {
    let Some(&tile) = pass.live.indices().get(position) else {
        return;
    };
    let width = pass.live.width();
    let (x0, y0, x1, y1) = pass.live.tile_rect(tile);
    let mut results = buffer.pairs().iter();
    for y in y0..y1 {
        for x in x0..x1 {
            let Some(&(total, odd)) = results.next() else {
                return;
            };
            let pixel = (y * width + x) as usize;
            sum[pixel] += total;
            half_b[pixel] += odd;
        }
    }
}

#[cfg(test)]
mod tests;
