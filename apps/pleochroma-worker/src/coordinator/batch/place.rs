//! Placement: which lane takes the next queued picture.
//!
//! [`choose`] is pure. It weighs each lane's outstanding work and measured rate and returns the
//! lane that finishes the picture first, or tells the caller to wait for a better lane.

use crate::coordinator::LaneKey;
use pleochroma_net::messages::BatchItem;
use std::cmp::Ordering;

/// Relative difference under which two finish times count as a tie.
const TIE: f64 = 1e-9;

/// What the router knows about one batch lane when it places a picture.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct LaneView {
    /// The machine this lane belongs to.
    pub(super) key: LaneKey,
    /// Credits still free: items the lane may take before its window is full.
    pub(super) free: u16,
    /// Items the lane has taken and not yet answered.
    pub(super) outstanding: u16,
    /// Pixel-samples of those outstanding items.
    pub(super) outstanding_work: f64,
    /// Measured pixel-samples per second; `None` until the lane has answered an item.
    pub(super) rate: Option<f64>,
    /// Whether this is the coordinator's own lane (not a joined worker).
    pub(super) own: bool,
    /// The largest picture, in pixels, the lane accepts.
    pub(super) max_pixels: u32,
}

/// The placement verdict for one picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Choice {
    /// Give the picture to the lane at this index of the slice.
    Lane(usize),
    /// A better lane exists but has no free credit: keep the picture queued.
    Wait,
    /// The router has no lane at all.
    NoLane,
    /// Lanes exist but none accepts a picture this large: fail the item at once.
    TooLarge,
}

/// Work of a picture in pixel-samples (`width * height * samples`), the load book's unit.
#[must_use]
pub(super) fn work_of(item: &BatchItem) -> f64 {
    f64::from(item.width) * f64::from(item.height) * f64::from(item.samples)
}

/// Pixels of a picture (`width * height`), saturating.
#[must_use]
pub(super) const fn pixels_of(item: &BatchItem) -> u32 {
    item.width.saturating_mul(item.height)
}

/// The measured rate of `lane`, if it is usable (finite and positive).
fn measured(lane: &LaneView) -> Option<f64> {
    lane.rate.filter(|r| r.is_finite() && *r > 0.0)
}

/// Seconds until `lane` has finished a picture of `work` pixel-samples on top of what it holds,
/// once its rate is known. The one formula of the finish estimate: placement and the placement
/// log both use it.
fn finish_secs(lane: &LaneView, work: f64) -> Option<f64> {
    measured(lane).map(|rate| (lane.outstanding_work + work) / rate)
}

/// The finish estimates the placement log prints for a picture of `work` pixel-samples and
/// `pixels` pixels placed on `lanes[chosen]`: the best estimate among the lanes that accept the
/// picture, and the chosen lane's own. `None` where no lane or the chosen lane has no rate yet.
#[must_use]
pub(super) fn estimates(
    lanes: &[LaneView],
    work: f64,
    pixels: u32,
    chosen: usize,
) -> (Option<f64>, Option<f64>) {
    let best = lanes
        .iter()
        .filter(|lane| lane.max_pixels >= pixels)
        .filter_map(|lane| finish_secs(lane, work))
        .min_by(f64::total_cmp);
    (
        best,
        lanes.get(chosen).and_then(|lane| finish_secs(lane, work)),
    )
}

/// Joined workers before the own lane, then by key.
fn rank(a: &LaneView, b: &LaneView) -> Ordering {
    (a.own, &a.key).cmp(&(b.own, &b.key))
}

/// The best-ranked lane among `candidates` (indices) that satisfy `keep`.
fn first_ranked(
    lanes: &[LaneView],
    candidates: &[usize],
    keep: impl Fn(&LaneView) -> bool,
) -> Option<usize> {
    candidates
        .iter()
        .copied()
        .filter(|&i| keep(&lanes[i]))
        .min_by(|&a, &b| rank(&lanes[a], &lanes[b]))
}

/// Whether finish time `a` is better than `b`: smaller beyond the tie band, or tied and ranked
/// ahead.
fn better(a: (f64, &LaneView), b: (f64, &LaneView)) -> bool {
    let band = TIE * a.0.max(b.0);
    if (a.0 - b.0).abs() <= band {
        rank(a.1, b.1) == Ordering::Less
    } else {
        a.0 < b.0
    }
}

/// Which lane takes a picture of `work` pixel-samples and `pixels` pixels.
///
/// Lanes too small for the picture are skipped. Without any measured rate the first lane with a
/// free credit takes it (joined workers first). An unmeasured idle lane takes one picture to
/// measure itself. Otherwise the lane with the earliest finish wins, and when it has no free
/// credit the picture waits rather than go to a worse lane.
#[must_use]
pub(super) fn choose(lanes: &[LaneView], work: f64, pixels: u32) -> Choice {
    if lanes.is_empty() {
        return Choice::NoLane;
    }
    let eligible: Vec<usize> = (0..lanes.len())
        .filter(|&i| lanes[i].max_pixels >= pixels)
        .collect();
    if eligible.is_empty() {
        return Choice::TooLarge;
    }
    if eligible.iter().all(|&i| measured(&lanes[i]).is_none()) {
        return first_ranked(lanes, &eligible, |l| l.free > 0).map_or(Choice::Wait, Choice::Lane);
    }
    if let Some(i) = first_ranked(lanes, &eligible, |l| {
        measured(l).is_none() && l.outstanding == 0 && l.free > 0
    }) {
        return Choice::Lane(i);
    }
    let mut best: Option<(usize, f64)> = None;
    for &i in &eligible {
        let Some(finish) = finish_secs(&lanes[i], work) else {
            continue;
        };
        let wins = best.is_none_or(|(b, bf)| better((finish, &lanes[i]), (bf, &lanes[b])));
        if wins {
            best = Some((i, finish));
        }
    }
    match best {
        Some((i, _)) if lanes[i].free > 0 => Choice::Lane(i),
        _ => Choice::Wait,
    }
}
