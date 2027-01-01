//! The one question every final output asks between its conversion and its write: did the
//! request end meanwhile?
//!
//! Converting a finished picture (tone-mapping, denoising, encoding for the wire) takes a while
//! and reads nothing, so a `CANCEL` that arrives during it is found only afterwards. The final
//! `FINAL_IMAGE`, `FRAME` and `DISPLAY_FRAME` all go through [`FinalGate::may_write`] once the
//! picture is ready: a request that ended gets no picture, and the run loop answers the end it
//! found (the cancelled `DONE`).

use super::super::FinalEncoder;
use pleochroma_net::messages::NetError;

/// The run loop's answer to "did the request end meanwhile": `Ok(true)` when the viewer
/// cancelled, pipelined a next request or hung up; `Err` is a transport failure.
pub(in crate::stream_emit) type Ended<'a, S> = &'a mut dyn FnMut(&mut S) -> Result<bool, NetError>;

/// Asks [`Ended`] once, when the first final output is ready, and keeps the answer.
pub(in crate::stream_emit) struct FinalGate<'a, S> {
    encoder: Option<&'a dyn FinalEncoder>,
    ended: Ended<'a, S>,
    answer: Option<bool>,
}

impl<'a, S> FinalGate<'a, S> {
    /// A gate over `ended`; `encoder` (`None` is the program's) is told the conversion is done.
    pub(in crate::stream_emit) fn new(
        encoder: Option<&'a dyn FinalEncoder>,
        ended: Ended<'a, S>,
    ) -> Self {
        Self {
            encoder,
            ended,
            answer: None,
        }
    }

    /// Whether the converted output may be written: `false` once the request ended. The first
    /// call looks at the viewer's messages; later calls repeat its answer.
    ///
    /// # Errors
    ///
    /// [`NetError`] for a transport failure while looking.
    pub(in crate::stream_emit) fn may_write(&mut self, stream: &mut S) -> Result<bool, NetError> {
        if let Some(ended) = self.answer {
            return Ok(!ended);
        }
        if let Some(encoder) = self.encoder {
            encoder.converted();
        }
        let ended = (self.ended)(stream)?;
        self.answer = Some(ended);
        Ok(!ended)
    }
}
