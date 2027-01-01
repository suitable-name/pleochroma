//! The limits of the render pool's silence watchdog: a repeating timer the pool uses to
//! find a render Worker that took a chunk and went quiet (a hang, or a crash that raised no
//! `error` event).

/// How often the watchdog looks, in milliseconds.
pub(super) const CHECK_INTERVAL_MS: u32 = 5_000;

/// Silence from a Worker holding a chunk that counts as a hang, however small the
/// chunk: 30 s.
pub(super) const SILENCE_LIMIT_MS: f64 = 30_000.0;

/// The silence budget per pixel-sample of a chunk, in milliseconds.
///
/// A big chunk (one sample of a 4096 px export frame over a few Workers) legitimately runs
/// for minutes on a slow machine, so the silence limit grows with the chunk.
const MS_PER_PIXEL_SAMPLE: f64 = 0.25;

/// How long a Worker may stay silent on a chunk of `pixels` pixels at `spp` samples per
/// pixel before it counts as hung: [`SILENCE_LIMIT_MS`], or more for a chunk big enough
/// to need it.
pub(super) fn silence_limit_ms(pixels: u32, spp: u32) -> f64 {
    (f64::from(pixels) * f64::from(spp) * MS_PER_PIXEL_SAMPLE).max(SILENCE_LIMIT_MS)
}
