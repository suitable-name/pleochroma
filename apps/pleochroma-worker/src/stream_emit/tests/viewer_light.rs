//! A streamed request draws a tilted frame about its camera: the whole way from `run_stream`
//! through the tracer thread to the radiance `FRAME`.

use super::fixtures::decode_payload;
use crate::{
    cli::ComputeMode,
    serve::ConnectionTimeouts,
    stream_emit::{StreamOutcome, TimeoutRead, TimeoutWrite, run_stream},
    test_support::{tilted_scene, trace::assert_lit_about_the_viewer},
};
use pleochroma::{optics::raytracer::LightingPreset, renderer::gpu_backend::GpuBackend};
use pleochroma_net::messages::{
    PayloadEncoding, RenderRequest, RequestIntent, StreamConfig, StreamEvent, TransferMode,
};
use std::{
    io::{Read, Write},
    sync::Arc,
    time::Duration,
};

/// A connection double with nothing to read; everything written is kept.
struct Wire(Vec<u8>);

impl Read for Wire {
    fn read(&mut self, _buf: &mut [u8]) -> std::io::Result<usize> {
        Err(std::io::Error::new(
            std::io::ErrorKind::WouldBlock,
            "nothing pending",
        ))
    }
}

impl Write for Wire {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.0.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutRead for Wire {
    fn set_read_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

impl TimeoutWrite for Wire {
    fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
        Ok(())
    }
}

/// Fails if the streaming tracer lights the frame as fixed to the stone.
#[test]
fn a_streamed_request_is_lit_about_its_camera() {
    let gpu = Arc::new(GpuBackend::disabled());
    for (preset, pitch) in [
        (LightingPreset::IsoHemisphere, 0.9),
        (LightingPreset::IsoHemisphere, 0.72),
        (LightingPreset::Aset, 0.9),
        (LightingPreset::Aset, 0.72),
    ] {
        let mut tilted = tilted_scene(preset);
        tilted.pitch = pitch;
        let request = RenderRequest {
            intent: RequestIntent::Batch,
            request_id: 5,
            scene: tilted,
            first_sample: 0,
            samples: 4,
            stream: StreamConfig {
                transfer_mode: TransferMode::FinalOnly,
                cadence_ms: 100,
                preview: None,
            },
        };
        let mut wire = Wire(Vec::new());
        let (outcome, _) = run_stream(
            &mut wire,
            &request,
            2,
            &gpu,
            ComputeMode::OnlyCpu,
            (PayloadEncoding::Raw, None),
            &ConnectionTimeouts::default(),
        )
        .expect("the stream ends cleanly");
        assert_eq!(outcome, StreamOutcome::Completed);
        let scene = &request.scene;
        let drawn = decode_payload(&wire.0, scene.width, scene.height, |event| {
            matches!(event, StreamEvent::Frame(_))
        });
        assert_lit_about_the_viewer(&drawn, scene, (0, 4), &format!("{preset:?} at {pitch}"));
    }
}
