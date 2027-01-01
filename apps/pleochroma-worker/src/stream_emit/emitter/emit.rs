//! The emission logic itself: building and writing `FRAME`/`PREVIEW`/`PROGRESS`
//! [`StreamEvent`]s from an [`EmitterAccum`]'s state. [`emit_tick`] is one cadence-tick
//! emission, [`emit_final`] is the last emission once tracing finishes, and the
//! remaining functions are the cadence pacing ([`Pacing`], [`effective_cadence_ms`]) and the
//! bare `PROGRESS` heartbeat that [`super::run_stream_loop`] and the wind-down wait write
//! between real ticks.

use super::{
    super::{
        Output, StreamOutcome, StreamSpec, downsample::downsample_preview, tracer::SharedState,
    },
    accum::EmitterAccum,
    display::{DisplayDenoiser, DisplayUpdate},
    final_image::emit_final_image,
    gate::{Ended, FinalGate},
};
use glam::Vec3;
use pleochroma_net::{
    messages::{
        Done, ErrorMsg, FrameHeader, NetError, Preparing, PreviewConfig, PreviewHeader, Progress,
        RenderRequest, Stats, StreamEvent, TransferMode, error_codes,
    },
    radiance,
};
use std::{
    io::Write,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Computes [`Stats::effective_cadence_ms`]: the average wall-clock interval between
/// emissions over `elapsed`, or `0` if fewer than two emissions happened (nothing to
/// average -- see that field's doc comment).
pub(in crate::stream_emit) fn effective_cadence_ms(elapsed: Duration, emission_count: u32) -> u32 {
    if emission_count < 2 {
        0
    } else {
        u32::try_from(elapsed.as_millis() / u128::from(emission_count - 1)).unwrap_or(u32::MAX)
    }
}

/// What `run_stream`'s main loop owes the wire at one instant (see [`Pacing::due`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::stream_emit) enum Due {
    /// The cadence has elapsed since the last tick: a full [`emit_tick`].
    Tick,
    /// No tick is due but the heartbeat interval has elapsed since the last event written.
    Heartbeat,
    /// Neither: recent events already prove liveness.
    Nothing,
}

/// The two clocks of `run_stream`'s main loop. They are separate on purpose: a heartbeat is an
/// event but not a tick, so it must not push the next tick out. With one shared clock a cadence
/// above [`super::super::HEARTBEAT_INTERVAL`] never ticked again after its first tick, because
/// each heartbeat restarted the cadence.
pub(in crate::stream_emit) struct Pacing {
    /// The client's cadence for `FRAME`/`PREVIEW`/`DISPLAY_FRAME` ticks.
    pub(in crate::stream_emit) cadence: Duration,
    /// When the last full tick ran; reset only by a tick.
    pub(in crate::stream_emit) last_tick: Instant,
    /// When the last event of any kind (tick or heartbeat) was written; the heartbeat
    /// interval counts from here, and so does the wind-down heartbeat after a cancel.
    pub(in crate::stream_emit) last_event: Instant,
}

impl Pacing {
    /// Pacing for a loop starting at `now`: the first tick is due at once.
    pub(in crate::stream_emit) fn new(now: Instant, cadence: Duration) -> Self {
        Self {
            cadence,
            last_tick: now.checked_sub(cadence).unwrap_or(now),
            last_event: now,
        }
    }

    /// How long until a tick or a heartbeat is due, counted from `now`: zero when one is due
    /// already. The loop never waits on the socket longer than this, so a poll window cannot
    /// make a tick or a heartbeat late.
    pub(in crate::stream_emit) fn until_due(&self, now: Instant) -> Duration {
        let tick = (self.last_tick + self.cadence).saturating_duration_since(now);
        let beat =
            (self.last_event + super::super::HEARTBEAT_INTERVAL).saturating_duration_since(now);
        tick.min(beat)
    }

    /// What is due at `now`: a tick whenever the cadence has elapsed since the last tick, else a
    /// heartbeat once [`super::super::HEARTBEAT_INTERVAL`] has elapsed since the last event.
    pub(in crate::stream_emit) fn due(&self, now: Instant) -> Due {
        if now.saturating_duration_since(self.last_tick) >= self.cadence {
            Due::Tick
        } else if now.saturating_duration_since(self.last_event) >= super::super::HEARTBEAT_INTERVAL
        {
            Due::Heartbeat
        } else {
            Due::Nothing
        }
    }
}

/// One cadence-tick opportunity in `run_stream`'s main loop: the full [`emit_tick`]
/// when [`Pacing::due`] says so, else the bare heartbeat that caps the gap for a cadence wider
/// than [`super::super::HEARTBEAT_INTERVAL`]. `clock` reads the time (the real clock in
/// production); it is read again after a tick, so the next tick counts from the end of the write.
pub(in crate::stream_emit) fn emit_tick_or_heartbeat<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    state: &Arc<Mutex<SharedState>>,
    emitter_accum: &mut EmitterAccum,
    pacing: &mut Pacing,
    clock: impl Fn() -> Instant,
    emission_count: &mut u32,
) -> Result<(), NetError> {
    match pacing.due(clock()) {
        Due::Tick => {
            emit_tick(stream, request, state, emitter_accum, emission_count)?;
            let now = clock();
            pacing.last_tick = now;
            pacing.last_event = now;
        }
        Due::Heartbeat => {
            emit_progress_heartbeat(stream, request, state, emission_count)?;
            pacing.last_event = clock();
        }
        Due::Nothing => {}
    }
    Ok(())
}

/// Writes a bare `StreamEvent::Progress` -- no `FRAME`/`PREVIEW` -- for
/// the wind-down wait's heartbeat (`wait_for_tracer_until`); see that function's and the
/// emitter module's own doc comments for why.
pub(super) fn emit_progress_heartbeat<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    state: &Arc<Mutex<SharedState>>,
    emission_count: &mut u32,
) -> Result<(), NetError> {
    let samples_done = crate::blocks::lock::lock(state).samples_done;
    let rows_done = rows_done_of(state);
    write_progress(
        stream,
        request.request_id,
        (samples_done, rows_done),
        emission_count,
    )
}

/// The image rows the tracer has finished inside the sub-batch it is on, counted over the whole
/// request (see [`Progress::rows_done`]). Read without the tracer's lock held past the clone of
/// the counter, so a heartbeat never waits on a fold.
pub(super) fn rows_done_of(state: &Arc<Mutex<SharedState>>) -> u64 {
    let rows = Arc::clone(&crate::blocks::lock::lock(state).rows_done);
    rows.rows()
}

/// The heartbeat event of a request: `PREPARING` while the graphics card builds its shader cache
/// (`preparing` is `Some((done, total))`) and the request has traced nothing, else `PROGRESS`.
/// Once samples exist the plain `PROGRESS` always returns.
pub(super) const fn progress_event(
    request_id: u32,
    (samples_done, rows_done): (u32, u64),
    preparing: Option<(u32, u32)>,
) -> StreamEvent {
    match preparing {
        Some((done, total)) if samples_done == 0 => StreamEvent::Preparing(Preparing {
            request_id,
            done,
            total,
        }),
        _ => StreamEvent::Progress(Progress {
            request_id,
            samples_done,
            rows_done,
        }),
    }
}

/// One periodic (cadence-elapsed) emission: `FRAME` (if [`TransferMode::LiveProgressive`]
/// and there's a pending delta), `PREVIEW` (if configured, at least one sample has
/// landed, and it isn't redundant with a `FRAME` this same tick), then `PROGRESS` --
/// always, even under [`TransferMode::FinalOnly`] and before the first sample.
///
/// # The only work done under `state`'s lock is the swap
///
/// `emitter.swap_and_fold(state)` (see [`EmitterAccum`]) is the only place this function
/// touches `state`: it locks just long enough to exchange `pending_delta`'s buffer and
/// read `samples_done`, releasing the lock before folding, encoding, downsampling, or
/// writing anything. This avoids cloning the full-resolution `running_total` while
/// `state` is locked -- a `memcpy` of the whole frame (about 25 MB at 1080p) that would
/// otherwise stand directly between `run_tracer` and the lock it needs after every
/// sub-batch.
///
/// The swap happens unconditionally regardless of [`TransferMode`], since
/// `running_total` must stay current for `PREVIEW` under every mode; whether the
/// swapped-out delta is also written as a `FRAME` is decided separately below.
pub(in crate::stream_emit) fn emit_tick<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    state: &Arc<Mutex<SharedState>>,
    emitter: &mut EmitterAccum,
    emission_count: &mut u32,
) -> Result<(), NetError> {
    let (range, samples_done) = emitter.swap_and_fold(state);

    // "Final picture only" live view: a denoised DISPLAY_FRAME of the whole request so
    // far (never a FRAME or PREVIEW), see `emit_display_tick`.
    if request.stream.transfer_mode == TransferMode::DisplayOnly {
        emit_display_tick(stream, request, emitter, range.is_some(), samples_done)?;
        return write_progress(
            stream,
            request.request_id,
            (samples_done, rows_done_of(state)),
            emission_count,
        );
    }

    // Whether this tick actually wrote a `FRAME` -- consulted below before deciding
    // whether a full-scale `PREVIEW` would be redundant with it. Only
    // `LiveProgressive` ever sends the swapped-out delta as a `FRAME` here;
    // `FinalOnly` still needed the swap to keep `running_total` current, but
    // `emit_final` sends its one and only `FRAME` once tracing completes.
    let frame_sent_this_tick =
        range.is_some() && matches!(request.stream.transfer_mode, TransferMode::LiveProgressive);

    if let Some((first_sample, samples)) = range
        && frame_sent_this_tick
    {
        // Encoded for the connection's measured link; for `Raw` this is a reinterpreted
        // view over `emitter`'s own delta buffer, not a fresh per-tick `Vec<u8>`
        // allocation+copy (see `radiance::as_bytes`).
        let lost = emitter.delta_lost();
        emitter.send_delta(|encoded| {
            let header = FrameHeader::for_encoded_sized(
                request.request_id,
                first_sample,
                samples,
                (request.scene.width, request.scene.height),
                encoded,
            )
            .with_lost(lost);
            pleochroma_net::messages::write_stream_event(
                stream,
                &StreamEvent::Frame(header),
                Some(encoded.bytes),
            )
        })?;
    }

    // Skip the PREVIEW when nothing has been folded in yet: without this check the
    // first tick would write a full-size PREVIEW of pure zeros (~99.5 MB at 4K) for a
    // client about to overwrite it. PROGRESS still goes out unconditionally below.
    //
    // Also skip it when `cfg` is exactly the frame's own full resolution under
    // `LiveProgressive`: a client's `Accumulator` rebuilds the identical image from the
    // `FRAME` deltas it already received, on every tick, whether or not this tick carried
    // a delta of its own. Only applies under `LiveProgressive`; a downscaled `PREVIEW`
    // is never skipped.
    //
    // And skip it when `samples_done` hasn't advanced by [`EmitterAccum::preview_due`]'s
    // 1%-of-budget threshold since the last one this emitter actually wrote: a
    // coordinator job's running total (and so `samples_done`) only changes when a chunk
    // merges, so calling this every cadence tick regardless would otherwise resend a
    // byte-identical `PREVIEW` between merges.
    if let Some(cfg) = request.stream.preview
        && samples_done > 0
        && !full_scale_preview_is_redundant(request, cfg)
        && emitter.preview_due(samples_done, request.samples)
    {
        write_preview(stream, request, cfg, emitter, samples_done)?;
        emitter.record_preview_sent(samples_done);
    }

    write_progress(
        stream,
        request.request_id,
        (samples_done, rows_done_of(state)),
        emission_count,
    )
}

/// Whether a `PREVIEW` of `cfg` would only repeat what the client already holds: a
/// full-resolution preview under [`TransferMode::LiveProgressive`], where the `FRAME`
/// deltas already rebuild exactly that image on the client.
fn full_scale_preview_is_redundant(request: &RenderRequest, cfg: PreviewConfig) -> bool {
    request.stream.transfer_mode == TransferMode::LiveProgressive
        && cfg.width == request.scene.width
        && cfg.height == request.scene.height
}

/// Writes one `PROGRESS` (or `PREPARING`, see [`progress_event`]) and counts it as an emission.
/// `progress` is `(samples_done, rows_done)`.
fn write_progress<S: Write>(
    stream: &mut S,
    request_id: u32,
    progress: (u32, u64),
    emission_count: &mut u32,
) -> Result<(), NetError> {
    let samples_done = progress.0;
    let event = progress_event(request_id, progress, crate::control::renders::preparing());
    pleochroma_net::messages::write_stream_event(stream, &event, None)?;
    // The same value goes to the coordinator status's "rendering now" list (this runs on the
    // connection thread that owns the request's registry entry).
    crate::control::renders::note_progress(samples_done);
    *emission_count += 1;
    Ok(())
}

/// The final emission once the producer has finished (without cancellation, a panic or
/// a failure): the last payload, then `DONE { cancelled: false }`.
///
/// - [`Output::FinalImage`]: the one `FINAL_IMAGE` (see [`super::picture`]);
/// - [`TransferMode::FinalOnly`]: one `FRAME` of the whole request;
/// - [`TransferMode::LiveProgressive`]: whatever's left un-coalesced as a `FRAME`;
/// - [`TransferMode::DisplayOnly`]: the final, denoised `DISPLAY_FRAME`.
///
/// Under `FinalOnly`/`LiveProgressive` with a downscaled preview configured, a last
/// `PREVIEW` of the running total goes out first whenever the last one sent is stale.
///
/// The whole-request sum is the producer's own `final_total` when it left one (a
/// coordinator's deterministic merge), else the emitter's running total. Swaps once more
/// before reading `emitter`'s state: the producer's last chunk(s) may have landed after
/// the last cadence tick's swap but before `finished` was noticed.
///
/// Returns [`StreamOutcome::Failed`] (nothing written, no `DONE`) if the final picture
/// could not be encoded.
///
/// Every kind of final output is converted first and written after `ended` has been asked, once,
/// whether the request ended meanwhile (see [`FinalGate`]): then nothing more is written, not
/// even the `DONE`, and [`StreamOutcome::Completed`] comes back for the run loop to answer the
/// end it found.
pub(in crate::stream_emit) fn emit_final<S: Write>(
    stream: &mut S,
    spec: &StreamSpec<'_>,
    state: &Arc<Mutex<SharedState>>,
    emitter: &mut EmitterAccum,
    (streaming_start, emission_count): (Instant, &mut u32),
    ended: Ended<'_, S>,
) -> Result<StreamOutcome, NetError> {
    let mut gate = FinalGate::new(spec.final_encoder, ended);
    if let Output::FinalImage(color_space) = spec.output {
        return emit_final_image(
            stream,
            spec,
            (state, emitter),
            (streaming_start, emission_count),
            (color_space, &mut gate),
        );
    }
    let request = spec.request;
    let (range, samples_done) = emitter.swap_and_fold(state);
    let (final_total, reclaimed_samples) = take_final_total(state);

    // A producer that promised its own sum (`StreamSpec::final_total_supplied`) and ended
    // without one leaves no picture to send: the emitter kept no total to fall back on.
    if request.stream.transfer_mode == TransferMode::FinalOnly
        && final_total.is_none()
        && emitter.running_total().is_empty()
    {
        return Ok(StreamOutcome::Failed(missing_total(request.request_id)));
    }

    emit_final_payload(
        stream,
        request,
        state,
        emitter,
        (range, samples_done),
        final_total.as_deref(),
        (&mut *emission_count, &mut gate),
    )?;

    // A request without a final payload to write (nothing was left un-sent) is asked here.
    if !gate.may_write(stream)? {
        return Ok(StreamOutcome::Completed);
    }
    write_done(
        stream,
        request,
        streaming_start,
        *emission_count,
        reclaimed_samples,
    )?;
    Ok(StreamOutcome::Completed)
}

/// The sum the producer left for the final emission and the samples it rendered itself for a
/// viewer's late share: taken out of `state`, which keeps neither afterwards.
pub(super) fn take_final_total(state: &Arc<Mutex<SharedState>>) -> (Option<Vec<Vec3>>, u32) {
    let mut guard = crate::blocks::lock::lock(state);
    (guard.final_total.take(), guard.reclaimed_samples)
}

/// The failure of a request that finished without the sum its picture is made from.
pub(super) fn missing_total(request_id: u32) -> ErrorMsg {
    ErrorMsg {
        code: error_codes::TRACE_PANIC,
        message: "internal error: the request finished without its summed radiance".to_string(),
        request_id: Some(request_id),
    }
}

/// A `DisplayOnly` cadence tick's picture (see `super::display`): a denoised picture
/// that finished since the last tick, if any, while the running total is handed to the
/// denoise thread only when no denoise is in flight -- so frames never outpace their
/// own denoising, and this emitter thread never denoises during a tick. Falls back to the
/// plain tone-mapped running average only if the denoise thread is unavailable.
/// Whether a `DISPLAY_FRAME` was written.
fn emit_display_tick<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    emitter: &mut EmitterAccum,
    fresh: bool,
    samples_done: u32,
) -> Result<bool, NetError> {
    let dims = (request.scene.width, request.scene.height);
    let lost = emitter.total_lost();
    match emitter.display_tick(&request.scene, fresh, samples_done) {
        DisplayUpdate::Picture(picture) => super::picture::write_display_rgba(
            stream,
            request.request_id,
            dims,
            (picture.samples, lost),
            &picture.rgba,
            emitter.link(),
        ),
        DisplayUpdate::Plain => super::picture::write_display_frame(
            stream,
            request.request_id,
            dims,
            (samples_done, lost),
            emitter.running_total(),
            emitter.link(),
        ),
        DisplayUpdate::Nothing => Ok(false),
    }
}

enum FinalPayload {
    Preview(PreviewConfig),
    Frame(u32, u32),
}

/// The last payload of a finished request, by [`TransferMode`]: the whole sum as one `FRAME`
/// (`FinalOnly`, from `final_total` when the producer left one, else the running total), the
/// delta still un-sent as a `FRAME` (`LiveProgressive`, when there is one), or the final
/// denoised `DISPLAY_FRAME` (`DisplayOnly`, see [`emit_final_display`]).
fn emit_final_payload<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    state: &Arc<Mutex<SharedState>>,
    emitter: &mut EmitterAccum,
    (range, samples_done): (Option<(u32, u32)>, u32),
    final_total: Option<&[Vec3]>,
    (emission_count, gate): (&mut u32, &mut FinalGate<'_, S>),
) -> Result<(), NetError> {
    if request.stream.transfer_mode == TransferMode::DisplayOnly {
        return emit_final_display(
            stream,
            (request, state),
            (emitter, final_total),
            (emission_count, gate),
        );
    }

    let preview = request
        .stream
        .preview
        .filter(|&cfg| {
            samples_done > 0
                && !full_scale_preview_is_redundant(request, cfg)
                && emitter.preview_stale(samples_done)
        })
        .map(|cfg| (preview_pixels(request, cfg, emitter), cfg));
    let frame = if request.stream.transfer_mode == TransferMode::FinalOnly {
        let total = final_total.unwrap_or_else(|| emitter.running_total());
        Some((
            radiance::as_bytes(total),
            FinalPayload::Frame(request.first_sample, request.samples),
        ))
    } else {
        range.map(|(first, samples)| {
            (
                radiance::as_bytes(emitter.delta()),
                FinalPayload::Frame(first, samples),
            )
        })
    };
    let mut preview_sent = false;
    let total_lost = emitter.total_lost();
    // A `FinalOnly` FRAME holds the whole request, another FRAME only the last delta.
    let frame_lost = if request.stream.transfer_mode == TransferMode::FinalOnly {
        total_lost
    } else {
        emitter.delta_lost()
    };
    let result = emitter.link().send_final_payloads(
        stream,
        preview
            .as_ref()
            .map(|(pixels, cfg)| (radiance::as_bytes(pixels), FinalPayload::Preview(*cfg))),
        frame,
        |stream| gate.may_write(stream),
        |stream, kind, encoded| {
            let event = match kind {
                FinalPayload::Preview(cfg) => StreamEvent::Preview(
                    PreviewHeader::for_encoded(
                        request.request_id,
                        cfg.width,
                        cfg.height,
                        samples_done,
                        encoded,
                    )
                    .with_lost(total_lost),
                ),
                FinalPayload::Frame(first, samples) => StreamEvent::Frame(
                    FrameHeader::for_encoded_sized(
                        request.request_id,
                        first,
                        samples,
                        (request.scene.width, request.scene.height),
                        encoded,
                    )
                    .with_lost(frame_lost),
                ),
            };
            pleochroma_net::messages::write_stream_event(stream, &event, Some(encoded.bytes))?;
            match kind {
                FinalPayload::Preview(_) => preview_sent = true,
                FinalPayload::Frame(..) => *emission_count += 1,
            }
            Ok(())
        },
    );
    if preview_sent {
        emitter.record_preview_sent(samples_done);
    }
    result
}

/// The final `DISPLAY_FRAME`: the whole request's sum (`final_total`, the job's
/// deterministic merge, else the running total) denoised by this request's display
/// denoiser -- waited for, with a `PROGRESS` heartbeat every
/// [`super::super::HEARTBEAT_INTERVAL`] so a slow 4K denoise never looks like a dead
/// server. A denoise of an older sum still in flight is abandoned, not waited for. Falls
/// back to the plain tone-map if the denoise thread is unavailable.
fn emit_final_display<S: Write>(
    stream: &mut S,
    (request, state): (&RenderRequest, &Arc<Mutex<SharedState>>),
    (emitter, final_total): (&mut EmitterAccum, Option<&[Vec3]>),
    (emission_count, gate): (&mut u32, &mut FinalGate<'_, S>),
) -> Result<(), NetError> {
    let mut denoiser = emitter
        .take_display()
        .unwrap_or_else(|| DisplayDenoiser::spawn(&request.scene));
    let dims = (request.scene.width, request.scene.height);
    let lost = emitter.total_lost();
    let total = final_total.unwrap_or_else(|| emitter.running_total());
    let filtered = denoiser.finish(
        request.samples,
        total,
        super::super::HEARTBEAT_INTERVAL,
        || emit_progress_heartbeat(stream, request, state, emission_count),
    )?;
    if !gate.may_write(stream)? {
        return Ok(());
    }
    let written = match filtered {
        Some(rgba) => super::picture::write_display_rgba(
            stream,
            request.request_id,
            dims,
            (request.samples, lost),
            &rgba,
            emitter.link(),
        )?,
        None => super::picture::write_display_frame(
            stream,
            request.request_id,
            dims,
            (request.samples, lost),
            total,
            emitter.link(),
        )?,
    };
    *emission_count += u32::from(written);
    Ok(())
}

/// Writes the completed request's `DONE { cancelled: false }`.
pub(super) fn write_done<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    streaming_start: Instant,
    emission_count: u32,
    reclaimed_samples: u32,
) -> Result<(), NetError> {
    let stats = Stats {
        samples_done: request.samples,
        requested_cadence_ms: request.stream.cadence_ms,
        effective_cadence_ms: effective_cadence_ms(streaming_start.elapsed(), emission_count),
        reclaimed_samples,
    };
    pleochroma_net::messages::write_stream_event(
        stream,
        &StreamEvent::Done(Done {
            request_id: request.request_id,
            cancelled: false,
            stats,
        }),
        None,
    )
}

fn preview_pixels(
    request: &RenderRequest,
    cfg: PreviewConfig,
    emitter: &EmitterAccum,
) -> Vec<Vec3> {
    downsample_preview(
        emitter.running_total(),
        request.scene.width,
        request.scene.height,
        cfg.width,
        cfg.height,
    )
}

/// Downsamples `emitter`'s running total to `cfg` and writes it as a `PREVIEW`, encoded
/// with the connection's negotiated encoding like every `FRAME`.
fn write_preview<S: Write>(
    stream: &mut S,
    request: &RenderRequest,
    cfg: PreviewConfig,
    emitter: &EmitterAccum,
    samples_done: u32,
) -> Result<(), NetError> {
    let preview_buffer = preview_pixels(request, cfg, emitter);
    let lost = emitter.total_lost();
    // `preview_buffer` above is already a fresh allocation (downsampling can't avoid
    // one); a `Raw` encoder hands its bytes to the writer without a second copy.
    emitter.send_other(&preview_buffer, |encoded| {
        let header = PreviewHeader::for_encoded(
            request.request_id,
            cfg.width,
            cfg.height,
            samples_done,
            encoded,
        )
        .with_lost(lost);
        pleochroma_net::messages::write_stream_event(
            stream,
            &StreamEvent::Preview(header),
            Some(encoded.bytes),
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_with_no_samples_hears_preparing_while_the_card_warms_up() {
        let event = progress_event(7, (0, 0), Some((12, 40)));
        assert!(matches!(
            event,
            StreamEvent::Preparing(Preparing {
                request_id: 7,
                done: 12,
                total: 40
            })
        ));
    }

    #[test]
    fn progress_returns_once_samples_exist_or_the_warm_up_ends() {
        assert!(matches!(
            progress_event(7, (3, 5), Some((12, 40))),
            StreamEvent::Progress(Progress {
                request_id: 7,
                samples_done: 3,
                rows_done: 5
            })
        ));
        assert!(matches!(
            progress_event(7, (0, 0), None),
            StreamEvent::Progress(Progress {
                request_id: 7,
                samples_done: 0,
                rows_done: 0
            })
        ));
    }
}
