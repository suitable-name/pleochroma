//! Stage 1: the base of a search and its sensing, and the result of a run that never had one.

use super::super::{
    EXPLORE_MODEL_VERSION,
    base::BaseAnalysis,
    observations::{
        ExploreObservations, percentages, rated_tilt, validate_pattern, validate_table_up,
    },
    score::{CandidateFacts, ScreenKind, screen_design, screen_design_observed, screening_inputs},
    sense::{SensedStone, detect, reference_fire_index, sense_design_observed},
    sense_measurement::{check_cancel, trace_lightness, trace_tilt},
    types::{
        BaseSummary, ExploreConfig, ExploreProgress, ExploreResult, ExploreStage, FamilyTried,
        GatedStone, GirdleState, MAX_STEPS, MoveFamily, NotTried, Path, PathFigures, SenseInputs,
        SenseResult, ShapeFigures, TILT_RATING_WIDE_DEG, TableUpFigures, TriedSummary, Weakness,
        WeaknessKind,
    },
};
use super::{
    ExploreRun, MIN_RATING_RANGE_DEG, Root, Search, lanes::lane_plan, rank::combined_kind,
};
use crate::{design::Design, optimize::canonical_environment};
use pleochroma::{
    color::metrics::{PatternFigures, StoneOutline, TiltMeans, TiltWindow},
    observation::{ObservationReason, ObservationStatus},
    optics::materials::GemMaterial,
};

/// The rating range of a run: the request's, kept between [`MIN_RATING_RANGE_DEG`] and 90.
fn rating_range(config: &ExploreConfig) -> u16 {
    config
        .tilt_rating_range_deg
        .clamp(MIN_RATING_RANGE_DEG, TILT_RATING_WIDE_DEG)
}

/// What the screening has to trace for a base with these weaknesses.
fn screen_kind_for(weaknesses: &[Weakness]) -> ScreenKind {
    let fired = |kind: WeaknessKind| weaknesses.iter().any(|weakness| weakness.kind == kind);
    ScreenKind {
        full_table_up: fired(WeaknessKind::LowContrast) || fired(WeaknessKind::WeakFire),
        region_lightness: fired(WeaknessKind::DarkCenter),
    }
}

/// The facts of the base, read from its analysis, with `shape` as the sensing holds it.
fn base_facts(base: &BaseAnalysis, shape: ShapeFigures) -> CandidateFacts {
    CandidateFacts {
        warnings: base.warnings.clone(),
        girdle_level: base.girdle_level.clone(),
        yield_report: base.yield_report.clone(),
        shape,
    }
}

/// The sensing of a design with full figures `stored` (a path of an earlier run, or a design a
/// multi-step run carries on) as a new base: the detectors on those figures.
///
/// Traces only what the stored figures lack: the tilt window when the run rates over a wider range
/// than the stored one, the region lightness of an absorbing material, and the reference fire
/// index.
fn sense_stored(
    analysis: &BaseAnalysis,
    stored: &PathFigures,
    material: &GemMaterial,
    range: u16,
    cancel: &(dyn Fn() -> bool + Sync),
) -> Result<SenseResult, ObservationStatus> {
    check_cancel(cancel)?;
    validate_table_up(&stored.table_up, true)?;
    validate_pattern(&stored.pattern)?;
    validate_pattern(&stored.pattern_second_grid)?;
    percentages([stored.dark_pocket_pct])?;
    let sensed = SensedStone::of(&analysis.design, &analysis.solved, &analysis.planes);
    let mut figures = stored.clone();
    let wider = range > figures.tilt.max_tilt_deg;
    // The wider tilt window and the region lightness of an absorbing material score this one
    // stone: its outline is measured once.
    let base = sensed.finished();
    let outline =
        (wider && analysis.material.absorbs).then(|| StoneOutline::measure(base.geometry().planes));
    let stone = outline
        .as_ref()
        .map_or(base, |outline| base.with_outline(outline));
    if wider {
        figures.tilt = trace_tilt(stone, material, None, range, cancel)?;
    }
    let tilt = rated_tilt(&figures.tilt, range)?;
    figures.tilt.max_tilt_deg = range;
    figures.tilt_means = tilt.means;
    figures.small_tilt_windowing_pct = tilt.small_windowing_pct;
    figures.tilt_rating_range_deg = range;
    // The stored weight is that of the run that made the path; this run may weigh at another
    // specific gravity, and its paths are compared against this base.
    figures.shape.carat_weight = analysis.shape.carat_weight;
    let region_lightness = trace_lightness(
        stone,
        material,
        canonical_environment(),
        None,
        analysis.material.absorbs,
        cancel,
    )?;
    let inputs = SenseInputs {
        figures,
        warnings: analysis.warnings.clone(),
        cut_meets: analysis.cut_meets.clone(),
        girdle_level: analysis.girdle_level.clone(),
        yield_report: analysis.yield_report.clone(),
        material: analysis.material.clone(),
        reference_fire_index: reference_fire_index(material),
        region_lightness,
    };
    let weaknesses = detect(&inputs);
    Ok(SenseResult { inputs, weaknesses })
}

/// The result of a run that never had a base.
pub(super) fn early_result(
    design: &Design,
    run: &ExploreRun<'_>,
    status: ObservationStatus,
) -> ExploreResult {
    let range = rating_range(run.config);
    let tier_count = design.tiers.len();
    ExploreResult {
        base: BaseSummary {
            figures: empty_figures(range, tier_count),
            floating: Vec::new(),
            girdle: GirdleState::None,
            tier_count,
            facet_count: 0,
        },
        weaknesses: Vec::new(),
        paths: Vec::new(),
        tried: TriedSummary {
            families: MoveFamily::ALL
                .iter()
                .map(|&family| FamilyTried::skipped(family, NotTried::NotApplicable))
                .collect(),
        },
        observations: ExploreObservations {
            base: status,
            finalist_batches: Vec::new(),
        },
        stopped_early: matches!(status, ObservationStatus::Cancelled(_)),
        model_version: EXPLORE_MODEL_VERSION,
        tilt_rating_range_deg: range,
        scored_on: run.scorer.place(),
    }
}

/// Figures of nothing, for the base of a run that never had one.
fn empty_figures(range: u16, tier_count: usize) -> PathFigures {
    PathFigures {
        table_up: TableUpFigures {
            brilliance_pct: 0.0,
            fire_index: 0.0,
            scintillation_pct: 0.0,
            windowing_pct: 0.0,
            extinction_pct: 0.0,
            doubling_arcmin: 0.0,
            aset: None,
            fire_and_scintillation_measured: false,
            measured: false,
        },
        pattern: PatternFigures::default(),
        pattern_second_grid: PatternFigures::default(),
        dark_pocket_pct: 0.0,
        small_tilt_windowing_pct: None,
        tilt: TiltWindow {
            max_tilt_deg: range,
            axes: Vec::new(),
        },
        tilt_means: TiltMeans {
            brilliance: 0.0,
            windowing: 0.0,
            extinction: 0.0,
        },
        tilt_rating_range_deg: range,
        shape: ShapeFigures {
            volumetric_yield: None,
            carat_weight: None,
            depth_pct: None,
            table_width_pct: None,
            crown_height_pct: None,
            pavilion_depth_pct: None,
            girdle_thickness_pct: None,
            facet_count: 0,
            tier_count,
            smallest_facet_area_w2: None,
            smallest_facet_mm: None,
        },
    }
}

impl<'a> Search<'a> {
    /// Stage 1: the base analysis, its sensing and its screening score.
    pub(super) fn begin(
        design: &Design,
        material: &'a GemMaterial,
        run: &'a ExploreRun<'a>,
        from: Option<&Path>,
    ) -> Result<Self, ObservationStatus> {
        let range = rating_range(run.config);
        let cancel = run.hooks.cancel;
        let (lanes, threads) = lane_plan(run.config.max_lanes);
        let steps = run.config.budget.steps.clamp(1, MAX_STEPS);
        (run.hooks.on_progress)(ExploreProgress {
            stage: ExploreStage::Sensing,
            family: None,
            done: 0,
            total: 1,
            step: 1,
            steps,
        });
        check_cancel(cancel)?;
        let analysis = BaseAnalysis::build(design, material, run.specific_gravity)
            .ok_or(ObservationStatus::Failed(ObservationReason::SolverFailed))?;
        let sense = from.map_or_else(
            || sense_design_observed(design, material, run.specific_gravity, range, None, cancel),
            |path| sense_stored(&analysis, &path.figures, material, range, cancel),
        )?;
        (run.hooks.on_base)(&sense);
        let kind = screen_kind_for(&sense.weaknesses);
        let screen = screen_design_observed(
            &analysis.design,
            &analysis.solved,
            material,
            kind,
            None,
            cancel,
        )?;
        let facts = base_facts(&analysis, sense.inputs.figures.shape);
        let base_screen =
            screening_inputs(&sense.inputs, &analysis.cut_meets, &facts, &screen, range);
        (run.hooks.on_progress)(ExploreProgress {
            stage: ExploreStage::Sensing,
            family: None,
            done: 1,
            total: 1,
            step: 1,
            steps,
        });
        Ok(Self {
            material,
            run,
            range,
            lanes,
            threads,
            base: analysis.with_sense(sense.clone()),
            sense,
            kind,
            base_screen,
            prefix: from.map_or_default(|path| path.chain.clone()),
            parent: from.map(|path| path.id),
            root: None,
            step: 1,
            steps,
        })
    }

    /// The search of a design a multi-step run carries on, for its expansion in `step`.
    ///
    /// `stone` is the design as gated and `figures` its full figures, which it is sensed from as
    /// "Explore Further" senses a path. Its screenings trace what the run's base and its own
    /// weaknesses both ask for. `run` is the root's request with the design's own optimizer seed and
    /// later-step seed count; `girdle_in_chain` says whether the chain so far holds a girdle move.
    /// `None` when the design does not solve or the run was cancelled.
    pub(in crate::explore) fn begin_node(
        root: &'a Self,
        run: &'a ExploreRun<'a>,
        stone: &GatedStone,
        figures: &PathFigures,
        girdle_in_chain: bool,
        step: usize,
    ) -> Option<Self> {
        let cancel = run.hooks.cancel;
        let analysis = BaseAnalysis::build(&stone.design, root.material, run.specific_gravity)?;
        let sense = sense_stored(&analysis, figures, root.material, root.range, cancel).ok()?;
        let kind = combined_kind(root.kind, screen_kind_for(&sense.weaknesses));
        let screen = screen_design(
            &analysis.design,
            &analysis.solved,
            root.material,
            kind,
            None,
            cancel,
        )?;
        let facts = base_facts(&analysis, sense.inputs.figures.shape);
        let base_screen = screening_inputs(
            &sense.inputs,
            &analysis.cut_meets,
            &facts,
            &screen,
            root.range,
        );
        Some(Self {
            material: root.material,
            run,
            range: root.range,
            lanes: root.lanes,
            threads: root.threads,
            base: analysis.with_sense(sense.clone()),
            sense,
            kind,
            base_screen,
            prefix: Vec::new(),
            parent: root.parent,
            root: Some(Root {
                base: &root.base,
                girdle_in_chain,
            }),
            step,
            steps: root.steps,
        })
    }

    /// The screening inputs of this search's design at `kind`: its own when `kind` is its kind,
    /// else a new screening. `None` when the run was cancelled.
    pub(in crate::explore) fn base_screen_as(&self, kind: ScreenKind) -> Option<SenseInputs> {
        if kind == self.kind {
            return Some(self.base_screen.clone());
        }
        let screen = screen_design(
            &self.base.design,
            &self.base.solved,
            self.material,
            kind,
            None,
            self.run.hooks.cancel,
        )?;
        let facts = base_facts(&self.base, self.sense.inputs.figures.shape);
        Some(screening_inputs(
            &self.sense.inputs,
            &self.base.cut_meets,
            &facts,
            &screen,
            self.range,
        ))
    }
}
