//! Tone-map the finished accumulation buffer into RGBA bytes (sRGB or wide-gamut).
//!
//! The tone-mapping ([`tonemap_accumulation`]) lives in `pleochroma::renderer::tonemap`, so a
//! server answering a final-picture request runs the same code and its PNG is byte-identical
//! to a local export. The PNG+ICC encoding ([`pleochroma::render_setup::encode_png_with_icc`])
//! is in memory and also lives in `pleochroma`. Still exports publish those encoded bytes
//! through the shared file stage.

pub use pleochroma::renderer::tonemap::tonemap_accumulation;
#[cfg(test)]
use pleochroma::{color::ColorSpace, render_setup::encode_png_with_icc};
#[cfg(test)]
use std::{
    fs::File,
    io::{self, Write},
    path::Path,
};

/// Writes `rgba` (`width * height * 4` bytes) to `path` as PNG, embedding an ICC
/// profile for any non-`Srgb` `color_space` -- see
/// [`pleochroma::render_setup::encode_png_with_icc`] for the encoding itself.
#[cfg(test)]
pub(super) fn save_png(
    path: &Path,
    width: u32,
    height: u32,
    rgba: &[u8],
    color_space: ColorSpace,
) -> io::Result<()> {
    let bytes = encode_png_with_icc(rgba, width, height, color_space).map_err(io::Error::other)?;
    let mut file = File::create_new(path)?;
    file.write_all(&bytes)?;
    file.sync_all()
}
