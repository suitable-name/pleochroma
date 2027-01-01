//! The message a one-shot request becomes on the wire.

use super::{super::stream_io::CoordinatorFrame, OneShotRequest};
use pleochroma_net::messages::{
    FinalImageRequest, FinalOutput, RenderCapability, RenderRequest,
};

/// The message a request becomes on the wire.
pub(super) enum WireRequest {
    Render(Box<RenderRequest>),
    FinalImage(Box<FinalImageRequest>),
}

impl OneShotRequest {
    /// The message for a server of `capability`, and the rule its frames are accepted by.
    pub(super) fn wire(
        &self,
        capability: &RenderCapability,
    ) -> (WireRequest, Option<CoordinatorFrame>) {
        match self {
            Self::Render(request, dispatch) => {
                // `export_stream_config`, not `stream_config`: the one-shot callers are the
                // export's chunk dispatch and the batch preview (the live viewport uses the
                // persistent connection with the live `stream_config`), so the
                // export-specific choices (no preview stream, a larger cadence floor) apply
                // unconditionally here.
                let mut stream = request
                    .worker
                    .export_stream_config(capability.min_cadence_ms);
                let coordinator_frame = dispatch.as_ref().and_then(|_| {
                    CoordinatorFrame::for_render(
                        &capability.backend,
                        &mut stream,
                        request.first_sample,
                        request.samples,
                    )
                });
                let render_request = RenderRequest {
                    request_id: request.request_id,
                    scene: request.scene.as_ref().clone(),
                    first_sample: request.first_sample,
                    samples: request.samples,
                    stream,
                    intent: request.intent,
                };
                (
                    WireRequest::Render(Box::new(render_request)),
                    coordinator_frame,
                )
            }
            Self::FinalImage(request, _) => {
                let final_request = FinalImageRequest {
                    request_id: request.request_id,
                    scene: request.scene.clone(),
                    first_sample: request.first_sample,
                    samples: request.samples,
                    width: request.scene.width,
                    height: request.scene.height,
                    color_space: request.color_space.into(),
                    output: FinalOutput::PngRgba8,
                    viewer_samples: request.viewer_samples,
                };
                (WireRequest::FinalImage(Box::new(final_request)), None)
            }
        }
    }
}
