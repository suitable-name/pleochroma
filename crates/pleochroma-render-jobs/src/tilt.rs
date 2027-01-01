//! The tilt frame enumeration: the one definition of which angles a tilt video visits.
//!
//! The tilt video dialog, the job editor, the job validator and the frame loop all count and
//! list frames through this module, so the number a person sees, the number a job stores and
//! the number the renderer produces cannot drift apart.
//!
//! One axis is one pass `start -> end`. Several axes rock through face-up, each
//! `0 -> end -> start -> 0`, one after the other; a pose shared by two legs, or by two axes at
//! face-up, is drawn once.

use crate::num::whole_u32;

/// How close two angles must be, in degrees, for the second to count as a repeat of the first.
const REPEAT_DEG: f64 = 1e-9;

/// The number of frames of the sweep `[start_deg, end_deg]` at `step_deg`:
/// `floor((end - start) / step) + 1`.
///
/// `0` for a degenerate request (a step that is not positive, an end before the start, a
/// number that is not finite). A count past `u32::MAX` is reported as `usize::MAX`, so a
/// caller that bounds the count refuses it without the exact figure.
#[must_use]
pub fn frame_count(start_deg: f64, end_deg: f64, step_deg: f64) -> usize {
    let finite = start_deg.is_finite() && end_deg.is_finite() && step_deg.is_finite();
    if !finite || step_deg <= 0.0 || end_deg < start_deg {
        return 0;
    }
    // The epsilon guards against float division landing a hair under an exact multiple, e.g.
    // `180.0 / 0.01` can evaluate to `17999.999999999996` rather than `18000.0`, which a bare
    // `.floor()` would under-count by one frame.
    // A quotient that overflows to infinity (a step of 1e-320) is a count past `u32::MAX` too.
    let steps = ((end_deg - start_deg) / step_deg + 1e-6).floor();
    whole_u32(steps).map_or(usize::MAX, |whole| {
        usize::try_from(whole).map_or(usize::MAX, |whole| whole.saturating_add(1))
    })
}

/// The exact fractional tilt angle, in degrees, of frame `index` of a `total`-frame sweep
/// (`total` must equal [`frame_count`] of the same sweep).
///
/// The last frame is pinned to exactly `end_deg` rather than `start_deg + step_deg * index`, so
/// the camera pose and the overlay's angle readout reach the end angle, not the last grid step
/// short of it.
///
/// An `index` past `u32::MAX` (a sweep no job may hold, see [`frame_count`]) reads as the end
/// angle.
#[must_use]
pub fn frame_angle_deg(
    start_deg: f64,
    end_deg: f64,
    step_deg: f64,
    index: usize,
    total: usize,
) -> f64 {
    if total == 0 {
        start_deg
    } else if index + 1 >= total {
        end_deg
    } else {
        u32::try_from(index).map_or(end_deg, |index| {
            step_deg.mul_add(f64::from(index), start_deg)
        })
    }
}

/// The angles a sweep visits, in frame order. Nothing is allocated.
pub fn frame_angles(
    start_deg: f64,
    end_deg: f64,
    step_deg: f64,
) -> impl ExactSizeIterator<Item = f64> + Clone {
    let total = frame_count(start_deg, end_deg, step_deg);
    (0..total).map(move |index| frame_angle_deg(start_deg, end_deg, step_deg, index, total))
}

/// The angles of one leg from `from_deg` to `to_deg` at `step_deg`, both ends included and in
/// either direction; the last angle is pinned to `to_deg` like [`frame_angle_deg`].
pub fn leg_angles(
    from_deg: f64,
    to_deg: f64,
    step_deg: f64,
) -> impl ExactSizeIterator<Item = f64> + Clone {
    let span = (to_deg - from_deg).abs();
    let count = frame_count(0.0, span, step_deg);
    let sign: f64 = if to_deg < from_deg { -1.0 } else { 1.0 };
    (0..count).map(move |index| {
        sign.mul_add(frame_angle_deg(0.0, span, step_deg, index, count), from_deg)
    })
}

/// Every frame of a video over `axis_count` axes, in order, as `(axis position, tilt in
/// degrees)`; the position counts from 0 in the order the video shows the axes.
///
/// Empty for no axis, an empty range (an end before the start) and a step that is not positive.
/// The sequence is lazy: nothing is allocated, however many frames it has.
pub fn pose_sequence(
    axis_count: usize,
    start_deg: f64,
    end_deg: f64,
    step_deg: f64,
) -> impl Iterator<Item = (usize, f64)> {
    let total = frame_count(start_deg, end_deg, step_deg);
    // One axis is the plain pass and the rocking part is empty then; for several axes the pass
    // is empty. Both are empty for no frames.
    let pass_len = if axis_count == 1 { total } else { 0 };
    let rocked_axes = if total > 0 && axis_count > 1 {
        axis_count
    } else {
        0
    };
    let pass = frame_angles(start_deg, end_deg, step_deg)
        .take(pass_len)
        .map(|tilt| (0, tilt));
    let rock = (0..rocked_axes)
        .flat_map(move |axis| {
            [(0.0, end_deg), (end_deg, start_deg), (start_deg, 0.0)]
                .into_iter()
                .flat_map(move |(from, to)| {
                    leg_angles(from, to, step_deg).map(move |tilt| (axis, tilt))
                })
        })
        .scan(None::<f64>, |last, (axis, tilt)| {
            // A leg starts where the last one ended; the next axis starts table-up, where the
            // last one ended too.
            let repeats = last.is_some_and(|last| (last - tilt).abs() < REPEAT_DEG);
            if !repeats {
                *last = Some(tilt);
            }
            Some((!repeats).then_some((axis, tilt)))
        })
        .flatten();
    pass.chain(rock)
}

/// The number of frames of a video over `axes`: the length of [`pose_sequence`] with one entry
/// per axis. Only the number of axes counts, so any slice type serves. Nothing is allocated.
#[must_use]
pub fn pose_count<A>(axes: &[A], start_deg: f64, end_deg: f64, step_deg: f64) -> usize {
    pose_sequence(axes.len(), start_deg, end_deg, step_deg).count()
}

#[cfg(test)]
mod tests;
