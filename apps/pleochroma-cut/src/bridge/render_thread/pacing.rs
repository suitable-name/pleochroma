//! Display pacing constants, shared unchanged by both image engines.
use std::time::{Duration, Instant};

/// Minimum real-time gap between two display cycles with the denoiser while samples still
/// accumulate.
///
/// [`cycle_due`]'s `always` covers the cycles that send regardless (a reset, a redisplay, a
/// preview, reaching `target_samples`).
/// The À-Trous denoiser dominates every live frame (267 ms to 1072 ms per call at 800x600 to
/// 1920x1080), so running it on every ~16 ms iteration while converging capped the viewport
/// at a few FPS. 120 ms still feels live while converging.
///
/// The denoise, tone-map and push work runs on [`super::display_thread`], so the render
/// thread never blocks on a cycle's cost.
pub(super) const DENOISE_MIN_INTERVAL: Duration = Duration::from_millis(120);

/// Timeout for the wait on `display.busy()`. À-Trous cycles run in the 100 ms to 1 s range,
/// so 5 s is generous for a healthy display thread.
pub(super) const DISPLAY_BUSY_WAIT_TIMEOUT: Duration = Duration::from_secs(5);

/// Target length of one loop iteration while the camera is moving (~60 FPS), and the least
/// gap between two display cycles of a still picture without the denoiser.
///
/// # Pacing rule
///
/// The loop sleeps only the *remainder* of this interval, measured from the start of the
/// iteration, and only when the iteration handled a moving camera. A still picture is
/// limited in how often it is shown, not in how fast it is traced: the GPU is fed the next
/// chunk immediately. An idle loop waits for the next wake (`LiveLoop::rest`).
pub(super) const FRAME_PACE: Duration = Duration::from_millis(16);

/// When a picture that stands still may be shown again after the cycle sent at `last`;
/// `None`: at once.
pub(super) fn next_cycle_at(last: Option<Instant>, denoise: bool) -> Option<Instant> {
    let gap = if denoise {
        DENOISE_MIN_INTERVAL
    } else {
        FRAME_PACE
    };
    last.and_then(|at| at.checked_add(gap))
}

/// Whether a display cycle is due at `now`. `always`: the picture must be shown whatever the
/// interval says.
pub(super) fn cycle_due(always: bool, last: Option<Instant>, denoise: bool, now: Instant) -> bool {
    always || next_cycle_at(last, denoise).is_none_or(|at| now >= at)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The least gap between two display cycles, and what overrides it.
    #[test]
    fn a_picture_is_shown_again_only_after_its_interval() {
        let sent = Instant::now();
        let after = |ms| sent + Duration::from_millis(ms);
        assert_eq!(next_cycle_at(None, true), None);
        assert_eq!(next_cycle_at(None, false), None);
        assert_eq!(next_cycle_at(Some(sent), true), Some(after(120)));
        assert_eq!(next_cycle_at(Some(sent), false), Some(after(16)));

        // always, last, denoise, now -> due
        let rows = [
            (false, None, true, sent, true),
            (false, Some(sent), true, after(119), false),
            (false, Some(sent), true, after(120), true),
            (false, Some(sent), true, after(121), true),
            (false, Some(sent), false, after(15), false),
            (false, Some(sent), false, after(16), true),
            (true, Some(sent), true, sent, true),
        ];
        for (index, (always, last, denoise, now, due)) in rows.into_iter().enumerate() {
            assert_eq!(cycle_due(always, last, denoise, now), due, "row {index}");
        }
    }
}
