//! Tests of the request loop (`super` is `requests`): zone attachment on a coordinator, the
//! refusals of builds without a feature, and a single request served after a batch.

#[cfg(test)]
mod outcome_tests {
    use super::super::*;
    use pleochroma_net::messages::{StreamEvent, read_stream_event};
    use std::time::Duration;

    /// A peer that takes every byte.
    #[derive(Default)]
    struct Sink(Vec<u8>);

    impl Write for Sink {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.extend_from_slice(buf);
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutWrite for Sink {
        fn set_write_timeout(&mut self, _duration: Option<Duration>) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// A render whose tracer panicked is answered with exactly one `TRACE_PANIC` `ERROR` that
    /// names the request, and the answer is not an error of the connection, so the request loop
    /// reads on. A completed one is answered with nothing.
    ///
    /// Fails when a panicked stream is treated as completed, names another request, or ends the
    /// connection.
    #[test]
    fn a_trace_panic_is_answered_with_one_error_and_the_connection_goes_on() {
        let request = RenderRequest {
            request_id: 31,
            scene: crate::serve::tests::fixtures::tiny_scene(),
            first_sample: 0,
            samples: 1,
            stream: crate::serve::tests::fixtures::final_only(0),
            intent: RequestIntent::Batch,
        };
        let timeouts = crate::serve::ConnectionTimeouts::default();
        let mut peer = Sink::default();

        answer_outcome(&mut peer, StreamOutcome::Completed, &request, &timeouts)
            .expect("nothing to write");
        assert!(peer.0.is_empty(), "a completed stream gets no error");

        answer_outcome(&mut peer, StreamOutcome::TracePanicked, &request, &timeouts)
            .expect("the connection goes on");
        let mut written = peer.0.as_slice();
        let (event, _) = read_stream_event(&mut written).expect("one event");
        let StreamEvent::Error(error) = event else {
            panic!("an ERROR event, got {event:?}");
        };
        assert_eq!(error.code, TRACE_PANIC_CODE);
        assert_eq!(error.request_id, Some(31));
        assert!(written.is_empty(), "exactly one event");
    }
}

#[cfg(test)]
mod zoning_tests {
    use super::super::*;
    use crate::serve::zoning::{ConnectionGuard, stash};
    use pleochroma_net::messages::{BatchReply, StreamEvent, ZoningPayload};

    const fn batch(request_id: u32) -> NextRequest {
        NextRequest::Batch(BatchRenderRequest {
            request_id,
            reply: BatchReply::FinalPng,
            items: Vec::new(),
        })
    }

    fn render(request_id: u32) -> NextRequest {
        NextRequest::Render(RenderRequest {
            request_id,
            scene: crate::serve::tests::fixtures::tiny_scene(),
            first_sample: 0,
            samples: 1,
            stream: crate::serve::tests::fixtures::final_only(0),
            intent: pleochroma_net::messages::RequestIntent::Batch,
        })
    }

    #[test]
    fn a_render_validation_error_ends_at_the_whole_reply_deadline() {
        use crate::test_support::{clock::ManualClock, trickle::TricklePeer};
        use std::time::Duration;
        let _guard = ConnectionGuard::new();
        stash(ZoningPayload {
            request_id: 12,
            materials: Vec::new(),
        });
        let clock = ManualClock::new();
        let start = clock.now();
        let bound = Duration::from_secs(5);
        let replies = crate::serve::ConnectionTimeouts::all(bound)
            .standing_replies()
            .on_clock(&clock);
        let mut peer = TricklePeer::new(&clock, Duration::from_secs(1), Vec::new());
        let error = attach_zoning_on_coordinator(&mut peer, &replies, &mut render(12)).unwrap_err();
        assert!(error.to_string().contains("deadline exceeded"), "{error}");
        assert_eq!(clock.now() - start, bound);
        assert_eq!(peer.taken, 5);
        assert_eq!(peer.write_timeout, Some(bound));
    }

    /// A payload that does not fit the request's scene is answered with `VALIDATION_FAILED`
    /// naming the request, and its stash slot is consumed.
    #[test]
    fn an_unfitting_payload_on_a_coordinator_is_refused_loudly() {
        let _guard = ConnectionGuard::new();
        // No materials at all: `ZoningPayloadError::Empty`.
        stash(ZoningPayload {
            request_id: 12,
            materials: Vec::new(),
        });
        let mut out = Vec::new();
        assert!(
            !attach_zoning_on_coordinator(
                &mut out,
                &crate::serve::ConnectionTimeouts::default().standing_replies(),
                &mut render(12)
            )
            .unwrap()
        );
        let (event, _) =
            pleochroma_net::messages::read_stream_event(&mut std::io::Cursor::new(out)).unwrap();
        let StreamEvent::Error(error) = event else {
            panic!("expected an error, got {event:?}");
        };
        assert_eq!(error.code, VALIDATION_FAILED_CODE);
        assert_eq!(error.request_id, Some(12));
        assert!(error.message.contains("request 12"), "{}", error.message);
        // The payload was consumed: asking again finds nothing and serves the request.
        let mut again = Vec::new();
        assert!(
            attach_zoning_on_coordinator(
                &mut again,
                &crate::serve::ConnectionTimeouts::default().standing_replies(),
                &mut render(12)
            )
            .unwrap()
        );
        assert_eq!(again.len(), 0);
    }

    /// The zones the viewer sent are installed on the scene the coordinator then serves;
    /// nothing is written.
    ///
    /// The scene is per-millimetre, as every zoned scene the app sends is (applying a pattern
    /// switches the material to `PerMm`, zone lengths being millimetres): the fixture's
    /// Diamond is a model-unit material, which the payload check refuses on purpose.
    #[test]
    fn a_coordinator_attaches_the_zones_to_the_scene_it_serves() {
        let _guard = ConnectionGuard::new();
        let mut per_mm = crate::serve::tests::fixtures::tiny_scene();
        per_mm.material.absorption_unit = pleochroma::optics::materials::AbsorptionUnit::PerMm;
        let mut zoned = per_mm.clone();
        zoned.material =
            zoned
                .material
                .with_zoning(pleochroma::optics::zoning::ZonedAbsorption::new(
                    pleochroma::optics::zoning::ZoneAbsorption::per_mm(
                        pleochroma::optics::absorption::AbsorptionTensor::isotropic(vec![]),
                    ),
                ));
        stash(ZoningPayload::for_scene(5, &zoned).unwrap());
        let mut next = render(5);
        if let NextRequest::Render(request) = &mut next {
            request.scene = per_mm;
        }
        let mut out = Vec::new();
        assert!(
            attach_zoning_on_coordinator(
                &mut out,
                &crate::serve::ConnectionTimeouts::default().standing_replies(),
                &mut next
            )
            .unwrap()
        );
        assert_eq!(out, Vec::<u8>::new());
        let NextRequest::Render(request) = next else {
            unreachable!("built as a render request");
        };
        assert_eq!(request.scene.material.zoning, zoned.material.zoning);
    }

    /// A request without a payload, and a batch (served on the own lane, which attaches its
    /// own zones), pass untouched.
    #[test]
    fn a_request_without_a_payload_passes_a_coordinator_untouched() {
        let _guard = ConnectionGuard::new();
        let mut out = Vec::new();
        assert!(
            attach_zoning_on_coordinator(
                &mut out,
                &crate::serve::ConnectionTimeouts::default().standing_replies(),
                &mut render(3)
            )
            .unwrap()
        );
        stash(ZoningPayload {
            request_id: 4,
            materials: Vec::new(),
        });
        assert!(
            attach_zoning_on_coordinator(
                &mut out,
                &crate::serve::ConnectionTimeouts::default().standing_replies(),
                &mut batch(4)
            )
            .unwrap()
        );
        assert_eq!(out.len(), 0);
    }
}

#[cfg(all(test, not(feature = "adaptive-sampling")))]
mod live_pass_refusal_tests {
    use super::super::*;
    use crate::serve::zoning::{ConnectionGuard, stash, take};
    use pleochroma_net::messages::{StreamEvent, ZoningPayload};

    /// A build without the `adaptive-sampling` feature refuses live passes.
    ///
    /// The reply to a `LivePassRequest` is `UNSUPPORTED_REQUEST` (code 5 on the wire) carrying the
    /// request id and naming the missing feature, exactly one frame is written, and the zoning
    /// payload sent ahead for the request is dropped.
    #[test]
    fn a_build_without_adaptive_sampling_refuses_a_live_pass_request_as_unsupported() {
        let _guard = ConnectionGuard::new();
        stash(ZoningPayload {
            request_id: 51,
            materials: Vec::new(),
        });
        let mut out = Vec::new();
        refuse_live_pass_unbuilt(
            &mut out,
            &crate::serve::ConnectionTimeouts::default().standing_replies(),
            51,
        )
        .unwrap();
        let mut frames = std::io::Cursor::new(out);
        let (event, payload) = pleochroma_net::messages::read_stream_event(&mut frames).unwrap();
        let StreamEvent::Error(error) = event else {
            panic!("expected an error, got {event:?}");
        };
        assert_eq!(error.code, error_codes::UNSUPPORTED_REQUEST);
        assert_eq!(error.code, 5, "UNSUPPORTED_REQUEST keeps its wire value");
        assert_eq!(error.request_id, Some(51));
        assert!(
            error.message.contains("adaptive-sampling"),
            "{}",
            error.message
        );
        assert!(error.message.contains("51"), "{}", error.message);
        assert!(payload.is_none());
        assert_eq!(
            usize::try_from(frames.position()).unwrap(),
            frames.get_ref().len(),
            "exactly one frame was written"
        );
        assert!(take(51).is_none(), "the zoning payload is dropped");
    }
}

/// A single request after a batch, and the sorting of every message kind.
#[cfg(test)]
mod serving_tests {
    use super::super::*;
    use crate::serve::{
        tests::fixtures::{final_only, tiny_scene},
        zoning::{ConnectionGuard, take},
    };
    use pleochroma_net::messages::{
        AssetHeader, BatchItem, BatchReply, Cancel, ClientMessage, JobRequest, StreamEvent,
        ZoningPayload,
    };
    use std::io::Cursor;

    /// A scripted connection. `first` is readable at once; `later` only once the batch's
    /// `BATCH_DONE` has been written, so a request sent "after the batch" really arrives while
    /// the session lingers. An exhausted script reads as `WouldBlock` (nothing yet), never as EOF.
    struct GatedWire {
        input: Cursor<Vec<u8>>,
        later: Vec<u8>,
        out: Vec<u8>,
    }

    fn batch_done_written(out: &[u8]) -> bool {
        let mut events = Cursor::new(out);
        while let Ok((event, _)) = pleochroma_net::messages::read_stream_event(&mut events) {
            if matches!(event, StreamEvent::BatchDone(_)) {
                return true;
            }
        }
        false
    }

    impl Read for GatedWire {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            if !self.later.is_empty() && batch_done_written(&self.out) {
                self.input.get_mut().append(&mut self.later);
            }
            match self.input.read(buf)? {
                0 => Err(std::io::ErrorKind::WouldBlock.into()),
                n => Ok(n),
            }
        }
    }

    impl Write for GatedWire {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.out.write(buf)
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutRead for GatedWire {
        fn set_read_timeout(
            &mut self,
            _duration: Option<std::time::Duration>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutWrite for GatedWire {
        fn set_write_timeout(
            &mut self,
            _duration: Option<std::time::Duration>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    /// `classify_message` bounds the payload it discards by a deadline of its own, so its stream
    /// must take a read timeout; an in-memory cursor takes any.
    impl TimeoutRead for Cursor<Vec<u8>> {
        fn set_read_timeout(
            &mut self,
            _duration: Option<std::time::Duration>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    impl TimeoutWrite for Cursor<Vec<u8>> {
        fn set_write_timeout(
            &mut self,
            _duration: Option<std::time::Duration>,
        ) -> std::io::Result<()> {
            Ok(())
        }
    }

    fn render_request(request_id: u32) -> RenderRequest {
        RenderRequest {
            request_id,
            scene: tiny_scene(),
            first_sample: 0,
            samples: 1,
            stream: final_only(0),
            intent: RequestIntent::Batch,
        }
    }

    /// A plain worker with a CPU lane: a batch, its `BATCH_DONE`, then a `RenderRequest` within
    /// the linger is rendered to its `DONE` on the same connection, never refused.
    #[test]
    fn a_single_request_after_a_batch_is_served_not_refused() {
        let mut first = Vec::new();
        let batch = BatchRenderRequest {
            request_id: 1,
            reply: BatchReply::FinalPng,
            items: vec![BatchItem {
                item_id: 0,
                scene: tiny_scene(),
                first_sample: 0,
                samples: 2,
                width: 4,
                height: 4,
            }],
        };
        pleochroma_net::messages::write_message(
            &mut first,
            &ClientMessage::BatchRenderRequest(Box::new(batch)),
        )
        .unwrap();
        let mut later = Vec::new();
        pleochroma_net::messages::write_message(
            &mut later,
            &ClientMessage::RenderRequest(Box::new(render_request(2))),
        )
        .unwrap();
        let mut wire = GatedWire {
            input: Cursor::new(first),
            later,
            out: Vec::new(),
        };
        let gpu = Arc::new(GpuBackend::disabled());
        // A viewer's connection, which always has a library handle (an absent one on a server
        // without a library: `accept`). `db: None` is a joined worker's, whose silent peer is a
        // lost coordinator, an error; a viewer's that sent nothing more is closed cleanly.
        let library = crate::serve::library::LibraryHandle::absent(None);
        let ctx = RequestContext {
            threads: 2,
            gpu: &gpu,
            db: Some(&library),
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
            granted_credits: 8,
            #[cfg(feature = "adaptive-sampling")]
            frames: crate::render_core::live::ConnectionFrames::default(),
        };

        serve_requests(&mut wire, &ctx).unwrap();

        let mut out = Cursor::new(wire.out);
        let mut events = Vec::new();
        while usize::try_from(out.position()).unwrap() < out.get_ref().len() {
            events.push(
                pleochroma_net::messages::read_stream_event(&mut out)
                    .unwrap()
                    .0,
            );
        }
        assert!(
            events
                .iter()
                .any(|e| matches!(e, StreamEvent::BatchDone(done) if done.request_id == 1)),
            "the batch finished"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, StreamEvent::Done(done) if done.request_id == 2)),
            "the single request after it was rendered to DONE"
        );
        assert!(
            !events.iter().any(|e| matches!(e, StreamEvent::Error(_))),
            "nothing was refused: {events:?}"
        );
    }

    /// Requests become the matching [`NextRequest`] and write nothing; a `Ping` is answered, a
    /// zoning payload stashed, a `Cancel` swallowed and an `Asset`'s payload frame consumed.
    ///
    /// The kinds not built here (tilt curves, RI range, pattern score, final image, live pass,
    /// library, contribution) go through the same exhaustive match, which the
    /// compiler keeps in step with `ClientMessage`.
    #[test]
    fn classify_message_sorts_every_message_kind_like_before() {
        let _guard = ConnectionGuard::new();
        let mut stream = Cursor::new(Vec::new());

        let render = ClientMessage::RenderRequest(Box::new(render_request(7)));
        let timeouts = crate::serve::ConnectionTimeouts::default();
        let sorted = classify_message(&mut stream, render, None, &timeouts).unwrap();
        assert!(matches!(sorted, Some(NextRequest::Render(r)) if r.request_id == 7));
        let batch = ClientMessage::BatchRenderRequest(Box::new(BatchRenderRequest {
            request_id: 8,
            reply: BatchReply::FinalPng,
            items: Vec::new(),
        }));
        let sorted = classify_message(&mut stream, batch, None, &timeouts).unwrap();
        assert!(matches!(sorted, Some(NextRequest::Batch(b)) if b.request_id == 8));
        let job = ClientMessage::Job(Box::new(JobRequest::List));
        let sorted = classify_message(&mut stream, job, None, &timeouts).unwrap();
        assert!(matches!(sorted, Some(NextRequest::Job(_))));
        assert_eq!(stream.get_ref().len(), 0, "a request writes nothing");

        let cancel = ClientMessage::Cancel(Cancel { request_id: 9 });
        assert!(
            classify_message(&mut stream, cancel, None, &timeouts)
                .unwrap()
                .is_none()
        );
        assert_eq!(stream.get_ref().len(), 0, "a stray cancel writes nothing");

        let zones = ZoningPayload {
            request_id: 9,
            materials: Vec::new(),
        };
        let message = ClientMessage::ZoningPayload(Box::new(zones));
        assert!(
            classify_message(&mut stream, message, None, &timeouts)
                .unwrap()
                .is_none()
        );
        assert!(
            take(9).is_some(),
            "the zones are stashed for the next request"
        );

        let ping = ClientMessage::Ping { nonce: 5 };
        assert!(
            classify_message(&mut stream, ping, None, &timeouts)
                .unwrap()
                .is_none()
        );
        let (event, _) =
            pleochroma_net::messages::read_stream_event(&mut Cursor::new(stream.get_ref().clone()))
                .unwrap();
        assert_eq!(event, StreamEvent::Pong { nonce: 5 });

        let mut framed = Vec::new();
        pleochroma_net::framing::write_frame(&mut framed, &[1, 2, 3]).unwrap();
        let mut asset_stream = Cursor::new(framed);
        let header = AssetHeader {
            content_hash: [0; 32],
            len: 3,
        };
        let message = ClientMessage::Asset(header);
        assert!(
            classify_message(&mut asset_stream, message, None, &timeouts)
                .unwrap()
                .is_none()
        );
        assert_eq!(
            usize::try_from(asset_stream.position()).unwrap(),
            asset_stream.get_ref().len(),
            "the asset's payload frame was consumed"
        );
    }
}

/// A refused request leaves no zones behind for a later request that reuses its id.
#[cfg(test)]
mod claim_tests {
    use super::super::*;
    use crate::serve::{
        tests::fixtures::{final_only, tiny_scene},
        zoning::{ConnectionGuard, stash, take},
    };
    use pleochroma_net::messages::{ClientMessage, StreamConfig, StreamEvent, ZoningPayload};

    fn render(request_id: u32, stream: StreamConfig) -> ClientMessage {
        ClientMessage::RenderRequest(Box::new(RenderRequest {
            request_id,
            scene: tiny_scene(),
            first_sample: 0,
            samples: 1,
            stream,
            intent: RequestIntent::Batch,
        }))
    }

    fn zones(request_id: u32) -> ClientMessage {
        ClientMessage::ZoningPayload(Box::new(ZoningPayload {
            request_id,
            materials: Vec::new(),
        }))
    }

    /// Serves `script` on a plain worker's viewer connection, whose peer stays connected after
    /// it (so the last request is served to its end), and returns what it wrote.
    fn serve(script: &[ClientMessage], own_lane: bool) -> Vec<StreamEvent> {
        let mut wire = crate::test_support::wire::ScriptedWire::kept_open(script);
        let gpu = Arc::new(GpuBackend::disabled());
        // A viewer's connection has a library handle (an absent one here): its idle peer is
        // closed cleanly, where `db: None` (a joined worker's) would report a lost coordinator.
        let library = crate::serve::library::LibraryHandle::absent(None);
        let ctx = RequestContext {
            threads: 2,
            gpu: &gpu,
            db: Some(&library),
            compute_mode: ComputeMode::OnlyCpu,
            payload_encoding: PayloadEncoding::Raw,
            link: None,
            own_lane,
            session: None,
            assets: None,
            jobs: None,
            viewer: None,
            batch: None,
            timeouts: crate::serve::ConnectionTimeouts::default(),
            granted_credits: 8,
            #[cfg(feature = "adaptive-sampling")]
            frames: crate::render_core::live::ConnectionFrames::default(),
        };
        serve_requests(&mut wire, &ctx).unwrap();
        wire.events()
    }

    /// A claim drops the payload of its id when it goes, and only that one. Fails if the claim
    /// is removed from the loop (a payload for a skipped or refused request would wait for the
    /// next one that reuses the id).
    #[test]
    fn a_claim_discards_its_payload_when_its_turn_ends() {
        let _guard = ConnectionGuard::new();
        stash(ZoningPayload {
            request_id: 9,
            materials: Vec::new(),
        });
        stash(ZoningPayload {
            request_id: 10,
            materials: Vec::new(),
        });
        drop(ZoningClaim(Some(9)));
        drop(ZoningClaim(None));
        assert!(take(9).is_none());
        assert!(take(10).is_some(), "another request's payload stays");
    }

    /// A render refused for want of a lane leaves no zones: a later request with the same id is
    /// served as the unzoned request it is, not refused for a payload it never sent.
    #[test]
    fn a_refused_request_leaves_no_zones_for_a_later_request_with_its_id() {
        let _guard = ConnectionGuard::new();
        let events = serve(&[zones(5), render(5, final_only(0))], false);
        assert!(
            matches!(&events[..], [StreamEvent::Error(e)] if e.code == NO_RENDER_CAPACITY_CODE),
            "{events:?}"
        );
        assert!(take(5).is_none(), "the refused request's zones are gone");
    }

    /// The same for a `DisplayOnly` request a plain worker refuses, followed by a request with the
    /// same id and no payload, which is served to its `DONE`. The payload fits the zoned scene of
    /// the refused request, so the refusal is the display one, not the payload's.
    #[test]
    fn a_display_only_refusal_leaves_no_zones_for_the_request_that_reuses_its_id() {
        let _guard = ConnectionGuard::new();
        let mut display = final_only(0);
        display.transfer_mode = pleochroma_net::messages::TransferMode::DisplayOnly;
        let zoned = pleochroma_net::SceneState {
            material: crate::test_support::zoned_material(),
            ..tiny_scene()
        };
        let payload = ZoningPayload::for_scene(6, &zoned).expect("the scene is zoned");
        let ClientMessage::RenderRequest(mut refused) = render(6, display) else {
            unreachable!("`render` builds a render request");
        };
        refused.scene = zoned;
        let events = serve(
            &[
                ClientMessage::ZoningPayload(Box::new(payload)),
                ClientMessage::RenderRequest(refused),
                render(6, final_only(0)),
            ],
            true,
        );
        let first = events.first();
        assert!(
            matches!(first, Some(StreamEvent::Error(e)) if e.code == error_codes::UNSUPPORTED_REQUEST),
            "the display request is refused as display-only: {events:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, StreamEvent::Done(done) if done.request_id == 6)),
            "the later request was served: {events:?}"
        );
        assert!(take(6).is_none());
    }
}
