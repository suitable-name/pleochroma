//! The path of one filmed drag: a straight way with one duration, cut into a move per frame.

use pleochroma::cast::f32_to_u32;
use std::time::Duration;

/// The time a drag takes before its length counts, in milliseconds.
const BASE_MS: f32 = 600.0;
/// The time each pixel of the way adds, in milliseconds (one second per 600 px).
const MS_PER_PX: f32 = 1000.0 / 600.0;
/// The shortest and the longest drag, in milliseconds.
const SHORTEST_MS: f32 = 700.0;
const LONGEST_MS: f32 = 2000.0;
/// The time of a way under one pixel, in milliseconds.
const STILL_MS: u64 = 100;

/// One drag of the pointer: a straight way with one duration, cut into a move per video frame.
#[derive(Clone, Debug, PartialEq)]
pub struct DragPath {
    from: (f32, f32),
    to: (f32, f32),
    time_ms: u64,
    moves: u64,
}

impl DragPath {
    /// The drag from `from` to `to` in a video of `fps` frames per second (at least 1).
    #[must_use]
    pub fn new(from: (f32, f32), to: (f32, f32), fps: u32) -> Self {
        let way = (to.0 - from.0).hypot(to.1 - from.1);
        let (time_ms, moves) = if way < 1.0 {
            (STILL_MS, 1)
        } else {
            let time = way
                .mul_add(MS_PER_PX, BASE_MS)
                .clamp(SHORTEST_MS, LONGEST_MS);
            let time_ms = u64::from(f32_to_u32(time.round()));
            (time_ms, (time_ms * u64::from(fps.max(1))).div_ceil(1000))
        };
        Self {
            from,
            to,
            time_ms,
            moves,
        }
    }

    /// Where the drag ends.
    #[must_use]
    pub const fn end(&self) -> (f32, f32) {
        self.to
    }

    /// How long the whole drag takes.
    #[must_use]
    pub const fn time(&self) -> Duration {
        Duration::from_millis(self.time_ms)
    }

    /// The moves in order: how long each takes and where it ends.
    ///
    /// `ease` maps the time gone (0 to 1) to the way gone.
    pub fn moves(&self, ease: fn(f32) -> f32) -> impl Iterator<Item = (Duration, (f32, f32))> + '_ {
        // The rounding the recorder uses for the end of its frames.
        let ends = |k: u64| (self.time_ms * k + self.moves / 2) / self.moves;
        (1..=self.moves).map(move |k| {
            let duration = Duration::from_millis(ends(k) - ends(k - 1));
            let point = if k == self.moves {
                self.to
            } else {
                let way = ease(k as f32 / self.moves as f32);
                (
                    (self.to.0 - self.from.0).mul_add(way, self.from.0),
                    (self.to.1 - self.from.1).mul_add(way, self.from.1),
                )
            };
            (duration, point)
        })
    }
}
