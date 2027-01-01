//! Drawing: blending glyph coverage into an RGBA8 buffer.

use crate::{numeric::round_i32, raster::GlyphBitmap};

/// An RGBA8 picture the text is drawn into: four bytes per pixel, straight (not premultiplied)
/// alpha, rows from the top, no padding between rows.
#[derive(Debug)]
pub struct Canvas<'a> {
    pixels: &'a mut [u8],
    width: u32,
    height: u32,
}

impl<'a> Canvas<'a> {
    /// Wraps `pixels` as a picture of `width` x `height`.
    ///
    /// Returns `None` if the buffer is shorter than `width * height * 4` bytes. A longer buffer
    /// is allowed; only the first `width * height * 4` bytes are used.
    #[must_use]
    pub fn new(pixels: &'a mut [u8], width: u32, height: u32) -> Option<Self> {
        let needed = u64::from(width)
            .checked_mul(u64::from(height))?
            .checked_mul(4)?;
        if u64::try_from(pixels.len()).ok()? < needed {
            return None;
        }
        Some(Self {
            pixels,
            width,
            height,
        })
    }

    /// The width in pixels.
    #[must_use]
    pub const fn width(&self) -> u32 {
        self.width
    }

    /// The height in pixels.
    #[must_use]
    pub const fn height(&self) -> u32 {
        self.height
    }
}

/// The part of the picture that may change.
///
/// It covers columns `left..right` and rows `top..bottom` in pixels; the right and bottom
/// edges are outside. It is cut to the picture, so a clip larger than the picture, or one with
/// negative edges, is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clip {
    /// The first column that may change.
    pub left: i32,
    /// The first row that may change.
    pub top: i32,
    /// The first column after the clip.
    pub right: i32,
    /// The first row after the clip.
    pub bottom: i32,
}

impl Clip {
    /// A clip that allows the whole picture.
    pub const ALL: Self = Self {
        left: i32::MIN,
        top: i32::MIN,
        right: i32::MAX,
        bottom: i32::MAX,
    };

    /// A clip of the given edges.
    #[must_use]
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }
}

/// The pixel range `first..end` of one axis that lies in both `0..limit` and `low..high`.
fn visible(first: i64, length: i64, low: i32, high: i32, limit: u32) -> (i64, i64) {
    let start = first.max(i64::from(low)).max(0);
    let end = (first + length).min(i64::from(high)).min(i64::from(limit));
    (start, end)
}

/// `source` over `target` with straight alpha, one color channel: `source_alpha` is the alpha of
/// the source, `target_alpha` the alpha of the target pixel and `out_alpha` the alpha of the
/// result (all on a scale of 0 to 255).
fn blend_channel(
    source: u8,
    target: u8,
    source_alpha: u32,
    target_alpha: u32,
    out_alpha: u32,
) -> u8 {
    let weight_target = target_alpha * (255 - source_alpha);
    let numerator = u32::from(source) * source_alpha * 255 + u32::from(target) * weight_target;
    let denominator = out_alpha * 255;
    let value = (numerator + denominator / 2) / denominator;
    u8::try_from(value.min(255)).unwrap_or(u8::MAX)
}

/// Blends one pixel of coverage `coverage` of `color` into `pixel` (RGBA, straight alpha).
fn blend_pixel(pixel: &mut [u8], color: [u8; 4], coverage: u8) {
    let source_alpha = (u32::from(coverage) * u32::from(color[3]) + 127) / 255;
    if source_alpha == 0 {
        return;
    }
    let Some(&target_alpha) = pixel.get(3) else {
        return;
    };
    let target_alpha = u32::from(target_alpha);
    let out_alpha = source_alpha + (target_alpha * (255 - source_alpha) + 127) / 255;
    if out_alpha == 0 {
        return;
    }
    for (channel, &source) in pixel.iter_mut().zip(&color[..3]) {
        *channel = blend_channel(source, *channel, source_alpha, target_alpha, out_alpha);
    }
    if let Some(alpha) = pixel.get_mut(3) {
        *alpha = u8::try_from(out_alpha.min(255)).unwrap_or(u8::MAX);
    }
}

/// Blends `bitmap`, whose glyph origin is at the whole pixel (`origin_x`, `origin_y`), into
/// `canvas` inside `clip`.
pub fn blit(
    canvas: &mut Canvas<'_>,
    bitmap: &GlyphBitmap,
    origin_x: i32,
    origin_y: i32,
    color: [u8; 4],
    clip: Clip,
) {
    if bitmap.width == 0 || bitmap.height == 0 {
        return;
    }
    let first_x = i64::from(origin_x) + i64::from(bitmap.left);
    let first_y = i64::from(origin_y) + i64::from(bitmap.top);
    let (x0, x1) = visible(
        first_x,
        i64::from(bitmap.width),
        clip.left,
        clip.right,
        canvas.width,
    );
    let (y0, y1) = visible(
        first_y,
        i64::from(bitmap.height),
        clip.top,
        clip.bottom,
        canvas.height,
    );
    if x0 >= x1 || y0 >= y1 {
        return;
    }
    let (Ok(columns), Ok(canvas_columns)) =
        (usize::try_from(bitmap.width), usize::try_from(canvas.width))
    else {
        return;
    };
    for y in y0..y1 {
        let (Ok(source_row), Ok(target_row)) = (usize::try_from(y - first_y), usize::try_from(y))
        else {
            continue;
        };
        for x in x0..x1 {
            let (Ok(source_column), Ok(target_column)) =
                (usize::try_from(x - first_x), usize::try_from(x))
            else {
                continue;
            };
            let Some(&coverage) = bitmap.alpha.get(source_row * columns + source_column) else {
                continue;
            };
            if coverage == 0 {
                continue;
            }
            let start = (target_row * canvas_columns + target_column) * 4;
            if let Some(pixel) = canvas.pixels.get_mut(start..start + 4) {
                blend_pixel(pixel, color, coverage);
            }
        }
    }
}

/// The whole pixel a glyph origin at `position` snaps to: the nearest pixel, halves rounded
/// toward positive infinity. The same rule for every glyph, so the same input gives the same
/// pixels.
#[must_use]
pub fn snap(position: f32) -> i32 {
    round_i32(position)
}
