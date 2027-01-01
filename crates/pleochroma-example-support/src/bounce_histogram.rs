//! The path walk and the termination histogram of the `bounce_cost` example, in a module the
//! example and `tests/examples_and_benches_facts.rs` both use.

use std::fmt::Write as _;

use glam::Vec3;
use pleochroma::optics::raytracer::{
    HERO_WAVELENGTH_ROTATION_STREAM, PIXEL_JITTER_X_ROTATION_STREAM,
    PIXEL_JITTER_Y_ROTATION_STREAM, PathTermination, cranley_patterson_rotate, hash_u32,
    low_discrepancy_base2, radical_inverse_base,
};

/// Cap values the histogram's survival fractions are reported at.
const HIST_THRESHOLDS: [u32; 7] = [8, 12, 16, 24, 32, 64, 128];

const REASON_LABELS: [&str; 5] = [
    "escaped to environment",
    "scatter-absorbed",
    "killed by Russian roulette",
    "hit the bounce cap",
    "no exit (dropped inside)",
];

const fn reason_index(reason: PathTermination) -> usize {
    match reason {
        PathTermination::Escaped => 0,
        PathTermination::ScatterAbsorbed => 1,
        PathTermination::RussianRoulette => 2,
        PathTermination::HitCap => 3,
        PathTermination::NoExit => 4,
    }
}

/// Per-bounce-count and per-reason tallies.
///
/// Bucket `i` holds the count of paths whose termination bounce (see [`PathTermination`]) was
/// `i`, for `0..=cap`; the last bucket holds every path that reached the cap.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TerminationStats {
    bounce_counts: Vec<u64>,
    reason_counts: [u64; REASON_LABELS.len()],
    /// Paths that escaped without a single bounce: the rays that miss the gem on their first
    /// test (counted when recorded, not inferred from bucket 0).
    first_test_misses: u64,
}

impl TerminationStats {
    /// Empty tallies for paths traced with at most `cap` bounces.
    #[must_use]
    pub fn new(cap: u32) -> Self {
        Self {
            bounce_counts: vec![0u64; cap as usize + 1],
            reason_counts: [0; REASON_LABELS.len()],
            first_test_misses: 0,
        }
    }

    /// Counts one path that ended after `bounces` bounces for `reason`.
    pub fn record(&mut self, bounces: u32, reason: PathTermination) {
        let idx = (bounces as usize).min(self.bounce_counts.len() - 1);
        self.bounce_counts[idx] += 1;
        self.reason_counts[reason_index(reason)] += 1;
        if bounces == 0 && matches!(reason, PathTermination::Escaped) {
            self.first_test_misses += 1;
        }
    }

    /// Adds the tallies of `other`, which has the same cap.
    pub fn merge(&mut self, other: &Self) {
        for (a, b) in self.bounce_counts.iter_mut().zip(&other.bounce_counts) {
            *a += b;
        }
        for (a, b) in self.reason_counts.iter_mut().zip(&other.reason_counts) {
            *a += b;
        }
        self.first_test_misses += other.first_test_misses;
    }

    /// How many paths were recorded.
    #[must_use]
    pub fn total(&self) -> u64 {
        self.reason_counts.iter().sum()
    }

    /// The paths per termination bounce.
    #[must_use]
    pub const fn bounce_counts(&self) -> &[u64] {
        self.bounce_counts.as_slice()
    }

    /// The paths that missed the gem on their first test.
    #[must_use]
    pub const fn first_test_misses(&self) -> u64 {
        self.first_test_misses
    }

    /// Fraction of paths whose termination bounce is `>= cap`, which is the population a
    /// `max_bounces = cap` render would have cut off; `None` without paths.
    #[must_use]
    pub fn fraction_hitting_cap(&self, cap: u32) -> Option<f64> {
        let total = self.total();
        let cap = (cap as usize).min(self.bounce_counts.len() - 1);
        let hit: u64 = self.bounce_counts[cap..].iter().sum();
        (total > 0).then_some(hit as f64 / total as f64)
    }

    /// (mean, median, p95, max) bounce count; `None` without paths.
    #[must_use]
    pub fn summary(&self) -> Option<(f64, u32, u32, u32)> {
        let total = self.total();
        if total == 0 {
            return None;
        }
        let mean = self
            .bounce_counts
            .iter()
            .enumerate()
            .map(|(i, &c)| i as f64 * c as f64)
            .sum::<f64>()
            / total as f64;
        let median = self.percentile(total, 0.5);
        let p95 = self.percentile(total, 0.95);
        let max = bucket(self.bounce_counts.iter().rposition(|&c| c > 0).unwrap_or(0));
        Some((mean, median, p95, max))
    }

    fn percentile(&self, total: u64, p: f64) -> u32 {
        // `p` is a fraction in 0..=1, so the ceil is within 0..=total.
        let target = pleochroma::cast::f64_to_u64((p * total as f64).ceil()).max(1);
        let mut cumulative = 0u64;
        for (i, &c) in self.bounce_counts.iter().enumerate() {
            cumulative += c;
            if cumulative >= target {
                return bucket(i);
            }
        }
        bucket(self.bounce_counts.len() - 1)
    }

    /// These tallies without the paths that miss the gem on their first test (background or
    /// margin pixels). A `max_bounces` change cannot affect those misses, so keeping them would
    /// dilute every fraction.
    #[must_use]
    pub fn interior_only(&self) -> Self {
        let mut out = self.clone();
        let misses = out.first_test_misses;
        out.bounce_counts[0] = out.bounce_counts[0].saturating_sub(misses);
        let escaped = reason_index(PathTermination::Escaped);
        out.reason_counts[escaped] = out.reason_counts[escaped].saturating_sub(misses);
        out.first_test_misses = 0;
        out
    }
}

fn bucket(index: usize) -> u32 {
    u32::try_from(index).expect("bounce count fits u32")
}

/// The termination reasons, the bounce-count summary and the survival fractions of one
/// histogram traced at `hist_cap`, as `bounce_cost` prints them.
#[must_use]
pub fn histogram_report(stats: &TerminationStats, hist_cap: u32) -> String {
    let mut text = String::new();
    let total = stats.total();
    if total == 0 {
        text.push_str("    no path was traced: there is no histogram\n");
        return text;
    }
    let background = stats.first_test_misses;
    // Writing to a `String` cannot fail.
    let _ = writeln!(
        text,
        "    {background} of {total} traced samples ({:.2}%) never hit the gem at all \
         (background/margin around the stone) -- excluded from everything below, since a \
         bounce cap has nothing to say about a ray that misses on its very first test.",
        100.0 * background as f64 / total as f64
    );
    let interior = stats.interior_only();
    let interior_total = interior.total();
    let Some((mean, median, p95, max)) = interior.summary() else {
        text.push_str("    no path entered the gem: there is nothing to say about a bounce cap\n");
        return text;
    };
    let _ = writeln!(
        text,
        "    of the {interior_total} paths that DID enter the gem, termination reasons:"
    );
    for (label, &count) in REASON_LABELS.iter().zip(&interior.reason_counts) {
        let pct = 100.0 * count as f64 / interior_total as f64;
        let _ = writeln!(text, "      {label:<28} {count:>10} paths  ({pct:>6.2}%)");
    }
    let _ = writeln!(
        text,
        "    bounce count: mean={mean:.2}  median={median}  p95={p95}  max={max}"
    );
    text.push_str("    fraction of interior paths that would hit a cap of:\n");
    let percent = |cap| 100.0 * interior.fraction_hitting_cap(cap).unwrap_or(0.0);
    for cap in HIST_THRESHOLDS {
        let _ = writeln!(text, "      {cap:>4}: {:>6.2}%", percent(cap));
    }
    let _ = writeln!(
        text,
        "      {hist_cap:>4}: {:>6.2}%  (== the 'hit the bounce cap' row above, by construction)",
        percent(hist_cap)
    );
    text
}

/// One sample's seed, jitter and hero draw, stratified exactly like the real render loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SampleDraw {
    /// The seed of the path's random decisions.
    pub seed: u32,
    /// Horizontal jitter in `[-0.5, 0.5)`.
    pub jx: f32,
    /// Vertical jitter in `[-0.5, 0.5)`.
    pub jy: f32,
    /// The hero wavelength draw.
    pub hero: f32,
}

/// The path a row walk asks its tracer for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PathId {
    /// Column.
    pub x: u32,
    /// Row.
    pub y: u32,
    /// Sample index within the pixel.
    pub sample: u32,
    /// The path's draws.
    pub draw: SampleDraw,
}

/// The draws of sample `sample` of `pixel`: each is the Cranley-Patterson rotation of its own
/// low-discrepancy sequence by the pixel's rotation.
#[must_use]
pub fn sample_draw(pixel: u32, sample: u32) -> SampleDraw {
    let rotation = |stream: u32| low_discrepancy_base2(hash_u32(pixel ^ stream));
    SampleDraw {
        seed: hash_u32(pixel.wrapping_mul(0x9e37_79b9) ^ sample.wrapping_mul(0x85eb_ca6b)),
        jx: cranley_patterson_rotate(
            low_discrepancy_base2(sample),
            rotation(PIXEL_JITTER_X_ROTATION_STREAM),
        ) - 0.5,
        jy: cranley_patterson_rotate(
            radical_inverse_base(sample, 3),
            rotation(PIXEL_JITTER_Y_ROTATION_STREAM),
        ) - 0.5,
        hero: cranley_patterson_rotate(
            radical_inverse_base(sample, 5),
            rotation(HERO_WAVELENGTH_ROTATION_STREAM),
        ),
    }
}

/// Row `y` of a frame `width` pixels wide: every pixel's sum of `spp` paths of `trace`.
pub fn walk_row(width: u32, y: u32, spp: u32, mut trace: impl FnMut(PathId) -> Vec3) -> Vec<Vec3> {
    (0..width)
        .map(|x| {
            let pixel = y * width + x;
            (0..spp).fold(Vec3::ZERO, |sum, sample| {
                sum + trace(PathId {
                    x,
                    y,
                    sample,
                    draw: sample_draw(pixel, sample),
                })
            })
        })
        .collect()
}

/// [`walk_row`] for a tracer that also says how each path ended; every path is counted into
/// `stats`.
pub fn instrumented_row(
    width: u32,
    y: u32,
    spp: u32,
    stats: &mut TerminationStats,
    mut trace: impl FnMut(PathId) -> (Vec3, u32, PathTermination),
) -> Vec<Vec3> {
    walk_row(width, y, spp, |path| {
        let (radiance, bounces, reason) = trace(path);
        stats.record(bounces, reason);
        radiance
    })
}
