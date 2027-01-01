//! The text sizes of a printed view and the measuring of its text. The sizes are defined in
//! points on paper: the view is told the scale of its placement (points per drawing unit) and no
//! text is set below [`MIN_PRINT_PT`]. The boxes come from the shaped runs of `pleochroma-text`,
//! the font the sheet draws the text with.

use super::{VectorLabel, VectorViewError};
use crate::text::TextMetrics;
use pleochroma_text::{TextRenderer, Weight};

/// The smallest size, in points on paper, that any text of a printed view is set in.
///
/// It is the em of a label, a tooth number or a caption. The sheet is read at the machine;
/// smaller text cannot be read there. A label that does not fit its facet at this size is never
/// shrunk below it: it becomes a leader label, and a tier that finds no place is reported.
pub const MIN_PRINT_PT: f32 = 6.0;
/// A facet label's font size as a fraction of the view's shorter side, before the floor.
pub(super) const LABEL_SIZE: f32 = 0.032;
/// The index wheel's tooth numbers, as a fraction of the view's shorter side, before the floor.
pub(super) const TOOTH_SIZE: f32 = 0.026;
/// The caption's font size, as a fraction of the view's shorter side, before the floor.
pub(super) const CAPTION_SIZE: f32 = 0.03;
/// The smaller size a label is tried at when it does not fit at the full size (never below the
/// floor).
pub(super) const LABEL_SHRINK: f32 = 0.7;
/// The weight every text of a printed view is set in: the one the sheet prints it in.
pub(super) const TEXT_WEIGHT: Weight = Weight::Regular;
/// The margin a label's box keeps above and below its ink, in ems.
pub(super) const BOX_MARGIN_EMS: f32 = 0.09;

/// The font sizes of one view, in drawing units.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct TextSizes {
    /// A facet label inside its facet.
    pub(super) full: f32,
    /// A smaller facet label inside its facet, and every leader label.
    pub(super) shrunk: f32,
    /// A tooth number of the index wheel.
    pub(super) tooth: f32,
    /// The caption.
    pub(super) caption: f32,
}

impl TextSizes {
    /// The sizes of a `width` x `height` view placed at `points_per_unit` points per drawing
    /// unit: each is its share of the view's shorter side, raised to the floor. A scale that is
    /// not positive and finite sets no floor.
    pub(super) const fn new(width: f32, height: f32, points_per_unit: f32) -> Self {
        let floor = if points_per_unit.is_finite() && points_per_unit > 0.0 {
            MIN_PRINT_PT / points_per_unit
        } else {
            0.0
        };
        let base = width.min(height);
        let full = (base * LABEL_SIZE).max(floor);
        Self {
            full,
            shrunk: (full * LABEL_SHRINK).max(floor),
            tooth: (base * TOOTH_SIZE).max(floor),
            caption: (base * CAPTION_SIZE).max(floor),
        }
    }
}

/// One text measured at one font size: the shaped run's advance, the half size of its box and
/// where its baseline sits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Measure {
    /// The font size (the em), in drawing units.
    pub(super) size: f32,
    /// The width of the shaped run.
    pub(super) advance: f32,
    /// Half the width and half the height of the box that holds the run's ink.
    pub(super) half: (f32, f32),
    /// How far below the label's centre the baseline sits: half the font's cap height.
    pub(super) baseline_drop: f32,
}

impl Measure {
    /// The label of `text` (the text this was measured for), centred on `centre`.
    pub(super) fn label(&self, text: &str, centre: (f32, f32)) -> VectorLabel {
        VectorLabel {
            text: text.to_string(),
            weight: TEXT_WEIGHT,
            x: centre.0,
            y: centre.1,
            size: self.size,
            advance: self.advance,
            baseline_drop: self.baseline_drop,
            box_width: self.half.0 * 2.0,
            box_height: self.half.1 * 2.0,
        }
    }
}

/// Measures text with the font the sheet prints it in. One is made per call of
/// [`super::render_vector_views`] and keeps its shaped runs, so a label that appears in several
/// places or sizes is shaped once per size.
pub(super) struct Measurer {
    renderer: TextRenderer,
}

impl Measurer {
    /// A measurer with both weights of the compiled-in family open.
    pub(super) fn new() -> Result<Self, VectorViewError> {
        TextRenderer::new()
            .map(|renderer| Self { renderer })
            .map_err(|_| VectorViewError::Text)
    }

    /// The proportions of the fonts this measurer shapes with: what the single-panel layout's
    /// caption row is worked out from.
    pub(super) fn metrics(&mut self) -> Result<TextMetrics, VectorViewError> {
        TextMetrics::read(&mut self.renderer).map_err(|_| VectorViewError::Text)
    }

    /// How many runs this measurer has shaped (a repeated text and size is not shaped again).
    #[cfg(test)]
    pub(super) const fn shaped_runs(&self) -> u64 {
        self.renderer.stats().shaped_runs
    }

    /// `text` set at `size` (drawing units).
    ///
    /// The box is as wide as the run's advance, widened symmetrically where the ink reaches past
    /// it, and as tall as the ink and the capital height (which the baseline is centred on)
    /// need, plus [`BOX_MARGIN_EMS`] above and below. The baseline and the capital height come
    /// from the font's metrics.
    pub(super) fn measure(&mut self, text: &str, size: f32) -> Measure {
        let run = self.renderer.shape(text, TEXT_WEIGHT, size);
        let half_advance = run.advance / 2.0;
        let half_width = half_advance
            .max(half_advance - run.ink.left)
            .max(run.ink.right - half_advance);
        let baseline_drop = run.cap_height / 2.0;
        let above = (-run.ink.top).max(run.cap_height) - baseline_drop;
        let below = run.ink.bottom.max(0.0) + baseline_drop;
        let half_height = BOX_MARGIN_EMS.mul_add(size, above.max(below));
        Measure {
            size,
            advance: run.advance,
            half: (half_width, half_height),
            baseline_drop,
        }
    }
}
