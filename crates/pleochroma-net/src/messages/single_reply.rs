//! The family tag of a single reply: [`ReplyTag`], [`SingleReply`], [`write_single_reply`],
//! [`decode_single_reply`] and [`read_single_reply_frame`].
//!
//! `TILT_CURVES`, `RI_RANGE`, `PATTERN_SCORE` and the durable jobs answer with ONE reply that is
//! not a [`StreamEvent`] (`TiltCurvesResponse`, `RiRangeResponse`, `PatternScoreResponse`,
//! `JobResponse`). `postcard` is not self-describing, so the bytes of a stream event can also be
//! the bytes of such a reply: `StreamEvent::Progress { request_id: 7, samples_done: 0,
//! rows_done: 0 }` is `[2, 7, 0, 0]`, and so is `TiltCurvesResponse::Error` with code 7, no text
//! and no request id. A stale progress frame of an earlier stream request would read as a failed
//! analysis. Only a tag on the wire can tell the families apart.
//!
//! # Wire format
//!
//! A single reply is one frame: one tag byte ([`ReplyTag`]), then the `postcard` encoding of the
//! reply. The rule of the first byte of a worker-to-viewer frame:
//!
//! - below `0x80`: a [`StreamEvent`] (its variant index as one varint byte; 16 variants today);
//! - `0xA1..=0xA4`: a single reply of the family the tag names;
//! - anything else: not a frame of this protocol.
//!
//! A reader that waits for a reply decides by the tag. A frame of another reply family is
//! [`NetError::WrongReplyFamily`]; a stream event is handed back as [`ReplyFrame::Stream`] so
//! the caller can skip the harmless ones (`CapabilityChanged`, `Pong`) and refuse the rest
//! ([`NetError::StrayStreamEvent`]).
//!
//! The tags exist since protocol 50.

use super::{NetError, StreamEvent, codec::write_control_frame, decode_control_frame};
use crate::framing;
use serde::{Serialize, de::DeserializeOwned};

/// The first byte of a stream event is its variant index; every index is below this bound.
const FIRST_REPLY_TAG_BOUND: u8 = 0x80;

/// The family of a single reply: the first byte of its frame.
#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyTag {
    /// `TiltCurvesResponse`.
    TiltCurves = 0xA1,
    /// `RiRangeResponse`.
    RiRange = 0xA2,
    /// `PatternScoreResponse`.
    PatternScore = 0xA3,
    /// `JobResponse`.
    Job = 0xA4,
}

impl ReplyTag {
    /// Every tag, in byte order.
    pub const ALL: [Self; 4] = [
        Self::TiltCurves,
        Self::RiRange,
        Self::PatternScore,
        Self::Job,
    ];

    /// The tag a frame's first byte names, or `None` for any other byte.
    #[must_use]
    pub const fn from_byte(byte: u8) -> Option<Self> {
        match byte {
            0xA1 => Some(Self::TiltCurves),
            0xA2 => Some(Self::RiRange),
            0xA3 => Some(Self::PatternScore),
            0xA4 => Some(Self::Job),
            _ => None,
        }
    }

    /// The tag as the byte that starts the frame.
    #[must_use]
    pub const fn byte(self) -> u8 {
        self as u8
    }
}

/// A message that is the single reply of one request family and carries that family's tag.
pub trait SingleReply: Serialize + DeserializeOwned {
    /// The tag of this reply's family.
    const TAG: ReplyTag;
}

#[cfg(feature = "render")]
mod impls {
    use super::{ReplyTag, SingleReply};
    use crate::messages::{JobResponse, PatternScoreResponse, RiRangeResponse, TiltCurvesResponse};

    impl SingleReply for TiltCurvesResponse {
        const TAG: ReplyTag = ReplyTag::TiltCurves;
    }
    impl SingleReply for RiRangeResponse {
        const TAG: ReplyTag = ReplyTag::RiRange;
    }
    impl SingleReply for PatternScoreResponse {
        const TAG: ReplyTag = ReplyTag::PatternScore;
    }
    impl SingleReply for JobResponse {
        const TAG: ReplyTag = ReplyTag::Job;
    }
}

/// What a reader that waits for a single reply found in the next frame.
#[derive(Debug)]
pub enum ReplyFrame<T> {
    /// The reply it waits for.
    Reply(T),
    /// A stream event.
    Stream(StreamEvent),
}

impl<T> ReplyFrame<T> {
    /// The reply, or [`NetError::StrayStreamEvent`] for a stream event (of any kind).
    ///
    /// # Errors
    ///
    /// [`NetError::StrayStreamEvent`] when the frame is a stream event.
    pub fn into_reply(self) -> Result<T, NetError> {
        match self {
            Self::Reply(reply) => Ok(reply),
            Self::Stream(event) => Err(stray_stream_event(&event)),
        }
    }
}

/// The error for a stream event that arrived where a single reply was expected.
#[must_use]
pub const fn stray_stream_event(event: &StreamEvent) -> NetError {
    NetError::StrayStreamEvent {
        variant: stream_event_name(event),
    }
}

/// The name of a stream event's variant, for messages.
#[must_use]
pub const fn stream_event_name(event: &StreamEvent) -> &'static str {
    match event {
        StreamEvent::Frame(_) => "Frame",
        StreamEvent::Preview(_) => "Preview",
        StreamEvent::Progress(_) => "Progress",
        StreamEvent::Done(_) => "Done",
        StreamEvent::Error(_) => "Error",
        StreamEvent::Pong { .. } => "Pong",
        StreamEvent::DisplayFrame(_) => "DisplayFrame",
        StreamEvent::FinalImage(_) => "FinalImage",
        StreamEvent::CapabilityChanged { .. } => "CapabilityChanged",
        StreamEvent::NeedAsset { .. } => "NeedAsset",
        StreamEvent::BatchItemProgress(_) => "BatchItemProgress",
        StreamEvent::BatchItemDone(_) => "BatchItemDone",
        StreamEvent::BatchItemFailed(_) => "BatchItemFailed",
        StreamEvent::BatchDone(_) => "BatchDone",
        StreamEvent::LivePass(_) => "LivePass",
        StreamEvent::Preparing(_) => "Preparing",
    }
}

/// The frame body of `reply`: its family tag, then its `postcard` encoding.
pub(crate) fn encode_single_reply<T: SingleReply>(reply: &T) -> Result<Vec<u8>, NetError> {
    let body = postcard::to_allocvec(reply)?;
    let mut bytes = Vec::with_capacity(body.len() + 1);
    bytes.push(T::TAG.byte());
    bytes.extend_from_slice(&body);
    Ok(bytes)
}

/// Writes `reply` as one frame: its family tag, then its `postcard` encoding. Refuses a frame
/// over [`framing::MAX_CONTROL_FRAME_LEN`] before anything is written, as every control reader
/// would refuse it.
///
/// # Errors
///
/// [`NetError::Postcard`] if encoding fails, [`NetError::Framing`] if the frame is over the
/// control bound or writing fails.
pub fn write_single_reply<W: std::io::Write, T: SingleReply>(
    writer: &mut W,
    reply: &T,
) -> Result<(), NetError> {
    write_control_frame(writer, &encode_single_reply(reply)?)
}

/// Decodes the bytes of one frame that should hold a reply of family `T` (see the module doc).
///
/// A first byte equal to `T::TAG` decodes the rest as `T` (bytes left over are an error); the
/// tag of another family is [`NetError::WrongReplyFamily`]; a byte below `0x80` decodes the
/// whole frame as a [`StreamEvent`].
///
/// # Errors
///
/// [`NetError::WrongReplyFamily`], or the codec's decode error for anything else that does not
/// decode (an empty frame, a first byte that is neither a tag nor below `0x80`, trailing bytes).
pub fn decode_single_reply<T: SingleReply>(bytes: &[u8]) -> Result<ReplyFrame<T>, NetError> {
    let Some((&first, rest)) = bytes.split_first() else {
        return Err(postcard::Error::DeserializeUnexpectedEnd.into());
    };
    if first == T::TAG.byte() {
        return decode_control_frame::<T>(rest).map(ReplyFrame::Reply);
    }
    if let Some(got) = ReplyTag::from_byte(first) {
        return Err(NetError::WrongReplyFamily {
            expected: T::TAG,
            got,
        });
    }
    if first < FIRST_REPLY_TAG_BOUND {
        return decode_control_frame::<StreamEvent>(bytes).map(ReplyFrame::Stream);
    }
    Err(postcard::Error::DeserializeBadEnum.into())
}

/// Reads one frame (under [`framing::MAX_CONTROL_FRAME_LEN`]) and decodes it with
/// [`decode_single_reply`].
///
/// # Errors
///
/// [`NetError::Framing`] if reading fails or the frame is over the bound, else as
/// [`decode_single_reply`].
pub fn read_single_reply_frame<R: std::io::Read, T: SingleReply>(
    reader: &mut R,
) -> Result<ReplyFrame<T>, NetError> {
    let bytes = framing::read_frame_bounded(reader, framing::MAX_CONTROL_FRAME_LEN)?;
    decode_single_reply(&bytes)
}

#[cfg(all(test, feature = "render"))]
mod tests {
    use super::*;
    use crate::messages::{
        AxisTiltCurves, BatchDone, BatchItemDoneHeader, BatchItemFailed, BatchItemProgress,
        DisplayEncoding, DisplayFrameHeader, Done, ErrorMsg, FinalImageHeader, FrameHeader,
        JobInfo, JobPhase, JobResponse, LivePassHeader, PatternScoreResponse, PayloadEncoding,
        Preparing, PreviewHeader, Progress, RiRangeResponse, RiRangeResult, Stats,
        TILT_CURVE_POINTS_PER_AXIS, TiltCurvesResponse, TiltCurvesResult,
    };

    const VARIANT_COUNT: usize = 16;

    /// The position of `event`'s variant. The exhaustive match makes a new variant a compile
    /// error here until it is given a sample in [`every_stream_event`].
    const fn variant_position(event: &StreamEvent) -> usize {
        match event {
            StreamEvent::Frame(_) => 0,
            StreamEvent::Preview(_) => 1,
            StreamEvent::Progress(_) => 2,
            StreamEvent::Done(_) => 3,
            StreamEvent::Error(_) => 4,
            StreamEvent::Pong { .. } => 5,
            StreamEvent::DisplayFrame(_) => 6,
            StreamEvent::FinalImage(_) => 7,
            StreamEvent::CapabilityChanged { .. } => 8,
            StreamEvent::NeedAsset { .. } => 9,
            StreamEvent::BatchItemProgress(_) => 10,
            StreamEvent::BatchItemDone(_) => 11,
            StreamEvent::BatchItemFailed(_) => 12,
            StreamEvent::BatchDone(_) => 13,
            StreamEvent::LivePass(_) => 14,
            StreamEvent::Preparing(_) => 15,
        }
    }

    const fn every_stream_event() -> [StreamEvent; VARIANT_COUNT] {
        [
            StreamEvent::Frame(FrameHeader::for_payload_sized(1, 0, 1, (0, 0), &[])),
            StreamEvent::Preview(PreviewHeader {
                request_id: 1,
                width: 1,
                height: 1,
                samples_done: 1,
                payload_len: 0,
                encoding: PayloadEncoding::ShuffleLz4,
                raw_len: 0,
                lost: crate::messages::LostLight::NONE,
            }),
            StreamEvent::Progress(Progress {
                request_id: 7,
                samples_done: 0,
                rows_done: 0,
            }),
            StreamEvent::Done(Done {
                request_id: 1,
                cancelled: false,
                stats: Stats {
                    samples_done: 0,
                    requested_cadence_ms: 0,
                    effective_cadence_ms: 0,
                    reclaimed_samples: 0,
                },
            }),
            StreamEvent::Error(error(7)),
            StreamEvent::Pong { nonce: 1 },
            StreamEvent::DisplayFrame(DisplayFrameHeader {
                request_id: 1,
                samples_done: 0,
                width: 1,
                height: 1,
                encoding: DisplayEncoding::Rgba8,
                payload_len: 0,
                lost: crate::messages::LostLight::NONE,
            }),
            StreamEvent::FinalImage(FinalImageHeader {
                request_id: 1,
                width: 1,
                height: 1,
                samples_done: 0,
                encoding: DisplayEncoding::Png,
                payload_len: 0,
                lost: crate::messages::LostLight::NONE,
            }),
            StreamEvent::CapabilityChanged { render: None },
            StreamEvent::NeedAsset {
                content_hash: [0; 32],
            },
            StreamEvent::BatchItemProgress(BatchItemProgress {
                request_id: 1,
                item_id: 1,
                samples_done: 1,
            }),
            StreamEvent::BatchItemDone(BatchItemDoneHeader {
                request_id: 1,
                item_id: 1,
                samples_done: 1,
                payload_len: 0,
                lost: crate::messages::LostLight::NONE,
            }),
            StreamEvent::BatchItemFailed(BatchItemFailed {
                request_id: 1,
                item_id: 1,
                reason: String::new(),
            }),
            StreamEvent::BatchDone(BatchDone {
                request_id: 1,
                cancelled: false,
            }),
            StreamEvent::LivePass(LivePassHeader {
                request_id: 1,
                first_sample: 0,
                samples: 1,
                live_pixels: 0,
                payload_len: 0,
                lost: crate::messages::LostLight::NONE,
            }),
            StreamEvent::Preparing(Preparing {
                request_id: 1,
                done: 0,
                total: 0,
            }),
        ]
    }

    const fn error(code: u32) -> ErrorMsg {
        ErrorMsg {
            code,
            message: String::new(),
            request_id: None,
        }
    }

    fn axis(base: f32) -> AxisTiltCurves {
        AxisTiltCurves {
            brilliance_pct: vec![base; TILT_CURVE_POINTS_PER_AXIS],
            extinction_pct: vec![base + 1.0; TILT_CURVE_POINTS_PER_AXIS],
            windowing_pct: vec![base + 2.0; TILT_CURVE_POINTS_PER_AXIS],
        }
    }

    fn job_info(phase: JobPhase) -> JobInfo {
        JobInfo {
            job_id: [9; 16],
            phase,
            samples_done: 32,
            samples_total: 64,
            width: 8,
            height: 6,
            label: "Round".to_owned(),
            created_unix: 1_791_302_580,
            finished_unix: None,
            expires_unix: None,
            result_len: None,
            note: String::new(),
        }
    }

    fn tilt_replies() -> Vec<TiltCurvesResponse> {
        vec![
            TiltCurvesResponse::Curves(Box::new(TiltCurvesResult {
                request_id: 7,
                axes: [axis(0.0), axis(10.0), axis(20.0), axis(30.0)],
            })),
            TiltCurvesResponse::Cancelled { request_id: 7 },
            TiltCurvesResponse::Error(error(7)),
        ]
    }

    fn ri_replies() -> Vec<RiRangeResponse> {
        vec![
            RiRangeResponse::Range(RiRangeResult {
                request_id: 7,
                n_low: Some(1.5),
                n_high: None,
                threshold_version: 1,
            }),
            RiRangeResponse::Cancelled { request_id: 7 },
            RiRangeResponse::Error(error(7)),
        ]
    }

    fn pattern_replies() -> Vec<PatternScoreResponse> {
        vec![
            PatternScoreResponse::Scored(Box::new(crate::messages::pattern::tests::sample_result(
                30,
            ))),
            PatternScoreResponse::Cancelled { request_id: 7 },
            PatternScoreResponse::Error(error(7)),
        ]
    }

    fn job_replies() -> Vec<JobResponse> {
        vec![
            JobResponse::Accepted(Box::new(job_info(JobPhase::Queued))),
            JobResponse::NeedAsset {
                content_hash: [5; 32],
            },
            JobResponse::AssetStored {
                content_hash: [6; 32],
            },
            JobResponse::Info(Box::new(job_info(JobPhase::Running))),
            JobResponse::Result(Box::new(job_info(JobPhase::Done))),
            JobResponse::List(vec![job_info(JobPhase::Done)]),
            JobResponse::Deleted { job_id: [8; 16] },
            JobResponse::Error(error(7)),
        ]
    }

    fn round_trip<T: SingleReply + PartialEq + std::fmt::Debug>(reply: &T) {
        let mut wire = Vec::new();
        write_single_reply(&mut wire, reply).unwrap();
        assert_eq!(wire[4], T::TAG.byte(), "the frame body starts with the tag");
        let frame = read_single_reply_frame::<_, T>(&mut std::io::Cursor::new(wire)).unwrap();
        let ReplyFrame::Reply(decoded) = frame else {
            panic!("expected a reply, got {frame:?}");
        };
        assert_eq!(&decoded, reply);
    }

    /// A progress frame of a stream request is a stream event for every single-reply reader,
    /// never a failed analysis. Read as the reply type, `[2, 7, 0, 0]` would be
    /// `Error { code: 7 }`.
    #[test]
    fn a_progress_frame_is_not_a_tilt_curves_error() {
        fn stream_progress<T>(frame: ReplyFrame<T>, progress: &StreamEvent) -> bool {
            match frame {
                ReplyFrame::Stream(event) => event == *progress,
                ReplyFrame::Reply(_) => false,
            }
        }
        let progress = StreamEvent::Progress(Progress {
            request_id: 7,
            samples_done: 0,
            rows_done: 0,
        });
        let bytes = postcard::to_allocvec(&progress).unwrap();
        assert_eq!(bytes, [2, 7, 0, 0]);
        assert_eq!(
            postcard::from_bytes::<TiltCurvesResponse>(&bytes).unwrap(),
            TiltCurvesResponse::Error(error(7)),
            "the collision the tag removes"
        );
        assert!(stream_progress(
            decode_single_reply::<TiltCurvesResponse>(&bytes).unwrap(),
            &progress
        ));
        assert!(stream_progress(
            decode_single_reply::<RiRangeResponse>(&bytes).unwrap(),
            &progress
        ));
        assert!(stream_progress(
            decode_single_reply::<PatternScoreResponse>(&bytes).unwrap(),
            &progress
        ));
        assert!(stream_progress(
            decode_single_reply::<JobResponse>(&bytes).unwrap(),
            &progress
        ));
    }

    /// Every variant of the four reply types is written under its tag and
    /// read back equal.
    #[test]
    fn every_single_reply_round_trips_under_its_tag() {
        tilt_replies().iter().for_each(round_trip);
        ri_replies().iter().for_each(round_trip);
        pattern_replies().iter().for_each(round_trip);
        job_replies().iter().for_each(round_trip);
        assert_eq!(<TiltCurvesResponse as SingleReply>::TAG.byte(), 0xA1);
        assert_eq!(<RiRangeResponse as SingleReply>::TAG.byte(), 0xA2);
        assert_eq!(<PatternScoreResponse as SingleReply>::TAG.byte(), 0xA3);
        assert_eq!(<JobResponse as SingleReply>::TAG.byte(), 0xA4);
    }

    fn tagged_bytes<T: SingleReply>(reply: &T) -> Vec<u8> {
        encode_single_reply(reply).unwrap()
    }

    /// A reply of another family is refused with both tags named, for all
    /// twelve ordered pairs.
    #[test]
    fn a_reply_of_another_family_is_refused() {
        let frames: [(ReplyTag, Vec<u8>); 4] = [
            (
                ReplyTag::TiltCurves,
                tagged_bytes(&TiltCurvesResponse::Cancelled { request_id: 1 }),
            ),
            (
                ReplyTag::RiRange,
                tagged_bytes(&RiRangeResponse::Cancelled { request_id: 1 }),
            ),
            (
                ReplyTag::PatternScore,
                tagged_bytes(&PatternScoreResponse::Cancelled { request_id: 1 }),
            ),
            (ReplyTag::Job, tagged_bytes(&JobResponse::Error(error(1)))),
        ];
        let mut pairs = 0;
        for (got, bytes) in &frames {
            for expected in ReplyTag::ALL {
                if expected == *got {
                    continue;
                }
                let result: Result<(), NetError> = match expected {
                    ReplyTag::TiltCurves => {
                        decode_single_reply::<TiltCurvesResponse>(bytes).map(drop)
                    }
                    ReplyTag::RiRange => decode_single_reply::<RiRangeResponse>(bytes).map(drop),
                    ReplyTag::PatternScore => {
                        decode_single_reply::<PatternScoreResponse>(bytes).map(drop)
                    }
                    ReplyTag::Job => decode_single_reply::<JobResponse>(bytes).map(drop),
                };
                assert!(
                    matches!(
                        result,
                        Err(NetError::WrongReplyFamily { expected: e, got: g })
                            if e == expected && g == *got
                    ),
                    "{expected:?} reader, {got:?} frame"
                );
                pairs += 1;
            }
        }
        assert_eq!(pairs, 12);
    }

    /// The families never overlap. Every stream event encodes with a first
    /// byte below `0x80`, every tag is `0x80` or above, and a first byte that is neither is
    /// refused.
    #[test]
    fn no_stream_event_starts_with_a_reply_tag() {
        let events = every_stream_event();
        let mut previous = None;
        for event in &events {
            let position = variant_position(event);
            assert!(previous < Some(position), "sample order");
            previous = Some(position);
            let bytes = postcard::to_allocvec(event).unwrap();
            assert!(bytes[0] < FIRST_REPLY_TAG_BOUND, "{event:?}");
            assert_eq!(
                usize::from(bytes[0]),
                position,
                "the variant index is byte 0"
            );
            assert!(ReplyTag::from_byte(bytes[0]).is_none());
            assert_ne!(stream_event_name(event).len(), 0, "{event:?}");
        }
        for tag in ReplyTag::ALL {
            assert!(tag.byte() >= FIRST_REPLY_TAG_BOUND);
            assert_eq!(ReplyTag::from_byte(tag.byte()), Some(tag));
        }
        for byte in [0xA0_u8, 0xA5, 0xFF, 0x80] {
            assert!(ReplyTag::from_byte(byte).is_none());
            assert!(matches!(
                decode_single_reply::<TiltCurvesResponse>(&[byte, 0, 0]),
                Err(NetError::Postcard(_))
            ));
        }
        assert!(decode_single_reply::<TiltCurvesResponse>(&[]).is_err());
    }

    /// A reply with bytes after its value is refused, as every frame holds
    /// exactly one message.
    #[test]
    fn a_reply_frame_with_trailing_bytes_is_refused() {
        let mut bytes = tagged_bytes(&TiltCurvesResponse::Cancelled { request_id: 1 });
        bytes.push(0);
        assert!(matches!(
            decode_single_reply::<TiltCurvesResponse>(&bytes),
            Err(NetError::TrailingBytes { extra: 1 })
        ));
    }

    /// `into_reply` turns any stream event into `StrayStreamEvent` naming it.
    #[test]
    fn a_stream_frame_is_a_stray_event_for_into_reply() {
        let frame = ReplyFrame::<TiltCurvesResponse>::Stream(StreamEvent::Preparing(Preparing {
            request_id: 1,
            done: 0,
            total: 0,
        }));
        assert!(matches!(
            frame.into_reply(),
            Err(NetError::StrayStreamEvent {
                variant: "Preparing"
            })
        ));
    }
}
