//! The figures of Design Paths as view data: rows with "same", region bars, the sheet changes.
//!
//! Every figure of blueprint 5.1 is shown as the path's value and its change against the base of
//! the run (5.3): points for percentages, relative percent for yield, counts for facets. A change
//! inside the noise band of its figure is printed as "same". The bands are named constants with the
//! start values of the blueprint until the owner's calibration sessions measure them.
//!
//! The tilt profile of a path is read only through `tilt_window_means_within` (and the stored
//! means), never as raw arrays outside its range; the one exception is [`rocked_pose`], which reads
//! the entries of 10 degrees of tilt, inside both rating ranges.

use crate::live_deltas::{DeltaTone, signed};
use pleochroma::color::metrics::{RegionFigures, TiltMeans, TiltWindow, tilt_window_means_within};
use pleochroma_cut_core::{
    ConstraintTier, CutSheetRow, CuttingSheet, Design,
    design::TierRef,
    explore::{PathFigures, Region, WeaknessKind as Kind},
    format_sheet_indices,
};

/// The noise band of a table-up percentage (brilliance, windowing, extinction), in points.
///
/// A start value until the calibration sessions measure it on two shifted grids.
pub const NOISE_TABLE_UP_POINTS: f64 = 0.2;

/// The noise band of a rated or displayed tilt average, in points. A start value.
pub const NOISE_TILT_POINTS: f64 = 0.2;

/// The noise band of a pattern figure (a percentage of cells), in points. A start value.
pub const NOISE_PATTERN_POINTS: f64 = 1.5;

/// The noise band of the fire index. A start value.
pub const NOISE_FIRE_INDEX: f64 = 0.05;

/// The noise band of scintillation, in points. A start value.
pub const NOISE_SCINTILLATION_POINTS: f64 = 1.0;

/// The noise band of a proportion (depth, table width, crown height), in points. A start value.
pub const NOISE_SHAPE_POINTS: f64 = 0.2;

/// The noise band of the yield, in points. A start value.
pub const NOISE_YIELD_POINTS: f64 = 0.1;

/// The word printed in the change column inside the noise band.
pub const SAME_TEXT: &str = "same";

/// The tooltip of a figure that changed inside its noise band.
pub const SAME_TOOLTIP: &str = "Within the noise band, about the same.";

/// The text of a displayed tilt group whose entries are still being traced.
pub const MEASURING_TEXT: &str = "Measuring\u{2026}";

/// The tilt of the rocked picture of a card, in degrees.
pub const ROCKED_TILT_DEG: i32 = 10;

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
    /// The noise band: a change up to this size is "same".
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

    /// Whether the change is inside the noise band.
    #[must_use]
    pub fn is_same(&self) -> bool {
        self.change().abs() <= self.band
    }

    /// Whether the path's value is better than the base's, past the noise band.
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

    /// The change as text: "same" inside the noise band, else the signed number.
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
                "{}: your design {}, this path {}.",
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
    /// The signed change ("−0.8"), or "same" inside the noise band.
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
    /// Whether the group's values are still being traced; the page reads "Measuring…".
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
        NOISE_PATTERN_POINTS,
    )
    .with_decimals(0)
    .with_suffix(PERCENT)
}

/// The figure a detector is about, for the card's first chip and the sentence's main effect.
///
/// `None` when the figures the detector reads are not there (no tilt profile, no zone figures).
#[must_use]
pub fn target_figure(
    kind: Kind,
    region: Region,
    base: &PathFigures,
    path: &PathFigures,
) -> Option<FigureSpec> {
    let (a, b) = (&base.pattern, &path.pattern);
    match kind {
        Kind::ViewerReflection => Some(
            pattern_spec(
                "Center reflection",
                a.center.observer_pct,
                b.center.observer_pct,
                Direction::LowerBetter,
            )
            .with_noun("the viewer's reflection in the center"),
        ),
        Kind::OneNoteCenter => Some(
            FigureSpec::new(
                "Center light mix",
                f64::from(a.center.zone_evenness * 100.0),
                f64::from(b.center.zone_evenness * 100.0),
                Direction::HigherBetter,
                NOISE_PATTERN_POINTS,
            )
            .with_decimals(0)
            .with_noun("the light mix of the center"),
        ),
        Kind::Static if region == Region::Face => Some(
            pattern_spec(
                "Static area",
                a.face.static_pct,
                b.face.static_pct,
                Direction::LowerBetter,
            )
            .with_noun("the static area of the stone"),
        ),
        Kind::Static => Some(
            pattern_spec(
                "Center static",
                a.center.static_pct,
                b.center.static_pct,
                Direction::LowerBetter,
            )
            .with_noun("the static area of the center"),
        ),
        Kind::CoarseCenter => Some(
            pattern_spec(
                "Center pattern size",
                a.center.grain_pct,
                b.center.grain_pct,
                Direction::LowerBetter,
            )
            .with_noun("the pattern size of the center"),
        ),
        other => later_target(other, base, path),
    }
}

/// The target figure of the detectors S5 to S12.
fn later_target(kind: Kind, base: &PathFigures, path: &PathFigures) -> Option<FigureSpec> {
    let (a, b) = (&base.pattern, &path.pattern);
    match kind {
        Kind::SmallTiltWindow => small_window_figure(base, path),
        Kind::DarkPocket => Some(
            pattern_spec(
                "Dark pocket",
                base.dark_pocket_pct,
                path.dark_pocket_pct,
                Direction::LowerBetter,
            )
            .with_noun("the dark patch"),
        ),
        Kind::LowContrast => {
            base.table_up
                .contrast()
                .zip(path.table_up.contrast())
                .map(|(was, now)| {
                    FigureSpec::new(
                        "Contrast",
                        f64::from(was),
                        f64::from(now),
                        Direction::HigherBetter,
                        NOISE_PATTERN_POINTS,
                    )
                    .with_decimals(0)
                })
        }
        Kind::WeakFire => Some(
            FigureSpec::new(
                "Fire",
                f64::from(base.table_up.fire_index),
                f64::from(path.table_up.fire_index),
                Direction::HigherBetter,
                NOISE_FIRE_INDEX,
            )
            .with_decimals(2),
        ),
        Kind::WeakSparkle => Some(
            pattern_spec(
                "Sparkle",
                a.face.edge_pct,
                b.face.edge_pct,
                Direction::HigherBetter,
            )
            .with_noun("the sparkle"),
        ),
        Kind::YieldOrDepth => yield_or_depth_figure(base, path),
        Kind::Cuttability => Some(
            FigureSpec::new(
                "Facets",
                base.shape.facet_count as f64,
                path.shape.facet_count as f64,
                Direction::LowerBetter,
                0.0,
            )
            .with_decimals(0)
            .with_noun("the facet count"),
        ),
        Kind::DarkCenter => Some(
            pattern_spec(
                "Center bright",
                a.center.lit_pct,
                b.center.lit_pct,
                Direction::HigherBetter,
            )
            .with_noun("the brightness of the center"),
        ),
        Kind::ViewerReflection | Kind::OneNoteCenter | Kind::Static | Kind::CoarseCenter => None,
    }
}

/// The windowing at the small tilt where the base is worst (5, 10 or 15 degrees).
fn small_window_figure(base: &PathFigures, path: &PathFigures) -> Option<FigureSpec> {
    let (was, now) = (
        base.small_tilt_windowing_pct?,
        path.small_tilt_windowing_pct?,
    );
    let tilts = [5_u32, 10, 15];
    let worst = (0..tilts.len()).fold(
        0,
        |best, index| {
            if was[index] > was[best] { index } else { best }
        },
    );
    let tilt = tilts[worst];
    Some(
        pattern_spec(
            &format!("Window at {tilt}\u{b0}"),
            was[worst],
            now[worst],
            Direction::LowerBetter,
        )
        .with_noun(&format!("the window at {tilt}\u{b0}")),
    )
}

/// The yield when both sides have one, else the depth.
fn yield_or_depth_figure(base: &PathFigures, path: &PathFigures) -> Option<FigureSpec> {
    if let Some((was, now)) = base.shape.volumetric_yield.zip(path.shape.volumetric_yield) {
        return Some(
            FigureSpec::new(
                "Yield",
                was * 100.0,
                now * 100.0,
                Direction::HigherBetter,
                NOISE_YIELD_POINTS,
            )
            .with_suffix(PERCENT)
            .with_noun("the yield"),
        );
    }
    let (was, now) = base.shape.depth_pct.zip(path.shape.depth_pct)?;
    Some(
        FigureSpec::new(
            "Depth",
            was,
            now,
            Direction::LowerBetter,
            NOISE_SHAPE_POINTS,
        )
        .with_suffix(PERCENT)
        .with_noun("the depth"),
    )
}

/// The rows of the table-up group.
fn table_up_rows(base: &PathFigures, path: &PathFigures) -> Vec<FigureRowView> {
    let (was, now) = (&base.table_up, &path.table_up);
    let mut specs = vec![
        FigureSpec::new(
            "Brilliance",
            f64::from(was.brilliance_pct),
            f64::from(now.brilliance_pct),
            Direction::HigherBetter,
            NOISE_TABLE_UP_POINTS,
        ),
        FigureSpec::new(
            "Windowing",
            f64::from(was.windowing_pct),
            f64::from(now.windowing_pct),
            Direction::LowerBetter,
            NOISE_TABLE_UP_POINTS,
        ),
        FigureSpec::new(
            "Extinction",
            f64::from(was.extinction_pct),
            f64::from(now.extinction_pct),
            Direction::LowerBetter,
            NOISE_TABLE_UP_POINTS,
        ),
    ];
    if was.fire_and_scintillation_measured && now.fire_and_scintillation_measured {
        specs.push(
            FigureSpec::new(
                "Fire",
                f64::from(was.fire_index),
                f64::from(now.fire_index),
                Direction::HigherBetter,
                NOISE_FIRE_INDEX,
            )
            .with_decimals(2),
        );
        specs.push(FigureSpec::new(
            "Scintillation",
            f64::from(was.scintillation_pct),
            f64::from(now.scintillation_pct),
            Direction::HigherBetter,
            NOISE_SCINTILLATION_POINTS,
        ));
    }
    if let Some((before, after)) = was.contrast().zip(now.contrast()) {
        specs.push(
            FigureSpec::new(
                "Contrast",
                f64::from(before),
                f64::from(after),
                Direction::HigherBetter,
                NOISE_PATTERN_POINTS,
            )
            .with_decimals(0),
        );
    }
    specs.iter().map(FigureSpec::to_row).collect()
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
            NOISE_PATTERN_POINTS,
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
            NOISE_PATTERN_POINTS,
        )
        .with_suffix("\u{b0}"),
    ];
    specs.iter().map(FigureSpec::to_row).collect()
}

/// The windowing at 5, 10, 15 and 20 degrees, when both sides hold it.
fn small_tilt_rows(base: &PathFigures, path: &PathFigures) -> Vec<FigureRowView> {
    let (Some(was), Some(now)) = (base.small_tilt_windowing_pct, path.small_tilt_windowing_pct)
    else {
        return Vec::new();
    };
    [5_u32, 10, 15, 20]
        .iter()
        .zip(was.iter().zip(&now))
        .map(|(tilt, (before, after))| {
            pattern_spec(
                &format!("Window at {tilt}\u{b0}"),
                *before,
                *after,
                Direction::LowerBetter,
            )
            .to_row()
        })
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
            NOISE_TILT_POINTS,
        ),
        FigureSpec::new(
            "Windowing",
            f64::from(was.windowing),
            f64::from(now.windowing),
            Direction::LowerBetter,
            NOISE_TILT_POINTS,
        ),
        FigureSpec::new(
            "Extinction",
            f64::from(was.extinction),
            f64::from(now.extinction),
            Direction::LowerBetter,
            NOISE_TILT_POINTS,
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
            NOISE_YIELD_POINTS,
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
            NOISE_SHAPE_POINTS,
            PERCENT,
            1,
        ),
        (
            "Table width",
            was.table_width_pct,
            now.table_width_pct,
            Direction::Neutral,
            NOISE_SHAPE_POINTS,
            PERCENT,
            1,
        ),
        (
            "Crown height",
            was.crown_height_pct,
            now.crown_height_pct,
            Direction::Neutral,
            NOISE_SHAPE_POINTS,
            PERCENT,
            1,
        ),
        (
            "Pavilion depth",
            was.pavilion_depth_pct,
            now.pavilion_depth_pct,
            Direction::Neutral,
            NOISE_SHAPE_POINTS,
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
/// Table up, Rocked, Window at small tilts, Rated tilt, Tilt average, Stone (blueprint 6.4). The
/// two tilt groups are never put under one caption (5.2). The rated group comes first, with its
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
    let mut groups = vec![
        group("Table up", "", table_up_rows(base, path)),
        group("Rocked", ROCKED_NOTE, rocked_rows(base, path)),
    ];
    let small = small_tilt_rows(base, path);
    if !small.is_empty() {
        groups.push(group("Window at small tilts", "", small));
    }
    groups.push(group(
        &rated_tilt_caption(rated_range),
        if same_range {
            RATED_TILT_LINE_SAME
        } else {
            RATED_TILT_LINE
        },
        tilt_rows(base.tilt_means, path.tilt_means),
    ));
    if !same_range {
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

/// The pose where the path differs most from the base (blueprint 6.3).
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

/// Which kind of change a tier row of the sheet is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetChangeTag {
    /// A tier the path adds.
    New,
    /// A tier the path keeps and changes (angle, indices, meet or depth rule).
    Changed,
    /// A tier of the base the path takes away.
    Removed,
}

impl SheetChangeTag {
    /// The pill's text: "New", "Changed" or "Removed".
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::New => "New",
            Self::Changed => "Changed",
            Self::Removed => "Removed",
        }
    }
}

/// One row of "What changes on the sheet" (screen C, sheet 3): a tier that is new, changed or removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SheetChangeRowView {
    /// The pill: new, changed or removed.
    pub tag: SheetChangeTag,
    /// The tier's place in the cutting order of its own sheet, from 1.
    pub order: u32,
    /// The tier's code on the sheet: "P4".
    pub code: String,
    /// The tier's name.
    pub name: String,
    /// The tier before: "40.75° 0 16 32", empty for a new tier.
    pub from: String,
    /// The tier after, empty for a removed tier.
    pub to: String,
    /// The meet text the sheet prints for the tier after: "Meet P1, P2", empty for a removed tier.
    pub meets: String,
}

/// A sheet row's angle and index set as one text: "40.75° 0 16 32".
fn describe_row(row: &CutSheetRow) -> String {
    format!(
        "{:.2}\u{b0} {}",
        row.angle_deg,
        format_sheet_indices(&row.indices)
    )
}

/// The flat tiers of `design` with their sheet rows, in cutting order.
fn flat_rows<'a>(design: &Design, sheet: &'a CuttingSheet) -> Vec<(usize, &'a CutSheetRow)> {
    design
        .cutting_order()
        .into_iter()
        .zip(&sheet.rows)
        .filter_map(|(tier, row)| match tier {
            TierRef::Flat(index) => Some((index, row)),
            TierRef::Concave(_) => None,
        })
        .collect()
}

/// Whether a tier that both designs hold differs, in what it cuts or in what the sheet prints.
fn tier_differs(
    before: (&ConstraintTier, &CutSheetRow),
    after: (&ConstraintTier, &CutSheetRow),
) -> bool {
    before.0.angle_deg != after.0.angle_deg
        || before.0.indices != after.0.indices
        || before.0.constraint != after.0.constraint
        || before.1.meet_instruction != after.1.meet_instruction
}

/// The row count as a sheet order.
fn order_of(row: &CutSheetRow) -> u32 {
    u32::try_from(row.sequence).unwrap_or(u32::MAX)
}

/// The tier rows a path changes on the cutting sheet, with the meet text each will print.
///
/// Tiers are matched by their `TierId`, so a tier that moved position is still the same tier. New
/// and changed rows come in the cutting order of the path's sheet, removed rows after them in the
/// base's cutting order. Empty when either design does not solve or has no sheet. Concave tiers
/// are not changed by any move and are left out.
#[must_use]
pub fn sheet_change_rows(base: &Design, path: &Design) -> Vec<SheetChangeRowView> {
    let (Ok(base_solved), Ok(path_solved)) = (base.solve(), path.solve()) else {
        return Vec::new();
    };
    let (Ok(base_sheet), Ok(path_sheet)) = (
        base.try_cutting_sheet(&base_solved),
        path.try_cutting_sheet(&path_solved),
    ) else {
        return Vec::new();
    };
    let base_rows = flat_rows(base, &base_sheet);
    let path_rows = flat_rows(path, &path_sheet);
    let mut rows = Vec::new();
    for &(tier, row) in &path_rows {
        let Some(after) = path.tiers.get(tier) else {
            continue;
        };
        let earlier = path
            .tier_id_at(tier)
            .and_then(|id| base.index_of_tier_id(id));
        let shown = |tag: SheetChangeTag, from: String| SheetChangeRowView {
            tag,
            order: order_of(row),
            code: row.code.clone(),
            name: row.name.clone(),
            from,
            to: describe_row(row),
            meets: row.meet_instruction.clone(),
        };
        let Some(index) = earlier else {
            rows.push(shown(SheetChangeTag::New, String::new()));
            continue;
        };
        let before = base.tiers.get(index).zip(
            base_rows
                .iter()
                .find(|(position, _)| *position == index)
                .map(|(_, before_row)| *before_row),
        );
        if let Some(before) = before
            && tier_differs(before, (after, row))
        {
            rows.push(shown(SheetChangeTag::Changed, describe_row(before.1)));
        }
    }
    for &(tier, row) in &base_rows {
        let kept = base
            .tier_id_at(tier)
            .is_some_and(|id| path.index_of_tier_id(id).is_some());
        if !kept {
            rows.push(SheetChangeRowView {
                tag: SheetChangeTag::Removed,
                order: order_of(row),
                code: row.code.clone(),
                name: row.name.clone(),
                from: describe_row(row),
                to: String::new(),
                meets: String::new(),
            });
        }
    }
    rows
}
