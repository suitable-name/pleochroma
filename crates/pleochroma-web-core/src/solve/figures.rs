//! Figures jobs in the solve Worker: the Baseline card and trial scores, "Measure the
//! Pattern" and the compare strip's sides.
//!
//! [`run_score_design`] scores one finished design under the Grading tray through the
//! editor's single scoring call (`pleochroma_editor::sweep::score_design_with_profiles`),
//! with or without the tilt average and the four tilt profiles it is the mean of.
//! [`run_measure_table_up`] measures one compare side's table-up figures through the
//! editor's compare strip ([`pleochroma_editor::compare_view::strip::figures_for`]), and
//! [`run_measure_pattern`] traces the design's rock stack, and the Baseline's when one is
//! given, through the editor's trial measurement
//! (`pleochroma_editor::trials::measured_pattern`); asked for maps, it traces the trial's
//! stack once and returns both the figures and the two maps
//! ([`pleochroma_editor::compare_view::strip::PaletteMaps`]), in the standard and the
//! high-contrast palette; the page shows the pair that fits. All three run on the figures
//! lane's Worker (`crate::jobs::Lane::Figures`, which holds no HDR map) with one worker, so
//! a card or dialog's figure never waits behind the analysis Worker's readings and never
//! stops one.
//!
//! Both jobs use [`resolve_stone_material`] with the session's custom materials.
//! A blank selection may match a built-in by the design's schedule index. An
//! unusable selection returns the catalog's sentence.
//!
//! The wire types here mirror the editor's and the core's types field for field: every
//! conversion destructures its source in full, so a field added to the source type fails
//! to compile here instead of being dropped from the wire.

use std::sync::atomic::{AtomicBool, Ordering};

use pleochroma::{
    color::metrics::{
        AxisProfile, PROFILE_AZIMUTHS_DEG, PatternFigures, RegionFigures, pattern_figures,
    },
    geometry::meet_solver::SolvedTier,
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{Design, MaterialSelection};
use pleochroma_editor::{
    compare_view::{
        session::{CompareSide, SideInput},
        strip::{PaletteMaps, SideMaps, figures_for},
    },
    material_lookup::{EditorMaterialLookup, StoneMaterial, resolve_stone_material},
    metric_deltas::OpticalFigures,
    sweep::{Cancelled, ScoreOutcome, SweepOptions, score_design_with_profiles},
    trials::{
        BaselinePattern, MeasuredPattern, at_own_width, measure_pattern_of, measure_pattern_stack,
        measured_pattern,
    },
};
use serde::{Deserialize, Serialize};

use super::{
    AsetSharesData, MaterialSelectionData, RowMetricsData, SolveResponse, SolvedTierData,
    TiltAxisData, design_from_toml, to_solved_tiers,
};

/// A [`SolveRequest::ScoreDesign`](super::SolveRequest::ScoreDesign) input: the material to
/// score in, the solved masts when the page already has them, and whether the tilt average
/// and its profiles are measured too.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoreParams {
    /// The material selection the figures are scored in.
    pub material: MaterialSelectionData,
    /// The design's solved masts; `None` solves the design inside the scoring call.
    pub solved: Option<Vec<SolvedTierData>>,
    /// Also measure the tilt average and the four tilt profiles behind it.
    pub tilt: bool,
}

/// A finished score: the design's figures and, when the job measured tilt, the profiles
/// their tilt average is the mean of.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScoredDesignData {
    /// The figures; `None` when the design gives no stone (it does not solve or close, or
    /// the masts do not match its tiers).
    pub metrics: Option<RowMetricsData>,
    /// The four 181-point tilt profiles, in [`PROFILE_AZIMUTHS_DEG`] order; `None` when
    /// tilt was not measured or no profile was.
    pub profiles: Option<Vec<TiltAxisData>>,
}

/// A [`SolveRequest::MeasureTableUp`](super::SolveRequest::MeasureTableUp) job's answer: one
/// stone's table-up figures under the Grading tray ([`OpticalFigures`]) as plain data.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct TableUpData {
    /// Share of the light returned to the eye, percent (higher is better).
    pub brilliance_pct: f32,
    /// Share of the face that reads as see-through, percent (lower is better).
    pub windowing_pct: f32,
    /// Share of the face that reads as dark: no window, and less than middle gray through
    /// the stone, percent (lower is better).
    pub extinction_pct: f32,
    /// The fire index (higher is more fire).
    pub fire_index: f32,
    /// Scintillation, percent (higher is more sparkle).
    pub scintillation_pct: f32,
    /// The zone shares (ASET-style) and Contrast; `None` when the stone was not traced for
    /// them.
    pub aset: Option<AsetSharesData>,
}

impl TableUpData {
    /// `figures` as plain data, field by field.
    #[must_use]
    pub fn from_figures(figures: &OpticalFigures) -> Self {
        let OpticalFigures {
            brilliance_pct,
            windowing_pct,
            extinction_pct,
            fire_index,
            scintillation_pct,
            aset,
        } = figures;
        Self {
            brilliance_pct: *brilliance_pct,
            windowing_pct: *windowing_pct,
            extinction_pct: *extinction_pct,
            fire_index: *fire_index,
            scintillation_pct: *scintillation_pct,
            aset: aset.map(AsetSharesData::from_shares),
        }
    }

    /// The editor's table-up figures these fields came from.
    #[must_use]
    pub fn to_figures(self) -> OpticalFigures {
        let Self {
            brilliance_pct,
            windowing_pct,
            extinction_pct,
            fire_index,
            scintillation_pct,
            aset,
        } = self;
        OpticalFigures {
            brilliance_pct,
            windowing_pct,
            extinction_pct,
            fire_index,
            scintillation_pct,
            aset: aset.map(AsetSharesData::to_shares),
        }
    }
}

/// The Baseline's design a
/// [`SolveRequest::MeasurePattern`](super::SolveRequest::MeasurePattern) job traces: its
/// design file and its masts.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternSubjectData {
    /// The design as a self-contained native file (`design_to_toml`).
    pub design_toml: String,
    /// Its solved masts; `None` solves it inside the measurement.
    pub solved: Option<Vec<SolvedTierData>>,
}

/// A [`SolveRequest::MeasurePattern`](super::SolveRequest::MeasurePattern) input: the
/// Baseline to read the trial against, when the page holds one, and the material to trace
/// in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatternParams {
    /// The Baseline's design and masts; `None` measures the trial alone.
    pub baseline: Option<PatternSubjectData>,
    /// The material selection the stones are traced in.
    pub material: MaterialSelectionData,
    /// Also return the trial's two pattern maps ([`PatternMapsData`]) in
    /// [`MeasuredPatternData::maps`].
    pub maps: bool,
}

/// One region's pattern figures ([`RegionFigures`]) as plain data.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RegionFiguresData {
    /// Share of on-stone cells lit at table-up, in percent.
    pub lit_pct: f32,
    /// Share in state `Observer` at table-up, in percent.
    pub observer_pct: f32,
    /// Share of every other state (`Unlit`, `Leak`, `Lost`) at table-up, in percent.
    pub dark_pct: f32,
    /// Mean red, green and blue zone weights over the cells with an upward exit, in percent.
    pub zone_pct: [f32; 3],
    /// Entropy of the high, low, overhead-or-observer and dark shares over `ln 4`, 0 to 1.
    pub zone_evenness: f32,
    /// Share of cells whose lit or not-lit state is the same in every pose, in percent.
    pub static_pct: f32,
    /// Mean over the rock poses of the share of cells whose lit state differs from table-up.
    pub flip_pct: f32,
    /// Mean area of a virtual facet at table-up, as a percentage of the face area.
    pub grain_pct: f32,
    /// Mean over the poses of the share of neighbouring cell pairs with a different lit
    /// state.
    pub edge_pct: f32,
    /// Mean angle, in degrees, between the exit directions of neighbouring `Lit` cells.
    pub direction_spread_deg: f32,
    /// Count of connected same-path groups at table-up (detector S4).
    pub virtual_facets: u32,
    /// Mean neighbour difference of the overhead-zone weight at table-up, 0 to 100 (S7).
    pub overhead_contrast: f32,
}

impl From<&RegionFigures> for RegionFiguresData {
    fn from(figures: &RegionFigures) -> Self {
        let RegionFigures {
            lit_pct,
            observer_pct,
            dark_pct,
            zone_pct,
            zone_evenness,
            static_pct,
            flip_pct,
            grain_pct,
            edge_pct,
            direction_spread_deg,
            virtual_facets,
            overhead_contrast,
        } = figures;
        Self {
            lit_pct: *lit_pct,
            observer_pct: *observer_pct,
            dark_pct: *dark_pct,
            zone_pct: *zone_pct,
            zone_evenness: *zone_evenness,
            static_pct: *static_pct,
            flip_pct: *flip_pct,
            grain_pct: *grain_pct,
            edge_pct: *edge_pct,
            direction_spread_deg: *direction_spread_deg,
            virtual_facets: *virtual_facets,
            overhead_contrast: *overhead_contrast,
        }
    }
}

impl RegionFiguresData {
    /// The editor's figures these fields came from.
    #[must_use]
    pub const fn to_editor(self) -> RegionFigures {
        let Self {
            lit_pct,
            observer_pct,
            dark_pct,
            zone_pct,
            zone_evenness,
            static_pct,
            flip_pct,
            grain_pct,
            edge_pct,
            direction_spread_deg,
            virtual_facets,
            overhead_contrast,
        } = self;
        RegionFigures {
            lit_pct,
            observer_pct,
            dark_pct,
            zone_pct,
            zone_evenness,
            static_pct,
            flip_pct,
            grain_pct,
            edge_pct,
            direction_spread_deg,
            virtual_facets,
            overhead_contrast,
        }
    }
}

/// The pattern figures of the three regions and of the whole face ([`PatternFigures`]) as
/// plain data.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct PatternFiguresData {
    /// The center third of the radius.
    pub center: RegionFiguresData,
    /// The middle third.
    pub mid: RegionFiguresData,
    /// The outer third.
    pub rim: RegionFiguresData,
    /// Every on-stone cell.
    pub face: RegionFiguresData,
}

impl From<&PatternFigures> for PatternFiguresData {
    fn from(figures: &PatternFigures) -> Self {
        let PatternFigures {
            center,
            mid,
            rim,
            face,
        } = figures;
        Self {
            center: RegionFiguresData::from(center),
            mid: RegionFiguresData::from(mid),
            rim: RegionFiguresData::from(rim),
            face: RegionFiguresData::from(face),
        }
    }
}

impl PatternFiguresData {
    /// The core's figures these fields came from.
    #[must_use]
    pub const fn to_editor(self) -> PatternFigures {
        let Self {
            center,
            mid,
            rim,
            face,
        } = self;
        PatternFigures {
            center: center.to_editor(),
            mid: mid.to_editor(),
            rim: rim.to_editor(),
            face: face.to_editor(),
        }
    }
}

/// The two pattern maps of one side's rock stack as plain data, each `MAP_SIZE` pixels
/// square in straight-alpha RGBA8, top row first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PatternMapsData {
    /// The maps in the standard palette.
    pub standard: SideMapsData,
    /// The maps in the high-contrast palette.
    pub high_contrast: SideMapsData,
}

/// The two maps of one palette.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SideMapsData {
    /// "Static When Rocked".
    pub static_map: Vec<u8>,
    /// "Viewer's Reflection".
    pub reflection_map: Vec<u8>,
}

impl From<SideMaps> for SideMapsData {
    fn from(maps: SideMaps) -> Self {
        let SideMaps {
            static_map,
            reflection_map,
        } = maps;
        Self {
            static_map: static_map.rgba,
            reflection_map: reflection_map.rgba,
        }
    }
}

/// A finished "Measure the Pattern": the trial's pattern figures and, when the Baseline has
/// a design and gave figures, the Baseline's.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeasuredPatternData {
    /// The rock stack's figures of the trial's design.
    pub trial: PatternFiguresData,
    /// The Baseline's, when it has a design: the changes are read against these.
    pub baseline: Option<PatternFiguresData>,
    /// The trial's two pattern maps when the job set [`PatternParams::maps`]; `None`
    /// otherwise or when the trial gives no closed stone.
    pub maps: Option<PatternMapsData>,
}

impl From<&MeasuredPattern> for MeasuredPatternData {
    fn from(measured: &MeasuredPattern) -> Self {
        let MeasuredPattern { trial, baseline } = measured;
        Self {
            trial: PatternFiguresData::from(trial),
            baseline: baseline.as_ref().map(PatternFiguresData::from),
            maps: None,
        }
    }
}

impl MeasuredPatternData {
    /// The editor's measurement these fields came from (the maps are display pixels and
    /// have no editor counterpart).
    #[must_use]
    pub fn to_editor(self) -> MeasuredPattern {
        let Self {
            trial,
            baseline,
            maps: _,
        } = self;
        MeasuredPattern {
            trial: trial.to_editor(),
            baseline: baseline.map(PatternFiguresData::to_editor),
        }
    }
}

/// Scores `design` under the Grading tray in the material of `params` -- see the module
/// doc comment.
///
/// The answer is [`SolveResponse::DesignScored`]: the figures and, when `params.tilt` is
/// set, the tilt profiles they were averaged from; `metrics` is `None` when the design
/// gives no stone (its masts do not match its tiers, it does not solve or close, or its
/// stone cannot be measured). [`SolveResponse::Cancelled`] means the cancel flag was set;
/// [`SolveResponse::AnalysisFailed`] carries the catalog's sentence for an unusable
/// material.
#[must_use]
pub fn run_score_design(
    design: &Design,
    params: &ScoreParams,
    custom: &[GemMaterial],
    cancel: &AtomicBool,
) -> SolveResponse {
    let material = match resolve_material(design, &params.material, custom) {
        Ok(material) => material,
        Err(response) => return *response,
    };
    let solved = params.solved.as_deref().map(to_solved_tiers);
    let options = SweepOptions {
        tilt_average: params.tilt,
        workers: 1,
    };
    match score_design_with_profiles(design, solved.as_deref(), &material, &options, cancel) {
        Ok(ScoreOutcome::Scored(scored)) => SolveResponse::DesignScored(ScoredDesignData {
            metrics: Some(RowMetricsData::from(&scored.metrics)),
            profiles: scored.profiles.as_deref().map(profiles_data),
        }),
        Ok(ScoreOutcome::NoStone(_)) => SolveResponse::DesignScored(ScoredDesignData {
            metrics: None,
            profiles: None,
        }),
        Err(Cancelled) => SolveResponse::Cancelled,
    }
}

/// Measures one stone's table-up figures for the compare window -- see the module doc
/// comment.
///
/// `params` is the page's material selection and, when it already holds them, the design's
/// solved masts; `params.tilt` is not used here (the compare window asks each side for its
/// tilt average separately). The answer is [`SolveResponse::TableUpMeasured`]: the figures,
/// or `None` when the design gives no closed stone (its masts do not match its tiers, it
/// does not solve or close), or [`SolveResponse::AnalysisFailed`] with the catalog's
/// sentence for an unusable material.
#[must_use]
pub fn run_measure_table_up(
    design: &Design,
    params: &ScoreParams,
    custom: &[GemMaterial],
) -> SolveResponse {
    let material = match resolve_material(design, &params.material, custom) {
        Ok(material) => material,
        Err(response) => return *response,
    };
    let side = match &params.solved {
        Some(solved) => CompareSide::from_solved(
            design,
            &to_solved_tiers(solved),
            String::new(),
            Ok(material),
        ),
        None => CompareSide::build_until(
            SideInput {
                design: design.clone(),
                label: String::new(),
                material: Ok(material),
            },
            &|| false,
        ),
    };
    let figures = side.as_ref().and_then(figures_for);
    SolveResponse::TableUpMeasured(figures.as_ref().map(TableUpData::from_figures))
}

/// Measures the pattern figures of `design` ("Measure the Pattern") -- see the module doc
/// comment.
///
/// `design` is the trial; `params.baseline` is the Baseline's design and masts when the page
/// holds one. The answer is [`SolveResponse::PatternMeasured`]: the trial's figures and the
/// Baseline's when it gave figures, or `None` when the trial gives no closed stone. When
/// `params.maps` is set, the trial's rock stack is traced once and the answer also carries
/// its two maps in [`MeasuredPatternData::maps`], each in both palettes.
/// [`SolveResponse::Cancelled`] means the
/// cancel flag was set during the trace, [`SolveResponse::InvalidDesign`] that the
/// Baseline's design file could not be read, and [`SolveResponse::AnalysisFailed`] carries
/// the catalog's sentence for an unusable material.
#[must_use]
pub fn run_measure_pattern(
    design: &Design,
    params: &PatternParams,
    custom: &[GemMaterial],
    cancel: &AtomicBool,
) -> SolveResponse {
    let material = match resolve_material(design, &params.material, custom) {
        Ok(material) => material,
        Err(response) => return *response,
    };
    let baseline = match &params.baseline {
        Some(subject) => match baseline_design(subject) {
            Ok(baseline) => Some(baseline),
            Err(response) => return *response,
        },
        None => None,
    };
    let cancelled = || cancel.load(Ordering::Relaxed);
    if params.maps {
        // The wire has no word for "unavailable"; the browser's worker has no comparison
        // switch, so a refusal here is a design without a stone or a cancel.
        let trial_material = at_own_width(design, &material);
        let Ok(stack) = measure_pattern_stack(design, None, &trial_material, &cancelled) else {
            if cancel.load(Ordering::Relaxed) {
                return SolveResponse::Cancelled;
            }
            return SolveResponse::PatternMeasured(None);
        };
        let baseline_figures = baseline.as_ref().and_then(|(design, solved)| {
            measure_pattern_of(design, solved.as_deref(), &material, &cancelled).ok()
        });
        if cancel.load(Ordering::Relaxed) {
            return SolveResponse::Cancelled;
        }
        let painted = PaletteMaps::of(&stack);
        return SolveResponse::PatternMeasured(Some(MeasuredPatternData {
            trial: PatternFiguresData::from(&pattern_figures(&stack)),
            baseline: baseline_figures.as_ref().map(PatternFiguresData::from),
            maps: Some(PatternMapsData {
                standard: painted.standard.into(),
                high_contrast: painted.high_contrast.into(),
            }),
        }));
    }
    let against = baseline
        .as_ref()
        .map_or(BaselinePattern::Known(None), |(design, solved)| {
            BaselinePattern::Trace(design, solved.as_deref())
        });
    let measured = measured_pattern((design, None), against, &material, &cancelled).ok();
    if cancel.load(Ordering::Relaxed) {
        return SolveResponse::Cancelled;
    }
    SolveResponse::PatternMeasured(measured.as_ref().map(MeasuredPatternData::from))
}

/// `selection` resolved against the catalog with `custom` for `design`, as the desktop's
/// trial re-score resolves it; an unusable selection answers the catalog's sentence as
/// [`SolveResponse::AnalysisFailed`].
fn resolve_material(
    design: &Design,
    selection: &MaterialSelectionData,
    custom: &[GemMaterial],
) -> Result<StoneMaterial, Box<SolveResponse>> {
    let selection: MaterialSelection = selection.clone().into();
    resolve_stone_material(
        &selection,
        design.meta.refractive_index,
        &EditorMaterialLookup::new(custom),
    )
    .map_err(|problem| Box::new(analysis_failed(problem.sentence())))
}

/// The Baseline's design loaded from its native file with its masts, or the refusal of an
/// unreadable file.
fn baseline_design(
    subject: &PatternSubjectData,
) -> Result<(Design, Option<Vec<SolvedTier>>), Box<SolveResponse>> {
    let design = design_from_toml(&subject.design_toml)
        .map_err(|message| Box::new(SolveResponse::InvalidDesign { message }))?;
    let solved = subject.solved.as_deref().map(to_solved_tiers);
    Ok((design, solved))
}

/// The tilt profiles as plain data, in [`PROFILE_AZIMUTHS_DEG`] order.
fn profiles_data(profiles: &[AxisProfile]) -> Vec<TiltAxisData> {
    PROFILE_AZIMUTHS_DEG
        .iter()
        .zip(profiles)
        .map(|(&azimuth, profile)| TiltAxisData::new(azimuth, profile))
        .collect()
}

/// The answer for a request that cannot run.
const fn analysis_failed(message: String) -> SolveResponse {
    SolveResponse::AnalysisFailed {
        message,
        missing_anchor: false,
    }
}
