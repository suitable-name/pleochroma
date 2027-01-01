//! The receive loop of one interactive remote render, and the handling of a capacity change.

use super::{
    FrameUpdate, HdrAsset, MAX_REMOTE_PIXELS, RunError, client_error, net_error, preparing_report,
    read_payload, refusal,
};
use crate::{compute_policy::ComputePolicy, remote::ReplyStream};
use pleochroma::renderer::tonemap::tonemap_to_rgba_with_threads;
use pleochroma_net::{
    client::{self, Accumulator, ApplyOutcome},
    messages::{self, StreamEvent, Welcome},
};
use pleochroma_web_core::{
    display::{DenoiseFrame, Denoiser},
    scene::OwnedScene,
};
use std::time::Duration;

/// Takes a `CAPABILITY_CHANGED` event that arrives during a request into the kept `welcome`,
/// as the desktop's persistent connection does: `render: None` ends the request (the capacity
/// is gone), `render: Some(..)` is build-checked against this build before it is taken, and a
/// refusal ends the request. Any other event is no change.
///
/// # Errors
///
/// [`RunError::Failed`] when the capacity was withdrawn or the build check refuses.
pub(in crate::remote) fn take_capability_change(
    welcome: &mut Welcome,
    event: &StreamEvent,
) -> Result<(), RunError> {
    let StreamEvent::CapabilityChanged { render } = event else {
        return Ok(());
    };
    if render.is_none() {
        return Err("Remote render capacity was withdrawn.".into());
    }
    client::apply_capability_change(welcome, render.as_ref()).map_err(|error| client_error(&error))
}

/// The status hooks of one receive loop.
pub(super) struct Notices<'a> {
    /// Replaces the status report.
    pub(super) report: &'a dyn Fn(String),
    /// The report to return to once samples arrive.
    pub(super) label: &'a str,
    /// The computer's name, as the user gave it.
    pub(super) name: &'a str,
}

/// The longest raw payload the phone reads for one event: a full radiance frame at the
/// pixel budget (12 bytes per pixel) plus header slack.
fn max_payload() -> u32 {
    u32::try_from(MAX_REMOTE_PIXELS * 12 + 65536).unwrap_or(u32::MAX)
}

#[expect(
    clippy::too_many_arguments,
    clippy::too_many_lines,
    reason = "one remote call takes the endpoint, the scene, its lighting map, the sample plan and the cancel and report hooks, and its loop is one state machine over the endpoint's events: every arm shares the last picture, the sample count and the upload flag, so splitting it would only pass them around"
)]
pub(super) fn receive<S: ReplyStream>(
    stream: &mut S,
    welcome: &mut Welcome,
    accumulator: &mut Accumulator,
    scene: &OwnedScene,
    asset: Option<&HdrAsset>,
    target: u32,
    display_only: bool,
    denoise: bool,
    policy: &ComputePolicy,
    cancelled: &dyn Fn() -> bool,
    frame: &dyn Fn(FrameUpdate),
    notices: &Notices<'_>,
) -> Result<(), RunError> {
    let mut last_picture = None;
    let mut last_samples = 0;
    let mut uploaded = false;
    // Whether the status still shows a waiting or preparing sentence.
    let mut notice = true;
    loop {
        stream.expect_within(Duration::from_secs(12));
        let event: StreamEvent =
            messages::read_control_message(stream).map_err(|error| net_error(&error))?;
        if matches!(&event, StreamEvent::Frame(_)) && display_only
            || matches!(&event, StreamEvent::DisplayFrame(_)) && !display_only
        {
            return Err(
                "Endpoint sent an image transfer mode different from the requested mode.".into(),
            );
        }
        if matches!(
            event,
            StreamEvent::Preview(_)
                | StreamEvent::FinalImage(_)
                | StreamEvent::BatchItemDone(_)
                | StreamEvent::BatchItemProgress(_)
                | StreamEvent::BatchItemFailed(_)
                | StreamEvent::BatchDone(_)
        ) {
            return Err("Endpoint sent an output mode not requested by this session.".into());
        }
        // Bound the raw payload before reading/allocating it. The shared accumulator
        // separately validates sample ranges, decoded dimensions and raw radiance size.
        let payload = read_payload(stream, &event, max_payload())?;
        let _permit = policy
            .acquire(cancelled)
            .ok_or_else(|| RunError::Interrupted("Remote session cancelled.".into()))?;
        let applied = accumulator
            .apply_owned(&event, payload)
            .map_err(|error| error.to_string())?;
        if notice
            && (matches!(
                applied,
                ApplyOutcome::FrameSummed { .. }
                    | ApplyOutcome::DisplayFrameReplaced
                    | ApplyOutcome::Done { .. }
            ) || matches!(applied, ApplyOutcome::Progress { samples_done } if samples_done > 0))
        {
            // The first samples arrived: the normal status returns.
            (notices.report)(notices.label.to_owned());
            notice = false;
        }
        match applied {
            ApplyOutcome::FrameSummed { samples_done } => {
                let rgba = tonemap_to_rgba_with_threads(
                    accumulator.buffer(),
                    1.0 / samples_done.max(1) as f32,
                    1,
                );
                last_samples = samples_done;
                last_picture = Some(rgba.clone());
                frame(FrameUpdate {
                    rgba: Some(rgba),
                    samples: samples_done,
                    done: false,
                    denoised: false,
                    lost_light: !accumulator.lost_light().is_none(),
                });
            }
            ApplyOutcome::DisplayFrameReplaced => {
                let picture = accumulator
                    .last_display_frame()
                    .ok_or("Remote display picture is missing.")?;
                if picture.width != scene.width()
                    || picture.height != scene.height()
                    || picture.samples_done > target
                    || picture.samples_done < last_samples
                {
                    return Err("Remote display dimensions or sample count are invalid.".into());
                }
                let rgba = pleochroma_net::display::decode_rgba8_cow(
                    picture.encoding,
                    picture.width,
                    picture.height,
                    &picture.bytes,
                )
                .map_err(|error| error.to_string())?;
                last_samples = picture.samples_done;
                last_picture = Some(rgba.to_vec());
                frame(FrameUpdate {
                    rgba: Some(rgba.into_owned()),
                    samples: last_samples,
                    done: false,
                    denoised: scene.engine().denoises(),
                    lost_light: !accumulator.lost_light().is_none(),
                });
            }
            ApplyOutcome::Progress { samples_done } => {
                if samples_done > target {
                    return Err("Remote progress exceeds the requested sample count.".into());
                }
                frame(FrameUpdate {
                    rgba: None,
                    samples: samples_done,
                    done: false,
                    denoised: false,
                    lost_light: !accumulator.lost_light().is_none(),
                });
            }
            ApplyOutcome::Done { cancelled: stopped } => {
                if stopped || cancelled() {
                    return Err(RunError::Interrupted("Remote rendering cancelled.".into()));
                }
                if last_samples != target || (!display_only && accumulator.samples_done() != target)
                {
                    return Err(
                        "Remote session ended without the complete requested sample count.".into(),
                    );
                }
                if denoise {
                    let rgba = Denoiser::single_thread().denoised_rgba(&DenoiseFrame {
                        guide_key: 1,
                        width: scene.width(),
                        height: scene.height(),
                        camera: scene.camera(),
                        planes: scene.planes(),
                        tools: scene.tools(),
                        n_d: scene.material().dispersion.n_d(),
                        sample_count: accumulator.samples_done(),
                        sum: accumulator.buffer(),
                    });
                    last_picture = Some(rgba);
                }
                frame(FrameUpdate {
                    rgba: last_picture,
                    samples: target,
                    done: true,
                    denoised: scene.engine().denoises()
                        && (denoise || accumulator.last_display_frame().is_some()),
                    lost_light: !accumulator.lost_light().is_none(),
                });
                return Ok(());
            }
            ApplyOutcome::WorkerError => {
                if let StreamEvent::Error(error) = event {
                    return Err(refusal(&error));
                }
            }
            ApplyOutcome::NeedAsset { content_hash } => {
                let asset = asset.ok_or(
                    "Endpoint requested an unadvertised asset; no substituted lighting was sent.",
                )?;
                asset.answer(stream, content_hash, &mut uploaded)?;
            }
            ApplyOutcome::CapabilityChanged => take_capability_change(welcome, &event)?,
            ApplyOutcome::Preparing { done, total } => {
                // Liveness: the deadline was renewed at the top of the loop. The accumulator
                // already dropped other epochs' notices.
                if last_samples == 0 {
                    (notices.report)(preparing_report(notices.name, done, total));
                    notice = true;
                }
            }
            ApplyOutcome::PreviewReplaced
            | ApplyOutcome::FinalImageReceived
            | ApplyOutcome::Pong { .. }
            | ApplyOutcome::StaleDropped => {}
        }
    }
}
