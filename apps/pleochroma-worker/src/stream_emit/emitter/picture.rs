//! The 8-bit picture events: `DISPLAY_FRAME` for a `TransferMode::DisplayOnly` request
//! and `FINAL_IMAGE` for a `FinalImageRequest`.
//!
//! A `FINAL_IMAGE` tone-maps the float sum with [`tonemap_accumulation`], the same final
//! 8-bit conversion the GUI export uses, so the PNG matches what the viewer writes from
//! the same sum.
//!
//! A `DISPLAY_FRAME` is the live-view picture of the merged sum: averaged, À-Trous
//! denoised with guides from a primary-ray prepass, and tone-mapped
//! (`pleochroma::renderer::frame_denoise`). `super::display` makes it off the emitter
//! thread, and [`write_display_rgba`] writes it. [`write_display_frame`] is the plain
//! tone-mapped running average (the picture with denoising off). It is used only when the
//! denoise thread could not run.

use super::super::{FinalEncoder, Tonemap};
use glam::Vec3;
use pleochroma::{color::ColorSpace, renderer::tonemap::tonemap_accumulation};
use pleochroma_net::messages::{
    DisplayEncoding, DisplayFrameHeader, FinalImageHeader, LostLight, NetError, StreamEvent,
    adaptive::PeerLink,
};
use std::io::Write;

/// Writes one `DISPLAY_FRAME`: `sum` (`samples_done` samples) tone-mapped for sRGB (the
/// live view's color space) WITHOUT denoising -- the fallback when the display denoiser
/// is unavailable. Nothing is written for an empty sum.
pub(super) fn write_display_frame<S: Write>(
    stream: &mut S,
    request_id: u32,
    (width, height): (u32, u32),
    (samples_done, lost): (u32, LostLight),
    sum: &[Vec3],
    link: &PeerLink,
) -> Result<bool, NetError> {
    if samples_done == 0 || sum.len() != width as usize * height as usize {
        return Ok(false);
    }
    let rgba = tonemap_accumulation(width, height, samples_done, sum, ColorSpace::Srgb);
    write_display_rgba(
        stream,
        request_id,
        (width, height),
        (samples_done, lost),
        &rgba,
        link,
    )
}

/// Writes one `DISPLAY_FRAME` carrying `rgba` (a finished `width x height` picture of
/// `samples_done` samples), encoded by `link` for the connection's measured speed (PNG or
/// raw RGBA8). `Ok(false)` (logged, nothing written) if the encoder refuses it.
pub(super) fn write_display_rgba<S: Write>(
    stream: &mut S,
    request_id: u32,
    (width, height): (u32, u32),
    (samples_done, lost): (u32, LostLight),
    rgba: &[u8],
    link: &PeerLink,
) -> Result<bool, NetError> {
    link.send_display((width, height), rgba, false, |encoding, payload| {
        let header = DisplayFrameHeader {
            request_id,
            samples_done,
            width,
            height,
            encoding,
            payload_len: u32::try_from(payload.len()).expect("a display frame payload fits u32"),
            lost,
        };
        pleochroma_net::messages::write_stream_event(
            stream,
            &StreamEvent::DisplayFrame(header),
            Some(payload),
        )
    })
}

/// The message of a `FINAL_IMAGE` that cannot be made.
fn refused((width, height): (u32, u32)) -> String {
    format!("could not encode the finished {width}x{height} picture")
}

/// The RGBA8 picture of a finished request: `sum` (`samples` samples) through `encoder`
/// (`None` is [`Tonemap`], the GUI export's own conversion) for `color_space`.
///
/// # Errors
///
/// The message for the stream error when there is nothing to convert: no samples, or a sum that
/// is not `width * height` long.
pub(super) fn final_rgba(
    encoder: Option<&dyn FinalEncoder>,
    size: (u32, u32),
    samples: u32,
    sum: &[Vec3],
    color_space: ColorSpace,
) -> Result<Vec<u8>, String> {
    if samples == 0 || sum.len() != size.0 as usize * size.1 as usize {
        return Err(refused(size));
    }
    Ok(encoder
        .unwrap_or(&Tonemap)
        .rgba8(size, samples, sum, color_space))
}

/// Writes the already encoded final picture. Only the socket write is timed.
pub(super) fn write_final_image<S: Write>(
    stream: &mut S,
    request_id: u32,
    (width, height): (u32, u32),
    (samples, lost): (u32, LostLight),
    png: &[u8],
    link: &PeerLink,
) -> Result<(), NetError> {
    link.send_final_png(png, |payload| {
        let header = FinalImageHeader {
            request_id,
            width,
            height,
            samples_done: samples,
            encoding: DisplayEncoding::Png,
            payload_len: u32::try_from(payload.len()).expect("a final image payload fits u32"),
            lost,
        };
        pleochroma_net::messages::write_stream_event(
            stream,
            &StreamEvent::FinalImage(header),
            Some(payload),
        )
    })
}
