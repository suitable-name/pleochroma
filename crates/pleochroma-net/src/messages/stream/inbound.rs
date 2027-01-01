//! How a receiver sorts and refuses a post-handshake [`ClientMessage`] it does not serve.
//!
//! Every variant of [`ClientMessage`] after `Library` exists only with this crate's `render`
//! feature, a flag a dependent crate cannot test in its own `cfg`. The methods here match the
//! enum itself, so they exist in every feature set and the caller needs no wildcard arm:
//!
//! - [`ClientMessage::inbound`] says what a message is: a `CANCEL`, a library request, a `PING`,
//!   a message nobody replies to, or a request with the reply family that answers it;
//! - [`ClientMessage::discard_payload`] consumes the raw frame an `ASSET`, a `CONTRIBUTION` or a
//!   job upload carries, so the stream stays in sync;
//! - [`ClientMessage::refuse`] consumes that frame and answers a request in its own reply
//!   family, naming its `request_id`.

use super::types::ClientMessage;
use crate::{library::LibraryRequest, messages::codec::NetError};
use std::io::{Read, Write};

#[cfg(feature = "render")]
use super::{
    types::{ErrorMsg, StreamEvent},
    wire::write_stream_event,
};
#[cfg(feature = "render")]
use crate::{
    framing::FramingError,
    messages::{
        asset::{AssetError, AssetHeader, MAX_ASSET_LEN, discard_asset_payload},
        contribution::discard_contribution_payload,
        job::{JobRequest, JobResponse, write_job_response},
        pattern::PatternScoreResponse,
        ri_range::RiRangeResponse,
        single_reply::write_single_reply,
        tilt::TiltCurvesResponse,
    },
};

/// The reply envelope that answers a request.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplyFamily {
    /// A run of `StreamEvent`s; a refusal is `StreamEvent::Error`.
    Stream,
    /// One `TiltCurvesResponse`.
    TiltCurves,
    /// One `RiRangeResponse`.
    RiRange,
    /// One `PatternScoreResponse`.
    PatternScore,
    /// One `JobResponse`.
    Job,
}

/// A message that asks for work: its name for a log line, the id it carries and how it is
/// answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RequestKind {
    /// The message's name as the protocol documentation spells it.
    pub name: &'static str,
    /// The `request_id` the request carries (`None` for a job request, which has none).
    pub request_id: Option<u32>,
    /// The envelope of its reply.
    pub family: ReplyFamily,
}

/// What a post-handshake message is, for a receiver that is busy or serves none of the requests.
#[derive(Debug, Clone, Copy)]
pub enum Inbound<'a> {
    /// `CANCEL` for the request with this id.
    Cancel(u32),
    /// A design-library request.
    Library(&'a LibraryRequest),
    /// `PING` with this nonce; answered with `PONG`.
    Ping(u64),
    /// `ASSET`, `CONTRIBUTION` or `ZONING_PAYLOAD`: nobody is owed a reply, but an asset or a
    /// contribution is followed by a payload frame ([`ClientMessage::discard_payload`]).
    Unsolicited,
    /// A request for work.
    Request(RequestKind),
}

#[cfg(feature = "render")]
const fn ask(name: &'static str, request_id: Option<u32>, family: ReplyFamily) -> Inbound<'static> {
    Inbound::Request(RequestKind {
        name,
        request_id,
        family,
    })
}

impl ClientMessage {
    /// Sorts this message; see [`Inbound`].
    #[must_use]
    pub fn inbound(&self) -> Inbound<'_> {
        #[cfg(feature = "render")]
        use ReplyFamily::{Job, PatternScore, RiRange, Stream, TiltCurves};
        match self {
            Self::Cancel(cancel) => Inbound::Cancel(cancel.request_id),
            Self::Library(request) => Inbound::Library(request.as_ref()),
            #[cfg(feature = "render")]
            Self::Ping { nonce } => Inbound::Ping(*nonce),
            #[cfg(feature = "render")]
            Self::Asset(_) | Self::Contribution(_) | Self::ZoningPayload(_) => Inbound::Unsolicited,
            #[cfg(feature = "render")]
            Self::RenderRequest(r) => ask("RenderRequest", Some(r.request_id), Stream),
            #[cfg(feature = "render")]
            Self::TiltCurvesRequest(r) => ask("TiltCurvesRequest", Some(r.request_id), TiltCurves),
            #[cfg(feature = "render")]
            Self::FinalImageRequest(r) => ask("FinalImageRequest", Some(r.request_id), Stream),
            #[cfg(feature = "render")]
            Self::BatchRenderRequest(r) => ask("BatchRenderRequest", Some(r.request_id), Stream),
            #[cfg(feature = "render")]
            Self::Job(_) => ask("Job", None, Job),
            #[cfg(feature = "render")]
            Self::LivePassRequest(r) => ask("LivePassRequest", Some(r.request_id), Stream),
            #[cfg(feature = "render")]
            Self::RiRangeRequest(r) => ask("RiRangeRequest", Some(r.request_id), RiRange),
            #[cfg(feature = "render")]
            Self::PatternScore(r) => ask("PatternScore", Some(r.request_id), PatternScore),
        }
    }

    /// Consumes the raw payload frame this message carries, if it carries one: an `ASSET`, a
    /// `CONTRIBUTION` or a job's `PutAsset`. Any other message has none and nothing is read.
    ///
    /// An asset whose hash or length does not match its header is consumed whole all the same
    /// (it is being thrown away); one over [`crate::messages::MAX_ASSET_LEN`] cannot be skipped
    /// in sync and is an error.
    ///
    /// # Errors
    ///
    /// [`NetError`] when the frame cannot be read in sync.
    #[cfg(feature = "render")]
    pub fn discard_payload<R: Read>(&self, reader: &mut R) -> Result<(), NetError> {
        match self {
            Self::Asset(header) => discard_asset(reader, header),
            Self::Contribution(header) => discard_contribution_payload(reader, header),
            Self::Job(request) => match request.as_ref() {
                JobRequest::PutAsset(header) => discard_asset(reader, header),
                _ => Ok(()),
            },
            _ => Ok(()),
        }
    }

    /// Consumes the raw payload frame this message carries; this feature set has no message
    /// that carries one, so nothing is read.
    ///
    /// # Errors
    ///
    /// Never fails in this feature set.
    #[cfg(not(feature = "render"))]
    pub const fn discard_payload<R: Read>(&self, _reader: &mut R) -> Result<(), NetError> {
        match self {
            Self::Cancel(_) | Self::Library(_) => Ok(()),
        }
    }

    /// Refuses this message with `code` and `message`: consumes its payload frame first, then
    /// answers a request in its own reply family (`StreamEvent::Error`, or the `Error` of its
    /// tilt, RI-range, pattern-score or job response), naming its `request_id`.
    ///
    /// A message nobody is owed a reply for (`CANCEL`, `PING`, a library request, `ASSET`,
    /// `CONTRIBUTION`, `ZONING_PAYLOAD`) is only consumed and gets no reply here.
    ///
    /// # Errors
    ///
    /// [`NetError`] when the payload cannot be read in sync or the reply cannot be written.
    #[cfg(feature = "render")]
    pub fn refuse<S: Read + Write>(
        &self,
        stream: &mut S,
        code: u32,
        message: &str,
    ) -> Result<(), NetError> {
        self.discard_payload(stream)?;
        self.write_refusal(stream, code, message)
    }

    /// The reply half of [`Self::refuse`]: writes the refusal of a request in its own reply
    /// family, naming its `request_id`, and consumes nothing. A message nobody is owed a reply
    /// for gets none.
    ///
    /// For a caller that writes under a deadline of its own and has consumed the payload frame
    /// already ([`Self::discard_payload`]).
    ///
    /// # Errors
    ///
    /// [`NetError`] when the reply cannot be written.
    #[cfg(feature = "render")]
    pub fn write_refusal<W: Write>(
        &self,
        out: &mut W,
        code: u32,
        message: &str,
    ) -> Result<(), NetError> {
        let Inbound::Request(kind) = self.inbound() else {
            return Ok(());
        };
        let error = ErrorMsg {
            code,
            message: message.to_owned(),
            request_id: kind.request_id,
        };
        match kind.family {
            ReplyFamily::Stream => write_stream_event(out, &StreamEvent::Error(error), None),
            ReplyFamily::TiltCurves => write_single_reply(out, &TiltCurvesResponse::Error(error)),
            ReplyFamily::RiRange => write_single_reply(out, &RiRangeResponse::Error(error)),
            ReplyFamily::PatternScore => {
                write_single_reply(out, &PatternScoreResponse::Error(error))
            }
            ReplyFamily::Job => write_job_response(out, &JobResponse::Error(error)),
        }
    }

    /// The reply half of [`Self::refuse`]; this feature set has no request to answer, so nothing
    /// is written.
    ///
    /// # Errors
    ///
    /// Never fails in this feature set.
    #[cfg(not(feature = "render"))]
    pub const fn write_refusal<W: Write>(
        &self,
        _out: &mut W,
        _code: u32,
        _message: &str,
    ) -> Result<(), NetError> {
        Ok(())
    }

    /// Refuses this message; this feature set has no request to answer, so nothing is read or
    /// written.
    ///
    /// # Errors
    ///
    /// Never fails in this feature set.
    #[cfg(not(feature = "render"))]
    pub const fn refuse<S: Read + Write>(
        &self,
        stream: &mut S,
        _code: u32,
        _message: &str,
    ) -> Result<(), NetError> {
        self.discard_payload(stream)
    }
}

/// Consumes the payload frame of an `ASSET` nobody asked for.
#[cfg(feature = "render")]
fn discard_asset<R: Read>(reader: &mut R, header: &AssetHeader) -> Result<(), NetError> {
    match discard_asset_payload(reader, header) {
        Ok(()) | Err(AssetError::HashMismatch | AssetError::LengthMismatch { .. }) => Ok(()),
        Err(AssetError::TooLarge { len }) => Err(NetError::Framing(FramingError::FrameTooLarge {
            len: u64::from(len),
            max: MAX_ASSET_LEN,
        })),
        Err(AssetError::Framing(e)) => Err(NetError::Framing(e)),
    }
}

#[cfg(all(test, feature = "render"))]
mod tests {
    use super::*;
    use crate::messages::{
        Cancel, TiltCurvesRequest, codec::read_control_message, write_asset_message,
        write_job_asset,
    };
    use std::io::Cursor;

    fn tilt(request_id: u32) -> ClientMessage {
        ClientMessage::TiltCurvesRequest(Box::new(TiltCurvesRequest {
            request_id,
            scene: crate::messages::test_scene::scene(8, 8),
            model_version: pleochroma::color::metrics::FIGURE_MODEL_VERSION,
        }))
    }

    #[test]
    fn inbound_names_a_ping_by_its_nonce_and_a_cancel_by_its_id() {
        assert!(matches!(
            ClientMessage::Ping { nonce: 77 }.inbound(),
            Inbound::Ping(77)
        ));
        assert!(matches!(
            ClientMessage::Cancel(Cancel { request_id: 5 }).inbound(),
            Inbound::Cancel(5)
        ));
    }

    #[test]
    fn inbound_gives_a_request_its_id_name_and_reply_family() {
        let Inbound::Request(kind) = tilt(9).inbound() else {
            panic!("a tilt-curves request is a request");
        };
        assert_eq!(kind.request_id, Some(9));
        assert_eq!(kind.name, "TiltCurvesRequest");
        assert_eq!(kind.family, ReplyFamily::TiltCurves);
    }

    /// The refusal of a tilt request is one frame that starts with the
    /// `TiltCurves` tag byte, then the family's error naming the request.
    #[test]
    fn refusing_a_request_answers_in_its_own_reply_family_naming_its_id() {
        use crate::messages::{ReplyFrame, ReplyTag, read_single_reply_frame};
        let mut stream = Cursor::new(Vec::new());
        tilt(12).refuse(&mut stream, 17, "busy").expect("refused");
        let bytes = stream.into_inner();
        assert_eq!(bytes[4], ReplyTag::TiltCurves.byte());
        let ReplyFrame::Reply(response) =
            read_single_reply_frame::<_, TiltCurvesResponse>(&mut Cursor::new(bytes))
                .expect("one reply")
        else {
            panic!("expected a reply, not a stream event");
        };
        match response {
            TiltCurvesResponse::Error(error) => {
                assert_eq!(error.code, 17);
                assert_eq!(error.request_id, Some(12));
                assert_eq!(error.message, "busy");
            }
            other => panic!("expected the tilt envelope's error, got {other:?}"),
        }
    }

    #[test]
    fn refusing_an_asset_consumes_its_payload_frame_and_replies_nothing() {
        let mut wire = Vec::new();
        write_asset_message(&mut wire, b"not wanted").expect("written");
        let mut reader = Cursor::new(wire.clone());
        let message: ClientMessage = read_control_message(&mut reader).expect("the header");
        message
            .refuse(&mut reader, 17, "busy")
            .expect("the payload is consumed");
        assert_eq!(
            reader.position(),
            u64::try_from(wire.len()).expect("small"),
            "the whole payload frame was read"
        );
        assert_eq!(reader.get_ref().len(), wire.len(), "nothing was written");
        assert!(matches!(message.inbound(), Inbound::Unsolicited));
    }

    #[test]
    fn refusing_a_job_upload_consumes_its_payload_and_answers_a_job_error() {
        let mut wire = Vec::new();
        write_job_asset(&mut wire, b"a map").expect("written");
        // The stream holds the request; the reply is appended after its payload frame.
        let mut stream = Cursor::new(wire.clone());
        let message: ClientMessage = read_control_message(&mut stream).expect("the header");
        message.refuse(&mut stream, 17, "busy").expect("refused");
        let tail = &stream.get_ref()[wire.len()..];
        let response =
            crate::messages::read_job_response(&mut Cursor::new(tail)).expect("one reply");
        assert_eq!(tail[4], crate::messages::ReplyTag::Job.byte());
        assert!(matches!(response, JobResponse::Error(error) if error.code == 17));
    }
}
