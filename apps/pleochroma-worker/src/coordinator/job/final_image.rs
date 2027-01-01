//! A viewer's `FinalImageRequest`: validated, carried through the emitter as an equivalent
//! `FinalOnly` request, and answered with one PNG (see [`serve_final_image`]).

use super::{Ask, ViewerSession, stream_request, write_error};
use crate::{
    assets::HeldAsset,
    stream_emit::{self, Output, TimeoutRead, TimeoutWrite},
    validate,
};
use pleochroma_dispatch::SampleRange;
use pleochroma_net::messages::{
    ErrorMsg, FinalImageRequest, NetError, PreviewConfig, RenderRequest, RequestIntent,
    StreamConfig, TransferMode, error_codes,
};
use std::{
    io::{Read, Write},
    sync::Arc,
};

/// Serves one `FinalImageRequest`.
///
/// The whole range runs as a `Batch` job, then one PNG goes out, tone-mapped for the
/// requested color space with the GUI export's own `tonemap_accumulation`, per the
/// reply sequence in `pleochroma_net::messages::final_image`. `asset` as in
/// [`super::serve_render`].
///
/// # Errors
///
/// [`NetError`] for a transport failure on the viewer connection.
pub fn serve_final_image<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    request: &FinalImageRequest,
    session: &ViewerSession,
    asset: Option<Arc<HeldAsset>>,
) -> Result<Option<RenderRequest>, NetError> {
    let checked = if request.output_matches_scene() {
        validate::validate_request(&request.scene, request.first_sample, request.samples)
    } else {
        Err(format!(
            "FinalImageRequest output {}x{} must equal the scene's {}x{} (the server does not scale the picture)",
            request.width, request.height, request.scene.width, request.scene.height
        ))
    };
    let checked = checked.and_then(|()| {
        if request.viewer_share_valid() {
            Ok(())
        } else {
            Err(format!(
                "FinalImageRequest viewer_samples ({}) must be at most half of samples ({})",
                request.viewer_samples, request.samples
            ))
        }
    });
    if let Err(message) = checked {
        write_error(
            stream,
            ErrorMsg {
                code: if request.scene.engine.is_ray() {
                    error_codes::UNSUPPORTED_REQUEST
                } else {
                    error_codes::VALIDATION_FAILED
                },
                message,
                request_id: Some(request.request_id),
            },
        )?;
        return Ok(None);
    }
    // The viewer's reserved tail, if any: the server plans only `request.server_samples()`
    // of the range, and the job's producer thread waits for this slot to fill once its own
    // lanes finish (see `stream_request` and `producer::run`).
    // `validate_request` above already refused a range whose end overflows, and the
    // reserved tail ends where the whole range ends, so `SampleRange::new` cannot refuse it.
    let slot = request
        .reserved_range()
        .and_then(|(first, samples)| SampleRange::new(first, samples))
        .map(|reserved| {
            Arc::new(stream_emit::ContributionSlot::new(
                reserved,
                request.width,
                request.height,
            ))
        });
    // Carried through the emitter as the equivalent FinalOnly request: PROGRESS on a 1 s
    // cadence, no FRAME; `Output::FinalImage` replaces the final FRAME. A downsampled
    // PREVIEW is always on, unlike a plain `RenderRequest` (whose `preview` is whatever it
    // asked for), because a `FinalImageRequest` has no `StreamConfig` to set one on. Without
    // it a final-picture-only export shows nothing until the whole job completes. See
    // `final_image_preview_config` for the size, and `stream_emit::emitter::emit::emit_tick`
    // for the 1%-of-budget gating that keeps the preview from being resent on every tick
    // between chunk merges.
    let as_render = RenderRequest {
        request_id: request.request_id,
        scene: request.scene.clone(),
        first_sample: request.first_sample,
        samples: request.samples,
        stream: StreamConfig {
            transfer_mode: TransferMode::FinalOnly,
            cadence_ms: 1000,
            preview: Some(final_image_preview_config(request.width, request.height)),
        },
        intent: RequestIntent::Batch,
    };
    let ask = Ask {
        intent: RequestIntent::Batch,
        transfer_mode: TransferMode::FinalOnly,
        pixels: super::producer::scene_pixels(&request.scene),
        samples: request.server_samples(),
        hdr: request.scene.hdr().is_some(),
    };
    let output = Output::FinalImage(request.color_space.into());
    stream_request(
        stream,
        &as_render,
        output,
        ask,
        session,
        asset,
        slot.as_ref(),
    )
}

/// Long-edge cap for a `FinalImageRequest` job's forced `PREVIEW`, matching the GUI's
/// own export-progress thumbnail size (`bridge::export_thread::preview::
/// PREVIEW_MAX_LONG_EDGE` in `pleochroma-cut`) so a server-forced preview never carries
/// more resolution than the client would ever draw.
const FINAL_IMAGE_PREVIEW_MAX_LONG_EDGE: u32 = 360;

/// The downsampled `PREVIEW` size for a `FinalImageRequest` job of `width x height`: the
/// largest size whose long edge is at most [`FINAL_IMAGE_PREVIEW_MAX_LONG_EDGE`], never
/// upsampling a request already smaller than the cap. Mirrors
/// `bridge::export_thread::preview::downsample_preview`'s own scale computation
/// (`pleochroma-cut`), so the two crates agree on what "the GUI's thumbnail size" means
/// without sharing code across the client/server boundary.
#[must_use]
pub(super) fn final_image_preview_config(width: u32, height: u32) -> PreviewConfig {
    let long_edge = width.max(height).max(1);
    // Integer arithmetic, rounded half up: `edge * cap / long_edge` with no float cast. An
    // image already within the cap keeps its size; a scaled edge never exceeds `edge`, so
    // the conversion back to `u32` cannot fail (the fallback is only for the type's sake).
    let scaled = |edge: u32| {
        if long_edge <= FINAL_IMAGE_PREVIEW_MAX_LONG_EDGE {
            return edge.max(1);
        }
        let long = u64::from(long_edge);
        let product = u64::from(edge) * u64::from(FINAL_IMAGE_PREVIEW_MAX_LONG_EDGE);
        u32::try_from((product + long / 2) / long)
            .unwrap_or(edge)
            .max(1)
    };
    PreviewConfig {
        width: scaled(width),
        height: scaled(height),
    }
}
