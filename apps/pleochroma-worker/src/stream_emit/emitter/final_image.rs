//! The last emission of a `FinalImageRequest`: the one `FINAL_IMAGE`, then `DONE`.
//!
//! The picture is converted ([`super::picture::final_rgba`]) before anything is written, and
//! the [`FinalGate`] asks whether the request ended while that took place: a viewer that
//! cancelled during the conversion gets its cancelled `DONE`, never the picture.

use super::{
    super::{StreamOutcome, StreamSpec, Tonemap, tracer::SharedState},
    accum::EmitterAccum,
    emit::{missing_total, take_final_total, write_done},
    gate::FinalGate,
    picture,
};
use pleochroma::color::ColorSpace;
use pleochroma_net::messages::{ErrorMsg, NetError, error_codes};
use std::{
    io::Write,
    sync::{Arc, Mutex},
    time::Instant,
};

/// Writes the `FINAL_IMAGE` of `spec`'s request in `color_space`, then its `DONE`.
///
/// `gate` is asked after the picture is converted and before it is written: when the request
/// ended meanwhile (the viewer cancelled, pipelined a next request or hung up) the call writes
/// nothing and returns [`StreamOutcome::Completed`]; the run loop answers the end it found.
///
/// Returns [`StreamOutcome::Failed`] (nothing written, no `DONE`) when the producer left no sum
/// or the picture cannot be made.
pub(super) fn emit_final_image<S: Write>(
    stream: &mut S,
    spec: &StreamSpec<'_>,
    (state, emitter): (&Arc<Mutex<SharedState>>, &mut EmitterAccum),
    (streaming_start, emission_count): (Instant, &mut u32),
    (color_space, gate): (ColorSpace, &mut FinalGate<'_, S>),
) -> Result<StreamOutcome, NetError> {
    let request = spec.request;
    emitter.swap_and_fold(state);
    let (final_total, reclaimed_samples) = take_final_total(state);
    // A producer that promised its own sum (`StreamSpec::final_total_supplied`) and ended
    // without one leaves no picture to send: the emitter kept no total to fall back on.
    if final_total.is_none() && emitter.running_total().is_empty() {
        return Ok(StreamOutcome::Failed(missing_total(request.request_id)));
    }
    let total = final_total
        .as_deref()
        .unwrap_or_else(|| emitter.running_total());
    let dims = (request.scene.width, request.scene.height);
    let rgba = match picture::final_rgba(
        spec.final_encoder,
        dims,
        request.samples,
        total,
        color_space,
    ) {
        Ok(rgba) => rgba,
        Err(message) => return Ok(StreamOutcome::Failed(not_made(request.request_id, message))),
    };
    let png = spec.final_encoder.unwrap_or(&Tonemap).png(dims, &rgba);
    drop(rgba);
    // The gate remembers its first answer. Ask only once the PNG is ready.
    if !gate.may_write(stream)? {
        return Ok(StreamOutcome::Completed);
    }
    let png = match png {
        Ok(bytes) => bytes,
        Err(error) => {
            return Ok(StreamOutcome::Failed(not_made(
                request.request_id,
                format!("could not encode the finished picture: {error}"),
            )));
        }
    };
    picture::write_final_image(
        stream,
        request.request_id,
        dims,
        (request.samples, emitter.total_lost()),
        &png,
        emitter.link(),
    )?;
    *emission_count += 1;
    write_done(
        stream,
        request,
        streaming_start,
        *emission_count,
        reclaimed_samples,
    )?;
    Ok(StreamOutcome::Completed)
}

/// The failure of a picture that could not be made in the form asked for: not a tracer panic
/// (that code means the trace itself died).
const fn not_made(request_id: u32, message: String) -> ErrorMsg {
    ErrorMsg {
        code: error_codes::UNSUPPORTED_REQUEST,
        message,
        request_id: Some(request_id),
    }
}
