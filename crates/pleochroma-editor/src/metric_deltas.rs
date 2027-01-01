//! "Deltas in words": the optical figures of two stones side by side, and a few plain
//! sentences about what changed between them.
//!
//! The compare window shows the table-up figures of the "before" and the "after" stone
//! ([`OpticalFigures`]: brilliance, windowing, extinction, fire, scintillation and, when
//! the stone was traced, Contrast and the zone shares) and
//! can add the tilt averages ([`TiltAverages`], the mean over four axes and the tilts up to
//! the displayed range from table up, by default every tilt to 90 degrees).
//! [`describe_metric_deltas`] turns the two sets into one to three short sentences,
//! [`metric_rows`] into the rows of the small table beside them.
//!
//! # Noise thresholds
//!
//! Two stones are never measured to the last digit. A small change (a facet edge sliding
//! across a ray) is not something a cutter can see, so a figure that moved by no more than its
//! threshold reads "about the same" instead of being reported as a gain or a loss. The
//! thresholds are the noise bands of [`crate::figure_change`].
//!
//! A frosted stone is noisier still: its figures are a sampled estimate, repeatable for the same
//! design but moving a little with every tiny angle change (Fire and Scintillation most). The
//! thresholds were sized for polished stones and are kept for frosted ones, so a frosted
//! comparison can read a small real change as "about the same" or a small noise as a change.
//!
//! The measuring functions ([`measure_table_up`], [`measure_tilt_average`]) are plain
//! calls into `pleochroma::color::metrics`; they hold no state. The tilt sweep runs on
//! the core's scoped worker threads (an inline loop on wasm), so a front end calls them
//! off its UI thread.

use crate::{
    figure_change::{
        ASET_NOISE_POINTS, BRILLIANCE_NOISE_POINTS, CONTRAST_NOISE_POINTS, EXTINCTION_NOISE_POINTS,
        FIRE_NOISE_FLOOR, FIRE_NOISE_RELATIVE, PATTERN_NOISE_POINTS, SCINTILLATION_NOISE_POINTS,
        TILT_NOISE_POINTS, WINDOWING_NOISE_POINTS, signed,
    },
    figure_limits::REFLECTION_GONE_PCT,
    live_deltas::DeltaFigure,
    sweep::TiltAverages,
    words::lower_first,
};
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{AsetAreaShares, PatternFigures},
};

mod measure;

pub use measure::{
    DEFAULT_DISPLAY_TILT_WINDOW_DEG, DISPLAY_TILT_WINDOW_CHOICES_DEG, any_axis_profile_measured,
    average_axis_profiles, average_axis_profiles_within, display_tilt_window_caption,
    display_tilt_window_plain, measure_table_up, measure_table_up_finished, measure_table_up_geom,
    measure_tilt_average, measure_tilt_average_finished, measure_tilt_average_geom,
    measure_tilt_average_within_finished, measure_tilt_profiles_finished,
    normalize_display_tilt_window_deg, tilt_angles_within, tilt_sentence_lead,
};

/// The subject of the sentences in the compare window: the "after" side.
pub const DEFAULT_SUBJECT: &str = "The after design";

/// The table-up figures of one stone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpticalFigures {
    /// Share of the light returned to the eye, percent (higher is better).
    pub brilliance_pct: f32,
    /// Share of the face that is a window, percent (lower is better).
    pub windowing_pct: f32,
    /// Share of the face that reads dark and is no window, percent (lower is better).
    pub extinction_pct: f32,
    /// Fire, percent of the light that falls on the face (higher is more fire).
    pub fire_index: f32,
    /// Scintillation, percent (higher is more sparkle).
    pub scintillation_pct: f32,
    /// The zone shares (ASET-style) and Contrast; `None` when the stone was not traced for
    /// them.
    pub aset: Option<AsetAreaShares>,
}

/// One of the figures the sentences talk about, in the order of importance.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeltaMetric {
    /// Brilliance: how bright the stone looks face-up.
    Brilliance,
    /// Windowing: see-through areas.
    Windowing,
    /// Extinction: dark areas.
    Extinction,
    /// Fire: the colored flashes.
    Fire,
    /// Scintillation: the on-off sparkle.
    Scintillation,
    /// Contrast: how finely the viewer's own shadow is broken up across the face.
    Contrast,
}

impl DeltaMetric {
    /// Every figure, most important first: the three that decide how the stone looks,
    /// then fire, scintillation and Contrast.
    pub const ALL: [Self; 6] = [
        Self::Brilliance,
        Self::Windowing,
        Self::Extinction,
        Self::Fire,
        Self::Scintillation,
        Self::Contrast,
    ];

    /// The Live Deltas figure of the same name; its unit is the one the figure is shown with.
    pub(crate) const fn figure(self) -> DeltaFigure {
        match self {
            Self::Brilliance => DeltaFigure::Brilliance,
            Self::Windowing => DeltaFigure::Windowing,
            Self::Extinction => DeltaFigure::Extinction,
            Self::Fire => DeltaFigure::Fire,
            Self::Scintillation => DeltaFigure::Scintillation,
            Self::Contrast => DeltaFigure::Contrast,
        }
    }

    /// The name of the figure.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Brilliance => "Brilliance",
            Self::Windowing => "Windowing",
            Self::Extinction => "Extinction",
            Self::Fire => "Fire",
            Self::Scintillation => "Scintillation",
            Self::Contrast => "Contrast",
        }
    }

    /// The name of the figure's tilt average. Contrast has no tilt average, so it keeps its
    /// own name.
    #[must_use]
    pub const fn tilt_label(self) -> &'static str {
        match self {
            Self::Brilliance => "Tilt Brilliance",
            Self::Windowing => "Tilt Windowing",
            Self::Extinction => "Tilt Extinction",
            Self::Fire => "Tilt Fire",
            Self::Scintillation => "Tilt Scintillation",
            Self::Contrast => "Contrast",
        }
    }

    /// Whether a larger figure is the better one.
    #[must_use]
    pub const fn higher_is_better(self) -> bool {
        !matches!(self, Self::Windowing | Self::Extinction)
    }

    /// Whether the figure is one of the three that lead the sentences.
    #[must_use]
    pub const fn is_main(self) -> bool {
        matches!(self, Self::Brilliance | Self::Windowing | Self::Extinction)
    }

    /// The figure of `figures`; NaN for Contrast when the stone carries no zone figures, so
    /// that [`judge`] leaves it out.
    #[must_use]
    pub const fn value(self, figures: &OpticalFigures) -> f32 {
        match self {
            Self::Brilliance => figures.brilliance_pct,
            Self::Windowing => figures.windowing_pct,
            Self::Extinction => figures.extinction_pct,
            Self::Fire => figures.fire_index,
            Self::Scintillation => figures.scintillation_pct,
            Self::Contrast => match &figures.aset {
                Some(aset) => aset.contrast,
                None => f32::NAN,
            },
        }
    }

    /// The change in percentage points under which a table-up figure reads "about the
    /// same". Fire is relative and has its own rule, see [`judge`].
    const fn noise_points(self) -> f64 {
        match self {
            Self::Brilliance => BRILLIANCE_NOISE_POINTS,
            Self::Windowing => WINDOWING_NOISE_POINTS,
            Self::Extinction => EXTINCTION_NOISE_POINTS,
            Self::Scintillation => SCINTILLATION_NOISE_POINTS,
            Self::Contrast => CONTRAST_NOISE_POINTS,
            Self::Fire => FIRE_NOISE_FLOOR,
        }
    }
}

/// Whether a change helps, hurts, or is lost in the noise.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Within the noise threshold: about the same.
    Same,
    /// A change for the better.
    Better,
    /// A change for the worse.
    Worse,
}

impl Tone {
    /// The word the table shows for the change.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Same => "same",
            Self::Better => "better",
            Self::Worse => "worse",
        }
    }

    /// The number the Slint side uses for the color: 0 same, 1 better, 2 worse.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::Same => 0,
            Self::Better => 1,
            Self::Worse => 2,
        }
    }
}

/// How one figure changed from "before" to "after".
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MetricChange {
    /// The figure.
    pub metric: DeltaMetric,
    /// After minus before in the figure's own unit: points for Contrast, percentage points
    /// for the rest.
    pub change: f32,
    /// Whether the change is better, worse or within the noise.
    pub tone: Tone,
}

/// How `metric` changed from `before` to `after`; `tilt` selects the tilt average's
/// threshold, and `None` means either figure is not a finite number.
///
/// Fire is judged by the larger of [`FIRE_NOISE_RELATIVE`] of `before` and
/// [`FIRE_NOISE_FLOOR`]. The change is `after - before` for every figure, Fire included:
/// points for Contrast, percentage points for the rest.
#[must_use]
pub fn judge(metric: DeltaMetric, before: f32, after: f32, tilt: bool) -> Option<MetricChange> {
    if !before.is_finite() || !after.is_finite() {
        return None;
    }
    let difference = after - before;
    let threshold = if metric == DeltaMetric::Fire {
        (f64_to_f32(FIRE_NOISE_RELATIVE) * before).max(f64_to_f32(FIRE_NOISE_FLOOR))
    } else if tilt {
        f64_to_f32(TILT_NOISE_POINTS)
    } else {
        f64_to_f32(metric.noise_points())
    };
    let tone = if difference.abs() <= threshold {
        Tone::Same
    } else if (difference > 0.0) == metric.higher_is_better() {
        Tone::Better
    } else {
        Tone::Worse
    };
    Some(MetricChange {
        metric,
        change: difference,
        tone,
    })
}

/// The sentences about what changed between `before` and `after`, with "The after
/// design" as their subject: see [`describe_metric_deltas_for`].
#[must_use]
pub fn describe_metric_deltas(
    before: &OpticalFigures,
    after: &OpticalFigures,
    tilt: Option<(&TiltAverages, &TiltAverages)>,
) -> Vec<String> {
    describe_metric_deltas_for(DEFAULT_SUBJECT, before, after, tilt)
}

/// [`describe_metric_deltas_for`] with the range the tilt pair was averaged over.
///
/// At [`DEFAULT_DISPLAY_TILT_WINDOW_DEG`] the tilt sentence reads "Averaged over all tilts, …";
/// below it, "Averaged over tilts up to 30°, …".
#[must_use]
pub fn describe_metric_deltas_within(
    subject: &str,
    before: &OpticalFigures,
    after: &OpticalFigures,
    tilt: Option<(&TiltAverages, &TiltAverages)>,
    tilt_window_deg: u8,
) -> Vec<String> {
    let judged: Vec<MetricChange> = DeltaMetric::ALL
        .iter()
        .filter_map(|&metric| judge(metric, metric.value(before), metric.value(after), false))
        .collect();
    let mut lines = table_up_lines(subject, &judged);
    if let Some((tilt_before, tilt_after)) = tilt {
        lines.push(tilt_line(subject, tilt_before, tilt_after, tilt_window_deg));
    }
    lines
}

/// The sentences about what changed from `before` to `after`, with `subject` ("The after
/// design", "The current design") as the thing that changed.
///
/// One to three sentences about the table-up figures, most important first: the changes
/// in brilliance, windowing and extinction; then the changes in fire, scintillation and
/// Contrast ("It also ..."); then the figures that stayed within their noise threshold ("Fire is
/// about the same."). When nothing moved beyond its threshold the answer is the single
/// sentence "No clear optical difference.". With `tilt` (the before and after tilt
/// averages) one more sentence follows, about the tilt averages, taken over every tilt to
/// 90 degrees; [`describe_metric_deltas_within`] names another range.
#[must_use]
pub fn describe_metric_deltas_for(
    subject: &str,
    before: &OpticalFigures,
    after: &OpticalFigures,
    tilt: Option<(&TiltAverages, &TiltAverages)>,
) -> Vec<String> {
    describe_metric_deltas_within(
        subject,
        before,
        after,
        tilt,
        DEFAULT_DISPLAY_TILT_WINDOW_DEG,
    )
}

/// The one to three sentences about the table-up figures.
fn table_up_lines(subject: &str, judged: &[MetricChange]) -> Vec<String> {
    if judged.is_empty() {
        return vec!["The optical figures could not be compared.".to_owned()];
    }
    let changed: Vec<&MetricChange> = judged
        .iter()
        .filter(|change| change.tone != Tone::Same)
        .collect();
    if changed.is_empty() {
        return vec!["No clear optical difference.".to_owned()];
    }
    let phrases = |main: bool| -> Vec<String> {
        changed
            .iter()
            .filter(|change| change.metric.is_main() == main)
            .map(|&&change| direction_phrase(change, false))
            .collect()
    };
    let (main, other) = (phrases(true), phrases(false));
    let mut lines = Vec::new();
    if !main.is_empty() {
        lines.push(format!("{subject} {}.", join_list(&main)));
    }
    if !other.is_empty() {
        let lead = if lines.is_empty() { subject } else { "It also" };
        lines.push(format!("{lead} {}.", join_list(&other)));
    }
    let same: Vec<&str> = judged
        .iter()
        .filter(|change| change.tone == Tone::Same)
        .map(|change| change.metric.label())
        .collect();
    lines.extend(same_line(&same));
    lines
}

/// The sentence about the tilt averages, which were taken over `window_deg` each way.
fn tilt_line(subject: &str, before: &TiltAverages, after: &TiltAverages, window_deg: u8) -> String {
    let lead = tilt_sentence_lead(window_deg);
    let pairs = [
        (
            DeltaMetric::Brilliance,
            before.brilliance_pct,
            after.brilliance_pct,
        ),
        (
            DeltaMetric::Windowing,
            before.windowing_pct,
            after.windowing_pct,
        ),
        (
            DeltaMetric::Extinction,
            before.extinction_pct,
            after.extinction_pct,
        ),
    ];
    let phrases: Vec<String> = pairs
        .iter()
        .filter_map(|&(metric, was, now)| judge(metric, was, now, true))
        .filter(|change| change.tone != Tone::Same)
        .map(|change| direction_phrase(change, true))
        .collect();
    if phrases.is_empty() {
        format!("{lead}, there is no clear difference.")
    } else {
        format!("{lead}, {} {}.", lower_first(subject), join_list(&phrases))
    }
}

/// "is brighter face-up (+4 %)": what happened to one figure, in words and as a number.
fn direction_phrase(change: MetricChange, tilt: bool) -> String {
    let more = change.change > 0.0;
    let words = match (change.metric, tilt, more) {
        (DeltaMetric::Brilliance, false, true) => "is brighter face-up",
        (DeltaMetric::Brilliance, false, false) => "is less bright face-up",
        (DeltaMetric::Brilliance, true, true) => "returns more light",
        (DeltaMetric::Brilliance, true, false) => "returns less light",
        (DeltaMetric::Windowing, _, true) => "shows more windowing",
        (DeltaMetric::Windowing, _, false) => "shows less windowing",
        (DeltaMetric::Extinction, _, true) => "has more extinction",
        (DeltaMetric::Extinction, _, false) => "has less extinction",
        (DeltaMetric::Fire, _, true) => "shows more fire",
        (DeltaMetric::Fire, _, false) => "shows less fire",
        (DeltaMetric::Scintillation, _, true) => "sparkles more",
        (DeltaMetric::Scintillation, _, false) => "sparkles less",
        (DeltaMetric::Contrast, _, true) => "has more contrast",
        (DeltaMetric::Contrast, _, false) => "has less contrast",
    };
    // Fire keeps a decimal because its values are small.
    let decimals = usize::from(change.metric == DeltaMetric::Fire);
    format!(
        "{words} ({}{})",
        signed(f64::from(change.change), decimals),
        change.metric.figure().unit()
    )
}

/// The largest moves of the zone shares from `before` to `after`, as "Blue −17, Dark −15".
///
/// Red, Green, Blue and Dark (Leak plus Lost) are compared; the two with the largest
/// change that exceeds [`ASET_NOISE_POINTS`] are named, the larger first (a tie keeps the
/// order Red, Green, Blue, Dark), each with its signed change in whole percentage points.
/// "about the same" when no share moved that far. The zone shares carry no better or worse:
/// no direction is better for every cut.
#[must_use]
pub fn aset_change_text(before: &AsetAreaShares, after: &AsetAreaShares) -> String {
    let mut moves: Vec<(&str, f32)> = [
        ("Red", after.red_pct - before.red_pct),
        ("Green", after.green_pct - before.green_pct),
        ("Blue", after.blue_pct - before.blue_pct),
        ("Dark", after.dark_pct() - before.dark_pct()),
    ]
    .into_iter()
    .filter(|(_, change)| change.is_finite() && change.abs() > f64_to_f32(ASET_NOISE_POINTS))
    .collect();
    if moves.is_empty() {
        return "about the same".to_owned();
    }
    moves.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    moves.truncate(2);
    moves
        .iter()
        .map(|(name, change)| format!("{name} {}", signed(f64::from(*change), 0)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// "Fire is about the same." / "Brilliance and windowing are about the same."; `None`
/// for an empty list.
fn same_line(labels: &[&str]) -> Option<String> {
    let (first, rest) = labels.split_first()?;
    let mut names = vec![(*first).to_owned()];
    names.extend(rest.iter().map(|label| label.to_lowercase()));
    let verb = if names.len() == 1 { "is" } else { "are" };
    Some(format!("{} {verb} about the same.", join_list(&names)))
}

/// "a", "a and b", "a, b and c".
fn join_list(items: &[String]) -> String {
    match items {
        [] => String::new(),
        [only] => only.clone(),
        [init @ .., last] => format!("{} and {last}", init.join(", ")),
    }
}

/// One row of the comparison table: a figure before and after, its change and whether
/// the change is better, worse or within the noise.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricRow {
    /// The figure's name.
    pub label: &'static str,
    /// The figure for the "before" stone, e.g. `62.4 %`.
    pub before: String,
    /// The figure for the "after" stone.
    pub after: String,
    /// The signed change, e.g. `+4.0 %`; for Contrast the change in points, without a unit.
    pub change: String,
    /// Whether the change is better, worse or about the same.
    pub tone: Tone,
}

/// The table rows: the five table-up figures, Contrast (when both stones carry zone
/// figures), then (with `tilt`) the three tilt averages.
#[must_use]
pub fn metric_rows(
    before: &OpticalFigures,
    after: &OpticalFigures,
    tilt: Option<(&TiltAverages, &TiltAverages)>,
) -> Vec<MetricRow> {
    metric_rows_with_pattern(before, after, None, tilt)
}

/// How many rows [`pattern_rows`] gives.
pub const PATTERN_ROW_COUNT: usize = 3;

/// The label of the center's viewer's reflection row.
pub const PATTERN_REFLECTION_LABEL: &str = "Viewer's reflection (center)";

/// The label of the center's static area row.
pub const PATTERN_STATIC_LABEL: &str = "Static area (center)";

/// The label of the center's light mix row.
pub const PATTERN_LIGHT_MIX_LABEL: &str = "Light mix (center)";

/// The three pattern rows of the center, rated table up and rocked under the grading tray:
/// the viewer's reflection, the static area and the light mix.
///
/// The change reads "same" inside the pattern noise band of the explore view.
#[must_use]
pub fn pattern_rows(before: &PatternFigures, after: &PatternFigures) -> Vec<MetricRow> {
    let (was, now) = (&before.center, &after.center);
    vec![
        pattern_row(
            PATTERN_REFLECTION_LABEL,
            (was.observer_pct, now.observer_pct),
            false,
            " %",
        ),
        pattern_row(
            PATTERN_STATIC_LABEL,
            (was.static_pct, now.static_pct),
            false,
            " %",
        ),
        pattern_row(
            PATTERN_LIGHT_MIX_LABEL,
            (was.zone_evenness * 100.0, now.zone_evenness * 100.0),
            true,
            "",
        ),
    ]
}

/// One pattern row: whole numbers, the signed change in points and its tone.
fn pattern_row(
    label: &'static str,
    (before, after): (f32, f32),
    higher_is_better: bool,
    unit: &str,
) -> MetricRow {
    if !before.is_finite() || !after.is_finite() {
        return MetricRow {
            label,
            before: NOT_AVAILABLE.to_owned(),
            after: NOT_AVAILABLE.to_owned(),
            change: NOT_AVAILABLE.to_owned(),
            tone: Tone::Same,
        };
    }
    let difference = after - before;
    let tone = if f64::from(difference).abs() <= PATTERN_NOISE_POINTS {
        Tone::Same
    } else if (difference > 0.0) == higher_is_better {
        Tone::Better
    } else {
        Tone::Worse
    };
    MetricRow {
        label,
        before: format!("{before:.0}{unit}"),
        after: format!("{after:.0}{unit}"),
        change: format!("{}{unit}", signed(f64::from(difference), 0)),
        tone,
    }
}

/// The sentence over the map pair, from the three pattern figures that moved.
///
/// "The viewer's reflection leaves the center; the center turns calmer when rocked." Without a
/// change beyond the noise band: "The pattern of the center is about the same."
#[must_use]
pub fn pattern_sentence(before: &PatternFigures, after: &PatternFigures) -> String {
    let (was, now) = (&before.center, &after.center);
    let moved = |was: f32, now: f32| f64::from(now - was).abs() > PATTERN_NOISE_POINTS;
    let mut parts: Vec<&str> = Vec::new();
    if moved(was.observer_pct, now.observer_pct) {
        parts.push(if now.observer_pct > was.observer_pct {
            "the viewer's reflection grows in the center"
        } else if now.observer_pct < REFLECTION_GONE_PCT {
            "the viewer's reflection leaves the center"
        } else {
            "the viewer's reflection shrinks in the center"
        });
    }
    if moved(was.static_pct, now.static_pct) {
        parts.push(if now.static_pct > was.static_pct {
            "the center turns calmer when rocked"
        } else {
            "the center turns livelier when rocked"
        });
    }
    if moved(was.zone_evenness * 100.0, now.zone_evenness * 100.0) {
        parts.push(if now.zone_evenness > was.zone_evenness {
            "the center shows more kinds of light"
        } else {
            "the center shows fewer kinds of light"
        });
    }
    if parts.is_empty() {
        return "The pattern of the center is about the same.".to_owned();
    }
    let mut sentence = parts.join("; ");
    if let Some(first) = sentence.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    sentence.push('.');
    sentence
}

/// [`metric_rows`] with the three pattern rows (when `pattern` is given) after Contrast, so the
/// tilt rows stay the last three.
#[must_use]
pub fn metric_rows_with_pattern(
    before: &OpticalFigures,
    after: &OpticalFigures,
    pattern: Option<(&PatternFigures, &PatternFigures)>,
    tilt: Option<(&TiltAverages, &TiltAverages)>,
) -> Vec<MetricRow> {
    let has_aset = before.aset.is_some() && after.aset.is_some();
    let mut rows: Vec<MetricRow> = DeltaMetric::ALL
        .iter()
        .filter(|&&metric| metric != DeltaMetric::Contrast || has_aset)
        .map(|&metric| {
            row(
                metric.label(),
                metric,
                metric.value(before),
                metric.value(after),
                false,
            )
        })
        .collect();
    if let Some((was, now)) = pattern {
        rows.extend(pattern_rows(was, now));
    }
    if let Some((tilt_before, tilt_after)) = tilt {
        let pairs = [
            (
                DeltaMetric::Brilliance,
                tilt_before.brilliance_pct,
                tilt_after.brilliance_pct,
            ),
            (
                DeltaMetric::Windowing,
                tilt_before.windowing_pct,
                tilt_after.windowing_pct,
            ),
            (
                DeltaMetric::Extinction,
                tilt_before.extinction_pct,
                tilt_after.extinction_pct,
            ),
        ];
        rows.extend(
            pairs
                .iter()
                .map(|&(metric, was, now)| row(metric.tilt_label(), metric, was, now, true)),
        );
    }
    rows
}

/// What shows where a figure could not be measured.
const NOT_AVAILABLE: &str = "n/a";

fn row(label: &'static str, metric: DeltaMetric, before: f32, after: f32, tilt: bool) -> MetricRow {
    let judged = judge(metric, before, after, tilt);
    let change = judged.map_or_else(
        || NOT_AVAILABLE.to_owned(),
        |judged| {
            format!(
                "{}{}",
                signed(f64::from(judged.change), 1),
                metric.figure().unit()
            )
        },
    );
    MetricRow {
        label,
        before: figure_text(metric, before),
        after: figure_text(metric, after),
        change,
        tone: judged.map_or(Tone::Same, |judged| judged.tone),
    }
}

/// A figure as a table cell: one decimal and the figure's unit.
fn figure_text(metric: DeltaMetric, value: f32) -> String {
    if value.is_finite() {
        format!("{value:.1}{}", metric.figure().unit())
    } else {
        NOT_AVAILABLE.to_owned()
    }
}

#[cfg(test)]
pub(crate) mod test_support;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_aset;
