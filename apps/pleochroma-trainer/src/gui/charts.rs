//! Immutable imported histories and the live chart ring. Geometry is materialized on demand
//! for visible charts only, and the two sources have independent revisions and render caches.

use std::{collections::VecDeque, num::NonZeroUsize, sync::Arc};

use super::chart_plot::{Plot, Sample, plot};
use crate::{
    ChartData,
    stats::{IterationMetricPoint, TrainingRunStats, drop_ratio, observations::UpdateEvent},
    ui_state::RATIO_GOAL,
};

/// Points kept per live run.
pub const MAX_POINTS: usize = 2000;
const COSINE_GOAL: f32 = 0.7;
const RECENT_ITERATIONS: usize = 200;
const MAX_COLUMNS: usize = 8192;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum ChartKind {
    Reward,
    Loss,
    Cosine,
    Accepted,
    Ratio,
    Evals,
    Seconds,
}

impl ChartKind {
    pub(super) const GRID: [Self; 6] = [
        Self::Loss,
        Self::Cosine,
        Self::Accepted,
        Self::Ratio,
        Self::Evals,
        Self::Seconds,
    ];
    pub(super) const ALL: [Self; 7] = [
        Self::Reward,
        Self::Loss,
        Self::Cosine,
        Self::Accepted,
        Self::Ratio,
        Self::Evals,
        Self::Seconds,
    ];

    pub(super) fn from_index(index: i32) -> Option<Self> {
        Self::ALL.get(usize::try_from(index).ok()?).copied()
    }

    pub(super) const fn index(self) -> usize {
        self as usize
    }

    fn value(self, point: &IterationMetricPoint) -> Option<f32> {
        match self {
            Self::Reward => Some(point.mean_step_reward),
            Self::Loss => point.measured_imitation_loss(),
            Self::Cosine => point.train_cosine,
            Self::Accepted => Some(point.accepted_frac * 100.0),
            Self::Ratio => ratio_of(point),
            Self::Evals => point.evaluations_per_sec(),
            Self::Seconds => iteration_secs(point),
        }
    }

    fn spec(self, latest: Option<&IterationMetricPoint>) -> Spec {
        let after_iteration = "Appears after the first iteration";
        let (title, unit, empty, help, guide) = match self {
            Self::Reward => (
                "Mean Reward per Step",
                "",
                after_iteration,
                "Smoothed mean reward per environment step; higher is better.",
                Some((0.0, "Zero")),
            ),
            Self::Loss => (
                "Imitation Loss",
                "",
                "Appears after the first supervised update",
                "Mean imitation loss by source rollout. Lower is better.",
                None,
            ),
            Self::Cosine => (
                "Direction Cosine",
                "",
                "Appears after the first update",
                "Cosine between the model's direction and the measured one; higher is better, above 0.7 within 50 rounds is the goal.",
                Some((COSINE_GOAL, "Goal 0.7")),
            ),
            Self::Accepted => (
                "Accepted Steps",
                "%",
                after_iteration,
                "Share of steps that changed the design; higher means fewer wasted candidates.",
                None,
            ),
            Self::Ratio => (
                "Model / Oracle Ratio",
                "",
                "Appears after the first validation",
                "Validation score drop of the model divided by the oracle's; higher is better, above 0.8 is the goal.",
                Some((RATIO_GOAL, "Goal 0.8")),
            ),
            Self::Evals => (
                "Evaluations per Second",
                "/s",
                after_iteration,
                "Candidate evaluations per second of one iteration; higher is faster.",
                None,
            ),
            Self::Seconds => ("Seconds per Iteration", "s", after_iteration, "", None),
        };
        Spec {
            title,
            unit,
            empty,
            help: if self == Self::Seconds {
                phase_help(latest)
            } else {
                help.to_owned()
            },
            guide,
            step: self == Self::Ratio,
        }
    }
}

struct Spec {
    title: &'static str,
    unit: &'static str,
    empty: &'static str,
    help: String,
    guide: Option<(f32, &'static str)>,
    step: bool,
}

impl Spec {
    fn chart(&self, plot: Option<Plot>) -> ChartData {
        let mut chart = ChartData {
            title: self.title.into(),
            unit: self.unit.into(),
            empty_text: self.empty.into(),
            help: self.help.as_str().into(),
            ..ChartData::default()
        };
        if let Some(plot) = plot {
            chart.has_data = true;
            chart.commands = plot.commands.into();
            chart.reference = plot.reference.into();
            chart.reference_label = self.guide.map_or("", |(_, label)| label).into();
            chart.latest = format_figure(f64::from(plot.latest)).into();
            chart.y_min = format_figure(plot.y_min).into();
            chart.y_max = format_figure(plot.y_max).into();
            chart.x_first = plot.x_first.to_string().into();
            chart.x_last = plot.x_last.to_string().into();
        }
        chart
    }
}

/// A figure for an axis label or a card: enough digits to tell neighbours apart.
pub fn format_figure(value: f64) -> String {
    let magnitude = value.abs();
    if !value.is_finite() {
        "—".to_owned()
    } else if magnitude == 0.0 {
        "0".to_owned()
    } else if magnitude >= 1000.0 {
        format!("{value:.0}")
    } else if magnitude >= 100.0 {
        format!("{value:.1}")
    } else if magnitude >= 1.0 {
        format!("{value:.2}")
    } else if magnitude >= 0.01 {
        format!("{value:.3}")
    } else {
        format!("{value:.1e}")
    }
}

/// The model's share of the oracle's validation drop in a point (`None` before a validation).
pub fn ratio_of(point: &IterationMetricPoint) -> Option<f32> {
    point
        .val_improvement
        .and_then(|model| drop_ratio(model, point.val_improvement_oracle))
}

/// Seconds the iteration took on the main thread (rollout plus the wait for the update; see
/// [`IterationMetricPoint::main_thread_secs`]); `None` when no time was recorded.
fn iteration_secs(point: &IterationMetricPoint) -> Option<f32> {
    let secs = point.main_thread_secs();
    (secs.is_finite() && secs > 0.0).then_some(secs)
}

/// The sentence under the seconds chart: where the latest iteration's time went.
fn phase_help(latest: Option<&IterationMetricPoint>) -> String {
    let base = "Wall time of one complete iteration, including the uncovered optimizer wait.";
    latest.map_or_else(
        || base.to_owned(),
        |p| {
            format!(
                "{base} Latest: rollout {:.1} s (of which labels {:.1} s), update {:.1} s \
                 (waited {:.1} s).{}",
                p.rollout_secs,
                p.label_secs,
                p.update_secs,
                p.update_wait_secs,
                if p.timing.is_none() {
                    " Imported legacy total covers rollout and wait only."
                } else {
                    ""
                },
            )
        },
    )
}

/// Read-only access to the primary values. The telemetry ledger, when supplied, takes
/// precedence for loss and includes final-drain updates without adding a fake rollout point.
enum Series<'a> {
    Live(ChartKind, &'a VecDeque<IterationMetricPoint>),
    Imported(ChartKind, &'a [IterationMetricPoint]),
    LiveLoss(&'a VecDeque<Sample>),
    ImportedLoss(&'a [UpdateEvent]),
}

impl Series<'_> {
    fn len(&self) -> usize {
        match self {
            Self::Live(_, points) => points.len(),
            Self::Imported(_, points) => points.len(),
            Self::LiveLoss(updates) => updates.len(),
            Self::ImportedLoss(updates) => updates.len(),
        }
    }

    fn sample(&self, index: usize) -> Sample {
        match self {
            Self::Live(kind, points) => (points[index].iteration, kind.value(&points[index])),
            Self::Imported(kind, points) => (points[index].iteration, kind.value(&points[index])),
            Self::LiveLoss(updates) => updates[index],
            Self::ImportedLoss(updates) => {
                let event = &updates[index];
                (event.display_rollout(), event.imitation_loss().value())
            }
        }
    }

    fn samples(&self) -> impl DoubleEndedIterator<Item = Sample> + '_ {
        (0..self.len()).map(move |index| self.sample(index))
    }

    fn nearest(
        &self,
        (first, last): (usize, usize),
        fraction: f32,
        ordered: bool,
    ) -> Option<Sample> {
        let target = (last - first) as f64 * f64::from(fraction.clamp(0.0, 1.0));
        let delta = |x: usize| {
            if x < first {
                -((first - x) as f64)
            } else {
                (x - first) as f64
            }
        };
        let in_bounds = |(x, _): &Sample| (first..=last).contains(x);
        let nearer = |a: &Sample, b: &Sample| {
            (delta(a.0) - target)
                .abs()
                .total_cmp(&(delta(b.0) - target).abs())
        };
        if !ordered {
            return self.samples().rev().filter(in_bounds).min_by(nearer);
        }
        let mut low = 0;
        let mut high = self.len();
        while low < high {
            let mid = low + (high - low) / 2;
            if delta(self.sample(mid).0) <= target {
                low = mid + 1;
            } else {
                high = mid;
            }
        }
        [low.checked_sub(1), (low < self.len()).then_some(low)]
            .into_iter()
            .flatten()
            .map(|index| self.sample(index))
            .filter(in_bounds)
            .min_by(nearer)
    }
}

struct ImportedHistory {
    raw: Arc<TrainingRunStats>,
    points_ordered: bool,
    updates_ordered: bool,
}

impl ImportedHistory {
    fn new(raw: Arc<TrainingRunStats>) -> Self {
        let points_ordered = raw
            .metrics_history
            .is_sorted_by_key(|point| point.iteration);
        let updates_ordered = raw.telemetry.as_ref().is_none_or(|ledger| {
            ledger
                .updates
                .is_sorted_by_key(UpdateEvent::display_rollout)
        });
        Self {
            raw,
            points_ordered,
            updates_ordered,
        }
    }

    fn updates(&self) -> Option<&[UpdateEvent]> {
        self.raw
            .telemetry
            .as_ref()
            .map(|ledger| ledger.updates.as_slice())
            .filter(|events| !events.is_empty())
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    Live,
    LiveLoss,
    Import,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct ChartView {
    // Logical size and scale both participate, even when they round to the same physical size.
    pub logical: (u32, u32),
    pub physical: (u32, u32),
    pub scale_bits: u32,
    pub recent: bool,
}

impl ChartView {
    fn columns(self) -> NonZeroUsize {
        let width = usize::try_from(self.physical.0)
            .unwrap_or(MAX_COLUMNS)
            .clamp(1, MAX_COLUMNS);
        NonZeroUsize::new(width).expect("positive column count")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RenderKey {
    source: Source,
    revision: u64,
    view: ChartView,
}

struct CachedChart {
    key: RenderKey,
    chart: ChartData,
    bounds: Option<(usize, usize)>,
}

#[derive(Default)]
pub(super) struct ChartStore {
    live: VecDeque<IterationMetricPoint>,
    imported: Option<ImportedHistory>,
    live_updates: VecDeque<Sample>,
    generation: Option<u64>,
    live_revision: u64,
    loss_revision: u64,
    import_revision: u64,
    live_cache: [Option<CachedChart>; 7],
    import_cache: [Option<CachedChart>; 7],
    published: [Option<RenderKey>; 7],
    #[cfg(test)]
    pub(super) import_renders: usize,
}

impl ChartStore {
    /// Appends a live point; the oldest falls out beyond [`MAX_POINTS`].
    pub fn push(&mut self, point: IterationMetricPoint) {
        push_live(&mut self.live, point);
        self.live_revision = self.live_revision.wrapping_add(1);
    }

    pub fn clear(&mut self) {
        self.live.clear();
        self.live_updates.clear();
        self.live_revision = self.live_revision.wrapping_add(1);
        self.loss_revision = self.loss_revision.wrapping_add(1);
    }

    pub fn push_update(&mut self, rollout: usize, loss: Option<f32>) {
        push_live(&mut self.live_updates, (rollout, loss));
        self.loss_revision = self.loss_revision.wrapping_add(1);
    }

    /// Records a generation change before new live points arrive.
    pub fn note_generation(&mut self, generation: u64) -> bool {
        let changed = self.generation.is_some_and(|old| old != generation);
        self.generation = Some(generation);
        if changed {
            self.clear();
        }
        changed
    }

    pub fn set_imported(&mut self, run: Option<Arc<TrainingRunStats>>) {
        self.imported = run.map(ImportedHistory::new);
        self.import_revision = self.import_revision.wrapping_add(1);
        self.import_cache = std::array::from_fn(|_| None);
    }

    pub fn imported_run(&self) -> Option<&Arc<TrainingRunStats>> {
        self.imported.as_ref().map(|imported| &imported.raw)
    }

    fn key(&self, kind: ChartKind, view: ChartView) -> RenderKey {
        let (source, revision) = if self.imported.is_some() {
            (Source::Import, self.import_revision)
        } else if kind == ChartKind::Loss && !self.live_updates.is_empty() {
            (Source::LiveLoss, self.loss_revision)
        } else {
            (Source::Live, self.live_revision)
        };
        RenderKey {
            source,
            revision,
            view,
        }
    }

    fn series(&self, kind: ChartKind) -> Series<'_> {
        if let Some(imported) = &self.imported {
            if kind == ChartKind::Loss
                && let Some(updates) = imported.updates()
            {
                return Series::ImportedLoss(updates);
            }
            return Series::Imported(kind, &imported.raw.metrics_history);
        }
        if kind == ChartKind::Loss && !self.live_updates.is_empty() {
            return Series::LiveLoss(&self.live_updates);
        }
        Series::Live(kind, &self.live)
    }

    fn build(&self, kind: ChartKind, key: RenderKey) -> CachedChart {
        let latest = self.imported.as_ref().map_or_else(
            || self.live.back(),
            |imported| imported.raw.metrics_history.last(),
        );
        let spec = kind.spec(latest);
        let series = self.series(kind);
        let first = if key.view.recent {
            series
                .samples()
                .map(|(x, _)| x)
                .max()
                .unwrap_or(0)
                .saturating_sub(RECENT_ITERATIONS - 1)
        } else {
            0
        };
        let plot = plot(
            || series.samples().map(|(x, y)| (x, y.filter(|_| x >= first))),
            spec.guide.map(|(value, _)| value),
            spec.step,
            matches!(series, Series::Live(_, _) | Series::Imported(_, _)),
            Some(key.view.columns()),
        );
        let bounds = plot.as_ref().map(|plot| (plot.x_first, plot.x_last));
        CachedChart {
            key,
            chart: spec.chart(plot),
            bounds,
        }
    }

    fn cached(&self, kind: ChartKind, source: Source) -> Option<&CachedChart> {
        if source == Source::Import {
            self.import_cache[kind.index()].as_ref()
        } else {
            self.live_cache[kind.index()].as_ref()
        }
    }

    /// Returns geometry and labels only when the visible Slint property needs a new revision.
    pub fn refresh(&mut self, kind: ChartKind, view: ChartView) -> Option<ChartData> {
        let key = self.key(kind, view);
        let index = kind.index();
        if self.published[index] == Some(key) {
            return None;
        }
        self.published[index] = Some(key);
        if let Some(cached) = self
            .cached(kind, key.source)
            .filter(|cached| cached.key == key)
        {
            return Some(cached.chart.clone());
        }
        let cached = self.build(kind, key);
        let chart = cached.chart.clone();
        if key.source == Source::Import {
            self.import_cache[index] = Some(cached);
            #[cfg(test)]
            {
                self.import_renders += 1;
            }
        } else {
            self.live_cache[index] = Some(cached);
        }
        Some(chart)
    }

    pub fn tooltip(&self, kind: ChartKind, fraction: f32) -> Option<String> {
        let key = self.published[kind.index()]?;
        if self.key(kind, key.view) != key || !fraction.is_finite() {
            return None;
        }
        let bounds = self.cached(kind, key.source)?.bounds?;
        let series = self.series(kind);
        let ordered = self.imported.as_ref().is_some_and(|imported| match series {
            Series::ImportedLoss(_) => imported.updates_ordered,
            _ => imported.points_ordered,
        });
        let (iteration, value) = series.nearest(bounds, fraction, ordered)?;
        let value = value
            .filter(|value| value.is_finite())
            .map_or_else(|| "No measurement".to_owned(), |value| value.to_string());
        Some(format!("Iteration {iteration} · {value}"))
    }

    #[cfg(test)]
    pub fn live_len(&self) -> usize {
        self.live.len()
    }
}

fn push_live<T>(ring: &mut VecDeque<T>, value: T) {
    if ring.len() == MAX_POINTS {
        ring.pop_front();
    }
    ring.push_back(value);
}

/// A point with every required field set, for the tests of this module tree.
#[cfg(test)]
pub fn test_point(iteration: usize) -> IterationMetricPoint {
    let json = format!(
        r#"{{"iteration":{iteration},"episode":0,"total_steps":0,"steps_per_sec":1.0,
        "mean_step_reward":0.5,"policy_loss":0.0,"value_loss":0.0,"entropy":0.0,
        "clip_fraction":0.0,"solid_closed":true,"brilliance":1.0,"windowing":1.0,
        "extinction":1.0,"yield_pct":1.0}}"#
    );
    serde_json::from_str(&json).expect("a minimal metric point")
}

#[cfg(test)]
pub(super) fn test_run(points: Vec<IterationMetricPoint>) -> TrainingRunStats {
    let mut run: TrainingRunStats = serde_json::from_value(serde_json::json!({
        "version": crate::stats::STATS_VERSION,
        "timestamp_rfc3339": "2026-10-13T08:30:00Z",
        "mode": "Optimizer", "model_tier": "M", "device": "CPU",
        "active_design_title": "Test", "active_design_filename": "test.asc",
        "target_material": "Diamond", "total_iterations": 0, "total_episodes": 0,
        "total_steps": 0, "final_return": 0.0, "baseline_brilliance": 0.0,
        "baseline_windowing": 0.0, "baseline_extinction": 0.0, "baseline_yield_pct": 0.0,
        "final_brilliance": 0.0, "final_windowing": 0.0, "final_extinction": 0.0,
        "final_yield_pct": 0.0, "train_designs_count": 0, "val_designs_count": 0,
        "test_designs_count": 0, "legacy_evaluation_counts": false, "algo": "imitation",
        "recent_rewards": [], "metrics_history": [], "event_logs": [],
    }))
    .expect("minimal run");
    run.total_iterations = points.last().map_or(0, |point| point.iteration);
    run.metrics_history = points;
    run
}

#[cfg(test)]
#[path = "chart_tests.rs"]
mod tests;
