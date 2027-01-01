//! Glyph coverage: the outline of one glyph at one size as an 8-bit alpha bitmap.

use skrifa::{
    instance::{LocationRef, Size},
    outline::{DrawSettings, OutlinePen},
};
use zeno::{Command, Format, Mask, Origin, PathBuilder};

use crate::{
    face::Face,
    numeric::{ceil_i32, floor_i32},
};

/// The largest side of a glyph bitmap in pixels. A glyph that needs more is not drawn; it can
/// only happen at sizes above 1,500 pixels per em, far beyond any label.
pub const MAX_BITMAP_SIDE: u32 = 2048;

/// The coverage of one glyph at one size, with its position relative to the glyph origin.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct GlyphBitmap {
    /// The offset of the left column from the glyph origin, in pixels.
    pub left: i32,
    /// The offset of the top row from the baseline, in pixels (negative above it).
    pub top: i32,
    /// The width in pixels; zero for a glyph without ink.
    pub width: u32,
    /// The height in pixels.
    pub height: u32,
    /// `width * height` coverage bytes, row by row from the top.
    pub alpha: Vec<u8>,
    /// The glyph has ink but needs a bitmap of more than [`MAX_BITMAP_SIDE`] pixels on a side,
    /// so it has no bitmap and is not drawn. A glyph without ink is not marked.
    pub too_large: bool,
}

/// An [`OutlinePen`] that writes zeno path commands, in pixels with `y` downward and the origin
/// at the top-left corner of the bitmap.
struct PixelPen {
    commands: Vec<Command>,
    scale: f32,
    left: f32,
    top: f32,
}

impl PixelPen {
    /// A font-unit point as a bitmap point.
    fn point(&self, x: f32, y: f32) -> (f32, f32) {
        (
            x.mul_add(self.scale, -self.left),
            (-y).mul_add(self.scale, -self.top),
        )
    }
}

impl OutlinePen for PixelPen {
    fn move_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.commands.move_to(to);
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let to = self.point(x, y);
        self.commands.line_to(to);
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let control = self.point(cx0, cy0);
        let to = self.point(x, y);
        self.commands.quad_to(control, to);
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let first = self.point(cx0, cy0);
        let second = self.point(cx1, cy1);
        let to = self.point(x, y);
        self.commands.curve_to(first, second, to);
    }

    fn close(&mut self) {
        self.commands.close();
    }
}

/// Rasterizes `glyph` of `face` at `size` pixels per em with the origin on a whole pixel.
///
/// The result has no ink (`width == 0`) for a glyph without outline and for one larger than
/// [`MAX_BITMAP_SIDE`]; the latter has [`GlyphBitmap::too_large`] set, so a caller can tell a
/// glyph that was dropped from one that is blank. The size must be valid, see
/// [`crate::Run::empty`].
pub fn rasterize(face: &Face, glyph: u16, size: f32) -> GlyphBitmap {
    let scale = size / face.units_per_em;
    let (Some(bounds), Some(outline)) = (face.bounds(glyph), face.outline(glyph)) else {
        return GlyphBitmap::default();
    };
    // One pixel of margin on every side keeps the anti-aliased edge inside the bitmap.
    let left = floor_i32(bounds.x_min * scale).saturating_sub(1);
    let right = ceil_i32(bounds.x_max * scale).saturating_add(1);
    let top = floor_i32(-bounds.y_max * scale).saturating_sub(1);
    let bottom = ceil_i32(-bounds.y_min * scale).saturating_add(1);
    let (Ok(width), Ok(height)) = (
        u32::try_from(i64::from(right) - i64::from(left)),
        u32::try_from(i64::from(bottom) - i64::from(top)),
    ) else {
        return GlyphBitmap::default();
    };
    if width > MAX_BITMAP_SIDE || height > MAX_BITMAP_SIDE {
        return GlyphBitmap {
            too_large: true,
            ..GlyphBitmap::default()
        };
    }
    if width == 0 || height == 0 {
        return GlyphBitmap::default();
    }
    let mut pen = PixelPen {
        commands: Vec::new(),
        scale,
        left: left as f32,
        top: top as f32,
    };
    let settings = DrawSettings::unhinted(Size::unscaled(), LocationRef::default());
    if outline.draw(settings, &mut pen).is_err() {
        return GlyphBitmap::default();
    }
    let (Ok(columns), Ok(rows)) = (usize::try_from(width), usize::try_from(height)) else {
        return GlyphBitmap::default();
    };
    let mut alpha = vec![0_u8; columns.saturating_mul(rows)];
    let mut mask = Mask::new(pen.commands.as_slice());
    mask.size(width, height)
        .origin(Origin::TopLeft)
        .format(Format::Alpha);
    mask.render_into(&mut alpha, Some(columns));
    GlyphBitmap {
        left,
        top,
        width,
        height,
        alpha,
        too_large: false,
    }
}
