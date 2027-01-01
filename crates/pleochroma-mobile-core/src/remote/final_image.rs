//! The `DisplayOnly` still export: one finished picture asked of a coordinator.
//!
//! A coordinator (not a standalone worker) answers a `FinalImageRequest` with the whole
//! range rendered, averaged and tone-mapped for the chosen color space, as one 8-bit PNG.
//! The phone cannot re-tone-map it (it holds no radiance), so the picture is exactly what
//! the endpoint produced; only the ICC profile of a wide-gamut space is attached here, as
//! the local export does, so the file means the same thing everywhere.

use super::{
    ReplyStream,
    rendering::{
        HdrAsset, Purpose, REQUEST_ID, RunError, Session, check_sample_target, client_error,
        net_error, open_session, read_payload, refusal, take_capability_change,
    },
};
use crate::{
    compute_policy::ComputePolicy, platform::Platform, render::DesignScene,
    settings::RemoteSettings,
};
use pleochroma::{
    color::ColorSpace,
    renderer::{engine::EngineSpec, env_map::EnvironmentMap},
};
use pleochroma_net::{
    client::{self, Accumulator, ApplyOutcome},
    display::decode_rgba8_cow,
    messages::{self, Backend, FinalImageRequest, FinalOutput, StreamEvent, Welcome},
};
use pleochroma_web_core::{render::LOST_LIGHT_WARNING, scene::CustomMaterialSpec};
use std::{sync::Arc, time::Duration};

/// The most bytes of PNG the phone reads: the picture is at most 1,048,576 pixels, so
/// even an incompressible RGBA PNG stays under this.
const MAX_PNG_BYTES: u32 = 4 * 1024 * 1024 + 64 * 1024;

/// A coordinator's optional thumbnail preview: its long edge is at most 360 pixels, so even
/// at 12 uncompressed bytes of radiance per pixel 2 MiB bounds it with room to spare.
const MAX_PREVIEW_BYTES: u32 = 2 * 1024 * 1024;

/// What one finished-picture export asks a coordinator for.
#[derive(Clone, Copy)]
pub struct FinalTarget<'a> {
    /// The platform services (sockets, certificates).
    pub platform: &'a dyn Platform,
    /// The remote endpoint settings.
    pub settings: &'a RemoteSettings,
    /// The scene to render.
    pub spec: &'a DesignScene,
    /// The custom materials the scene uses.
    pub customs: &'a [CustomMaterialSpec],
    /// The engine that renders.
    pub engine: EngineSpec,
    /// The lighting map, when the scene has one.
    pub hdr: Option<&'a Arc<EnvironmentMap>>,
    /// The sample count to render.
    pub samples: u32,
    /// The color space of the finished picture.
    pub color_space: ColorSpace,
}

/// Renders `target` on a coordinator and returns the finished PNG.
///
/// The PNG carries the ICC profile of `target.color_space`; beside it stands whether the
/// picture lost light to failed crystal boundary solves. Blocks; `progress` receives 0.0 to
/// 1.0.
///
/// # Errors
///
/// [`RunError::Interrupted`] when the transport ended or `cancelled` fired,
/// [`RunError::Failed`] when the endpoint is not a coordinator, refuses, or answers with
/// something other than the requested picture.
pub fn run(
    target: &FinalTarget<'_>,
    policy: &ComputePolicy,
    cancelled: &dyn Fn() -> bool,
    progress: &dyn Fn(f32),
) -> Result<(Vec<u8>, bool), RunError> {
    let FinalTarget {
        platform,
        settings,
        spec,
        customs,
        engine,
        hdr,
        samples,
        color_space,
    } = *target;
    check_sample_target(engine, samples)?;
    let Session {
        mut stream,
        mut welcome,
        capability,
        scene,
        asset,
        zoning,
        ..
    } = open_session(
        platform,
        settings,
        spec,
        customs,
        engine,
        hdr,
        Purpose::Final,
        policy,
        cancelled,
    )?;
    if !matches!(capability.backend, Backend::Coordinator { .. }) {
        return Err("Standalone workers cannot deliver a finished picture. Select FullData in Remote settings, or connect to a coordinator.".into());
    }
    let (width, height) = (scene.width, scene.height);
    let request = FinalImageRequest {
        request_id: REQUEST_ID,
        scene,
        first_sample: 0,
        samples,
        width,
        height,
        color_space: color_space.into(),
        output: FinalOutput::PngRgba8,
        viewer_samples: 0,
    };
    let mut accumulator = frame_accumulator(width, height)?;
    accumulator.begin_request(REQUEST_ID);
    client::send_final_image_request_for_peer(&mut stream, &request, zoning)
        .map_err(|error| client_error(&error))?;
    let outcome = receive(
        &mut stream,
        &mut welcome,
        &mut accumulator,
        &ReceiveContext {
            asset: asset.as_ref(),
            samples,
            policy,
            cancelled,
            progress,
        },
    );
    if outcome.is_err() {
        let _cancel = client::send_cancel(&mut stream.tls, REQUEST_ID);
    }
    outcome?;
    finished_picture(
        &accumulator,
        (width, height),
        samples,
        color_space,
        policy,
        cancelled,
    )
}

/// What an export hands on: the PNG, and what to say about light it lost.
pub(crate) fn with_warning((png, lost): (Vec<u8>, bool)) -> (Vec<u8>, Option<String>) {
    (png, lost.then(|| LOST_LIGHT_WARNING.to_owned()))
}

/// The PNG with its ICC profile of the picture `accumulator` received, and whether it lost
/// light.
///
/// # Errors
///
/// [`RunError`] when no picture of the request arrived, it does not decode, or the export was
/// cancelled.
pub(super) fn finished_picture(
    accumulator: &Accumulator,
    (width, height): (u32, u32),
    samples: u32,
    color_space: ColorSpace,
    policy: &ComputePolicy,
    cancelled: &dyn Fn() -> bool,
) -> Result<(Vec<u8>, bool), RunError> {
    let picture = accumulator
        .final_image()
        .ok_or("The endpoint finished without sending the picture.")?;
    if picture.width != width || picture.height != height || picture.samples_done != samples {
        return Err("The finished picture does not match the request.".into());
    }
    let rgba = decode_rgba8_cow(
        picture.encoding,
        picture.width,
        picture.height,
        &picture.bytes,
    )
    .map_err(|error| error.to_string())?;
    let _permit = policy
        .acquire(cancelled)
        .ok_or_else(|| RunError::Interrupted("The export was cancelled.".into()))?;
    let lost_light = !accumulator.lost_light().is_none();
    pleochroma::render_setup::encode_png_with_icc(&rgba, width, height, color_space)
        .map(|png| (png, lost_light))
        .map_err(RunError::Failed)
}

/// The accumulator a worker's frames of `width` x `height` fold into. A frame too large to
/// travel as one wire message cannot be rendered remotely: the caller gets the reason instead of
/// a panic (`Accumulator::new` panics on such a size).
pub(super) fn frame_accumulator(width: u32, height: u32) -> Result<Accumulator, RunError> {
    Accumulator::try_new(width, height).map_err(|error| {
        RunError::Failed(format!(
            "A {width}x{height} picture cannot be rendered remotely: {error}"
        ))
    })
}

/// What one export's receive loop reads but never changes.
pub(super) struct ReceiveContext<'a> {
    /// The lighting map the endpoint may ask for, when the scene has one.
    pub(super) asset: Option<&'a HdrAsset>,
    /// The requested sample count.
    pub(super) samples: u32,
    /// The governed worker's pause and permit policy.
    pub(super) policy: &'a ComputePolicy,
    /// Whether the user cancelled the export.
    pub(super) cancelled: &'a dyn Fn() -> bool,
    /// Receives 0.0 to 1.0.
    pub(super) progress: &'a dyn Fn(f32),
}

pub(super) fn receive<S: ReplyStream>(
    stream: &mut S,
    welcome: &mut Welcome,
    accumulator: &mut Accumulator,
    context: &ReceiveContext<'_>,
) -> Result<(), RunError> {
    let ReceiveContext {
        asset,
        samples,
        policy,
        cancelled,
        progress,
    } = *context;
    let mut uploaded = false;
    let mut received = false;
    loop {
        stream.expect_within(Duration::from_secs(12));
        let event: StreamEvent =
            messages::read_control_message(stream).map_err(|error| net_error(&error))?;
        if matches!(
            event,
            StreamEvent::Frame(_)
                | StreamEvent::DisplayFrame(_)
                | StreamEvent::BatchItemDone(_)
                | StreamEvent::BatchItemProgress(_)
                | StreamEvent::BatchItemFailed(_)
                | StreamEvent::BatchDone(_)
        ) {
            return Err("Endpoint sent an output mode not requested by this export.".into());
        }
        let max = if matches!(event, StreamEvent::FinalImage(_)) {
            MAX_PNG_BYTES
        } else {
            MAX_PREVIEW_BYTES
        };
        let payload = read_payload(stream, &event, max)?;
        let _permit = policy
            .acquire(cancelled)
            .ok_or_else(|| RunError::Interrupted("The export was cancelled.".into()))?;
        match accumulator
            .apply_owned(&event, payload)
            .map_err(|error| error.to_string())?
        {
            ApplyOutcome::Progress { samples_done } => {
                if samples_done > samples {
                    return Err("Remote progress exceeds the requested sample count.".into());
                }
                progress((samples_done as f32 / samples as f32).min(1.0));
            }
            ApplyOutcome::FinalImageReceived => received = true,
            ApplyOutcome::Done { cancelled: stopped } => {
                if stopped || cancelled() {
                    return Err(RunError::Interrupted("The export was cancelled.".into()));
                }
                if !received {
                    return Err("The endpoint finished without sending the picture.".into());
                }
                progress(1.0);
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
            ApplyOutcome::FrameSummed { .. } | ApplyOutcome::DisplayFrameReplaced => {
                return Err("Endpoint sent an output mode not requested by this export.".into());
            }
            // The computer builds its shader cache: liveness only (the deadline above was
            // renewed); the export's own progress stays where it was.
            ApplyOutcome::Preparing { .. }
            | ApplyOutcome::PreviewReplaced
            | ApplyOutcome::Pong { .. }
            | ApplyOutcome::StaleDropped => {}
        }
    }
}

#[cfg(test)]
mod frame_accumulator_tests {
    use super::*;

    /// An 8192 x 8192 export (768 MiB of radiance, more than one wire message holds) is a failed
    /// run naming the size, and a usual size builds.
    #[test]
    fn an_oversized_frame_is_an_error_not_a_panic() {
        match frame_accumulator(8192, 8192) {
            Err(RunError::Failed(message)) => assert!(message.contains("8192x8192"), "{message}"),
            Err(RunError::Interrupted(message)) => panic!("expected a failed run: {message}"),
            Ok(_) => panic!("an oversized frame built"),
        }
        assert!(frame_accumulator(64, 48).is_ok());
    }
}
