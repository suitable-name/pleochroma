//! Shaping: text in, positioned glyphs out.

use harfrust::{Buffer, Direction, ShapeOptions, shape};

use crate::{Weight, face::Face};

/// The largest size, in the unit of the caller, that is shaped. A larger size gives an empty run.
pub const MAX_SIZE: f32 = 16_384.0;

/// A rectangle in the unit of the size, relative to the pen start on the baseline.
///
/// `x` grows to the right and `y` grows downward, so the part of a letter above the baseline
/// has negative `y`.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    /// The left edge.
    pub left: f32,
    /// The top edge (negative above the baseline).
    pub top: f32,
    /// The right edge.
    pub right: f32,
    /// The bottom edge.
    pub bottom: f32,
}

impl Rect {
    /// The width of the box.
    #[must_use]
    pub const fn width(&self) -> f32 {
        self.right - self.left
    }

    /// The height of the box.
    #[must_use]
    pub const fn height(&self) -> f32 {
        self.bottom - self.top
    }

    /// The smallest box that holds both `self` and `other`.
    const fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }
}

/// One glyph of a run, in the unit of the size.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Glyph {
    /// The glyph id in the font file of the run's weight.
    pub id: u16,
    /// The byte offset in the text of the first character this glyph stands for. Several glyphs
    /// (a letter and its marks) can share a cluster; a ligature covers several characters.
    pub cluster: u32,
    /// The horizontal position of the glyph origin relative to the pen start of the run,
    /// mark offsets included.
    pub x: f32,
    /// The vertical offset of the glyph origin from the baseline (positive downward).
    pub y: f32,
    /// How far the pen moves after this glyph, kerning included.
    pub advance: f32,
    /// The advance the font file states for this glyph alone, the number a PDF width table
    /// holds. `advance - nominal_advance` is the kerning the shaper applied.
    pub nominal_advance: f32,
}

/// The shaped form of one text: glyph ids with positions and the measures of the line.
///
/// Every length is in the unit of the `size` the run was shaped for (pixels for pictures,
/// points for the sheet). The origin is the pen start on the baseline.
#[derive(Debug, Clone, PartialEq)]
pub struct Run {
    /// The weight the run was shaped in.
    pub weight: Weight,
    /// The size the run was shaped for.
    pub size: f32,
    /// The glyphs in drawing order, left to right.
    pub glyphs: Vec<Glyph>,
    /// The width of the run: the sum of the glyph advances.
    pub advance: f32,
    /// The box of the ink of all glyphs; zero-sized for a run without ink (spaces, empty text).
    pub ink: Rect,
    /// The height of the font above the baseline (positive).
    pub ascent: f32,
    /// The depth of the font below the baseline (positive).
    pub descent: f32,
    /// The height of the capital letters above the baseline.
    pub cap_height: f32,
}

impl Run {
    /// A run of no glyphs; the answer for an empty text and for a size that is zero, negative,
    /// not a number or larger than [`MAX_SIZE`].
    #[must_use]
    pub fn empty(weight: Weight, size: f32) -> Self {
        Self {
            weight,
            size,
            glyphs: Vec::new(),
            advance: 0.0,
            ink: Rect::default(),
            ascent: 0.0,
            descent: 0.0,
            cap_height: 0.0,
        }
    }

    /// Whether the run has no glyph.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.glyphs.is_empty()
    }
}

/// Whether `size` can be shaped.
#[must_use]
pub fn size_is_valid(size: f32) -> bool {
    size.is_finite() && size > 0.0 && size <= MAX_SIZE
}

/// Shapes `text` with `face` at `size`. The caller has checked the size.
#[must_use]
pub fn shape_text(face: &Face, weight: Weight, text: &str, size: f32) -> Run {
    if text.is_empty() {
        return Run::empty(weight, size);
    }
    let mut buffer = Buffer::new();
    for (offset, letter) in text.char_indices() {
        // A text longer than 4 GiB cannot be indexed by a `u32`; the clusters saturate.
        buffer.push(u32::from(letter), u32::try_from(offset).unwrap_or(u32::MAX));
    }
    // The script and language come from the text; the direction is left to right, as the
    // scope of the crate says.
    buffer.guess_segment_properties();
    buffer.set_direction(Direction::LeftToRight);
    // The shaper refuses only a buffer that is used wrongly: shaped before, or without a
    // direction. This one is new and has its direction.
    let shaped = shape(&face.shaper_font(), &mut buffer, ShapeOptions::new());
    debug_assert_eq!(shaped, Ok(()), "a new buffer with a direction is shaped");
    if shaped.is_err() {
        return Run::empty(weight, size);
    }
    let scale = size / face.units_per_em;
    let mut glyphs = Vec::with_capacity(buffer.len());
    let mut pen = 0_i64;
    let mut ink: Option<Rect> = None;
    for (info, position) in buffer.glyph_infos().iter().zip(buffer.glyph_positions()) {
        let id = u16::try_from(info.glyph_id).unwrap_or(0);
        let x = (pen.saturating_add(i64::from(position.x_offset)) as f32) * scale;
        let y = -(position.y_offset as f32) * scale;
        let nominal = face.nominal_advance(id).unwrap_or(0.0) * scale;
        glyphs.push(Glyph {
            id,
            cluster: info.cluster,
            x,
            y,
            advance: (position.x_advance as f32) * scale,
            nominal_advance: nominal,
        });
        if let Some(bounds) = face.bounds(id) {
            let glyph_box = Rect {
                left: bounds.x_min.mul_add(scale, x),
                top: bounds.y_max.mul_add(-scale, y),
                right: bounds.x_max.mul_add(scale, x),
                bottom: bounds.y_min.mul_add(-scale, y),
            };
            ink = Some(ink.map_or(glyph_box, |total| total.union(glyph_box)));
        }
        pen = pen.saturating_add(i64::from(position.x_advance));
    }
    // The width is the sum of the stored advances, so a caller that adds them up gets
    // exactly this number.
    let advance = glyphs.iter().map(|glyph| glyph.advance).sum();
    Run {
        weight,
        size,
        glyphs,
        advance,
        ink: ink.unwrap_or_default(),
        ascent: face.ascent * scale,
        descent: face.descent * scale,
        cap_height: face.cap_height * scale,
    }
}
