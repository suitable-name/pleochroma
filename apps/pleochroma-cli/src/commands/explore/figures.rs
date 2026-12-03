//! The figures of one path (or of the base design) as rows, and the changes between two rows.
//!
//! One list of rows serves the text report, the JSON and the CSV, so their keys and decimals
//! cannot drift apart. The tilt rows are the figures of the rated range (`PathFigures::tilt_means`);
//! the arrays of the stored tilt profile are never read here, because they hold entries only up to
//! the run's range.

use crate::format::{PERCENT_DECIMALS, fixed, fixed_or_na, round_to};
use pleochroma_cut_core::explore::PathFigures;

/// The decimals of a count.
const COUNT_DECIMALS: usize = 0;

/// The decimals of a length in millimeters or a weight in carat.
const SIZE_DECIMALS: usize = 3;

/// The decimals of a fire index.
const INDEX_DECIMALS: usize = 2;

/// Which block of the report a figure belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Group {
    /// The table-up pose.
    TableUp,
    /// The tilt the run rated on, to the run's range.
    RatedTilt,
    /// The windowing at 5, 10, 15 and 20 degrees of tilt.
    SmallTilt,
    /// The pattern of the center.
    PatternCenter,
    /// The pattern of the whole face.
    PatternFace,
    /// The shape of the stone and its yield.
    Stone,
}

impl Group {
    /// The heading of the group; the rated tilt names the range the run rated on.
    pub(super) fn heading(self, rating_range_deg: u16) -> String {
        match self {
            Self::TableUp => "Table up".to_string(),
            Self::RatedTilt => format!("Rated tilt, to \u{b1}{rating_range_deg}\u{b0}"),
            Self::SmallTilt => "Windowing at small tilts".to_string(),
            Self::PatternCenter => "Pattern, center".to_string(),
            Self::PatternFace => "Pattern, whole face".to_string(),
            Self::Stone => "Stone".to_string(),
        }
    }
}

/// One figure: its key, its label, its value and how many decimals it prints.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Row {
    /// The block it belongs to.
    pub(super) group: Group,
    /// The key in JSON and CSV.
    pub(super) key: &'static str,
    /// The label in the text report.
    pub(super) label: &'static str,
    /// The value; `None` when the run did not measure it.
    pub(super) value: Option<f64>,
    /// The decimals of the value and of its change.
    pub(super) decimals: usize,
}

impl Row {
    /// The value as the text report prints it.
    pub(super) fn value_text(&self) -> String {
        fixed_or_na(self.value, self.decimals)
    }

    /// The change from `base` to this row as the text report prints it: signed, `0.00` when it
    /// rounds to nothing, `n/a` when either value is missing.
    pub(super) fn change_text(&self, base: &Self) -> String {
        change(base.value, self.value).map_or_else(
            || "n/a".to_string(),
            |difference| {
                let places = i32::try_from(self.decimals).unwrap_or(0);
                if round_to(difference, places) == 0.0 {
                    fixed(0.0, self.decimals)
                } else {
                    format!("{difference:+.prec$}", prec = self.decimals)
                }
            },
        )
    }
}

/// The change from `before` to `now`, when both are known.
pub(super) fn change(before: Option<f64>, now: Option<f64>) -> Option<f64> {
    Some(now? - before?)
}

/// A row of a percentage or a score.
fn percent(group: Group, key: &'static str, label: &'static str, value: f32) -> Row {
    Row {
        group,
        key,
        label,
        value: Some(f64::from(value)),
        decimals: PERCENT_DECIMALS,
    }
}

/// A row of a value that may be missing.
const fn optional(
    group: Group,
    key: &'static str,
    label: &'static str,
    value: Option<f64>,
    decimals: usize,
) -> Row {
    Row {
        group,
        key,
        label,
        value,
        decimals,
    }
}

/// A row of a whole count.
fn count(group: Group, key: &'static str, label: &'static str, value: usize) -> Row {
    let value = u32::try_from(value).map_or_else(|_| f64::from(u32::MAX), f64::from);
    optional(group, key, label, Some(value), COUNT_DECIMALS)
}

/// The table-up rows.
fn table_up_rows(figures: &PathFigures) -> Vec<Row> {
    let up = &figures.table_up;
    vec![
        percent(
            Group::TableUp,
            "table_up_brilliance_pct",
            "Brilliance",
            up.brilliance_pct,
        ),
        percent(
            Group::TableUp,
            "table_up_windowing_pct",
            "Windowing",
            up.windowing_pct,
        ),
        percent(
            Group::TableUp,
            "table_up_extinction_pct",
            "Extinction",
            up.extinction_pct,
        ),
        optional(
            Group::TableUp,
            "table_up_fire_index",
            "Fire index",
            Some(f64::from(up.fire_index)),
            INDEX_DECIMALS,
        ),
        percent(
            Group::TableUp,
            "table_up_scintillation_pct",
            "Scintillation",
            up.scintillation_pct,
        ),
        optional(
            Group::TableUp,
            "table_up_contrast",
            "Contrast",
            up.contrast().map(f64::from),
            PERCENT_DECIMALS,
        ),
    ]
}

/// The rows of the rated tilt (the means over the run's range) and of the small tilts.
fn tilt_rows(figures: &PathFigures) -> Vec<Row> {
    let means = &figures.tilt_means;
    let small = figures.small_tilt_windowing_pct;
    let at = |position: usize| small.map(|values| f64::from(values[position]));
    vec![
        percent(
            Group::RatedTilt,
            "rated_tilt_brilliance_pct",
            "Brilliance",
            means.brilliance,
        ),
        percent(
            Group::RatedTilt,
            "rated_tilt_windowing_pct",
            "Windowing",
            means.windowing,
        ),
        percent(
            Group::RatedTilt,
            "rated_tilt_extinction_pct",
            "Extinction",
            means.extinction,
        ),
        optional(
            Group::SmallTilt,
            "pattern_window_tilt_5_pct",
            "At 5 degrees",
            at(0),
            PERCENT_DECIMALS,
        ),
        optional(
            Group::SmallTilt,
            "pattern_window_tilt_10_pct",
            "At 10 degrees",
            at(1),
            PERCENT_DECIMALS,
        ),
        optional(
            Group::SmallTilt,
            "pattern_window_tilt_15_pct",
            "At 15 degrees",
            at(2),
            PERCENT_DECIMALS,
        ),
        optional(
            Group::SmallTilt,
            "pattern_window_tilt_20_pct",
            "At 20 degrees",
            at(3),
            PERCENT_DECIMALS,
        ),
    ]
}

/// The rows of the pattern of the center and of the whole face (the grid the run reports).
fn pattern_rows(figures: &PathFigures) -> Vec<Row> {
    let center = &figures.pattern.center;
    let face = &figures.pattern.face;
    vec![
        percent(
            Group::PatternCenter,
            "pattern_center_observer_pct",
            "Viewer's reflection",
            center.observer_pct,
        ),
        percent(
            Group::PatternCenter,
            "pattern_center_light_mix",
            "Light mix",
            center.zone_evenness * 100.0,
        ),
        percent(
            Group::PatternCenter,
            "pattern_center_static_pct",
            "Static area",
            center.static_pct,
        ),
        percent(
            Group::PatternCenter,
            "pattern_center_flip_pct",
            "Flashes when rocked",
            center.flip_pct,
        ),
        percent(
            Group::PatternCenter,
            "pattern_center_grain_pct",
            "Pattern size",
            center.grain_pct,
        ),
        count(
            Group::PatternCenter,
            "pattern_center_virtual_facets",
            "Virtual facets",
            usize::try_from(center.virtual_facets).unwrap_or(usize::MAX),
        ),
        percent(
            Group::PatternFace,
            "pattern_face_observer_pct",
            "Viewer's reflection",
            face.observer_pct,
        ),
        percent(
            Group::PatternFace,
            "pattern_face_static_pct",
            "Static area",
            face.static_pct,
        ),
        percent(
            Group::PatternFace,
            "pattern_face_flip_pct",
            "Flashes when rocked",
            face.flip_pct,
        ),
        percent(
            Group::PatternFace,
            "pattern_face_edge_pct",
            "Sparkle",
            face.edge_pct,
        ),
        percent(
            Group::PatternFace,
            "pattern_dark_pocket_pct",
            "Dark pocket",
            figures.dark_pocket_pct,
        ),
    ]
}

/// The rows of the stone: yield, proportions and counts.
fn stone_rows(figures: &PathFigures) -> Vec<Row> {
    let shape = &figures.shape;
    vec![
        optional(
            Group::Stone,
            "yield_pct",
            "Yield",
            shape.volumetric_yield.map(|fraction| fraction * 100.0),
            PERCENT_DECIMALS,
        ),
        optional(
            Group::Stone,
            "carat_weight",
            "Weight, carat",
            shape.carat_weight,
            SIZE_DECIMALS,
        ),
        optional(
            Group::Stone,
            "depth_pct_of_width",
            "Depth, percent of width",
            shape.depth_pct,
            PERCENT_DECIMALS,
        ),
        optional(
            Group::Stone,
            "table_width_pct_of_width",
            "Table, percent of width",
            shape.table_width_pct,
            PERCENT_DECIMALS,
        ),
        optional(
            Group::Stone,
            "crown_height_pct_of_width",
            "Crown height, percent of width",
            shape.crown_height_pct,
            PERCENT_DECIMALS,
        ),
        optional(
            Group::Stone,
            "pavilion_depth_pct_of_width",
            "Pavilion depth, percent of width",
            shape.pavilion_depth_pct,
            PERCENT_DECIMALS,
        ),
        optional(
            Group::Stone,
            "smallest_facet_mm",
            "Smallest facet, mm",
            shape.smallest_facet_mm,
            SIZE_DECIMALS,
        ),
        count(Group::Stone, "facet_count", "Facets", shape.facet_count),
        count(Group::Stone, "tier_count", "Tiers", shape.tier_count),
    ]
}

/// Every figure of `figures`, in the order of the report.
pub(super) fn rows(figures: &PathFigures) -> Vec<Row> {
    let mut all = table_up_rows(figures);
    all.extend(tilt_rows(figures));
    all.extend(pattern_rows(figures));
    all.extend(stone_rows(figures));
    all
}

/// The groups in the order the report prints them.
pub(super) const GROUPS: [Group; 6] = [
    Group::TableUp,
    Group::RatedTilt,
    Group::SmallTilt,
    Group::PatternCenter,
    Group::PatternFace,
    Group::Stone,
];
