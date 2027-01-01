//! The text stamped into each exported frame: the tilt-performance readout and the caption of
//! the optical diagnostics, with the deterministic overlay-layout selection.
//!
//! Both are real text, shaped and drawn by `pleochroma_solid::text` (the same fonts as the
//! pictures of the app), so every letter has a glyph. Their size follows the frame:
//! the capital letters of the readout are [`READOUT_CAP_FRACTION`] of the frame's height, those
//! of the caption [`CAPTION_CAP_FRACTION`], and neither is ever under
//! [`MIN_CAP_HEIGHT_PX`] pixels high. The layout is decided on the shaped widths, so it holds
//! for every frame size.

use super::metrics::{Metric, MetricReading};
use pleochroma::color::{ColorSpace, reencode_rgba8};
use pleochroma_editor::figure_limits::{EXTINCTION_FLAG_PCT, WINDOWING_FLAG_PCT};
use pleochroma_solid::text::{
    MIN_CAP_HEIGHT_PX, Run, TextError, TextMetrics, Typesetter, Weight, ceil_pixels, round_pixels,
};
use std::sync::Arc;

/// The height of the capital letters of the readout, as a fraction of the frame's height.
pub const READOUT_CAP_FRACTION: f32 = 1.0 / 32.0;

/// The height of the capital letters of the diagnostics caption, as a fraction of the frame's
/// height.
pub const CAPTION_CAP_FRACTION: f32 = 1.0 / 60.0;

/// The line height of a text, as a multiple of its capital height.
const LINE_PITCH: f32 = 1.7;

/// The shaper and drawer of the video's texts. One lasts for a whole video, so a frame that
/// prints the same words as the last one shapes and rasterizes nothing.
#[derive(Debug)]
pub struct OverlayText {
    typesetter: Typesetter,
    /// The color space of the frames the texts are drawn into.
    color_space: ColorSpace,
}

impl OverlayText {
    /// An empty shaper for frames of `color_space`.
    ///
    /// # Errors
    ///
    /// [`TextError`] when the fonts of the pictures cannot be opened: the export then stops with
    /// that reason, rather than writing frames without their text.
    pub fn new(color_space: ColorSpace) -> Result<Self, TextError> {
        Ok(Self {
            typesetter: Typesetter::new()?,
            color_space,
        })
    }

    /// An sRGB color of the overlay in the color space of the frame.
    #[must_use]
    pub fn ink(&self, srgb: [u8; 3]) -> [u8; 3] {
        let mut pixel = [srgb[0], srgb[1], srgb[2], 255];
        reencode_rgba8(&mut pixel, ColorSpace::Srgb, self.color_space);
        [pixel[0], pixel[1], pixel[2]]
    }

    /// The proportions of the fonts, as the typesetter read them.
    #[must_use]
    pub const fn metrics(&self) -> TextMetrics {
        self.typesetter.metrics()
    }

    /// How many glyphs the draws left out so far because they were too large to rasterize.
    /// Nonzero means a frame is missing text: the export fails with it.
    #[must_use]
    pub const fn skipped_glyphs(&self) -> usize {
        self.typesetter.skipped_glyphs()
    }

    /// Shapes `text` bold with capital letters `cap` pixels high.
    pub fn shape(&mut self, text: &str, cap: f32) -> Arc<Run> {
        let size = cap / self.typesetter.metrics().cap_height_ratio();
        self.typesetter.shape_sized(text, Weight::Bold, size)
    }

    /// Draws `run` with its pen start (the baseline) at `pen` into the RGBA8 picture `rgba` of
    /// `size` `(width, height)`, in `color`, over what is there. Pixels outside the picture are
    /// skipped.
    pub fn draw(
        &mut self,
        rgba: &mut [u8],
        size: (u32, u32),
        run: &Run,
        pen: (f32, f32),
        color: [u8; 3],
    ) {
        self.typesetter.draw(run, rgba, size, pen, color, None);
    }
}

/// The height, in pixels, of the capital letters of a text that is `fraction` of the height of
/// a frame `height` pixels tall, never under [`MIN_CAP_HEIGHT_PX`].
#[must_use]
pub fn cap_height_for(height: u32, fraction: f32) -> f32 {
    (height as f32 * fraction).max(MIN_CAP_HEIGHT_PX)
}

/// Alpha-blends a solid `color` rectangle onto `frame` (RGBA8 of `size` `(width, height)`, the
/// rectangle `(x, y, width, height)`, `alpha` in `0..=255`) -- the dark backing bar drawn behind
/// each overlay row so light-colored text stays legible over a bright render.
pub fn fill_rect_alpha(
    frame: &mut [u8],
    (width, height): (u32, u32),
    (rect_x, rect_y, rect_w, rect_h): (i32, i32, u32, u32),
    color: [u8; 3],
    alpha: u8,
) {
    let alpha_frac = f32::from(alpha) / 255.0;
    for row in 0..rect_h {
        for col in 0..rect_w {
            let px = rect_x.saturating_add(col.cast_signed());
            let py = rect_y.saturating_add(row.cast_signed());
            if px < 0 || py < 0 || px.cast_unsigned() >= width || py.cast_unsigned() >= height {
                continue;
            }
            let Some(idx) = (py.cast_unsigned() * width + px.cast_unsigned())
                .checked_mul(4)
                .map(|byte_idx| byte_idx as usize)
            else {
                continue;
            };
            if idx + 3 >= frame.len() {
                continue;
            }
            for channel in 0..3 {
                let bg = f32::from(frame[idx + channel]);
                let fg = f32::from(color[channel]);
                // A blend of two 0..=255 channels with alpha in 0..=1 stays in 0..=255.
                let blended = bg.mul_add(1.0 - alpha_frac, fg * alpha_frac).floor();
                frame[idx + channel] = u8::try_from(ceil_pixels(blended)).unwrap_or(u8::MAX);
            }
        }
    }
}

/// The three overlay display types, richest to plainest -- see
/// [`plan_overlay`] for how one is chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OverlayLayout {
    NumbersOnly,
    ShortLabels,
    FullLabels,
}

/// The longest texts a row can print at each layout tier, the widest percentage and the widest
/// angle: the worst-case width [`plan_overlay`] budgets against.
///
/// The layout depends only on how many metrics are selected, so "Brilliance + Angle" and
/// "Tilt Brilliance + Windowing" get the same layout.
const fn worst_case_samples(layout: OverlayLayout) -> [&'static str; 2] {
    match layout {
        OverlayLayout::FullLabels => ["TILT BRILLIANCE 100.0%", "TILT ANGLE -90.00\u{b0}"],
        OverlayLayout::ShortLabels => ["TBR 100.0%", "ANG -90.00\u{b0}"],
        OverlayLayout::NumbersOnly => ["100.0%", "-90.00\u{b0}"],
    }
}

/// The padding around the rows (also the inset of the text in its bar) at capitals `cap`
/// pixels high.
fn row_pad(cap: f32) -> f32 {
    (cap / 2.0).round().max(1.0)
}

/// The pixel height of one row at capitals `cap` pixels high.
fn row_line(cap: f32) -> f32 {
    (cap * LINE_PITCH).round()
}

/// The room `metric_count` stacked rows need at `layout` with capitals `cap` pixels high, as
/// `(width, height)`: the widest row (the worst-case text of the layout and a pad at each
/// end) and all rows one below the other with the pad above the first.
fn stacked_extent(
    text: &mut OverlayText,
    layout: OverlayLayout,
    metric_count: usize,
    cap: f32,
) -> (f32, f32) {
    let pad = row_pad(cap);
    let widest = worst_case_samples(layout)
        .into_iter()
        .map(|sample| text.shape(sample, cap).advance)
        .fold(0.0_f32, f32::max)
        .ceil();
    let rows = f32::from(u16::try_from(metric_count).unwrap_or(u16::MAX));
    (
        2.0f32.mul_add(pad, widest),
        row_line(cap).mul_add(rows, pad),
    )
}

/// How far the stacked rows are over the frame's room: `(needed width / the 90% of the
/// width, needed height / the height)`; both at most 1 means they fit.
fn overshoot(
    text: &mut OverlayText,
    layout: OverlayLayout,
    metric_count: usize,
    cap: f32,
    (width, height): (u32, u32),
) -> (f32, f32) {
    let (need_w, need_h) = stacked_extent(text, layout, metric_count, cap);
    (need_w / (width as f32 * 0.9), need_h / height as f32)
}

/// The layout of the readout of a frame and the size of its capitals.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OverlayPlan {
    /// How much each row prints.
    pub layout: OverlayLayout,
    /// The height of the capitals in pixels.
    pub cap: f32,
}

/// How often the numbers-only size is measured again after being scaled down: shaped widths
/// do not scale exactly with the size, so the scaled size is checked and corrected.
const SHRINK_ROUNDS: usize = 8;

/// The richest layout whose stacked rows fit the frame at the readout's size
/// ([`READOUT_CAP_FRACTION`] of `height`); when not even the numbers fit there, the numbers at
/// the largest smaller size that does, never under [`MIN_CAP_HEIGHT_PX`]. `None` when the rows
/// cannot fit at that smallest size either (nothing is drawn then).
///
/// The rows are stacked, so the widest single row is measured against the width and all rows
/// against the height. The choice depends only on `(width, height, metric_count)`; see
/// [`worst_case_samples`].
#[must_use]
pub fn plan_overlay(
    text: &mut OverlayText,
    width: u32,
    height: u32,
    metric_count: usize,
) -> Option<OverlayPlan> {
    if metric_count == 0 {
        return None;
    }
    let base = cap_height_for(height, READOUT_CAP_FRACTION);
    let fits = |(over_w, over_h): (f32, f32)| over_w <= 1.0 && over_h <= 1.0;
    for layout in [OverlayLayout::FullLabels, OverlayLayout::ShortLabels] {
        if fits(overshoot(text, layout, metric_count, base, (width, height))) {
            return Some(OverlayPlan { layout, cap: base });
        }
    }
    let layout = OverlayLayout::NumbersOnly;
    let mut cap = base;
    for _ in 0..SHRINK_ROUNDS {
        let over = overshoot(text, layout, metric_count, cap, (width, height));
        if fits(over) {
            return Some(OverlayPlan { layout, cap });
        }
        if cap <= MIN_CAP_HEIGHT_PX {
            return None;
        }
        // A little under the exact ratio, so the next measure lands inside.
        cap = (cap * 0.98 / over.0.max(over.1)).clamp(MIN_CAP_HEIGHT_PX, cap);
    }
    None
}

/// The video ink for one metric reading. Windowing and Extinction use the same cutoff values
/// as the live figures card. The video uses `accent-ruby` above [`WINDOWING_FLAG_PCT`] and
/// `accent-amber` above [`EXTINCTION_FLAG_PCT`], with `text-secondary` for unflagged readings.
/// The live card shows both flags with amber dots. Brilliance uses `accent-emerald`, tilt
/// brilliance uses `accent-purple` and the angle uses `text-primary`. [`OverlayText::ink`]
/// converts these sRGB colors for the frame.
#[must_use]
pub const fn metric_color(metric: Metric, value: f32) -> [u8; 3] {
    const EMERALD: [u8; 3] = [0x10, 0xB9, 0x81];
    const RUBY: [u8; 3] = [0xF4, 0x3F, 0x5E];
    const AMBER: [u8; 3] = [0xF5, 0x9E, 0x0B];
    const PURPLE: [u8; 3] = [0xA8, 0x55, 0xF7];
    const SECONDARY: [u8; 3] = [0x94, 0xA3, 0xB8];
    const PRIMARY: [u8; 3] = [0xF1, 0xF5, 0xF9];
    match metric {
        Metric::Brilliance => EMERALD,
        Metric::Windowing => {
            if value > WINDOWING_FLAG_PCT {
                RUBY
            } else {
                SECONDARY
            }
        }
        Metric::Extinction => {
            if value > EXTINCTION_FLAG_PCT {
                AMBER
            } else {
                SECONDARY
            }
        }
        Metric::TiltBrilliance => PURPLE,
        Metric::Angle => PRIMARY,
    }
}

const fn full_label(metric: Metric) -> &'static str {
    match metric {
        Metric::Brilliance => "BRILLIANCE",
        Metric::Windowing => "WINDOWING",
        Metric::Extinction => "EXTINCTION",
        Metric::TiltBrilliance => "TILT BRILLIANCE",
        Metric::Angle => "TILT ANGLE",
    }
}

const fn short_label(metric: Metric) -> &'static str {
    match metric {
        Metric::Brilliance => "BRI",
        Metric::Windowing => "WIN",
        Metric::Extinction => "EXT",
        Metric::TiltBrilliance => "TBR",
        Metric::Angle => "ANG",
    }
}

/// How the tilt angle is printed on every frame of one video.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AngleFormat {
    decimals: usize,
}

impl AngleFormat {
    /// The format of a video over `start_deg` to `end_deg` in steps of `step_deg`.
    ///
    /// One decimal when all three are whole tenths of a degree, else two, so no two frames in a
    /// row print one number and the numbers do not change their length within a video.
    #[must_use]
    pub fn for_sweep(start_deg: f64, end_deg: f64, step_deg: f64) -> Self {
        let whole_tenth = |deg: f64| (deg * 10.0).round().mul_add(-0.1, deg).abs() <= 1e-6;
        let coarse = [start_deg, end_deg, step_deg].into_iter().all(whole_tenth);
        Self {
            decimals: if coarse { 1 } else { 2 },
        }
    }

    /// The angle with its sign and unit; an angle that rounds to zero carries no sign.
    #[must_use]
    pub fn text(self, tilt_deg: f64) -> String {
        let decimals = self.decimals;
        let scale = if decimals == 1 { 10.0 } else { 100.0 };
        let rounded = (tilt_deg * scale).round() / scale;
        // A negative zero compares equal to zero.
        let shown = if rounded == 0.0 { 0.0 } else { rounded };
        format!("{shown:.decimals$}\u{b0}")
    }
}

/// Formats one metric's value the way the overlay prints it: the tilt angle as `angle` says, a
/// one-decimal percentage for every other metric.
fn format_value(metric: Metric, value: f32, angle: AngleFormat) -> String {
    if metric == Metric::Angle {
        angle.text(f64::from(value))
    } else {
        format!("{value:.1}%")
    }
}

/// The exact text drawn for one metric reading at `layout`.
#[must_use]
pub fn format_reading(
    metric: Metric,
    value: f32,
    layout: OverlayLayout,
    angle: AngleFormat,
) -> String {
    let number = format_value(metric, value, angle);
    match layout {
        OverlayLayout::FullLabels => format!("{} {number}", full_label(metric)),
        OverlayLayout::ShortLabels => format!("{} {number}", short_label(metric)),
        OverlayLayout::NumbersOnly => number,
    }
}

/// Draws every selected metric reading into `frame` (RGBA8, `width x height`), choosing
/// the layout via [`plan_overlay`] and stacking one reading per row in the
/// top-left corner, each with a translucent backing bar for legibility over a bright
/// render. A no-op for an empty `readings` (the "Show performance values" toggle off).
pub fn draw_overlay(
    text: &mut OverlayText,
    frame: &mut [u8],
    width: u32,
    height: u32,
    readings: &[MetricReading],
    angle: AngleFormat,
) {
    if readings.is_empty() {
        return;
    }
    let Some(OverlayPlan { layout, cap }) = plan_overlay(text, width, height, readings.len())
    else {
        return;
    };
    let line = row_line(cap);
    let pad = row_pad(cap);
    for (row, reading) in (0_u16..).zip(readings.iter()) {
        let words = format_reading(reading.metric, reading.value, layout, angle);
        let run = text.shape(&words, cap);
        let top = line.mul_add(f32::from(row), pad);
        // The capitals are centred in the bar; the bar is as wide as the text and a pad at
        // each end.
        let baseline = top + f32::midpoint(line, cap).round();
        let bar_width = ceil_pixels(2.0f32.mul_add(pad, run.advance));
        let bar = text.ink([15, 21, 34]);
        let color = text.ink(metric_color(reading.metric, reading.value));
        fill_rect_alpha(
            frame,
            (width, height),
            (0, round_pixels(top), bar_width, ceil_pixels(line)),
            bar,
            170,
        );
        text.draw(frame, (width, height), &run, (pad, baseline), color);
    }
}

/// The lines the caption of a diagnostic overlay can print, richest first: the first that fits
/// the frame's width is used.
const CAPTIONS: [&[&str]; 3] = [
    &[
        "OPTICAL DIAGNOSTICS V1 - GEOMETRIC ESTIMATE",
        "FIRE = DISPERSION POTENTIAL",
    ],
    &["OPTICAL V1"],
    &["V1"],
];

/// Where the caption of a frame goes: its strip and its lines.
#[derive(Debug)]
pub struct CaptionLayout {
    /// The top row of the strip; it reaches to the bottom of the frame.
    pub strip_top: u32,
    /// The height of the strip in rows.
    pub strip_height: u32,
    /// Each line's shaped text and its pen start (on the baseline).
    pub lines: Vec<(Arc<Run>, (f32, f32))>,
}

/// The caption of a `width x height` frame: a strip at the bottom edge with one or two lines
/// of text, the capitals [`CAPTION_CAP_FRACTION`] of the height high.
///
/// The richest text whose widest line fits the width is used; `None` when not even the shortest
/// fits, or the strip would not fit the height.
pub fn caption_layout(text: &mut OverlayText, width: u32, height: u32) -> Option<CaptionLayout> {
    let cap = cap_height_for(height, CAPTION_CAP_FRACTION);
    let pad = (cap * 0.6).round().max(2.0);
    let pitch = (cap * LINE_PITCH).round();
    let room = 2.0f32.mul_add(-pad, width as f32);
    let runs = CAPTIONS.iter().find_map(|words| {
        let runs: Vec<Arc<Run>> = words.iter().map(|line| text.shape(line, cap)).collect();
        let widest = runs.iter().map(|run| run.advance).fold(0.0_f32, f32::max);
        (widest <= room).then_some(runs)
    })?;
    let metrics = text.metrics();
    let descent = cap * metrics.descent_ratio() / metrics.cap_height_ratio();
    let lines = f32::from(u16::try_from(runs.len()).unwrap_or(u16::MAX));
    let strip = pitch
        .mul_add(lines - 1.0, 2.0f32.mul_add(pad, cap) + descent)
        .ceil();
    let strip_height = ceil_pixels(strip);
    if strip_height > height {
        return None;
    }
    let strip_top = height - strip_height;
    let first_baseline = pad + cap + strip_top as f32;
    let lines = (0_u16..)
        .zip(runs)
        .map(|(row, run)| (run, (pad, pitch.mul_add(f32::from(row), first_baseline))))
        .collect();
    Some(CaptionLayout {
        strip_top,
        strip_height,
        lines,
    })
}

/// The caption strip at the bottom of a frame that carries a diagnostic overlay
/// ([`caption_layout`]).
pub fn draw_diagnostic_caption(text: &mut OverlayText, rgba: &mut [u8], width: u32, height: u32) {
    let Some(layout) = caption_layout(text, width, height) else {
        return;
    };
    fill_rect_alpha(
        rgba,
        (width, height),
        (
            0,
            i32::try_from(layout.strip_top).unwrap_or(i32::MAX),
            width,
            layout.strip_height,
        ),
        text.ink([0, 0, 0]),
        210,
    );
    let white = text.ink([255, 255, 255]);
    for (run, pen) in &layout.lines {
        text.draw(rgba, (width, height), run, *pen, white);
    }
}

#[cfg(test)]
mod tests;
