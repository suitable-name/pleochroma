//! Resolving the HDR map a render or final-image request names, before the request is served.
//!
//! [`prepare_hdr`] decides what the request holds while it is served ([`HdrPin`]) or that it is
//! not served at all ([`Prepared`]).

use super::{next_message::NextRequest, render_check::render_refusal, requests::RequestContext};
use crate::{
    assets::{self, Fetched, HdrRoute, HeldAsset},
    stream_emit::{TimeoutRead, TimeoutWrite},
    validate,
};
use pleochroma_net::messages::{NetError, RenderRequest, StreamEvent, TransferMode};
use std::{
    io::{Read, Write},
    sync::Arc,
};

/// What a request holds while it is served: nothing (studio-lit), the decoded
/// map (a plain or joined worker), or the job's [`HeldAsset`] (a coordinator; it also
/// pins the own lane's decoded map, if any).
pub(super) struct HdrPin {
    /// Only held (dropped when the request has been served).
    _map: Option<Arc<pleochroma::renderer::env_map::EnvironmentMap>>,
    /// A coordinator's job asset, handed to the job.
    pub(super) held: Option<Arc<HeldAsset>>,
}

impl HdrPin {
    /// Nothing to hold (studio-lit, or refused elsewhere).
    const NONE: Self = Self {
        _map: None,
        held: None,
    };

    /// A decoded map, pinned.
    const fn map(map: Arc<pleochroma::renderer::env_map::EnvironmentMap>) -> Self {
        Self {
            _map: Some(map),
            held: None,
        }
    }

    /// A coordinator's held asset.
    const fn held(held: Arc<HeldAsset>) -> Self {
        Self {
            _map: None,
            held: Some(held),
        }
    }
}

/// What [`prepare_hdr`] decided for one request.
pub(super) enum Prepared {
    /// Serve the request, holding this pin until it has been served.
    Serve(HdrPin),
    /// Do not serve it (refused, failed or cancelled -- the reply was already sent);
    /// serve this pipelined request next, if any.
    Skip(Option<Box<RenderRequest>>),
    /// The peer closed the connection.
    Closed,
}

/// Resolves the HDR map a render or final-image request names: the
/// policy first ([`assets::hdr_route`]), then [`assets::ensure_environment`] -- or, on a
/// coordinator's viewer connection, [`assets::ensure_held`] through the coordinator's
/// own cache (decoding only for its own lane). A request that fails validation is
/// passed through untouched -- its own path refuses it with the usual
/// `VALIDATION_FAILED`, and no asset is fetched for it.
pub(super) fn prepare_hdr<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    next: &NextRequest,
    ctx: &RequestContext<'_>,
) -> Result<Prepared, NetError> {
    let (request_id, scene, first_sample, samples, cadence_ms, stream_config) = match next {
        // Requests this connection refuses anyway (no own lane; a final picture on a
        // plain worker; a display-only picture on a plain worker) are not worth an asset
        // transfer.
        NextRequest::Render(_) if ctx.session.is_none() && !ctx.own_lane => {
            return Ok(Prepared::Serve(HdrPin::NONE));
        }
        NextRequest::Render(r)
            if ctx.session.is_none() && r.stream.transfer_mode == TransferMode::DisplayOnly =>
        {
            return Ok(Prepared::Serve(HdrPin::NONE));
        }
        NextRequest::FinalImage(_) if ctx.session.is_none() => {
            return Ok(Prepared::Serve(HdrPin::NONE));
        }
        // A batch item naming an HDR map fails by itself (`batch::check_item`); no asset is
        // fetched for a batch (nor for a tilt-curves request).
        // A live pass is studio-lit: one naming an HDR map is refused by its own validation.
        NextRequest::Batch(_)
        | NextRequest::TiltCurves(_)
        | NextRequest::RiRange(_)
        | NextRequest::PatternScore(_)
        | NextRequest::Job(_)
        | NextRequest::LivePass(_) => {
            return Ok(Prepared::Serve(HdrPin::NONE));
        }
        NextRequest::Render(r) => (
            r.request_id,
            &r.scene,
            r.first_sample,
            r.samples,
            r.stream.cadence_ms,
            Some(r.stream),
        ),
        NextRequest::FinalImage(r) => (
            r.request_id,
            &r.scene,
            r.first_sample,
            r.samples,
            1000,
            None,
        ),
    };
    let Some(hdr) = scene.hdr() else {
        return Ok(Prepared::Serve(HdrPin::NONE));
    };
    // The check the request is served under (`serve_one_render`): one that fails it is refused
    // by its own path, so no map is fetched for it.
    let refused = stream_config.map_or_else(
        || validate::validate_request(scene, first_sample, samples).is_err(),
        |mut stream_config| {
            render_refusal(scene, first_sample, samples, &mut stream_config).is_some()
        },
    );
    if refused {
        return Ok(Prepared::Serve(HdrPin::NONE));
    }
    match assets::hdr_route(scene, ctx.assets, ctx.session) {
        HdrRoute::NotHdr => return Ok(Prepared::Serve(HdrPin::NONE)),
        HdrRoute::Refuse(error) => {
            tracing::info!("request {request_id}: {}", error.message);
            ctx.timeouts.standing_replies().write_error(
                stream,
                error.code,
                error.message,
                request_id,
            )?;
            return Ok(Prepared::Skip(None));
        }
        HdrRoute::Serve => {}
    }
    let pending = assets::Pending {
        request_id,
        cadence_ms,
        hdr,
    };
    fetch_hdr(stream, ctx, pending)
}

/// Fetches a validated request's asset and pins it for the coordinator or the local worker.
fn fetch_hdr<S: Read + Write + TimeoutRead + TimeoutWrite>(
    stream: &mut S,
    ctx: &RequestContext<'_>,
    pending: assets::Pending<'_>,
) -> Result<Prepared, NetError> {
    match (ctx.session, ctx.assets) {
        (Some(session), _) => {
            let coordinator = &session.coordinator;
            let Some(cache) = coordinator.assets() else {
                return Ok(Prepared::Serve(HdrPin::NONE)); // `hdr_route` refuses without one
            };
            let decode = coordinator.own().is_some();
            let fetched = assets::ensure_held(stream, cache, pending, decode, &ctx.timeouts)?;
            finish_prepare(
                stream,
                &ctx.timeouts.standing_replies(),
                fetched,
                HdrPin::held,
            )
        }
        (None, Some(cache)) => {
            let fetched = assets::ensure_environment(stream, cache, pending, &ctx.timeouts)?;
            finish_prepare(
                stream,
                &ctx.timeouts.standing_replies(),
                fetched,
                HdrPin::map,
            )
        }
        // `hdr_route` refuses without a cache.
        (None, None) => Ok(Prepared::Serve(HdrPin::NONE)),
    }
}

/// Turns a resolve's outcome into [`Prepared`], writing the error a failed one owes.
fn finish_prepare<S: Write + TimeoutWrite, T>(
    stream: &mut S,
    replies: &crate::serve::ReplyWrites,
    fetched: Fetched<T>,
    pin: impl FnOnce(T) -> HdrPin,
) -> Result<Prepared, NetError> {
    Ok(match fetched {
        Fetched::Ready(value) => Prepared::Serve(pin(value)),
        Fetched::Failed(error) => {
            replies.event(stream, &StreamEvent::Error(error), None)?;
            Prepared::Skip(None)
        }
        Fetched::Superseded(next_request) => Prepared::Skip(next_request),
        Fetched::Closed => Prepared::Closed,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        cli::ComputeMode,
        serve::tests::fixtures::final_only,
        test_support::{hdr_scene, unique_hdr, wire::ScriptedWire},
    };
    use pleochroma::renderer::gpu_backend::GpuBackend;
    use pleochroma_net::messages::{PayloadEncoding, RequestIntent};

    fn request(samples: u32, stream: pleochroma_net::messages::StreamConfig) -> NextRequest {
        NextRequest::Render(RenderRequest {
            request_id: 3,
            scene: hdr_scene(&unique_hdr(8, 4), (8, 4), (4, 4)),
            first_sample: 0,
            samples,
            stream,
            intent: RequestIntent::Batch,
        })
    }

    /// What `prepare_hdr` decides for `next` on a plain worker with a lane and NO asset cache:
    /// a request it would resolve a map for is answered with the cache refusal (`Skip`), one it
    /// does not is passed on (`Serve`) with nothing written.
    fn decide(next: &NextRequest) -> (bool, usize) {
        let gpu = Arc::new(GpuBackend::disabled());
        let ctx = RequestContext {
            threads: 1,
            gpu: &gpu,
            db: None,
            compute_mode: ComputeMode::OnlyCpu,
            payload_encoding: PayloadEncoding::Raw,
            link: None,
            own_lane: true,
            session: None,
            assets: None,
            jobs: None,
            viewer: None,
            batch: None,
            timeouts: crate::serve::ConnectionTimeouts::default(),
            granted_credits: 0,
            #[cfg(feature = "adaptive-sampling")]
            frames: crate::render_core::live::ConnectionFrames::default(),
        };
        let mut wire = ScriptedWire::new(&[]);
        let resolves = matches!(prepare_hdr(&mut wire, next, &ctx), Ok(Prepared::Skip(_)));
        (resolves, wire.out.len())
    }

    /// A servable HDR request reaches the map resolve (here: its refusal for want of a cache).
    /// Fails if the guards below swallow every request.
    #[test]
    fn a_servable_hdr_request_resolves_its_map() {
        let (resolves, written) = decide(&request(1, final_only(0)));
        assert!(resolves);
        assert!(written > 0);
    }

    /// A request `serve_one_render` refuses (no samples; a preview larger than the scene; a
    /// display-only picture on a plain worker) fetches no map and writes nothing here. Fails if
    /// `prepare_hdr` goes back to the sample-range check alone or drops the display-only guard.
    #[test]
    fn a_request_that_is_refused_anyway_fetches_no_map() {
        let mut oversized = final_only(0);
        oversized.preview = Some(pleochroma_net::messages::PreviewConfig {
            width: u32::MAX,
            height: u32::MAX,
        });
        let mut display = final_only(0);
        display.transfer_mode = TransferMode::DisplayOnly;
        for refused in [
            request(0, final_only(0)),
            request(1, oversized),
            request(1, display),
        ] {
            assert_eq!(decide(&refused), (false, 0));
        }
    }
}
