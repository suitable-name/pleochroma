//! The figures of Design Paths as view data: rows with "same", region bars, the sheet changes.
//!
//! Every figure of Design Paths is shown as the path's value and its change against the base of
//! the run: points for percentages, the yield included, counts for facets. A change
//! inside the noise band of its figure, or one that prints as zero, is printed as "same" (a
//! change of at most half a unit of the last printed digit is always "same"). The bands are the
//! crate's own, in [`crate::figure_change`].
//!
//! The tilt profile of a path is read only through `tilt_window_means_within` (and the stored
//! means), never as raw arrays outside its range; the one exception is [`rocked_pose`], which reads
//! the entries of 10 degrees of tilt, inside both rating ranges.

mod sheet;
mod targets;

pub use sheet::{SheetChangeRowView, SheetChangeTag, breakable_indices, sheet_change_rows};
pub use targets::target_figure;
pub(super) use targets::{best_gain, brilliance_spec, cost_spec, rated_tilt_spec};

use super::cards::both_measured;
use crate::{
    figure_change::{
        BRILLIANCE_NOISE_POINTS, CONTRAST_NOISE_POINTS, EXTINCTION_NOISE_POINTS,
        PATTERN_NOISE_POINTS, SAME_TOOLTIP, SCINTILLATION_NOISE_POINTS, SHAPE_NOISE_POINTS,
        TILT_NOISE_POINTS, WINDOWING_NOISE_POINTS, YIELD_NOISE_POINTS, fire_band, signed,
    },
    live_deltas::DeltaTone,
};
use pleochroma::color::metrics::{RegionFigures, TiltMeans, TiltWindow, tilt_window_means_within};
use pleochroma_cut_core::explore::{PathFigures, Region};

/// The word printed in the change column inside the noise band or when the change prints as zero.
pub const SAME_TEXT: &str = "same";

/// The text of a displayed tilt group whose entries are still being traced.
pub const MEASURING_TEXT: &str = "Measuring...";

/// The note of a table-up or tilt group whose stone has no geometry to measure.
pub const NOT_MEASURED_NOTE: &str = "Not measured: the stone has no geometry.";

/// The tilt of the rocked picture of a card, in degrees.
pub const ROCKED_TILT_DEG: i32 = 10;

/// The edge of a traced picture, in pixels. A start value, shared by both apps.
pub const TRACE_EDGE: u32 = 256;

/// The edge of the solid raster stand-in, in pixels. A start value, shared by both apps.
pub const SOLID_EDGE: u32 = 200;

/// Samples per pixel of a traced picture. A start value, shared by both apps.
pub const TRACE_SPP: u32 = 24;

/// The index of table-up in the 181-point curves of a tilt profile.
const TABLE_UP_ENTRY: usize = 90;

/// The distance, in entries, from table-up to the rocked picture's tilt.
const ROCKED_STEP: usize = 10;

/// The axes of the tilt profile.
const PROFILE_AXES: usize = 4;

/// The suffix of a percentage.
const PERCENT: &str = " %";

/// Which way a figure is better.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// A larger value is better (brilliance, sparkle).
    HigherBetter,
    /// A smaller value is better (windowing, static area).
    LowerBetter,
    /// Neither is better: the change is shown without a tone (tier count, carat).
    Neutral,
}

/// One figure of the base and of a path, with how it is printed and judged.
///
/// The row of the detail page, the chip of a card and the main effect of a sentence are all made
/// from it, so they print the same numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct FigureSpec {
    /// The caption: "Center reflection", "Brilliance".
    pub label: String,
    /// The figure as a noun in a sentence: "the viewer's reflection in the center".
    pub noun: String,
    /// The value of the base design of the run.
    pub base: f64,
    /// The value of the path.
    pub path: f64,
    /// Decimals printed.
    pub decimals: usize,
    /// What follows the number: " %" or nothing.
    pub suffix: &'static str,
    /// Which way is better.
    pub direction: Direction,
    /// The noise band: a change up to this size is "same", and so is a change that prints as
    /// zero at this figure's `decimals`.
    pub band: f64,
}

impl FigureSpec {
    /// A figure with one decimal and no suffix; the noun is the label in lower case.
    #[must_use]
    pub fn new(label: &str, base: f64, path: f64, direction: Direction, band: f64) -> Self {
        Self {
            label: label.to_owned(),
            noun: label.to_lowercase(),
            base,
            path,
            decimals: 1,
            suffix: "",
            direction,
            band,
        }
    }

    /// This figure printed with `decimals` decimals.
    #[must_use]
    pub const fn with_decimals(mut self, decimals: usize) -> Self {
        self.decimals = decimals;
        self
    }

    /// This figure printed with `suffix` after the number.
    #[must_use]
    pub const fn with_suffix(mut self, suffix: &'static str) -> Self {
        self.suffix = suffix;
        self
    }

    /// This figure named `noun` inside a sentence.
    #[must_use]
    pub fn with_noun(mut self, noun: &str) -> Self {
        noun.clone_into(&mut self.noun);
        self
    }

    /// The path's value minus the base's.
    #[must_use]
    pub fn change(&self) -> f64 {
        self.path - self.base
    }

    /// Whether the change is inside the noise band or prints as zero: the effective band is the
    /// noise band or half a unit of the last printed digit, whichever is larger.
    #[must_use]
    pub fn is_same(&self) -> bool {
        let printed = 0.5 * 10f64.powi(-i32::try_from(self.decimals).unwrap_or(i32::MAX));
        self.change().abs() <= self.band.max(printed)
    }

    /// Whether the path's value is better than the base's, past its effective band
    /// ([`Self::is_same`]).
    #[must_use]
    pub fn is_better(&self) -> bool {
        matches!(self.tone(), DeltaTone::Better)
    }

    /// Better, worse or same: the tone of the change.
    #[must_use]
    pub fn tone(&self) -> DeltaTone {
        if self.is_same() {
            return DeltaTone::Same;
        }
        let rose = self.change() > 0.0;
        match self.direction {
            Direction::HigherBetter if rose => DeltaTone::Better,
            Direction::LowerBetter if !rose => DeltaTone::Better,
            Direction::HigherBetter | Direction::LowerBetter => DeltaTone::Worse,
            Direction::Neutral => DeltaTone::Same,
        }
    }

    /// `value` printed with this figure's decimals and suffix: "27 %", "84.1". A value that rounds
    /// to zero prints without a sign ("0", never "-0").
    #[must_use]
    pub fn value_text(&self, value: f64) -> String {
        let precision = self.decimals;
        let text = format!("{value:.precision$}");
        let text = match text.strip_prefix('-') {
            Some(digits) if digits.chars().all(|c| c == '0' || c == '.') => digits.to_owned(),
            _ => text,
        };
        format!("{text}{}", self.suffix)
    }

    /// The change as text: "same" inside the noise band or when it prints as zero, else the
    /// signed number.
    #[must_use]
    pub fn change_text(&self) -> String {
        if self.is_same() {
            SAME_TEXT.to_owned()
        } else {
            signed(self.change(), self.decimals)
        }
    }

    /// The tooltip: the two values, or the "about the same" sentence.
    #[must_use]
    pub fn tooltip(&self) -> String {
        if self.is_same() {
            SAME_TOOLTIP.to_owned()
        } else {
            format!(
                "{}: {} before, {} after.",
                self.label,
                self.value_text(self.base),
                self.value_text(self.path)
            )
        }
    }

    /// The row of the detail page for this figure.
    #[must_use]
    pub fn to_row(&self) -> FigureRowView {
        FigureRowView {
            label: self.label.clone(),
            base: self.value_text(self.base),
            path: self.value_text(self.path),
            change: self.change_text(),
            tone: self.tone(),
            tooltip: self.tooltip(),
        }
    }
}

/// One row of the Figures section of the detail page (screen C, sheet 3).
///
/// The page shows the three columns "your design", "path" and "change" per row; the change is
/// drawn in the better or worse token by `tone`, and in none when it is "same".
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigureRowView {
    /// The figure's caption.
    pub label: String,
    /// The base design's value, with its unit.
    pub base: String,
    /// The path's value, with its unit.
    pub path: String,
    /// The signed change ("−0.8"), or "same" inside the noise band or when it prints as zero.
    pub change: String,
    /// Better, worse or same; neutral figures are always same.
    pub tone: DeltaTone,
    /// The tooltip: both values, or the "about the same" sentence.
    pub tooltip: String,
}

/// One group of rows of the Figures section, with its caption and its muted line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FigureGroupView {
    /// The caption: "Table up", "Rated tilt, to ±30°", "Tilt average to ±90°".
    pub title: String,
    /// The muted line under the caption, empty when there is none.
    pub note: String,
    /// Whether the group's values are still being traced; the page reads "Measuring...".
    pub measuring: bool,
    /// The rows; empty while `measuring`.
    pub rows: Vec<FigureRowView>,
}

/// What the Figures section needs from the stored figures and the user's preference.
#[derive(Debug, Clone, Copy)]
pub struct FigureInputs<'a> {
    /// The base design's figures.
    pub base: &'a PathFigures,
    /// The path's figures.
    pub path: &'a PathFigures,
    /// The "Tilt Average Range" preference, in degrees from table-up.
    pub display_range_deg: u16,
    /// The base's tilt profile traced to 90 degrees, when the app traced it (nothing yet: `None`).
    pub base_wide: Option<&'a TiltWindow>,
    /// The path's tilt profile traced to 90 degrees, when the app traced it.
    pub path_wide: Option<&'a TiltWindow>,
}

/// Where the displayed tilt average of one side comes from.
fn displayed_means(
    figures: &PathFigures,
    wide: Option<&TiltWindow>,
    range_deg: u16,
) -> Option<TiltMeans> {
    tilt_window_means_within(wide.unwrap_or(&figures.tilt), range_deg)
}

/// The figures of one region of a pattern.
#[must_use]
pub const fn region_figures(figures: &PathFigures, region: Region) -> &RegionFigures {
    match region {
        Region::Center => &figures.pattern.center,
        Region::Mid => &figures.pattern.mid,
        Region::Rim => &figures.pattern.rim,
        Region::Face => &figures.pattern.face,
    }
}

/// A pattern percentage as a figure.
fn pattern_spec(label: &str, base: f32, path: f32, direction: Direction) -> FigureSpec {
    FigureSpec::new(
        label,
        f64::from(base),
        f64::from(path),
        direction,
        PATTERN_NOISE_POINTS,
    )
    .with_decimals(0)
    .with_suffix(PERCENT)
}

/// Contrast as a figure: one decimal and the crate's own band for it, in the chip, the row and
/// the sentence alike.
fn contrast_spec(was: f32, now: f32) -> FigureSpec {
    FigureSpec::new(
        "Contrast",
        f64::from(was),
        f64::from(now),
        Direction::HigherBetter,
        CONTRAST_NOISE_POINTS,
    )
    .with_decimals(1)
}

/// The figures of the table-up group, each with its band from [`crate::figure_change`]:
/// brilliance, windowing, extinction, fire, scintillation and contrast.
pub(super) fn table_up_specs(base: &PathFigures, path: &PathFigures) -> Vec<FigureSpec> {
    if !both_measured(base, path) {
        return Vec::new();
    }
    let (was, now) = (&base.table_up, &path.table_up);
    let mut specs = vec![
        FigureSpec::new(
            "Brilliance",
            f64::from(was.brilliance_pct),
            f64::from(now.brilliance_pct),
            Direction::HigherBetter,
            BRILLIANCE_NOISE_POINTS,
        ),
        FigureSpec::new(
            "Windowing",
            f64::from(was.windowing_pct),
            f64::from(now.windowing_pct),
            Direction::LowerBetter,
            WINDOWING_NOISE_POINTS,
        ),
        FigureSpec::new(
            "Extinction",
            f64::from(was.extinction_pct),
            f64::from(now.extinction_pct),
            Direction::LowerBetter,
            EXTINCTION_NOISE_POINTS,
        ),
    ];
    if was.fire_and_scintillation_measured && now.fire_and_scintillation_measured {
        specs.push(
            FigureSpec::new(
                "Fire",
                f64::from(was.fire_index),
                f64::from(now.fire_index),
                Direction::HigherBetter,
                fire_band(f64::from(was.fire_index)),
            )
            .with_suffix(PERCENT),
        );
        specs.push(FigureSpec::new(
            "Scintillation",
            f64::from(was.scintillation_pct),
            f64::from(now.scintillation_pct),
            Direction::HigherBetter,
            SCINTILLATION_NOISE_POINTS,
        ));
    }
    if let Some((before, after)) = was.contrast().zip(now.contrast()) {
        specs.push(contrast_spec(before, after));
    }
    specs
}

/// The rows of the table-up group.
fn table_up_rows(base: &PathFigures, path: &PathFigures) -> Vec<FigureRowView> {
    table_up_specs(base, path)
        .iter()
        .map(FigureSpec::to_row)
        .collect()
}

/// The rows of the rocked group: the pattern figures of the center and of the face.
fn rocked_rows(base: &PathFigures, path: &PathFigures) -> Vec<FigureRowView> {
    let (a, b) = (&base.pattern, &path.pattern);
    let specs = [
        pattern_spec(
            "Center: viewer's reflection",
            a.center.observer_pct,
            b.center.observer_pct,
            Direction::LowerBetter,
        ),
        FigureSpec::new(
            "Center: light mix",
            f64::from(a.center.zone_evenness * 100.0),
            f64::from(b.center.zone_evenness * 100.0),
            Direction::HigherBetter,
            PATTERN_NOISE_POINTS,
        )
        .with_decimals(0),
        pattern_spec(
            "Center: static area",
            a.center.static_pct,
            b.center.static_pct,
            Direction::LowerBetter,
        ),
        pattern_spec(
            "Center: flashes when rocked",
            a.center.flip_pct,
            b.center.flip_pct,
            Direction::HigherBetter,
        ),
        pattern_spec(
            "Center: pattern size",
            a.center.grain_pct,
            b.center.grain_pct,
            Direction::LowerBetter,
        ),
        pattern_spec(
            "Face: sparkle",
            a.face.edge_pct,
            b.face.edge_pct,
            Direction::HigherBetter,
        ),
        pattern_spec(
            "Face: static area",
            a.face.static_pct,
            b.face.static_pct,
            Direction::LowerBetter,
        ),
        pattern_spec(
            "Face: flashes when rocked",
            a.face.flip_pct,
            b.face.flip_pct,
            Direction::HigherBetter,
        ),
        pattern_spec(
            "Face: dark pocket",
            base.dark_pocket_pct,
            path.dark_pocket_pct,
            Direction::LowerBetter,
        ),
        FigureSpec::new(
            "Face: direction spread",
            f64::from(a.face.direction_spread_deg),
            f64::from(b.face.direction_spread_deg),
            Direction::Neutral,
            PATTERN_NOISE_POINTS,
        )
        .with_suffix("\u{b0}"),
    ];
    specs.iter().map(FigureSpec::to_row).collect()
}

/// The windowing figure at a fixed small tilt, used by the target chip and detail row.
fn small_tilt_spec(tilt: u32, before: f32, after: f32) -> FigureSpec {
    FigureSpec::new(
        &format!("Window at {tilt}\u{b0}"),
        f64::from(before),
        f64::from(after),
        Direction::LowerBetter,
        TILT_NOISE_POINTS,
    )
    .with_decimals(0)
    .with_suffix(PERCENT)
}

/// The windowing at 5, 10, 15 and 20 degrees, when both sides hold it.
fn small_tilt_rows(base: &PathFigures, path: &PathFigures) -> Vec<FigureRowView> {
    let (Some(was), Some(now)) = (base.small_tilt_windowing_pct, path.small_tilt_windowing_pct)
    else {
        return Vec::new();
    };
    if !both_measured(base, path) {
        return Vec::new();
    }
    [5_u32, 10, 15, 20]
        .iter()
        .zip(was.iter().zip(&now))
        .map(|(&tilt, (&before, &after))| small_tilt_spec(tilt, before, after).to_row())
        .collect()
}

/// The three rows of a tilt average: brilliance, windowing and extinction.
fn tilt_rows(was: TiltMeans, now: TiltMeans) -> Vec<FigureRowView> {
    let specs = [
        FigureSpec::new(
            "Brilliance",
            f64::from(was.brilliance),
            f64::from(now.brilliance),
            Direction::HigherBetter,
            TILT_NOISE_POINTS,
        ),
        FigureSpec::new(
            "Windowing",
            f64::from(was.windowing),
            f64::from(now.windowing),
            Direction::LowerBetter,
            TILT_NOISE_POINTS,
        ),
        FigureSpec::new(
            "Extinction",
            f64::from(was.extinction),
            f64::from(now.extinction),
            Direction::LowerBetter,
            TILT_NOISE_POINTS,
        ),
    ];
    specs.iter().map(FigureSpec::to_row).collect()
}

/// The rows of the stone group: counts, yield, proportions and the smallest facet.
fn stone_rows(base: &PathFigures, path: &PathFigures) -> Vec<FigureRowView> {
    let (was, now) = (&base.shape, &path.shape);
    let mut specs = vec![
        FigureSpec::new(
            "Facets",
            was.facet_count as f64,
            now.facet_count as f64,
            Direction::LowerBetter,
            0.0,
        )
        .with_decimals(0),
        FigureSpec::new(
            "Tiers",
            was.tier_count as f64,
            now.tier_count as f64,
            Direction::Neutral,
            0.0,
        )
        .with_decimals(0),
    ];
    let optional = [
        (
            "Yield",
            was.volumetric_yield.map(|value| value * 100.0),
            now.volumetric_yield.map(|value| value * 100.0),
            Direction::HigherBetter,
            YIELD_NOISE_POINTS,
            PERCENT,
            1,
        ),
        (
            "Carat weight",
            was.carat_weight,
            now.carat_weight,
            Direction::Neutral,
            0.0,
            " ct",
            3,
        ),
        (
            "Depth",
            was.depth_pct,
            now.depth_pct,
            Direction::Neutral,
            SHAPE_NOISE_POINTS,
            PERCENT,
            1,
        ),
        (
            "Table width",
            was.table_width_pct,
            now.table_width_pct,
            Direction::Neutral,
            SHAPE_NOISE_POINTS,
            PERCENT,
            1,
        ),
        (
            "Crown height",
            was.crown_height_pct,
            now.crown_height_pct,
            Direction::Neutral,
            SHAPE_NOISE_POINTS,
            PERCENT,
            1,
        ),
        (
            "Pavilion depth",
            was.pavilion_depth_pct,
            now.pavilion_depth_pct,
            Direction::Neutral,
            SHAPE_NOISE_POINTS,
            PERCENT,
            1,
        ),
        (
            "Smallest facet",
            was.smallest_facet_mm,
            now.smallest_facet_mm,
            Direction::HigherBetter,
            0.0,
            " mm",
            2,
        ),
    ];
    for (label, before, after, direction, band, suffix, decimals) in optional {
        if let Some((before, after)) = before.zip(after) {
            specs.push(
                FigureSpec::new(label, before, after, direction, band)
                    .with_suffix(suffix)
                    .with_decimals(decimals),
            );
        }
    }
    specs.iter().map(FigureSpec::to_row).collect()
}

/// The groups of the Figures section of the detail page, in their fixed order.
///
/// Table up, Rocked, Window at small tilts, Rated tilt, Tilt average, Stone. The
/// two tilt groups are never put under one caption. The rated group comes first, with its
/// line; the displayed group follows with its own, and is left out when the display range is the
/// run's range (then the rated group's line says so). A displayed group whose entries are not
/// traced yet has `measuring` set and no rows.
#[must_use]
pub fn figure_groups(inputs: &FigureInputs<'_>) -> Vec<FigureGroupView> {
    use super::text::{
        RATED_TILT_LINE, RATED_TILT_LINE_SAME, ROCKED_NOTE, TILT_AVERAGE_LINE, rated_tilt_caption,
        tilt_average_caption,
    };
    let (base, path) = (inputs.base, inputs.path);
    let rated_range = path.tilt_rating_range_deg;
    let same_range = inputs.display_range_deg == rated_range;
    let group = |title: &str, note: &str, rows: Vec<FigureRowView>| FigureGroupView {
        title: title.to_owned(),
        note: note.to_owned(),
        measuring: false,
        rows,
    };
    let measured = both_measured(base, path);
    let unmeasured_note = if measured { "" } else { NOT_MEASURED_NOTE };
    let mut groups = vec![
        group("Table up", unmeasured_note, table_up_rows(base, path)),
        group("Rocked", ROCKED_NOTE, rocked_rows(base, path)),
    ];
    let small = small_tilt_rows(base, path);
    if !small.is_empty() {
        groups.push(group("Window at small tilts", "", small));
    }
    groups.push(group(
        &rated_tilt_caption(rated_range),
        if !measured {
            NOT_MEASURED_NOTE
        } else if same_range {
            RATED_TILT_LINE_SAME
        } else {
            RATED_TILT_LINE
        },
        if measured {
            tilt_rows(base.tilt_means, path.tilt_means)
        } else {
            Vec::new()
        },
    ));
    if !same_range && measured {
        let displayed = displayed_means(base, inputs.base_wide, inputs.display_range_deg).zip(
            displayed_means(path, inputs.path_wide, inputs.display_range_deg),
        );
        let caption = tilt_average_caption(inputs.display_range_deg);
        groups.push(displayed.map_or_else(
            || FigureGroupView {
                measuring: true,
                ..group(&caption, TILT_AVERAGE_LINE, Vec::new())
            },
            |(was, now)| group(&caption, TILT_AVERAGE_LINE, tilt_rows(was, now)),
        ));
    }
    groups.push(group("Stone", "", stone_rows(base, path)));
    groups
}

/// The shares of a region's cells at table-up, in percent: the three parts of a region bar.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RegionSplit {
    /// Bright cells: light that returns (the bar's `Theme.accent-cyan` part).
    pub bright: f32,
    /// The viewer's reflection (the violet part).
    pub reflection: f32,
    /// Dark cells: unlit, leaking or lost (the ASET dark part).
    pub dark: f32,
}

impl From<&RegionFigures> for RegionSplit {
    fn from(figures: &RegionFigures) -> Self {
        Self {
            bright: figures.lit_pct,
            reflection: figures.observer_pct,
            dark: figures.dark_pct,
        }
    }
}

/// One region's pair of bars on the detail page (screen C, "By region").
///
/// The upper bar is the base design, the lower the path.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RegionBarView {
    /// The region's caption: "Center", "Mid" or "Rim".
    pub region: &'static str,
    /// The base design's shares.
    pub base: RegionSplit,
    /// The path's shares.
    pub path: RegionSplit,
}

/// The region bars of a path: center, mid and rim, in that order.
#[must_use]
pub fn region_bars(base: &PathFigures, path: &PathFigures) -> Vec<RegionBarView> {
    [
        ("Center", Region::Center),
        ("Mid", Region::Mid),
        ("Rim", Region::Rim),
    ]
    .iter()
    .map(|&(name, region)| RegionBarView {
        region: name,
        base: RegionSplit::from(region_figures(base, region)),
        path: RegionSplit::from(region_figures(path, region)),
    })
    .collect()
}

/// The pose of the rocked picture of a card: one of the eight poses at 10 degrees of tilt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RockedPose {
    /// The profile axis, 0 to 3, in the order of the tilt profile.
    pub axis: u32,
    /// The signed tilt in degrees: -10 or +10.
    pub tilt_deg: i32,
}

impl RockedPose {
    /// The first pose of the profile: the first axis, tilted the negative way. The "Your design now"
    /// tile uses it, and a card whose profile is not at hand.
    pub const FIRST: Self = Self {
        axis: 0,
        tilt_deg: -ROCKED_TILT_DEG,
    };
}

/// Whether a window holds the entries at 10 degrees on the four axes.
fn holds_rocked_poses(window: &TiltWindow) -> bool {
    usize::from(window.max_tilt_deg) >= ROCKED_STEP && window.axes.len() >= PROFILE_AXES
}

/// The pose where the path differs most from the base.
///
/// Of the eight poses at 10 degrees of the tilt profile, the one with the largest sum of the
/// absolute changes in brilliance and windowing; the first in the profile's order (axis by axis,
/// the negative tilt before the positive) on a tie. [`RockedPose::FIRST`] when a profile does not
/// hold the entries.
#[must_use]
pub fn rocked_pose(base: &PathFigures, path: &PathFigures) -> RockedPose {
    if !holds_rocked_poses(&base.tilt) || !holds_rocked_poses(&path.tilt) {
        return RockedPose::FIRST;
    }
    let mut best = (RockedPose::FIRST, f32::NEG_INFINITY);
    let entries = [
        (TABLE_UP_ENTRY - ROCKED_STEP, -ROCKED_TILT_DEG),
        (TABLE_UP_ENTRY + ROCKED_STEP, ROCKED_TILT_DEG),
    ];
    for (axis, (before, after)) in base
        .tilt
        .axes
        .iter()
        .zip(&path.tilt.axes)
        .take(PROFILE_AXES)
        .enumerate()
    {
        for (entry, tilt_deg) in entries {
            let change = (after.brilliance[entry] - before.brilliance[entry]).abs()
                + (after.windowing[entry] - before.windowing[entry]).abs();
            if change > best.1 {
                best = (
                    RockedPose {
                        axis: u32::try_from(axis).unwrap_or(0),
                        tilt_deg,
                    },
                    change,
                );
            }
        }
    }
    best.0
}
