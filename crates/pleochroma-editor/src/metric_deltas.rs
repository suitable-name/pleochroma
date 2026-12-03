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
//! Two stones are never measured to the last digit: the table-up figures come from an
//! 18 x 18 grid of rays, of which a disc of 180 cells is used, so one grid cell is
//! worth about 0.56 of a point. A change in the last few cells (a facet edge sliding across
//! a ray) is not something a cutter can see, so a figure that moved by less than its
//! threshold reads "about the same" instead of being reported as a gain or a loss. The
//! thresholds are named constants below, each with the reason for its size.
//!
//! A frosted stone is noisier still: its figures are a sampled estimate, repeatable for the same
//! design but moving a little with every tiny angle change (Fire and Scintillation most). The
//! thresholds were sized for polished stones and are kept for frosted ones, so a frosted
//! comparison can read a small real change as "about the same" or a small noise as a change.
//!
//! The measuring functions ([`measure_table_up`], [`measure_tilt_average`]) are plain
//! calls into `pleochroma::color::metrics`; they hold no state and no thread, so the
//! desktop runs them on its own worker threads.

use crate::{explore_view::figures::NOISE_PATTERN_POINTS, sweep::TiltAverages};
use pleochroma::{
    color::metrics::{
        AsetAreaShares, AxisProfile, FinishedStone, GemOpticalMetrics, PatternFigures,
        SweepProgress, TILT_ANGLES_DEG, evaluate_all_axes_profiles_stepped_finished_threaded,
        evaluate_gem_optical_metrics_finished,
    },
    geometry::{GpuFacetPlane, StoneGeometry},
    optics::{materials::GemMaterial, raytracer::EnvironmentSource},
};
use std::f32::consts::FRAC_PI_2;

/// Brilliance changes under this many percentage points read "about the same".
///
/// Two points is about five grid cells of the table-up measurement: more than the cells
/// that flip when a facet edge slides, and less than a change a cutter can see in the
/// stone.
pub const BRILLIANCE_NOISE_POINTS: f32 = 2.0;

/// Windowing changes under this many percentage points read "about the same".
///
/// Sized like [`BRILLIANCE_NOISE_POINTS`]: windowing is counted over the same grid.
pub const WINDOWING_NOISE_POINTS: f32 = 2.0;

/// Extinction changes under this many percentage points read "about the same".
///
/// Sized like [`BRILLIANCE_NOISE_POINTS`]: extinction is the share of rays that are
/// neither returned nor leaked, counted over the same grid.
pub const EXTINCTION_NOISE_POINTS: f32 = 2.0;

/// Scintillation changes under this many percentage points read "about the same".
///
/// Scintillation is a contrast figure (how unevenly the grid cells return light, blended
/// with how much they flicker when the stone is turned a few degrees). It moves more than
/// the plain shares above for the same small change in the cut, so its threshold is a
/// point higher.
pub const SCINTILLATION_NOISE_POINTS: f32 = 3.0;

/// Contrast changes under this many points (on its 0 to 100 scale) read "about the same".
///
/// One grid spot flipping from bright to blue moves at most four of the roughly 328
/// neighbouring pairs, about 1.2 points of Contrast. Four points allow about three and a
/// half such spots, the same slack the shares above have in cells.
pub const CONTRAST_NOISE_POINTS: f32 = 4.0;

/// A zone share (Red, Green, Blue or Dark) that moved by no more than this many percentage
/// points is left out of [`aset_change_text`].
///
/// One grid cell is worth about 0.56 of a point of a share, so two points allow about
/// three and a half cells, the same slack Brilliance has.
pub const ASET_NOISE_POINTS: f32 = 2.0;

/// Fire changes under this share of the "before" figure read "about the same".
///
/// Fire is an index on a display scale (`pleochroma::color::metrics`), not a percentage, so its
/// threshold is relative: 5 % of the "before" figure.
pub const FIRE_NOISE_RELATIVE: f32 = 0.05;

/// Fire changes under this many index points read "about the same", whatever the
/// relative threshold says.
///
/// The fire index never drops below 0.1, and a stone with almost no fire would otherwise
/// report a jump from 0.1 to 0.3 as "three times the fire". Half an index point is a
/// small step on the fire scale.
pub const FIRE_NOISE_FLOOR: f32 = 0.5;

/// Changes of a tilt average under this many percentage points read "about the same".
///
/// A tilt average is the mean of at least 124 poses (four axes, 31 tilts each at the narrowest
/// offered range of 15 degrees; 724 at the default), so the grid jitter of single poses
/// largely cancels out. One point is already a difference worth naming.
pub const TILT_NOISE_POINTS: f32 = 1.0;

/// Changes of the yield under this many percentage points read "about the same".
///
/// The yield is the carved stone's volume over the rough's: a ratio of two volumes, not a
/// count over the ray grid, so the cell jitter behind the thresholds above does not touch
/// it. What does move it between two evaluations of the same design is float noise in the
/// carved volume, which is far below a tenth of a point; 0.1 points leaves room for that and
/// still reads as nothing a cutter would weigh against a change in the cut.
pub const YIELD_NOISE_POINTS: f64 = 0.1;

/// The subject of the sentences in the compare window: the "after" side.
pub const DEFAULT_SUBJECT: &str = "The after design";

/// The camera pitch of the table-up measurement: looking straight down on the table.
const TABLE_UP_PITCH_RAD: f32 = FRAC_PI_2;

/// The table-up figures of one stone.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct OpticalFigures {
    /// Share of the light returned to the eye, percent (higher is better).
    pub brilliance_pct: f32,
    /// Share of the light that leaks out through the pavilion, percent (lower is better).
    pub windowing_pct: f32,
    /// Share of the light that is trapped or lost, percent (lower is better).
    pub extinction_pct: f32,
    /// The fire index (higher is more fire).
    pub fire_index: f32,
    /// Scintillation, percent (higher is more sparkle).
    pub scintillation_pct: f32,
    /// The zone shares (ASET-style) and Contrast; `None` when the stone was not traced for
    /// them.
    pub aset: Option<AsetAreaShares>,
}

/// A figure that was traced keeps its value; one that was not (the placeholder of a stone
/// with no geometry, the neutral fire and scintillation of a Fire-less pass) becomes NaN, the
/// "no value" that [`judge`] and the tables leave out.
impl From<GemOpticalMetrics> for OpticalFigures {
    fn from(metrics: GemOpticalMetrics) -> Self {
        let traced = |value: f32, measured: bool| if measured { value } else { f32::NAN };
        Self {
            brilliance_pct: traced(metrics.brilliance_pct, metrics.measured),
            windowing_pct: traced(metrics.windowing_pct, metrics.measured),
            extinction_pct: traced(metrics.extinction_pct, metrics.measured),
            fire_index: traced(
                metrics.fire_index,
                metrics.measured && metrics.fire_and_scintillation_measured,
            ),
            scintillation_pct: traced(
                metrics.scintillation_pct,
                metrics.measured && metrics.fire_and_scintillation_measured,
            ),
            aset: metrics.aset,
        }
    }
}

/// Measures `planes` in `material` under `environment`, looking straight down on the table.
#[must_use]
pub fn measure_table_up(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> OpticalFigures {
    measure_table_up_geom(StoneGeometry::planes_only(planes), material, environment)
}

/// [`measure_table_up`] for a stone that may carry concave tools (grooves, dimples).
///
/// With no tools this is bit-identical to [`measure_table_up`], which calls it. Every facet
/// is polished here; [`measure_table_up_finished`] takes the facet finishes too.
#[must_use]
pub fn measure_table_up_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> OpticalFigures {
    measure_table_up_finished(FinishedStone::polished(geom), material, environment)
}

/// [`measure_table_up_geom`] for a stone with facet finishes (frosted facets, a frosted
/// girdle).
///
/// A frosted facet scatters the traced light the way the render does, so a frosted stone's
/// figures differ from its polished ones. Without a frosted facet in `stone.finishes` this is
/// [`measure_table_up_geom`], bit for bit.
#[must_use]
pub fn measure_table_up_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
) -> OpticalFigures {
    evaluate_gem_optical_metrics_finished(stone, material, 0.0, TABLE_UP_PITCH_RAD, environment)
        .into()
}

/// The tilt performance of `planes` averaged over the four axes and 181 angles, or `None`
/// when `step` stopped the sweep.
///
/// `step` is called before each of the 724 evaluations and stops the sweep by answering `false`.
#[must_use]
pub fn measure_tilt_average(
    planes: &[GpuFacetPlane],
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Option<TiltAverages> {
    measure_tilt_average_geom(
        StoneGeometry::planes_only(planes),
        material,
        environment,
        step,
    )
}

/// [`measure_tilt_average`] for a stone that may carry concave tools.
///
/// With no tools this is bit-identical to [`measure_tilt_average`], which calls it. Every
/// facet is polished here; [`measure_tilt_average_finished`] takes the facet finishes too.
#[must_use]
pub fn measure_tilt_average_geom(
    geom: StoneGeometry<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Option<TiltAverages> {
    measure_tilt_average_finished(FinishedStone::polished(geom), material, environment, step)
}

/// [`measure_tilt_average_geom`] for a stone with facet finishes.
///
/// A frosted facet scatters the traced light, so the tilt curves of a frosted stone differ
/// from its polished ones. Without a frosted facet in `stone.finishes` this is
/// [`measure_tilt_average_geom`], bit for bit.
#[must_use]
pub fn measure_tilt_average_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Option<TiltAverages> {
    evaluate_all_axes_profiles_stepped_finished_threaded(stone, material, environment, None, step)
        .map(|axes| average_axis_profiles(&axes))
}

/// The range of the displayed tilt average when the user chose nothing: every tilt.
pub const DEFAULT_DISPLAY_TILT_WINDOW_DEG: u8 = 90;

/// The ranges the preference and the command line offer, in degrees from table up.
pub const DISPLAY_TILT_WINDOW_CHOICES_DEG: [u8; 6] = [15, 20, 30, 45, 60, 90];

/// `raw` when it is one of the choices, else 90.
///
/// The one rule a loaded, hand-edited, dialog-chosen or command-line value passes through.
#[must_use]
pub fn normalize_display_tilt_window_deg(raw: i64) -> u8 {
    DISPLAY_TILT_WINDOW_CHOICES_DEG
        .iter()
        .copied()
        .find(|choice| i64::from(*choice) == raw)
        .unwrap_or(DEFAULT_DISPLAY_TILT_WINDOW_DEG)
}

/// "to ±90°": the words after "Tilt average " in a caption.
#[must_use]
pub fn display_tilt_window_caption(window_deg: u8) -> String {
    format!("to \u{b1}{window_deg}\u{b0}")
}

/// "to 90°": the words inside a sentence ("tilted up to 90° each way").
#[must_use]
pub fn display_tilt_window_plain(window_deg: u8) -> String {
    format!("to {window_deg}\u{b0}")
}

/// The tilts kept on one axis for a window of `window_deg` each way: 181 at 90, 61 at 30.
#[must_use]
pub const fn tilt_angles_within(window_deg: u8) -> u16 {
    2 * window_deg as u16 + 1
}

/// How the sentence about the tilt averages begins: "Averaged over all tilts" at 90 and
/// "Averaged over tilts up to 30°" below it.
#[must_use]
pub fn tilt_sentence_lead(window_deg: u8) -> String {
    if window_deg >= DEFAULT_DISPLAY_TILT_WINDOW_DEG {
        "Averaged over all tilts".to_owned()
    } else {
        format!("Averaged over tilts up to {window_deg}\u{b0}")
    }
}

/// The four 181-point axis profiles of `stone`, or `None` when `step` stopped the sweep.
///
/// The caller keeps them and averages them again with [`average_axis_profiles_within`]
/// whenever the displayed range changes, so a change never traces a pose again.
#[must_use]
pub fn measure_tilt_profiles_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Option<Vec<AxisProfile>> {
    evaluate_all_axes_profiles_stepped_finished_threaded(stone, material, environment, None, step)
}

/// [`measure_tilt_average_finished`] over the tilts up to `max_tilt_deg` only.
///
/// The same 724 poses are traced; the mean keeps the entries with `|tilt| <= max_tilt_deg`
/// ([`average_axis_profiles_within`]). `step` can stop the sweep by answering `false`.
#[must_use]
pub fn measure_tilt_average_within_finished(
    stone: FinishedStone<'_>,
    material: &GemMaterial,
    environment: EnvironmentSource<'_>,
    max_tilt_deg: f32,
    step: &mut dyn FnMut(SweepProgress) -> bool,
) -> Option<TiltAverages> {
    evaluate_all_axes_profiles_stepped_finished_threaded(stone, material, environment, None, step)
        .map(|axes| average_axis_profiles_within(&axes, max_tilt_deg))
}

/// The mean brilliance, windowing and extinction over the tilts of `axes` up to
/// `max_tilt_deg` from table up, both ways.
///
/// Each axis holds 181 points, one per degree from -90 to +90 (`TILT_ANGLES_DEG`). A window of
/// 30 degrees keeps 61 points on each of the four axes, 244 in all. No new pose is traced.
#[must_use]
pub fn average_axis_profiles_within(axes: &[AxisProfile], max_tilt_deg: f32) -> TiltAverages {
    let mut brilliance = 0.0_f64;
    let mut windowing = 0.0_f64;
    let mut extinction = 0.0_f64;
    let mut samples = 0_u32;
    for axis in axes {
        for (index, tilt) in TILT_ANGLES_DEG.iter().enumerate() {
            if tilt.abs() <= max_tilt_deg {
                brilliance += f64::from(axis.brilliance[index]);
                windowing += f64::from(axis.windowing[index]);
                extinction += f64::from(axis.extinction[index]);
                samples += 1;
            }
        }
    }
    let samples = f64::from(samples.max(1));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "f32 is the UI/storage precision; the averages are percentages in 0..=100"
    )]
    let [brilliance_pct, windowing_pct, extinction_pct] = [
        brilliance / samples,
        windowing / samples,
        extinction / samples,
    ]
    .map(|mean| mean as f32);
    TiltAverages {
        brilliance_pct,
        windowing_pct,
        extinction_pct,
    }
}

/// The mean brilliance, windowing and extinction over every point of `axes` (all tilts to
/// +-90 degrees).
///
/// This is the score of Optimize, Angle Sweep, Retarget and Tune. The figure a person reads
/// for a design is [`average_axis_profiles_within`] with the displayed range, which is this
/// same mean at the default of [`DEFAULT_DISPLAY_TILT_WINDOW_DEG`].
#[must_use]
pub fn average_axis_profiles(axes: &[AxisProfile]) -> TiltAverages {
    let mut brilliance = 0.0_f64;
    let mut windowing = 0.0_f64;
    let mut extinction = 0.0_f64;
    let mut samples = 0_u32;
    for axis in axes {
        for ((b, w), e) in axis
            .brilliance
            .iter()
            .zip(&axis.windowing)
            .zip(&axis.extinction)
        {
            brilliance += f64::from(*b);
            windowing += f64::from(*w);
            extinction += f64::from(*e);
            samples += 1;
        }
    }
    let samples = f64::from(samples.max(1));
    #[expect(
        clippy::cast_possible_truncation,
        reason = "f32 is the UI/storage precision; the averages are percentages in 0..=100"
    )]
    let [brilliance_pct, windowing_pct, extinction_pct] = [
        brilliance / samples,
        windowing / samples,
        extinction / samples,
    ]
    .map(|mean| mean as f32);
    TiltAverages {
        brilliance_pct,
        windowing_pct,
        extinction_pct,
    }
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
    /// Fire: the coloured flashes.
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
    const fn noise_points(self) -> f32 {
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

    /// The number the Slint side uses for the colour: 0 same, 1 better, 2 worse.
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
    /// After minus before: percentage points, or for fire the relative change in percent.
    pub change: f32,
    /// Whether the change is better, worse or within the noise.
    pub tone: Tone,
}

/// How `metric` changed from `before` to `after`; `tilt` selects the tilt average's
/// threshold. `None` when either figure is not a finite number.
#[must_use]
pub fn judge(metric: DeltaMetric, before: f32, after: f32, tilt: bool) -> Option<MetricChange> {
    if !before.is_finite() || !after.is_finite() {
        return None;
    }
    let difference = after - before;
    let (threshold, change) = if metric == DeltaMetric::Fire {
        let relative = FIRE_NOISE_RELATIVE * before;
        (
            relative.max(FIRE_NOISE_FLOOR),
            difference / before.max(FIRE_NOISE_FLOOR) * 100.0,
        )
    } else if tilt {
        (TILT_NOISE_POINTS, difference)
    } else {
        (metric.noise_points(), difference)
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
        change,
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
    if change.metric == DeltaMetric::Contrast {
        format!("{words} ({:+.0})", change.change)
    } else {
        format!("{words} ({:+.0} %)", change.change)
    }
}

/// The largest moves of the zone shares from `before` to `after`, as "Blue -17, Dark -15".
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
    .filter(|(_, change)| change.is_finite() && change.abs() > ASET_NOISE_POINTS)
    .collect();
    if moves.is_empty() {
        return "about the same".to_owned();
    }
    moves.sort_by(|a, b| b.1.abs().total_cmp(&a.1.abs()));
    moves.truncate(2);
    moves
        .iter()
        .map(|(name, change)| format!("{name} {change:+.0}"))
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

/// `text` with its first letter in lower case.
fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_lowercase().chain(chars).collect()
    })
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
    /// The signed change, e.g. `+4.0 %`; for fire the relative change, for Contrast the
    /// change in points without a unit.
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

/// A reflection share under this many percent reads "leaves the center" in the sentence.
///
/// A start value until the owner's calibration sessions.
const REFLECTION_GONE_PCT: f32 = 5.0;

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
    let tone = if f64::from(difference).abs() <= NOISE_PATTERN_POINTS {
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
        change: format!("{}{unit}", signed(difference, 0)),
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
    let moved = |was: f32, now: f32| f64::from(now - was).abs() > NOISE_PATTERN_POINTS;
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
        |judged| match metric {
            DeltaMetric::Fire => format!("{} %", signed(judged.change, 0)),
            DeltaMetric::Contrast => signed(judged.change, 1),
            _ => format!("{} %", signed(judged.change, 1)),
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

/// A figure as a table cell: one decimal, with the percent sign unless it is the fire
/// index or Contrast.
fn figure_text(metric: DeltaMetric, value: f32) -> String {
    if !value.is_finite() {
        NOT_AVAILABLE.to_owned()
    } else if matches!(metric, DeltaMetric::Fire | DeltaMetric::Contrast) {
        format!("{value:.1}")
    } else {
        format!("{value:.1} %")
    }
}

/// `value` with an explicit sign and `decimals` decimals; a value that rounds to zero
/// carries no sign ("0.0", never "-0.0").
fn signed(value: f32, decimals: usize) -> String {
    let text = format!("{value:+.decimals$}");
    if text[1..].chars().all(|c| c == '0' || c == '.') {
        text[1..].to_owned()
    } else {
        text
    }
}

#[cfg(test)]
mod tests;
