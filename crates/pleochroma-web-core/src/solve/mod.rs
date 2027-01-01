//! The solve Worker's job: a design as native TOML in, everything the page needs to
//! install the result out.
//!
//! # Same solve as the desktop
//!
//! [`solve_design`] mirrors the desktop's background solve
//! (`apps/pleochroma-cut/src/gui/editor/auto_solve/dispatch.rs`) without the parts that need
//! the desktop's own state. It solves once with `solve_policy::solve_cancellably` and derives
//! the status line, the tier-tagged warnings and the viewport planes from that same solved
//! list. When the design does not solve, each readout falls back to its solving form.
//!
//! The tier rows and yield texts are not built here: they depend on the page's custom
//! materials (RI, specific gravity) and are cheap `*_from_solved` calls once the page
//! has [`SolveOutcome::solved`].
//!
//! # Transport
//!
//! The design travels as a self-contained design file (the desktop's autosave format),
//! which carries every tier's angle, indices, constraint, target and id plus the schedule
//! metadata. See [`design_to_toml`].
//!
//! # Angle sweeps
//!
//! [`SolveRequest::AngleSweep`] and [`SolveRequest::TwoTierSweep`] are the Angle Sweep
//! dialog's One Tier and Two Tiers sweeps: the design's own tier (or two tiers) over the
//! angles of a plan the dialog made (`pleochroma_editor::sweep::plan_sweep`,
//! `plan_sweep_2d`). Both run the editor's own sweep (`sweep_tier_angle`,
//! `sweep_two_tier_angles`) on one worker, rate the design's material as the desktop's
//! sweep job does, and report every finished row or cell through [`SolveHooks::on_job`].
//! A cancelled sweep answers with the rows (or cells) it finished, `cancelled` set; a
//! plan that no longer fits the design answers [`SolveResponse::AnalysisFailed`] with the
//! editor's refusal sentence.
//!
//! # Figures jobs
//!
//! [`SolveRequest::ScoreDesign`], [`SolveRequest::MeasureTableUp`] and
//! [`SolveRequest::MeasurePattern`] are the figures jobs (`figures.rs`): the Baseline card
//! and trial scores, the compare window's strip and sides, "Measure the Pattern" and the
//! compare strip's pattern rating. They run on the figures lane's Worker
//! (`crate::jobs::Lane::Figures`, which holds no HDR map) and score or trace under the
//! Grading tray on one worker, so they never wait behind the analysis Worker's readings and
//! never stop them. None reports progress. [`SolveRequest::PatternColors`]
//! (`pattern_colors.rs`), the Color Pattern editor's color solve, runs on the same lane: it
//! solves the pattern's unsolved picked colors into band rows with the body-color solver
//! and reports no progress (a cancel answers [`SolveResponse::Cancelled`]).
//!
//! # Design Paths
//!
//! [`SolveRequest::ExploreSense`] and [`SolveRequest::ExplorePaths`] (`explore.rs`) are Design
//! Paths: "Look at This Design" answers [`SolveResponse::ExploreSensed`] with the sensing result,
//! and "Explore Paths", "Explore Again" and "Explore Further" answer
//! [`SolveResponse::ExploredPaths`] with the run result and the solved masts of the base design
//! and of every path for the page's pictures and Preview. Both rate the design's own material as
//! the desktop does and report progress through [`SolveHooks::on_job`], so the Worker's hook
//! polls the job's cancel URL and emits progress. A run stopped through `SolveHooks::cancel`
//! answers the paths it finished with `stopped_early` set; a design whose material cannot be
//! used, a look that could not be taken and an Explore Further path that is no longer in its
//! result answer [`SolveResponse::AnalysisFailed`] with the editor's sentence.
//!
//! # Rough Planner jobs
//!
//! [`SolveRequest::RoughPlanner`] (`rough.rs`) carries the Rough Planner's jobs on the planner
//! lane's Worker: a rough's readout, a mesh file's import, Fit to Weight's scaling, the plan
//! search, the designs' meshes and a stone's re-fit. The page sends them under
//! [`RoughJob::key`]; a plan measures the files sent, reports its progress through
//! [`SolveHooks::on_job`] and stops gracefully through [`SolveHooks::cancel`]. Every job
//! answers [`SolveResponse::RoughPlanner`] with its [`RoughAnswer`].

use std::sync::atomic::{AtomicBool, Ordering};

use pleochroma::{
    geometry::{
        meet_solver::{SolveError, SolveStrategy, SolvedTier},
        tool::ToolPrimitive,
    },
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{
    Design, DesignSolveError,
    material::pattern::ColorPattern,
    native::{DesignExtras, design_from_str, design_to_string},
};
use pleochroma_editor::{
    solve_policy::{design_to_gpu_planes_from_solved, solve_cancellably, too_many_planes_message},
    view_model::{
        rows::manufacturability_warnings_tagged,
        solid_status::{
            design_to_gpu_planes, status_text_and_is_problem,
            status_text_and_is_problem_from_solved,
        },
    },
};
use serde::{Deserialize, Serialize};

use crate::scene::{PlaneData, planes_to_data};

mod analysis;
mod body_color;
mod deep;
#[cfg(test)]
mod deep_tests;
mod explore;
mod figures;
#[cfg(any(all(test, not(target_arch = "wasm32")), feature = "test-fixtures"))]
pub mod host_readings;
mod optical;
mod pattern_colors;
pub mod rough;
mod sweep;
#[cfg(test)]
mod tests;

pub use analysis::{
    AngleChangeData, BlockData, JobProgress, MaterialSelectionData, OptimizeParams,
    OptimizeResultData, ProgressReport, RetargetModeData, RetargetParams, RetargetResultData,
    RetargetRowData, RiskData, SolveHooks, VaryTick, run_optimize, run_retarget,
};
pub use body_color::{BodyColorParams, BodyColorResultData, run_body_color};
pub use deep::{
    DeepSolveParams, DeepSolveResultData, PrintedTargetsData, VerificationScoresData,
    VerifiedReportData, deep_progress_status, run_deep_solve,
};
pub use explore::{
    ExploreParams, ExploredData, FurtherFrom, SenseParams, SensedData, run_explore, run_sense,
};
pub use figures::{
    MeasuredPatternData, PatternFiguresData, PatternMapsData, PatternParams, PatternSubjectData,
    RegionFiguresData, ScoreParams, ScoredDesignData, SideMapsData, TableUpData,
    run_measure_pattern, run_measure_table_up, run_score_design,
};
pub use optical::{
    ActiveEnergyData, AsetSharesData, AxisExtrasData, FaceAppearanceData, HeadLadderData,
    LightBudgetData, MeasurementData, MetricsJob, MetricsParams, MetricsResultData, ScoredUnder,
    TiltAxisData, TiltJob, TiltParams, TiltResultData, TiltToWindowStateData, run_metrics,
    run_metrics_with_geometry, run_metrics_with_map, run_tilt, run_tilt_with_geometry,
    sweep_fraction, sweep_status, tilt_lighting_note,
};
pub use pattern_colors::run_pattern_colors;
pub use rough::{DesignSource, PlanRequest, RoughAnswer, RoughJob};
pub use sweep::{
    RowMetricsData, Sweep2dCellData, Sweep2dOutcomeData, Sweep2dParams, Sweep2dPlanData,
    SweepOutcomeData, SweepParams, SweepPlanData, SweepRowData, TiltAveragesData, run_angle_sweep,
    run_two_tier_sweep,
};

/// What the solve Worker is asked to do.
///
/// New variants go at the END of this enum and get their rows in
/// `protocol/tests/variant_index.rs`; postcard encodes variants by index, so existing ones
/// keep their encoding.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SolveRequest {
    /// A full solve, like the desktop's background solve.
    Solve,
    /// The desktop's Optimize action on the design (progress reports stream back).
    Optimize {
        /// Weights, budget, seed, polish and the "only selected tiers" restriction.
        params: OptimizeParams,
        /// The session's custom materials, for resolving the design's material.
        custom_materials: Vec<GemMaterial>,
    },
    /// The desktop's "Retarget for material" proposal for a target material (Optimize
    /// mode streams progress reports back).
    Retarget {
        /// The target material, crown policy, mode and search settings.
        params: RetargetParams,
        /// The session's custom materials, for resolving both materials.
        custom_materials: Vec<GemMaterial>,
    },
    /// The five optical metrics of the frame being rendered (no design needed: the
    /// message's `design_toml` is ignored), scored under the HDR map the Worker holds when
    /// the params name it.
    Metrics {
        /// The stone, material, pose and HDR map.
        params: MetricsParams,
    },
    /// The Tilt Performance sweep: four axes of 181 points (progress reports stream back;
    /// no design needed).
    Tilt {
        /// The stone, material and light.
        params: TiltParams,
    },
    /// The path-aware L*C*h body-color solve of the Design settings color editor (no design
    /// needed: the message's `design_toml` is ignored; the answer is
    /// [`SolveResponse::BodyColor`]).
    BodyColor {
        /// The typed color and the reference path.
        params: BodyColorParams,
    },
    /// [`Self::Metrics`] for a concave stone: the stone is scored with its tools, like the
    /// desktop (`StoneGeometry`). Build with [`Self::metrics`], which picks the planar
    /// variant when there are no tools.
    MetricsWithTools {
        /// The stone, material, pose and HDR map.
        params: MetricsParams,
        /// The resolved cutting tools in cutting order (never empty on the wire).
        tools: Vec<ToolPrimitive>,
    },
    /// [`Self::Tilt`] for a concave stone (build with [`Self::tilt`]).
    TiltWithTools {
        /// The stone, material and light.
        params: TiltParams,
        /// The resolved cutting tools in cutting order (never empty on the wire).
        tools: Vec<ToolPrimitive>,
    },
    /// The desktop's Deep Solve on the design: the verified repair search against the
    /// design's printed proportions (progress reports stream back; the answer is
    /// [`SolveResponse::DeepSolved`], or [`SolveResponse::AnalysisFailed`] when the design
    /// does not qualify).
    DeepSolve {
        /// The printed proportions to verify against.
        params: DeepSolveParams,
    },
    /// The Angle Sweep dialog's One Tier sweep: `params`'s tier over its angles (progress
    /// reports stream back through `on_job`; the answer is [`SolveResponse::AngleSwept`],
    /// or [`SolveResponse::AnalysisFailed`] when the plan no longer fits the design).
    AngleSweep {
        /// The tier and angles to sweep and whether to average the tilt.
        params: SweepParams,
        /// The session's custom materials, for resolving the design's material.
        custom_materials: Vec<GemMaterial>,
    },
    /// The Angle Sweep dialog's Two Tiers sweep: `params`'s two tiers over their angle
    /// grid (progress reports stream back through `on_job`; the answer is
    /// [`SolveResponse::TwoTierSwept`], or [`SolveResponse::AnalysisFailed`] when the plan
    /// no longer fits the design).
    TwoTierSweep {
        /// The two tiers, their angles and whether to average the tilt.
        params: Sweep2dParams,
        /// The session's custom materials, for resolving the design's material.
        custom_materials: Vec<GemMaterial>,
    },
    /// The Baseline card's and the trial re-scores' scoring job (`figures.rs`): the design
    /// scored under the Grading tray in `params`'s material on the figures lane's Worker.
    /// The answer is [`SolveResponse::DesignScored`], [`SolveResponse::Cancelled`] when the
    /// cancel flag was set, or [`SolveResponse::AnalysisFailed`] with the catalog's
    /// sentence for an unusable material.
    ScoreDesign {
        /// The material, the solved masts when known and whether to measure the tilt.
        params: ScoreParams,
        /// The session's custom materials, for resolving the material.
        custom_materials: Vec<GemMaterial>,
    },
    /// "Measure the Pattern" (`figures.rs`): the rock stack's figures of the design and,
    /// when `params` names one, of its Baseline, traced under the Grading tray on the
    /// figures lane's Worker. The answer is [`SolveResponse::PatternMeasured`],
    /// [`SolveResponse::Cancelled`] when the cancel flag was set,
    /// [`SolveResponse::InvalidDesign`] for an unreadable Baseline file, or
    /// [`SolveResponse::AnalysisFailed`] with the catalog's sentence for an unusable
    /// material.
    MeasurePattern {
        /// The Baseline to read the trial against and the material.
        params: PatternParams,
        /// The session's custom materials, for resolving the material.
        custom_materials: Vec<GemMaterial>,
    },
    /// The Color Pattern editor's color solve (`pattern_colors.rs`): every unsolved picked
    /// `[L*, C*, h]` of `pattern` solved into band rows at the light path `path_mm` with the
    /// body-color solver, on the figures lane's Worker (no design needed: the message's
    /// `design_toml` is ignored). The answer is [`SolveResponse::PatternColors`], or
    /// [`SolveResponse::Cancelled`] when the cancel flag was set.
    PatternColors {
        /// The pattern whose unsolved colors are solved; it crosses the wire through
        /// `crate::pattern_wire`.
        #[serde(deserialize_with = "crate::pattern_wire::deserialize_unsolved")]
        pattern: ColorPattern,
        /// The light path (mm) the colors are solved for.
        path_mm: f64,
    },
    /// "Look at This Design" (`explore.rs`): the sensing of the design the job carries in the
    /// design's own material (the Sensing stage reports through `on_job`; the answer is
    /// [`SolveResponse::ExploreSensed`], or [`SolveResponse::AnalysisFailed`] when the design
    /// could not be sensed).
    ExploreSense {
        /// The tilt rating range in degrees from table-up.
        params: SenseParams,
        /// The session's custom materials, for resolving the design's material.
        custom_materials: Vec<GemMaterial>,
    },
    /// "Explore Paths", "Explore Again" or "Explore Further" (`explore.rs`): a Design Paths run
    /// on the design the job carries in the design's own material, on this computer (progress
    /// reports stream through `on_job`; the answer is [`SolveResponse::ExploredPaths`], or
    /// [`SolveResponse::AnalysisFailed`] when the material or the path of `further` cannot be
    /// used). A cancelled run answers the paths it finished with `stopped_early` set.
    ExplorePaths {
        /// The run request, what it may change, and the earlier result and path of an Explore
        /// Further run.
        params: ExploreParams,
        /// The session's custom materials, for resolving the design's material.
        custom_materials: Vec<GemMaterial>,
    },
    /// The compare window's strip and traced sides (`figures.rs`): one stone's table-up
    /// figures measured under the Grading tray on the figures lane's Worker. The answer is
    /// [`SolveResponse::TableUpMeasured`] (`None` when the design gives no closed stone), or
    /// [`SolveResponse::AnalysisFailed`] with the catalog's sentence for an unusable
    /// material.
    MeasureTableUp {
        /// The material, the solved masts when known; `tilt` is not used.
        params: ScoreParams,
        /// The session's custom materials, for resolving the material.
        custom_materials: Vec<GemMaterial>,
    },
    /// A Rough Planner job on the planner lane's Worker (`rough.rs`): a rough readout, a mesh
    /// import, Fit to Weight's scaling, a plan search, design meshes or a stone re-fit. The
    /// page sends it under [`RoughJob::key`]; a plan reports progress through `on_job` and
    /// stops gracefully through `cancel`, and every job answers
    /// [`SolveResponse::RoughPlanner`].
    RoughPlanner(RoughJob),
}

impl SolveRequest {
    /// The metrics request for `params` and the stone's `tools`: [`Self::Metrics`] when there
    /// are none, else [`Self::MetricsWithTools`].
    #[must_use]
    pub fn metrics(params: MetricsParams, tools: &[ToolPrimitive]) -> Self {
        if tools.is_empty() {
            Self::Metrics { params }
        } else {
            Self::MetricsWithTools {
                params,
                tools: tools.to_vec(),
            }
        }
    }

    /// The tilt-sweep request for `params` and the stone's `tools`: [`Self::Tilt`] when there
    /// are none, else [`Self::TiltWithTools`].
    #[must_use]
    pub fn tilt(params: TiltParams, tools: &[ToolPrimitive]) -> Self {
        if tools.is_empty() {
            Self::Tilt { params }
        } else {
            Self::TiltWithTools {
                params,
                tools: tools.to_vec(),
            }
        }
    }

    /// Whether a running job of this kind can be asked to stop early with a partial
    /// answer (it polls the page's cancel URL): the searches, the tilt sweep, the angle
    /// sweeps, Design Paths and a Rough Planner plan. Deep Solve has no partial answer, so its early stop is
    /// [`SolveResponse::Cancelled`]. The figures jobs ([`Self::ScoreDesign`],
    /// [`Self::MeasureTableUp`], [`Self::MeasurePattern`] and [`Self::PatternColors`]) have no
    /// partial answer and poll no cancel URL while they run, so a cancel or a superseding job
    /// replaces the Worker.
    #[must_use]
    pub const fn supports_graceful_cancel(&self) -> bool {
        match self {
            Self::RoughPlanner(job) => job.supports_graceful_cancel(),
            _ => !matches!(
                self,
                Self::Solve
                    | Self::Metrics { .. }
                    | Self::MetricsWithTools { .. }
                    | Self::ScoreDesign { .. }
                    | Self::MeasureTableUp { .. }
                    | Self::MeasurePattern { .. }
                    | Self::PatternColors { .. }
            ),
        }
    }

    /// Whether the job reports progress while it runs, so a long one is only "hung"
    /// after a silence (`SolveClient`'s inactivity timeout) rather than after a fixed time.
    #[must_use]
    pub const fn streams_progress(&self) -> bool {
        match self {
            Self::RoughPlanner(job) => job.streams_progress(),
            _ => matches!(
                self,
                Self::Optimize { .. }
                    | Self::Retarget { .. }
                    | Self::Tilt { .. }
                    | Self::TiltWithTools { .. }
                    | Self::DeepSolve { .. }
                    | Self::AngleSweep { .. }
                    | Self::TwoTierSweep { .. }
                    | Self::ExploreSense { .. }
                    | Self::ExplorePaths { .. }
            ),
        }
    }
}

/// `SolveStrategy` as plain data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StrategyData {
    /// See `SolveStrategy::ScaleReference`.
    ScaleReference,
    /// See `SolveStrategy::DependencyOrder`.
    DependencyOrder,
    /// See `SolveStrategy::JointGroup`.
    JointGroup,
    /// See `SolveStrategy::LeastSquaresFallback`.
    LeastSquaresFallback,
    /// See `SolveStrategy::Failed`.
    Failed,
}

impl From<SolveStrategy> for StrategyData {
    fn from(strategy: SolveStrategy) -> Self {
        match strategy {
            SolveStrategy::ScaleReference => Self::ScaleReference,
            SolveStrategy::DependencyOrder => Self::DependencyOrder,
            SolveStrategy::JointGroup => Self::JointGroup,
            SolveStrategy::LeastSquaresFallback => Self::LeastSquaresFallback,
            SolveStrategy::Failed => Self::Failed,
        }
    }
}

impl From<StrategyData> for SolveStrategy {
    fn from(strategy: StrategyData) -> Self {
        match strategy {
            StrategyData::ScaleReference => Self::ScaleReference,
            StrategyData::DependencyOrder => Self::DependencyOrder,
            StrategyData::JointGroup => Self::JointGroup,
            StrategyData::LeastSquaresFallback => Self::LeastSquaresFallback,
            StrategyData::Failed => Self::Failed,
        }
    }
}

/// One solved tier (`SolvedTier`) as plain data; converts back losslessly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolvedTierData {
    /// The solved mast.
    pub mast: f64,
    /// How it was obtained.
    pub strategy: StrategyData,
    /// The solver's prose detail (tooltip text).
    pub detail: String,
}

impl From<&SolvedTier> for SolvedTierData {
    fn from(tier: &SolvedTier) -> Self {
        Self {
            mast: tier.mast,
            strategy: tier.strategy.into(),
            detail: tier.detail.clone(),
        }
    }
}

impl SolvedTierData {
    /// The `SolvedTier` this came from, for the editor's `*_from_solved` helpers.
    #[must_use]
    pub fn to_solved_tier(&self) -> SolvedTier {
        SolvedTier {
            mast: self.mast,
            strategy: self.strategy.into(),
            detail: self.detail.clone(),
        }
    }
}

/// Converts a whole solved list back (see [`SolvedTierData::to_solved_tier`]).
#[must_use]
pub fn to_solved_tiers(tiers: &[SolvedTierData]) -> Vec<SolvedTier> {
    tiers.iter().map(SolvedTierData::to_solved_tier).collect()
}

/// A manufacturability warning tagged with the tier it is about.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TierWarning {
    /// Tier index in the design.
    pub tier_index: u32,
    /// The warning line.
    pub text: String,
}

/// The result of a solve that ran to the end (solved or not).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SolveOutcome {
    /// Every tier's solved mast, `None` when the design does not solve.
    pub solved: Option<Vec<SolvedTierData>>,
    /// Why it did not solve (`DesignSolveError`'s text), `None` when it did.
    pub error: Option<String>,
    /// The solid-status line (`status_text_and_is_problem*`).
    pub status_text: String,
    /// Whether that line reports a problem.
    pub status_is_problem: bool,
    /// Manufacturability warnings, tier-tagged.
    pub warnings: Vec<TierWarning>,
    /// The viewport planes for the solved design (or the solving fallback).
    pub planes: Vec<PlaneData>,
    /// The design is over the solver's plane cap (the desktop's one-time toast).
    pub too_many_planes: bool,
    /// Tiers in the solved design.
    pub tier_count: u32,
}

/// The solve Worker's answer.
///
/// Later request variants add their response variants at the END (see
/// [`SolveRequest`]).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SolveResponse {
    /// The solve ran; see [`SolveOutcome`].
    Solved(SolveOutcome),
    /// The design TOML could not be loaded.
    InvalidDesign {
        /// Why.
        message: String,
    },
    /// The job was cancelled before it finished.
    Cancelled,
    /// An Optimize run finished (or was cancelled with a partial result).
    Optimized(OptimizeResultData),
    /// An Optimize run that could not start or solve: `message` is the reason, and
    /// `missing_anchor` tells the sentence of a `MissingAnchor` from an availability hint.
    AnalysisFailed {
        /// Why.
        message: String,
        /// Whether the design lacks a scale anchor for a block.
        missing_anchor: bool,
    },
    /// A Retarget proposal (or why there is none).
    Retargeted(RetargetResultData),
    /// The optical metrics of a [`SolveRequest::Metrics`], with what they were scored
    /// under (a failure is [`Self::AnalysisFailed`]).
    Metrics(MetricsResultData),
    /// A finished [`SolveRequest::Tilt`] sweep (a stopped one is [`Self::Cancelled`]).
    TiltCurves(TiltResultData),
    /// A finished [`SolveRequest::BodyColor`] solve (a superseded one is [`Self::Cancelled`]).
    BodyColor(BodyColorResultData),
    /// A finished [`SolveRequest::DeepSolve`] (a cancelled one is [`Self::Cancelled`], one
    /// the design does not qualify for is [`Self::AnalysisFailed`]).
    DeepSolved(DeepSolveResultData),
    /// A finished [`SolveRequest::AngleSweep`]: the rows it finished, in plan order. A
    /// cancelled sweep keeps the rows it finished, with `cancelled` set.
    AngleSwept(SweepOutcomeData),
    /// A finished [`SolveRequest::TwoTierSweep`]: the cells it finished, in row-major
    /// order. A cancelled sweep keeps the cells it finished, with `cancelled` set.
    TwoTierSwept(Sweep2dOutcomeData),
    /// A finished [`SolveRequest::ScoreDesign`]: the figures and, when tilt was measured,
    /// the tilt profiles behind their tilt average; `metrics` is `None` when the design
    /// gives no stone (a cancelled job is [`Self::Cancelled`]).
    DesignScored(ScoredDesignData),
    /// A finished [`SolveRequest::MeasurePattern`]: the trial's pattern figures and the
    /// Baseline's when it gave figures, or `None` when the trial gives no closed stone (a
    /// cancelled job is [`Self::Cancelled`]).
    PatternMeasured(Option<MeasuredPatternData>),
    /// A finished [`SolveRequest::PatternColors`] solve: the pattern with every unsolved color's
    /// band rows filled in, or `None` when a color could not be solved (a cancelled job is
    /// [`Self::Cancelled`]).
    PatternColors(Option<ColorPattern>),
    /// A finished [`SolveRequest::ExploreSense`]: the sensing result.
    ExploreSensed(Box<SensedData>),
    /// A finished [`SolveRequest::ExplorePaths`]: the run result and the solved masts of the
    /// base design and of every path. A run stopped through `cancel` answers the paths it
    /// finished with `result.stopped_early` set.
    ExploredPaths(Box<ExploredData>),
    /// A finished [`SolveRequest::MeasureTableUp`]: the stone's table-up figures, or `None`
    /// when the design gives no closed stone.
    TableUpMeasured(Option<TableUpData>),
    /// A finished [`SolveRequest::RoughPlanner`] job: the [`RoughAnswer`] of its
    /// [`RoughJob`].
    RoughPlanner(RoughAnswer),
}

/// What the answer of a [`SolveRequest::ScoreDesign`] means for its job.
#[derive(Debug, Clone, PartialEq)]
pub enum ScoreAnswer {
    /// The figures (boxed: by far the largest variant).
    Scored(Box<ScoredDesignData>),
    /// The job was stopped before it scored.
    Stopped,
    /// The job died or was refused.
    Failed,
}

impl SolveResponse {
    /// [`Self::DesignScored`] is scored, [`Self::Cancelled`] stopped, everything else failed.
    #[must_use]
    pub fn into_score_answer(self) -> ScoreAnswer {
        match self {
            Self::DesignScored(scored) => ScoreAnswer::Scored(Box::new(scored)),
            Self::Cancelled => ScoreAnswer::Stopped,
            _ => ScoreAnswer::Failed,
        }
    }
}

/// Encodes `design` for [`handle_solve`]: the self-contained design file, as the
/// desktop's autosave writes it.
///
/// # Errors
///
/// The design-file writer's error text (in practice unreachable -- see
/// `native::design_to_string`).
pub fn design_to_toml(design: &Design) -> Result<String, String> {
    design_to_string(design, None, &DesignExtras::default()).map_err(|e| e.to_string())
}

/// Loads a design sent through [`design_to_toml`].
///
/// # Errors
///
/// The loader's error text.
pub fn design_from_toml(design_toml: &str) -> Result<Design, String> {
    design_from_str(design_toml)
        .map(|loaded| loaded.design)
        .map_err(|e| e.to_string())
}

/// Runs `request` on the design in `design_toml` -- the solve Worker's handler, with no
/// progress reports and nothing to cancel it (see [`handle_solve_with`]).
#[must_use]
pub fn handle_solve(design_toml: &str, request: &SolveRequest) -> SolveResponse {
    let cancel = AtomicBool::new(false);
    handle_solve_with(design_toml, request, &SolveHooks::quiet(&cancel))
}

/// [`handle_solve`] with `hooks`: the flag a search polls for cancellation, and where
/// its progress reports go.
#[must_use]
pub fn handle_solve_with(
    design_toml: &str,
    request: &SolveRequest,
    hooks: &SolveHooks<'_>,
) -> SolveResponse {
    let with_design = |run: &dyn Fn(&Design) -> SolveResponse| match design_from_toml(design_toml) {
        Ok(design) => run(&design),
        Err(message) => SolveResponse::InvalidDesign { message },
    };
    match request {
        // These three carry their own inputs and never look at the design.
        SolveRequest::Metrics { params } => run_metrics(&mut None, params),
        SolveRequest::Tilt { params } => run_tilt(params, hooks),
        SolveRequest::MetricsWithTools { params, tools } => {
            run_metrics_with_geometry(&mut None, params, None, tools)
        }
        SolveRequest::TiltWithTools { params, tools } => {
            run_tilt_with_geometry(params, hooks, tools, None)
        }
        SolveRequest::BodyColor { params } => run_body_color(params, hooks.cancel),
        SolveRequest::PatternColors { pattern, path_mm } => {
            run_pattern_colors(pattern, *path_mm, hooks.cancel)
        }
        SolveRequest::Solve => with_design(&|design| solve_design(design, hooks.cancel)),
        SolveRequest::Optimize {
            params,
            custom_materials,
        } => with_design(&|design| run_optimize(design, params, custom_materials, hooks)),
        SolveRequest::Retarget {
            params,
            custom_materials,
        } => with_design(&|design| run_retarget(design, params, custom_materials, hooks)),
        // The Worker answers this one itself with a progress hook (`worker::jobs::run_deep_job`);
        // this arm runs the same solve without progress.
        SolveRequest::DeepSolve { params } => {
            with_design(&|design| run_deep_solve(design, params, hooks.cancel, &|_| {}))
        }
        SolveRequest::AngleSweep {
            params,
            custom_materials,
        } => with_design(&|design| run_angle_sweep(design, params, custom_materials, hooks)),
        SolveRequest::TwoTierSweep {
            params,
            custom_materials,
        } => with_design(&|design| run_two_tier_sweep(design, params, custom_materials, hooks)),
        SolveRequest::ScoreDesign {
            params,
            custom_materials,
        } => {
            with_design(&|design| run_score_design(design, params, custom_materials, hooks.cancel))
        }
        SolveRequest::MeasurePattern {
            params,
            custom_materials,
        } => with_design(&|design| {
            run_measure_pattern(design, params, custom_materials, hooks.cancel)
        }),
        SolveRequest::MeasureTableUp {
            params,
            custom_materials,
        } => with_design(&|design| run_measure_table_up(design, params, custom_materials)),
        SolveRequest::ExploreSense {
            params,
            custom_materials,
        } => with_design(&|design| run_sense(design, params, custom_materials, hooks)),
        SolveRequest::ExplorePaths {
            params,
            custom_materials,
        } => with_design(&|design| run_explore(design, params, custom_materials, hooks)),
        // The rough planner jobs carry their own rough and designs and never look at the
        // design.
        SolveRequest::RoughPlanner(job) => {
            SolveResponse::RoughPlanner(rough::handle_ref(job, hooks))
        }
    }
}

/// Solves `design` like the desktop's background solve -- see the module doc comment.
/// `cancel` is polled by the solver; a set flag returns [`SolveResponse::Cancelled`].
///
/// # Panics
///
/// Panics if the design has more than `u32::MAX` tiers, which no real design has.
#[must_use]
pub fn solve_design(design: &Design, cancel: &AtomicBool) -> SolveResponse {
    let solved = solve_cancellably(design, cancel);
    if matches!(solved, Err(DesignSolveError::Solve(SolveError::Cancelled)))
        || cancel.load(Ordering::Relaxed)
    {
        return SolveResponse::Cancelled;
    }
    let too_many_planes = solved.is_ok() && too_many_planes_message(design).is_some();
    let tier_count = u32::try_from(design.tiers.len()).expect("a design's tier count fits u32");
    let outcome = match solved {
        Ok(solved) => {
            let (status_text, status_is_problem) =
                status_text_and_is_problem_from_solved(design, &solved);
            SolveOutcome {
                warnings: tag_warnings(manufacturability_warnings_tagged(design, Some(&solved))),
                planes: planes_to_data(&design_to_gpu_planes_from_solved(design, &solved)),
                solved: Some(solved.iter().map(SolvedTierData::from).collect()),
                error: None,
                status_text,
                status_is_problem,
                too_many_planes,
                tier_count,
            }
        }
        Err(error) => {
            let (status_text, status_is_problem) = status_text_and_is_problem(design);
            SolveOutcome {
                solved: None,
                error: Some(error.to_string()),
                status_text,
                status_is_problem,
                warnings: tag_warnings(manufacturability_warnings_tagged(design, None)),
                planes: planes_to_data(&design_to_gpu_planes(design)),
                too_many_planes,
                tier_count,
            }
        }
    };
    SolveResponse::Solved(outcome)
}

fn tag_warnings(pairs: Vec<(usize, String)>) -> Vec<TierWarning> {
    pairs
        .into_iter()
        .map(|(tier_index, text)| TierWarning {
            tier_index: u32::try_from(tier_index).expect("a tier index fits u32"),
            text,
        })
        .collect()
}
