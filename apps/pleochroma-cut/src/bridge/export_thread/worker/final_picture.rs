//! [`render_image_rgba`]: one finished RGBA8 image for the still export and the tilt
//! video, through whichever transfer applies:
//!
//! - **Full data**: [`render_accumulation`] (local CPU/GPU plus the remote's float
//!   radiance, merged), then `tonemap_accumulation`.
//! - **Final picture only**: one `FinalImageRequest`; the remote renders and tone-maps
//!   with the same `pleochroma::renderer::tonemap::tonemap_accumulation`, the viewer
//!   decodes the PNG to RGBA8. The local lanes do not take part -- UNLESS `contribution_allowed`
//!   says the viewer may contribute its own reserved-tail share, in which case
//!   [`final_picture`] forks: the local lanes trace that tail concurrently while the
//!   remote handles the rest, and the sum is uploaded for the server to fold in before
//!   tone-mapping. Either way one finished PNG comes back.
//!
//! Either way the caller writes the RGBA through its own PNG writer, so ICC embedding
//! and file layout never depend on which side tone-mapped.

mod plan;
mod share_thread;

use self::{
    plan::planned_transfer,
    share_thread::{coordinator_rate, coordinator_rate_after, run_contribution},
};
#[cfg(doc)]
use crate::bridge::export_thread::remote::record_split_rates;
use super::{
    core::{RenderSetup, ShareCarry, render_accumulation, render_local_share},
    export::DIAGNOSTICS_NEED_PATH_TRACED,
    final_picture_note::{picture_lost_light, share_failure_note},
    taps::LinearImageKind,
    types::{Accumulation, AccumulationCarry, AccumulationOutcome, FinalPictureTransferMemory},
};
use crate::{
    bridge::export_thread::{
        ExportProgress, TracingTick,
        params::{ComputeTarget, ExportParams, LocalPart, RemoteSelection},
        progress::said_once,
        remote::{
            self, Decline, FinalPictureFollowUp, FinalPictureStamp, LocalShare, MEASURED_SAMPLES,
            TransferPlan, final_picture_follow_up, planned_viewer_share,
            remember_final_picture_refused, run_final_image_request, split_rates, wants_measuring,
        },
        scene_snapshot::SceneSnapshot,
        tonemap_png::tonemap_accumulation,
    },
    gui::background::CancelOnDrop,
    settings::{ExportTransfer, WorkerSettings},
};
use pleochroma::color::ColorSpace;
use pleochroma_net::SceneState;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::{
    cell::RefCell,
    sync::atomic::{AtomicBool, AtomicU32, Ordering},
    time::Instant,
};

/// One image's outcome from [`render_image_rgba`].
pub enum RenderedImage {
    /// Tone-mapped RGBA8, `width * height * 4` bytes, in the requested color space.
    Rgba(Vec<u8>),
    /// `cancel` was observed before the image finished.
    Cancelled,
    /// The picture could not be rendered; the text says why. Under every compute choice: a
    /// scene or sample range that is refused, a CPU refusal. With Remote Only also a lost
    /// coordinator, because no local lane takes over.
    Failed(String),
}

/// Renders one image at `(cam_yaw, cam_pitch)` to RGBA8 for `color_space`.
///
/// [`planned_transfer`] chooses the transfer and [`final_picture_follow_up`] says what a
/// failed final picture falls back to. `gpu` and `carry` are the caller's, as for
/// [`render_accumulation`], so a multi-frame video keeps its calibration and its record that a
/// coordinator refused final pictures.
pub fn render_image_rgba(
    setup: RenderSetup<'_>,
    color_space: ColorSpace,
    remote: &RemoteSelection,
    carry: &mut AccumulationCarry,
    cancel: &AtomicBool,
    report_progress: impl FnMut(ExportProgress),
) -> RenderedImage {
    // A still has a fresh carry, so a sentence is said once per picture; a video keeps its
    // carry, so once per sweep.
    let mut said = std::mem::take(&mut carry.notes_said);
    let image = render_image(
        setup,
        color_space,
        remote,
        carry,
        cancel,
        said_once(&mut said, report_progress),
    );
    carry.notes_said = said;
    image
}

/// [`render_image_rgba`] with every message passed on, also a repeated note.
fn render_image(
    setup: RenderSetup<'_>,
    color_space: ColorSpace,
    remote: &RemoteSelection,
    carry: &mut AccumulationCarry,
    cancel: &AtomicBool,
    mut report_progress: impl FnMut(ExportProgress),
) -> RenderedImage {
    let RenderSetup { scene, params, .. } = setup;
    let selected_scene;
    let scene = if scene.engine == params.engine {
        scene
    } else {
        selected_scene = {
            let mut selected = scene.clone();
            selected.engine = params.engine;
            selected
        };
        &selected_scene
    };
    let params = ExportParams {
        samples_per_pixel: params.engine.target_samples(params.samples_per_pixel),
        ..params
    };
    if let Some(reason) = refusal_before_render(scene, params, carry.taps.sample_offset) {
        return RenderedImage::Failed(reason);
    }
    let setup = RenderSetup {
        scene,
        params,
        ..setup
    };
    if let Some(note) = carry.taps.settle_for_this_build() {
        report_note(&mut report_progress, note.to_owned());
    }
    let worker = remote.worker.as_ref();
    carry.bind_final_picture_worker(worker);
    let planned = planned_transfer(scene, remote, carry);
    if let Some(note) = planned.note {
        report_note(&mut report_progress, note.to_owned());
    }
    match (planned.plan, worker.zip(carry.final_picture_worker.as_ref())) {
        (TransferPlan::FinalPicture, Some((worker, stamp))) => {
            let outcome = final_picture(
                setup,
                color_space,
                (remote, worker, stamp),
                &mut ShareCarry {
                    hybrid_frac: &mut carry.hybrid_frac,
                    ray_gpu: &mut carry.ray_gpu,
                    without_share: &mut carry.without_share,
                },
                cancel,
                &mut report_progress,
            );
            match final_picture_follow_up(outcome, remote.compute_target) {
                FinalPictureFollowUp::Use(rgba) => {
                    return if cancel.load(Ordering::Acquire) {
                        RenderedImage::Cancelled
                    } else {
                        RenderedImage::Rgba(rgba)
                    };
                }
                FinalPictureFollowUp::Cancelled => return RenderedImage::Cancelled,
                FinalPictureFollowUp::Fail(message) => return RenderedImage::Failed(message),
                FinalPictureFollowUp::FallBackToFullData { note, decline } => {
                    if decline == Decline::Session {
                        remember_final_picture_refused(stamp);
                    }
                    carry.final_picture_transfer = carry
                        .final_picture_transfer
                        .after_failure(decline != Decline::Once);
                    report_progress(restarted(params.samples_per_pixel));
                    report_note(&mut report_progress, note);
                }
            }
        }
        (TransferPlan::FullDataRefusedBefore, _) if !carry.final_picture_transfer.noted() => {
            carry.final_picture_transfer = FinalPictureTransferMemory::RefusalNoted;
            report_note(
                &mut report_progress,
                "The coordinator does not support Final Picture Only; using Full Data.".to_owned(),
            );
        }
        _ => {}
    }
    full_data(setup, color_space, remote, carry, cancel, report_progress)
}

/// Why this picture is refused before anything is traced or asked for.
fn refusal_before_render(
    scene: &SceneSnapshot,
    params: ExportParams,
    first_sample: u32,
) -> Option<String> {
    if first_sample
        .checked_add(params.samples_per_pixel)
        .is_none()
    {
        return Some("The requested sample range is too large.".to_owned());
    }
    if params.engine.is_ray() && scene.optical_diagnostics.is_some() {
        return Some(DIAGNOSTICS_NEED_PATH_TRACED.to_owned());
    }
    super::export_ray::refusal(scene)
}

/// The full-data transfer: [`render_accumulation`] then `tonemap_accumulation`.
fn full_data(
    setup: RenderSetup<'_>,
    color_space: ColorSpace,
    remote: &RemoteSelection,
    carry: &mut AccumulationCarry,
    cancel: &AtomicBool,
    report_progress: impl FnMut(ExportProgress),
) -> RenderedImage {
    let params = setup.params;
    match render_accumulation(
        setup,
        remote.compute_target,
        remote.worker.as_ref(),
        carry,
        cancel,
        report_progress,
    ) {
        AccumulationOutcome::Cancelled => RenderedImage::Cancelled,
        AccumulationOutcome::Failed(message) => RenderedImage::Failed(message),
        AccumulationOutcome::Completed(Accumulation {
            accum,
            samples_per_pixel,
            #[cfg(any(test, feature = "adaptive-sampling"))]
            adaptive,
        }) => {
            if cancel.load(Ordering::Acquire) {
                return RenderedImage::Cancelled;
            }
            dump_linear_xyz(params.width, params.height, samples_per_pixel, &accum);
            // An adaptive render's samples per pixel and per-pixel counts (only a build with
            // the `adaptive-sampling` feature, or a unit test build, runs one).
            #[cfg(any(test, feature = "adaptive-sampling"))]
            let counted = adaptive
                .as_ref()
                .map(|stats| (stats.samples_done, stats.counts.as_slice()));
            #[cfg(not(any(test, feature = "adaptive-sampling")))]
            let counted: Option<(u32, &[u32])> = None;
            match counted {
                // Each pixel's mean with its own count; the tone map below divides by the
                // `samples_per_pixel` of 1 an adaptive accumulation carries.
                Some((samples_done, counts)) => carry.taps.publish_counted(
                    LinearImageKind::Final,
                    (params.width, params.height),
                    samples_done,
                    &accum,
                    counts,
                ),
                None => carry.taps.publish(
                    LinearImageKind::Final,
                    (params.width, params.height),
                    samples_per_pixel,
                    &accum,
                ),
            }
            RenderedImage::Rgba(tonemap_accumulation(
                params.width,
                params.height,
                samples_per_pixel,
                &accum,
                color_space,
            ))
        }
    }
}

/// The environment variable naming a file for [`dump_linear_xyz`].
const LINEAR_XYZ_OUT_VAR: &str = "PLEOCHROMA_LINEAR_XYZ_OUT";

/// Color diagnostics: with `PLEOCHROMA_LINEAR_XYZ_OUT` set to a file path, writes the finished
/// full-data accumulation's per-pixel mean XYZ there, before any tone mapping.
///
/// The layout is `b"PXYZ"`, the width and the height as little-endian `u32`, then
/// `width * height` pixels of three little-endian `f32` (X, Y, Z) in row order. It is what
/// [`tonemap_accumulation`] encodes, so a display transform can be studied outside the
/// program on the same data. Nothing is written when the variable is unset, and a failed
/// write is ignored: the export itself never depends on it.
fn dump_linear_xyz(width: u32, height: u32, samples_per_pixel: u32, accum: &[glam::Vec3]) {
    let Some(path) = std::env::var_os(LINEAR_XYZ_OUT_VAR) else {
        return;
    };
    let inv_samples = 1.0 / samples_per_pixel.max(1) as f32;
    let mut bytes = Vec::with_capacity(12 + accum.len() * 12);
    bytes.extend_from_slice(b"PXYZ");
    bytes.extend_from_slice(&width.to_le_bytes());
    bytes.extend_from_slice(&height.to_le_bytes());
    for v in accum {
        for c in [v.x, v.y, v.z] {
            bytes.extend_from_slice(&(c * inv_samples).to_le_bytes());
        }
    }
    let _ = std::fs::write(path, bytes);
}

/// The final-picture transfer: one `FinalImageRequest`, progress from the remote's
/// `PROGRESS` heartbeats plus the coordinator's own forced periodic `PREVIEW` (see
/// `remote::final_image::run_final_image_request`'s doc comment) -- the same thumbnail
/// slot the full-data transfer's `PreviewThrottle` fills, so the export dialog shows a
/// live look either way.
///
/// # The viewer's own contribution
///
/// When [`contribution_allowed`] says yes, this reserves a tail of the sample budget
/// for the viewer's own local lanes ([`planned_viewer_share`]) and forks: one thread traces that
/// tail locally ([`render_local_share`]) while THIS thread dispatches the
/// `FinalImageRequest` for the server's own (smaller) share and uploads the local sum
/// the moment it's ready (`run_final_image_request`'s own `LocalShare` polling). Either
/// way the server tone-maps and returns one finished picture -- no share, a failed one,
/// or the local share simply not finishing in time, only ever costs
/// some fraction of the sample budget being rendered by the remote instead of the
/// viewer, never the export itself.
///
/// A computer whose measured rate leaves it no share is measured again at growing intervals
/// ([`measure_now`]), beside a request that reserves nothing.
fn final_picture(
    setup: RenderSetup<'_>,
    color_space: ColorSpace,
    (remote, worker, stamp): (&RemoteSelection, &WorkerSettings, &FinalPictureStamp),
    kept: &mut ShareCarry<'_>,
    cancel: &AtomicBool,
    report_progress: &mut impl FnMut(ExportProgress),
) -> remote::FinalPictureOutcome {
    let RenderSetup {
        scene,
        pose,
        params,
        ..
    } = setup;
    let (cam_yaw, cam_pitch) = pose;
    let ExportParams {
        width,
        height,
        samples_per_pixel,
        ..
    } = params;
    let state = remote::scene_state_from_snapshot(scene, width, height, cam_yaw, cam_pitch);
    let pixels = width.saturating_mul(height);

    let allowed = contribution_allowed(remote.compute_target, remote.contribute_local);
    let viewer = if allowed {
        planned_viewer_share(stamp, pixels, samples_per_pixel)
    } else {
        0
    };
    let fork = if viewer > 0 {
        *kept.without_share = 0;
        Some(Fork::share(samples_per_pixel, viewer))
    } else {
        let wanted = wants_measuring(stamp, pixels, samples_per_pixel);
        measure_now(allowed, wanted, kept.without_share)
            .then(|| Fork::measurement(samples_per_pixel))
    };

    let Some(fork) = fork else {
        let outcome = picture_of_the_coordinator(
            (worker, state),
            remote.compute_target,
            color_space,
            samples_per_pixel,
            cancel,
            report_progress,
        );
        if picture_lost_light(false, &outcome) {
            report_progress(ExportProgress::LostLight);
        }
        return outcome;
    };

    let outcome = final_picture_with_local_share(
        setup,
        color_space,
        ViewerFork {
            worker,
            stamp,
            state,
            fork,
        },
        kept,
        cancel,
        report_progress,
    );
    if let remote::FinalPictureOutcome::Completed {
        reclaimed_samples, ..
    } = &outcome
        && let Some(note) = reclaimed_note(*reclaimed_samples, viewer)
    {
        report_note(report_progress, note);
    }
    outcome
}

/// The picture without a share of this computer. With Remote Only nothing else can render it,
/// so a failed request is sent again; else Full Data takes the picture over after one.
fn picture_of_the_coordinator(
    (worker, state): (&WorkerSettings, SceneState),
    compute_target: ComputeTarget,
    color_space: ColorSpace,
    samples: u32,
    cancel: &AtomicBool,
    report_progress: &mut impl FnMut(ExportProgress),
) -> remote::FinalPictureOutcome {
    let report = RefCell::new(report_progress);
    let request = |state: SceneState| {
        run_final_image_request(
            worker,
            state,
            samples,
            color_space,
            cancel,
            None,
            |remote_done, local_done, preview| {
                report_combined_progress(
                    &mut **report.borrow_mut(),
                    remote_done,
                    local_done,
                    samples,
                    preview,
                );
            },
        )
    };
    if !matches!(compute_target, ComputeTarget::RemoteOnly) {
        return request(state);
    }
    remote::picture_with_retries(
        || request(state.clone()),
        |note| {
            // The next request starts the picture again from nothing.
            let report_progress = &mut **report.borrow_mut();
            report_progress(restarted(samples));
            report_note(report_progress, note);
        },
        |total| remote::cancellable_pause(cancel, total),
    )
}

/// The progress of a picture that starts again from nothing.
const fn restarted(samples_total: u32) -> ExportProgress {
    ExportProgress::Tracing(TracingTick {
        fraction: 0.0,
        samples_done: 0,
        samples_total,
        preview: None,
    })
}

/// What the cutter reads when the coordinator rendered a part of the reserved samples itself.
/// The count comes from another computer, so it never exceeds what was reserved.
fn reclaimed_note(reclaimed: u32, viewer: u32) -> Option<String> {
    let taken = reclaimed.min(viewer);
    (taken > 0).then(|| {
        format!(
            "The coordinator rendered {taken} of the {viewer} samples reserved for this \
             computer itself."
        )
    })
}

/// Whether this computer renders a share of a final picture ([`ComputeTarget::local_part`]). A map
/// the coordinator cannot get and an unresolved material never come this far.
const fn contribution_allowed(compute_target: ComputeTarget, contribute_local: bool) -> bool {
    matches!(
        compute_target.local_part(ExportTransfer::FinalPicture, contribute_local),
        LocalPart::Share
    )
}

/// Whether this picture measures a computer without a share: the 1st, 2nd, 4th, 8th .. one in a
/// row.
const fn measure_now(allowed: bool, wanted: bool, without: &mut u32) -> bool {
    if !(allowed && wanted) {
        return false;
    }
    *without = without.saturating_add(1);
    without.is_power_of_two()
}

/// What this computer does beside a forked request.
#[derive(Clone, Copy)]
struct Fork {
    /// The samples per pixel the request leaves to this computer; `0` for a measurement.
    reserved: u32,
    /// The first sample the local lanes trace.
    first: u32,
    /// How many samples they trace.
    count: u32,
}

impl Fork {
    /// The reserved tail of `viewer` samples.
    const fn share(samples: u32, viewer: u32) -> Self {
        Self {
            reserved: viewer,
            first: samples - viewer,
            count: viewer,
        }
    }

    /// A few samples that nobody waits for and that go nowhere.
    fn measurement(samples: u32) -> Self {
        Self {
            reserved: 0,
            first: 0,
            count: MEASURED_SAMPLES.min(samples),
        }
    }
}

/// What the forked request adds to the render's own setup: the remote worker, the scene state
/// already built for it (so it is not rebuilt), and what the local lanes do beside it.
struct ViewerFork<'a> {
    worker: &'a WorkerSettings,
    stamp: &'a FinalPictureStamp,
    state: SceneState,
    fork: Fork,
}

/// The viewer's own contribution forks the request: its local lanes trace the reserved tail
/// (`samples_per_pixel - viewer`..`samples_per_pixel`) on a scoped thread while this one
/// dispatches the `FinalImageRequest` for the server's own share, uploading the local
/// sum the moment it's ready. Also records this attempt's measured local/remote rates
/// ([`record_split_rates`]) so the NEXT final-picture export against the same remote
/// starts [`planned_viewer_share`] from a real split instead of the default guess.
///
/// A measurement ([`Fork::measurement`]) goes the same way, but its request reserves nothing
/// and the sum is dropped.
fn final_picture_with_local_share(
    setup: RenderSetup<'_>,
    color_space: ColorSpace,
    fork: ViewerFork<'_>,
    kept: &mut ShareCarry<'_>,
    cancel: &AtomicBool,
    report_progress: &mut impl FnMut(ExportProgress),
) -> remote::FinalPictureOutcome {
    let ViewerFork {
        worker,
        stamp,
        state,
        fork:
            Fork {
                reserved,
                first,
                count,
            },
    } = fork;
    let params = setup.params;
    let pixels = params.width.saturating_mul(params.height);
    let samples_per_pixel = params.samples_per_pixel;
    // The samples the coordinator traces itself.
    let remote_samples = samples_per_pixel - reserved;
    let stop = CancelOnDrop::new();
    let flag = stop.shared();
    let done = AtomicU32::new(0);
    let start = Instant::now();
    let mut share_lost = false;
    let (outcome, failure) = run_contribution(
        stamp,
        (pixels, reserved, samples_per_pixel),
        &done,
        stop,
        || render_local_share(setup, first, count, kept, &flag, &done, &mut share_lost),
        |result| {
            let local_share = LocalShare {
                samples: reserved,
                done: &done,
                result,
                stop: &flag,
            };
            let mut remote_rate: Option<f64> = None;
            let outcome = run_final_image_request(
                worker,
                state,
                samples_per_pixel,
                color_space,
                cancel,
                (reserved > 0).then_some(&local_share),
                |remote_done, local_done, preview| {
                    if remote_rate.is_none() {
                        remote_rate = coordinator_rate(
                            remote_done,
                            remote_samples,
                            samples_per_pixel,
                            start.elapsed(),
                        );
                    }
                    report_combined_progress(
                        report_progress,
                        remote_done,
                        local_done,
                        samples_per_pixel,
                        preview,
                    );
                },
            );
            if let remote::FinalPictureOutcome::Completed {
                reclaimed_samples, ..
            } = &outcome
            {
                remote_rate = coordinator_rate_after(
                    remote_rate,
                    split_rates(stamp, pixels).1,
                    remote_samples
                        .saturating_add(*reclaimed_samples)
                        .min(samples_per_pixel),
                    start.elapsed(),
                );
            }
            (outcome, remote_rate)
        },
        Instant::now,
    );
    // What a measurement traced is in no picture, and no share was promised for it.
    if picture_lost_light(share_lost && reserved > 0, &outcome) {
        report_progress(ExportProgress::LostLight);
    }
    if reserved > 0
        && let Some(note) = share_failure_note(failure.as_deref(), &outcome)
    {
        tracing::warn!("{note}");
        report_note(report_progress, note);
    }
    outcome
}

/// Combines the remote lane's own `PROGRESS`/`PREVIEW`-reported count with a local
/// share's running total into ONE progress tick. `min` covers the very end of a request
/// with a local share in play: the coordinator's own `PROGRESS` only includes the folded-in
/// contribution once it has actually merged, so the raw sum can transiently exceed
/// `samples` right at completion. Reduces to `remote_done` alone whenever there is no local
/// share (`local_done` is always `0` then). `remote_done` comes from another computer and is
/// therefore limited here.
fn report_combined_progress(
    report_progress: &mut impl FnMut(ExportProgress),
    remote_done: u32,
    local_done: u32,
    samples: u32,
    preview: Option<SharedPixelBuffer<Rgba8Pixel>>,
) {
    let done = remote_done
        .min(samples)
        .saturating_add(local_done)
        .min(samples);
    report_progress(ExportProgress::Tracing(TracingTick {
        fraction: done as f32 / samples.max(1) as f32,
        samples_done: done,
        samples_total: samples,
        preview,
    }));
}

/// Surfaces a one-off transfer note through the ordinary progress channel.
fn report_note(report_progress: &mut impl FnMut(ExportProgress), note: String) {
    report_progress(ExportProgress::Note(note));
}

#[cfg(test)]
mod tests;
