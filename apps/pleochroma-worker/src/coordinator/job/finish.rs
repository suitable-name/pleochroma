//! How a coordinator job ends once the server's own lanes are done: the viewer's
//! contribution is folded in (or reclaimed) and the merged picture is handed to the emitter.

use super::{
    acquire::acquire_lanes_of,
    errors::{failure_of, lost, merge_failed},
    limits::Admission,
    producer::{Job, PoolEnd, RunState, failed_or_stopped, reserve_lane_frames, run_pool},
};
use crate::stream_emit::{Awaited, ProducerOutcome, ProducerSink};
use glam::Vec3;
use pleochroma_dispatch::{Merger, PoolStatus, SampleRange};
use pleochroma_net::messages::LostLight;
use std::sync::Arc;

/// The server's own lanes finished ([`PoolStatus::Complete`]). If this job reserved a
/// viewer contribution, waits for it (or reclaims that range itself) before finishing;
/// otherwise finishes right away. Drops `admission` -- see [`super::producer::run`]'s doc
/// comment on why that happens here, not in `run` itself.
///
/// `state` is what the job's runs share: a reclaim places its lanes with the job's lane
/// state, so the workers that refused the picture's HDR map are not asked again, and runs on
/// the job's stop token.
pub(super) fn finish_complete(
    job: &Job,
    sink: ProducerSink,
    merger: Merger,
    (admission, state): (Admission<'_>, &RunState<'_>),
) {
    let Some(slot) = &job.contribution else {
        drop(admission);
        warn_dropped_pixels(merger.dropped_pixels(), 0);
        let (sum, _count) = merger.into_parts();
        return sink.finish(ProducerOutcome::Complete {
            final_total: Some(sum),
            reclaimed_samples: 0,
        });
    };
    let reserved = slot.reserved();
    let wait = job.coordinator.job_config().contribution_wait;
    match slot.await_until(wait, || sink.is_cancelled()) {
        Awaited::Arrived(sum) => {
            drop(admission);
            let lanes_dropped = merger.dropped_pixels();
            // The merger decides first; the viewer sees the share as a `FRAME` only when it
            // was accepted, exactly as a lane's chunk is.
            let joined = add_contribution_observed(
                &merger,
                reserved,
                reserved.samples(),
                sum,
                &mut |accepted| {
                    // The viewer counts what its own share lost.
                    sink.add_chunk(reserved.samples(), accepted, LostLight::NONE);
                },
            );
            let viewer_dropped = merger.dropped_pixels().saturating_sub(lanes_dropped);
            finish_joined(sink, merger, joined, (0, (lanes_dropped, viewer_dropped)));
        }
        Awaited::Cancelled => {
            drop(admission);
            sink.finish(ProducerOutcome::Cancelled);
        }
        Awaited::Reclaim { reason } => {
            tracing::info!("coordinator job: reclaiming viewer range {reserved:?}: {reason}");
            reclaim(job, sink, merger, (admission, state), reserved);
        }
    }
}

/// The range of the merger a run over the server's own share `own` is given: `own` itself,
/// or `own` followed by the viewer's reserved tail `reserved`, so the viewer's contribution
/// is one more [`Merger::add`] into the same merger once the run is complete.
///
/// The reserved tail must start exactly where the server's share ends. A tail that leaves
/// a gap or overlaps is an error here, before anything is rendered, never a picture
/// without the viewer's share.
pub(super) fn union_range(
    own: SampleRange,
    reserved: Option<SampleRange>,
) -> Result<SampleRange, String> {
    let Some(reserved) = reserved else {
        return Ok(own);
    };
    if reserved.first_sample() != own.end() {
        return Err(format!(
            "the viewer's reserved range [{}, {}) does not start where the server's share \
             [{}, {}) ends",
            reserved.first_sample(),
            reserved.end(),
            own.first_sample(),
            own.end()
        ));
    }
    SampleRange::new(own.first_sample(), reserved.end() - own.first_sample()).ok_or_else(|| {
        format!(
            "the server's share and the viewer's range [{}, {}) do not fit the sample index",
            reserved.first_sample(),
            reserved.end()
        )
    })
}

/// Adds the viewer's share `extra` (`count` samples summed in `sum`) to `merger`, which
/// holds the server's share and was built over both ([`union_range`]). An error when the
/// merger refuses the share (it overlaps, or lies outside the merger's range), when `count`
/// is not the whole range, or when the merger is not complete afterwards: the request must
/// end with an error, not with a picture that misses the viewer's samples.
pub(super) fn add_contribution(
    merger: &Merger,
    extra: SampleRange,
    count: u32,
    sum: Vec<Vec3>,
) -> Result<(), String> {
    add_contribution_observed(merger, extra, count, sum, &mut |_| {})
}

/// [`add_contribution`], lending the share's buffer to `accepted` once the merger has
/// accepted it (never when it refused it): the validated buffer, invalid pixels zeroed.
pub(super) fn add_contribution_observed(
    merger: &Merger,
    extra: SampleRange,
    count: u32,
    sum: Vec<Vec3>,
    accepted: &mut dyn FnMut(&[Vec3]),
) -> Result<(), String> {
    if extra.is_empty() {
        return Ok(());
    }
    if count != extra.samples() {
        return Err(format!(
            "the viewer's share [{}, {}) arrived with {count} of its {} samples",
            extra.first_sample(),
            extra.end(),
            extra.samples()
        ));
    }
    // The order is the contract: the merger decides first, and `accepted` sees the
    // buffer only once the merger took it. A share the merger refuses comes back inside the
    // `Refused` and is dropped here with the error, so the viewer never gets a `FRAME`
    // delta for samples the authoritative total did not count.
    merger
        .try_add_observed(extra.first_sample(), count, sum, accepted)
        .map_err(|refused| {
            format!(
                "the viewer's share [{}, {}) did not join the server's: {}",
                extra.first_sample(),
                extra.end(),
                refused.error
            )
        })?;
    let range = merger.range();
    if merger.frontier() != range.end() || merger.total() != range.samples() {
        return Err(format!(
            "the merge holds {} of {} samples with its frontier at {} after the viewer's share \
             [{}, {}) was added",
            merger.total(),
            range.samples(),
            merger.frontier(),
            extra.first_sample(),
            extra.end()
        ));
    }
    Ok(())
}

/// Finishes the request with the merged picture, or with the internal error when the
/// viewer's share did not join. `dropped` is where the zeroed pixels came from:
/// `(lanes, viewer)`, see [`warn_dropped_pixels`].
fn finish_joined(
    sink: ProducerSink,
    merger: Merger,
    joined: Result<(), String>,
    (reclaimed_samples, dropped): (u32, (u64, u64)),
) {
    if let Err(why) = joined {
        return sink.finish(ProducerOutcome::Failed(merge_failed(&why)));
    }
    warn_dropped_pixels(dropped.0, dropped.1);
    let (total, _count) = merger.into_parts();
    sink.finish(ProducerOutcome::Complete {
        final_total: Some(total),
        reclaimed_samples,
    });
}

/// What to log, once per finished request, about the pixels [`Merger`] zeroed for a
/// non-finite or negative component, by where they came from: the render lanes' chunks
/// (a lane returned corrupt radiance) or the viewer's own share (its upload did). The merge
/// hides both from the picture; nothing is logged for a source with none.
pub(super) fn dropped_pixel_notes(from_lanes: u64, from_viewer: u64) -> Vec<String> {
    let mut notes = Vec::new();
    if from_lanes > 0 {
        notes.push(format!(
            "{from_lanes} pixel(s) of the render lanes' chunks were zeroed for a non-finite or \
             negative component (a lane returned invalid radiance)"
        ));
    }
    if from_viewer > 0 {
        notes.push(format!(
            "{from_viewer} pixel(s) of the viewer's own share were zeroed for a non-finite or \
             negative component (the viewer's upload held invalid radiance)"
        ));
    }
    notes
}

/// Logs [`dropped_pixel_notes`].
fn warn_dropped_pixels(from_lanes: u64, from_viewer: u64) {
    for note in dropped_pixel_notes(from_lanes, from_viewer) {
        tracing::warn!("coordinator job: {note}");
    }
}

/// Re-traces `reserved` itself (the viewer's contribution didn't arrive in time, or
/// wasn't valid) with a freshly re-checked-out set of lanes -- the ones `run_pool`
/// already ran are released the moment it returns, so this must ask again. The lanes are
/// placed for the work of `reserved` only, with the job's shared lane state.
pub(super) fn reclaim(
    job: &Job,
    sink: ProducerSink,
    merger: Merger,
    (admission, state): (Admission<'_>, &RunState<'_>),
    reserved: SampleRange,
) {
    let lanes = acquire_lanes_of(
        job,
        reserved.samples(),
        &|| sink.is_cancelled(),
        state.shared,
    );
    if lanes.is_empty() {
        drop(admission);
        let outcome = failed_or_stopped(
            &sink,
            None,
            lost("no joined worker is connected that can reclaim the viewer's share"),
        );
        return sink.finish(outcome);
    }
    let (lanes, lane_frames) = match reserve_lane_frames(job, lanes) {
        Ok(reserved) => reserved,
        Err(error) => {
            drop(admission);
            return sink.finish(ProducerOutcome::Failed(error));
        }
    };
    let sink = Arc::new(sink);
    let end = run_pool(
        job,
        (lanes, lane_frames),
        (state, &sink),
        (reserved, reserved),
    );
    let Ok(sink) = Arc::try_unwrap(sink) else {
        drop(admission);
        return;
    };
    drop(admission);
    finish_reclaim(sink, merger, reserved, end);
}

/// How the run that re-traced the viewer's share `reserved` ends the request: a complete run's
/// sum joins `merger` and the picture is done; a run that stopped short is answered with its
/// cause.
pub(super) fn finish_reclaim(
    sink: ProducerSink,
    merger: Merger,
    reserved: SampleRange,
    end: PoolEnd,
) {
    match end {
        PoolEnd::Complete(extra) => {
            let lanes_dropped = merger
                .dropped_pixels()
                .saturating_add(extra.dropped_pixels());
            let (sum, count) = extra.into_parts();
            let joined = add_contribution(&merger, reserved, count, sum);
            finish_joined(
                sink,
                merger,
                joined,
                (reserved.samples(), (lanes_dropped, 0)),
            );
        }
        PoolEnd::Incomplete(PoolStatus::Cancelled { .. }) => {
            sink.finish(ProducerOutcome::Cancelled);
        }
        PoolEnd::Incomplete(failed) => {
            let error = failure_of(&failed, |missing| {
                format!(
                    "every render lane failed reclaiming the viewer's share, {missing} sample(s) left"
                )
            });
            sink.finish(ProducerOutcome::Failed(error));
        }
    }
}
