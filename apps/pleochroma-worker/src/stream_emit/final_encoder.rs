//! The 8-bit conversion of a `FINAL_IMAGE`, as a value the emitter is handed.
//!
//! The emitter converts a finished sum into the picture it sends ([`FinalEncoder::rgba8`]) and
//! only then writes it. The program's value is [`Tonemap`], the GUI export's own
//! `tonemap_accumulation`; a test passes its own value to hold the conversion at a known point
//! ([`FinalEncoder::converted`], which every kind of final output reaches).

use glam::Vec3;
use pleochroma::{color::ColorSpace, renderer::tonemap::tonemap_accumulation};

/// Turns the summed radiance of a finished request into the 8-bit picture of its `FINAL_IMAGE`.
pub trait FinalEncoder: std::fmt::Debug + Send + Sync {
    /// `sum` (`width * height` long, `samples` samples per pixel) as RGBA8 in `color_space`.
    fn rgba8(
        &self,
        size: (u32, u32),
        samples: u32,
        sum: &[Vec3],
        color_space: ColorSpace,
    ) -> Vec<u8>;

    /// Encodes the converted picture before the emitter checks for cancellation.
    ///
    /// # Errors
    ///
    /// Returns the PNG encoder's error if the picture cannot be encoded.
    fn png(
        &self,
        (width, height): (u32, u32),
        rgba: &[u8],
    ) -> Result<Vec<u8>, pleochroma_net::display::DisplayError> {
        pleochroma_net::display::encode_rgba8(
            pleochroma_net::messages::DisplayEncoding::Png,
            width,
            height,
            rgba,
        )
    }

    /// Called once per request when its last output (`FINAL_IMAGE`, the final `FRAME` or
    /// `DISPLAY_FRAME`) is converted and not yet written, just before the emitter looks once more
    /// at what the viewer sent meanwhile. Nothing to do in the program.
    fn converted(&self) {}
}

/// The conversion the GUI export uses (`tonemap_accumulation`), so the PNG matches what the
/// viewer writes from the same sum.
#[derive(Debug, Clone, Copy, Default)]
pub struct Tonemap;

impl FinalEncoder for Tonemap {
    fn rgba8(
        &self,
        (width, height): (u32, u32),
        samples: u32,
        sum: &[Vec3],
        color_space: ColorSpace,
    ) -> Vec<u8> {
        tonemap_accumulation(width, height, samples, sum, color_space)
    }
}
