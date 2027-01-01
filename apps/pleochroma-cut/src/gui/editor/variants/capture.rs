//! The small solid picture a variant keeps. Its `.psdd` text is written and read by
//! `pleochroma_editor::variants::capture`.
//!
//! The picture is the one the History tab draws of a step (`history_panel::draw_design`): the
//! finished stone with its concave tools, at one fixed three-quarter pose, on a transparent
//! background.

use crate::gui::editor::history_panel::{ThumbRenderer, draw_design};
use pleochroma_cut_core::Design;
use slint::{Rgba8Pixel, SharedPixelBuffer};
use std::io::Cursor;

/// A decoded picture's pixels, `Send` so they can cross back to the UI thread.
pub(super) type Pixels = SharedPixelBuffer<Rgba8Pixel>;

/// The edge of a stored picture in pixels: sharp enough for the 72-pixel tile on a
/// high-density screen.
pub(super) const PICTURE_EDGE_PX: u32 = 160;

/// `design` drawn into an `edge` by `edge` picture, or `None` when there is none: it does not
/// solve, its facets do not close into a solid, or the drawing failed.
fn draw(design: &Design, edge: u32) -> Option<Pixels> {
    ThumbRenderer::default()
        .guarded(|renderer| draw_design(renderer, design, edge))
        .ok()
}

/// PNG bytes for `pixels`.
fn encode_png(pixels: &Pixels) -> Option<Vec<u8>> {
    let image =
        image::RgbaImage::from_raw(pixels.width(), pixels.height(), pixels.as_bytes().to_vec())?;
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), image::ImageFormat::Png)
        .ok()?;
    Some(bytes)
}

/// The PNG a variant of `design` keeps, or `None` when the design cannot be drawn (it does
/// not solve): the variant is then saved without a picture.
pub(in crate::gui) fn picture_png(design: &Design) -> Option<Vec<u8>> {
    encode_png(&draw(design, PICTURE_EDGE_PX)?)
}

/// The pixels of a stored PNG, or `None` when it cannot be read (a damaged row shows "No
/// picture" instead of failing the list).
pub(super) fn decode_png(png: &[u8]) -> Option<Pixels> {
    let decoded = image::load_from_memory(png).ok()?.to_rgba8();
    let (width, height) = decoded.dimensions();
    let mut buffer = Pixels::new(width, height);
    let source: &[Rgba8Pixel] = bytemuck::cast_slice(decoded.as_raw());
    buffer.make_mut_slice().copy_from_slice(source);
    Some(buffer)
}
