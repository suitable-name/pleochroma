//! Banded Optical Diagnostics export: the shared plan that cuts a picture into bands no larger
//! than the diagnostic pixel limit, and draws each traced band onto the picture's rows.
//!
//! A diagnostic picture is limited to [`MAX_DIAGNOSTIC_PIXELS`] pixels per traced image. A
//! still export may be larger (a long edge up to 4096 px), so its pass is cut into bands of
//! `MAX_DIAGNOSTIC_PIXELS / width` rows, each traced as a region of the full projection and
//! composited into its own rows of the decoded picture.

use pleochroma::{
    color::{
        ColorSpace,
        metrics::{MAX_DIAGNOSTIC_PIXELS, OpticalImage},
    },
    renderer::optical_overlay::OpticalPresentation,
};
use pleochroma_editor::optical_view::export::compose_tile_rows;

/// A region of the projection frame the render Workers trace for one band.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TraceRegion {
    /// Top-left pixel of the region in the projection frame.
    pub origin: [u32; 2],
    /// Width and height of the traced region.
    pub extent: [u32; 2],
}

/// One band of a picture's diagnostic export pass, in picture rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExportBand {
    /// First picture row of the band.
    pub y: u32,
    /// Picture rows of the band: the rows this band's map draws.
    pub rows: u32,
}

impl ExportBand {
    /// The region of a picture `width` wide traced for this band: the band's rows at their
    /// place in the full projection frame.
    #[must_use]
    pub const fn region(self, width: u32) -> TraceRegion {
        TraceRegion {
            origin: [0, self.y],
            extent: [width, self.rows],
        }
    }
}

/// The bands of a diagnostic export of a `width` x `height` picture, in picture order.
///
/// Each band's traced region has at most [`MAX_DIAGNOSTIC_PIXELS`] pixels.
///
/// # Errors
///
/// When the picture has an empty side, or one row already exceeds the diagnostic pixel limit.
pub fn bands(width: u32, height: u32) -> Result<Vec<ExportBand>, String> {
    if width == 0 || height == 0 {
        return Err("Invalid diagnostic export dimensions".to_owned());
    }
    let width_usize =
        usize::try_from(width).map_err(|_| "Invalid diagnostic export dimensions".to_owned())?;
    let band_rows = MAX_DIAGNOSTIC_PIXELS / width_usize;
    if band_rows == 0 {
        return Err("Diagnostic export exceeds tile memory budget".to_owned());
    }
    let band_rows =
        u32::try_from(band_rows).map_err(|_| "Invalid diagnostic export dimensions".to_owned())?;
    let mut bands = Vec::new();
    let mut y = 0_u32;
    while y < height {
        let rows = band_rows.min(height - y);
        bands.push(ExportBand { y, rows });
        y += rows;
    }
    Ok(bands)
}

/// Draws the traced diagnostic band `map` onto its rows of `rgba`, the decoded export picture
/// of `width` x `height` pixels, in `color_space`.
///
/// The rows drawn are `band.y .. band.y + band.rows`.
///
/// # Errors
///
/// When `width` or `height` does not match `rgba`, or `map` is not the traced region of `band`.
pub fn compose_band(
    rgba: &mut [u8],
    width: u32,
    height: u32,
    map: &OpticalImage,
    style: OpticalPresentation,
    color_space: ColorSpace,
    band: ExportBand,
) -> Result<(), String> {
    let invalid = || "Invalid diagnostic export dimensions".to_owned();
    let row_bytes = scaled(width, 4).ok_or_else(invalid)?;
    let total = scaled(height, row_bytes).ok_or_else(invalid)?;
    if width == 0 || height == 0 || rgba.len() != total {
        return Err(invalid());
    }
    let region = band.region(width);
    if map.width != region.extent[0]
        || map.height != region.extent[1]
        || map.origin != region.origin
    {
        return Err("The diagnostic band does not match the export picture".to_owned());
    }
    let start = scaled(band.y, row_bytes).ok_or_else(invalid)?;
    let len = scaled(band.rows, row_bytes).ok_or_else(invalid)?;
    let end = start
        .checked_add(len)
        .filter(|&end| end <= rgba.len())
        .ok_or_else(invalid)?;
    compose_tile_rows(&mut rgba[start..end], map, style, color_space);
    Ok(())
}

/// `value * factor`, or `None` when it does not fit an index.
fn scaled(value: u32, factor: usize) -> Option<usize> {
    usize::try_from(value).ok()?.checked_mul(factor)
}
