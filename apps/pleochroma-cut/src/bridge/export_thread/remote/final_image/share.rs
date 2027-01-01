//! How many samples of a final picture this computer reserves: the measured rates of both
//! computers, the limit a late share leaves behind and the floor under which a share is not
//! worth a render context.

use super::{FinalPictureStamp, update_history, with_history};
use crate::bridge::export_thread::round::{rounded_u32, truncated_u32};

/// Viewer share (10%) used until a remote has a measured rate history, see [`viewer_share`].
/// Small enough that a wrong first guess costs little, and still measures a real rate to
/// seed the next split.
pub(in crate::bridge::export_thread) const DEFAULT_VIEWER_SHARE: f64 = 0.10;

/// The smallest share worth a render context of its own: below it, building the context (with a
/// stone shadow, a second Final map) costs more than the samples save.
const MIN_VIEWER_SAMPLES: u32 = 4;

/// What a computer without a share traces to be measured again; nobody waits for it.
pub(in crate::bridge::export_thread) const MEASURED_SAMPLES: u32 = 8;

/// `viewer` samples, or none when they are fewer than [`MIN_VIEWER_SAMPLES`].
#[must_use]
pub(in crate::bridge::export_thread) const fn worthwhile_share(viewer: u32) -> u32 {
    if viewer < MIN_VIEWER_SAMPLES {
        0
    } else {
        viewer
    }
}

/// The viewer's own sample share of a final-picture export's sample budget:
/// `clamp(round(samples * local/(local+remote)), 0, samples/2)`.
///
/// A local rate of exactly `0` gives `0`, whatever the other rate is. Otherwise it falls back
/// to [`DEFAULT_VIEWER_SHARE`] of `samples` (still capped at half) when either rate is unknown,
/// negative or non-finite, or the remote rate is zero; such rates count as unknown. The half cap
/// is the server's hard limit ([`FinalImageRequest::viewer_share_valid`]); enforcing it here
/// avoids refused requests.
#[must_use]
pub(in crate::bridge::export_thread) fn viewer_share(
    samples: u32,
    local_rate: Option<f64>,
    remote_rate: Option<f64>,
) -> u32 {
    if local_rate.is_some_and(|local| local == 0.0) {
        return 0;
    }
    let half = samples / 2;
    let fraction = match (local_rate, remote_rate) {
        (Some(local), Some(remote))
            if local.is_finite() && remote.is_finite() && local > 0.0 && remote > 0.0 =>
        {
            local / (local + remote)
        }
        _ => DEFAULT_VIEWER_SHARE,
    };
    // `fraction` is in 0..=1, so the rounded product is within 0..=samples.
    rounded_u32(f64::from(samples) * fraction).min(half)
}

/// One remote's measured local/remote throughput, pixel-normalised (`rate * pixels`) like
/// `coordinator::job::RateBook`, so a rate measured at one resolution applies to another.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SplitRates {
    pub(super) local_px_rate: Option<f64>,
    pub(super) remote_px_rate: Option<f64>,
    /// The largest fraction of the samples this computer may reserve, left by a late share.
    pub(super) share_limit: Option<f64>,
}

impl SplitRates {
    /// The local and remote rates in samples/sec for an image of `pixels` pixels.
    fn at(self, pixels: u32) -> (Option<f64>, Option<f64>) {
        let denorm = |px_rate: Option<f64>| px_rate.map(|rate| rate / f64::from(pixels.max(1)));
        (denorm(self.local_px_rate), denorm(self.remote_px_rate))
    }
}

/// A copy of this remote's entry, empty when nothing is recorded for the stamp's generation.
fn entry_of(stamp: &FinalPictureStamp) -> SplitRates {
    with_history(|history| {
        history
            .get(&stamp.identity)
            .filter(|entry| entry.generation == stamp.generation)
            .map(|entry| entry.rates)
    })
    .unwrap_or_default()
}

/// This remote's local/remote rates in samples/sec for an image of `pixels` pixels, the
/// stored pixel-normalised rates divided back down (as `RateBook::get`). `None` means not
/// measured yet for this remote.
#[must_use]
pub(in crate::bridge::export_thread) fn split_rates(
    stamp: &FinalPictureStamp,
    pixels: u32,
) -> (Option<f64>, Option<f64>) {
    entry_of(stamp).at(pixels)
}

/// Records a picture's measured local/remote rates (samples/sec at `pixels`), stored
/// pixel-normalised as `RateBook::set` does. `None` leaves that half unchanged, when
/// nothing was measured this time.
pub(in crate::bridge::export_thread) fn record_split_rates(
    stamp: &FinalPictureStamp,
    pixels: u32,
    local: Option<f64>,
    remote: Option<f64>,
) {
    if local.is_none() && remote.is_none() {
        return;
    }
    let pixels = f64::from(pixels.max(1));
    let local = local.map(|rate| rate * pixels);
    let remote = remote.map(|rate| rate * pixels);
    update_history(stamp, |entry| {
        if local.is_some() {
            entry.rates.local_px_rate = local;
        }
        if remote.is_some() {
            entry.rates.remote_px_rate = remote;
        }
    });
}

/// The samples this computer reserves of a final picture of `samples`: by the measured rates,
/// at most the limit a late share left behind, and none below `MIN_VIEWER_SAMPLES`.
#[must_use]
pub(in crate::bridge::export_thread) fn planned_viewer_share(
    stamp: &FinalPictureStamp,
    pixels: u32,
    samples: u32,
) -> u32 {
    let entry = entry_of(stamp);
    let (local, remote) = entry.at(pixels);
    let mut share = viewer_share(samples, local, remote);
    if let Some(limit) = entry.share_limit {
        share = share.min(truncated_u32(limit * f64::from(samples)));
    }
    worthwhile_share(share)
}

/// A finished share of `viewer` samples came too late (`late`): the next one is at most half of
/// it. One that came in time doubles the limit; `viewer` does not matter then.
///
/// A share that the limit itself had sized halves the limit, so the fraction that was cut off
/// for whole samples does not add up over the pictures.
pub(in crate::bridge::export_thread) fn record_share_arrival(
    stamp: &FinalPictureStamp,
    viewer: u32,
    samples: u32,
    late: bool,
) {
    update_history(stamp, |entry| {
        let present = entry.rates.share_limit;
        entry.rates.share_limit = if late {
            let fraction = present
                .filter(|limit| truncated_u32(limit * f64::from(samples)) == viewer)
                .unwrap_or_else(|| f64::from(viewer) / f64::from(samples.max(1)));
            Some(fraction / 2.0)
        } else {
            // A share is never larger than half, so such a limit limits nothing.
            present
                .map(|limit| limit * 2.0)
                .filter(|doubled| *doubled < 0.5)
        };
    });
}

/// Whether a measurement took the share away, so that a new one may give it back.
#[must_use]
pub(in crate::bridge::export_thread) fn wants_measuring(
    stamp: &FinalPictureStamp,
    pixels: u32,
    samples: u32,
) -> bool {
    samples / 2 >= MIN_VIEWER_SAMPLES
        && split_rates(stamp, pixels).0.is_some()
        && planned_viewer_share(stamp, pixels, samples) == 0
}

/// The limit a late share left behind.
#[cfg(test)]
pub(in crate::bridge::export_thread) fn share_limit(stamp: &FinalPictureStamp) -> Option<f64> {
    entry_of(stamp).share_limit
}

#[cfg(test)]
mod tests {
    use super::{
        super::{forget_final_picture_refusals, stamp_final_picture},
        *,
    };
    use crate::settings::WorkerSettings;

    /// The settings of a worker that only one test knows.
    fn worker_at(address: &str) -> WorkerSettings {
        WorkerSettings {
            address: address.to_string(),
            ..WorkerSettings::default()
        }
    }

    #[test]
    fn viewer_share_is_proportional_to_rates_and_capped_at_half() {
        // A slower local machine gets a proportionally smaller share.
        assert_eq!(viewer_share(100, Some(100.0), Some(300.0)), 25);
        // A faster local machine would be proportionally larger, but never past the half
        // the server accepts (`FinalImageRequest::viewer_share_valid`).
        assert_eq!(viewer_share(100, Some(300.0), Some(100.0)), 50);
        assert_eq!(viewer_share(100, Some(1_000.0), Some(1.0)), 50);
    }

    #[test]
    fn viewer_share_falls_back_to_ten_percent_without_rates() {
        assert_eq!(viewer_share(100, None, None), 10);
        assert_eq!(viewer_share(100, Some(5.0), None), 10);
        assert_eq!(viewer_share(100, None, Some(5.0)), 10);
        // Negative or non-finite rates are exactly as unusable as a missing one.
        assert_eq!(viewer_share(100, Some(-1.0), Some(5.0)), 10);
        assert_eq!(viewer_share(100, Some(f64::NAN), Some(5.0)), 10);
        // A computer that delivers nothing gets nothing.
        assert_eq!(viewer_share(100, Some(0.0), Some(5.0)), 0);
        assert_eq!(viewer_share(100, Some(0.0), None), 0);
    }

    #[test]
    fn viewer_share_is_zero_for_a_one_sample_budget() {
        // `half = samples / 2 == 0` caps every share to zero, however lopsided the rates.
        assert_eq!(viewer_share(1, Some(1_000.0), Some(1.0)), 0);
        assert_eq!(viewer_share(0, None, None), 0);
    }

    #[test]
    fn a_share_below_four_samples_is_not_forked() {
        for (viewer, expected) in [(0, 0), (3, 0), (4, 4), (50, 50)] {
            assert_eq!(worthwhile_share(viewer), expected, "{viewer}");
        }
        assert_eq!(worthwhile_share(viewer_share(8, None, None)), 0);
        assert_eq!(worthwhile_share(viewer_share(40, None, None)), 4);
    }

    #[test]
    fn split_rates_are_pixel_normalised_and_forgotten_with_refusals() {
        let worker = worker_at("split-rate-test.invalid:7878");
        let stamp = stamp_final_picture(&worker);
        assert_eq!(
            split_rates(&stamp, 100),
            (None, None),
            "nothing measured yet"
        );

        record_split_rates(&stamp, 100, Some(50.0), Some(200.0));
        let (local, remote) = split_rates(&stamp, 100);
        assert!((local.unwrap() - 50.0).abs() < 1e-9);
        assert!((remote.unwrap() - 200.0).abs() < 1e-9);

        // The same device throughput reads back scaled at another resolution: the point of
        // pixel-normalising before storing.
        let (local_at_200, remote_at_200) = split_rates(&stamp, 200);
        assert!((local_at_200.unwrap() - 25.0).abs() < 1e-9);
        assert!((remote_at_200.unwrap() - 100.0).abs() < 1e-9);

        forget_final_picture_refusals(Some(&worker), None);
        assert_eq!(
            split_rates(&stamp_final_picture(&worker), 100),
            (None, None),
            "forgetting refusals also forgets the measured split"
        );
    }

    #[test]
    fn a_late_share_halves_the_next_one_and_a_timely_one_doubles_it() {
        let worker = worker_at("reclaimed-share-test.invalid:7878");
        let stamp = stamp_final_picture(&worker);
        record_split_rates(&stamp, 16, Some(100.0), Some(300.0));
        let planned = || planned_viewer_share(&stamp, 16, 100);
        // The planned share arrives, late or in time; the answer is the next plan.
        let arrive = |late: bool| {
            record_share_arrival(&stamp, planned(), 100, late);
            planned()
        };
        assert_eq!(planned(), 25);
        assert_eq!(arrive(true), 12);
        assert_eq!(arrive(true), 6);
        assert_eq!(arrive(false), 12);
        assert_eq!(arrive(false), 25);
        assert_eq!(arrive(false), 25);
        assert_eq!(share_limit(&stamp), None);

        assert_eq!(arrive(true), 12);
        assert_eq!(arrive(true), 6);
        forget_final_picture_refusals(Some(&worker), None);
        let new = stamp_final_picture(&worker);
        assert_eq!(planned_viewer_share(&new, 16, 100), 10);
        record_share_arrival(&new, 0, 0, true);
        assert_eq!(planned_viewer_share(&new, 16, 100), 0);
    }

    #[test]
    fn only_a_lost_share_is_measured_again() {
        let stamp_with = |address: &str, local: Option<f64>| {
            let stamp = stamp_final_picture(&worker_at(address));
            record_split_rates(&stamp, 16, local, local.map(|_| 300.0));
            stamp
        };
        let unknown = stamp_with("measure-unknown-test.invalid:7878", None);
        assert!(!wants_measuring(&unknown, 16, 100));
        assert!(!wants_measuring(&unknown, 16, 8));
        let slow = stamp_with("measure-slow-test.invalid:7878", Some(1.0));
        assert!(wants_measuring(&slow, 16, 100));
        assert!(!wants_measuring(&slow, 16, 7));
        assert!(wants_measuring(&slow, 16, 8));
        let fast = stamp_with("measure-fast-test.invalid:7878", Some(100.0));
        assert!(!wants_measuring(&fast, 16, 100));
        let idle = stamp_with("measure-idle-test.invalid:7878", Some(0.0));
        assert!(wants_measuring(&idle, 16, 100));
    }
}
