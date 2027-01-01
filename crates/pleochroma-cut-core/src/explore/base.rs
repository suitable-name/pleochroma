//! The base design of a run, analysed once: [`BaseAnalysis`].
//!
//! Every move reads it to decide what applies and where to cut, and the gate compares each
//! candidate with it (floating tiers, level girdle, girdle band, outline, undersized facets,
//! complete orbits). It holds the design, its solve and planes, the cut-so-far meets, the girdle
//! readings, the manufacturability warnings, the corners each tier can be cut to and the hinge of
//! each tier. Building it costs one solve, one solid, one meet walk and one corner walk; the sensing
//! result is added afterwards ([`BaseAnalysis::with_sense`]) because sensing is optics, not geometry.

use super::types::{
    GirdleState, MaterialFacts, OutlineWall, SenseResult, ShapeFigures, WarningCounts,
};
use crate::{
    design::{
        AlignedMasts, CutMeets, Design, GirdleBand, PickCorner, TierHinge, TierId, TierRef,
        compute_tier_labels, girdle_band_in, girdle_level::GirdleLevel, is_girdle_angle,
        tier_hinges_in, tier_plane_ranges_aligned,
    },
    manufacturability::{
        DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2, ManufacturabilityWarning,
        check_manufacturability_flat_with_geometry, polygon_area,
    },
    orbit::{OrbitUnit, orbit_units},
    yield_metrics::YieldReport,
};
use glam::DVec3;
use pleochroma::{
    geometry::{
        meet_solver::{Block, SolveStrategy, SolvedTier, classify_blocks},
        stone_metrics::{SolidMesh, SolidMetrics, SolidStatus, build_solid_mesh_and_measure},
    },
    optics::materials::GemMaterial,
};
use std::{
    cmp::Ordering,
    collections::BTreeMap,
    hash::{DefaultHasher, Hash, Hasher},
    ops::Range,
    sync::atomic::{AtomicBool, Ordering as AtomicOrdering},
};

/// Two outline readings of one stone are the same within this, relative to the mast.
const OUTLINE_TOLERANCE: f64 = 1e-9;

/// The base design of a run with everything the moves and the gate read from it.
#[derive(Debug, Clone)]
pub struct BaseAnalysis {
    /// The design, as handed to the run.
    pub design: Design,
    /// Its solve, aligned with `design.tiers`.
    pub solved: Vec<SolvedTier>,
    /// The plane arrangement of the solved design (`Design::planes_from_aligned`).
    pub planes: Vec<(DVec3, f64)>,
    /// A hash of the planes as the renderer holds them (`f32`); see [`planes_hash`].
    pub planes_hash: u64,
    /// The cut-so-far meet of every flat tier.
    pub cut_meets: CutMeets,
    /// The tiers without a meet point, in cutting order. Empty for a meet-point design.
    pub floating: Vec<usize>,
    /// The girdle level reading, `None` for a design without a girdle tier.
    pub girdle_level: Option<GirdleLevel>,
    /// The girdle band: its thinnest point and its live walls, `None` without a live girdle.
    pub girdle_band: Option<GirdleBand>,
    /// The overall girdle thickness the solid measures, `None` without a live girdle.
    pub girdle_thickness: Option<f64>,
    /// The girdle walls (depth and indices), in a fixed order.
    pub outline: Vec<OutlineWall>,
    /// The cutting order, flat and concave tiers.
    pub cutting_order: Vec<TierRef>,
    /// The flat manufacturability warnings of the design.
    pub warnings: Vec<ManufacturabilityWarning>,
    /// The warning counts per tier id, for the gate's per-tier comparison.
    pub warning_counts: BTreeMap<TierId, WarningCounts>,
    /// Per tier, whether its index set is a complete orbit under the symmetry.
    pub orbit_complete: Vec<bool>,
    /// Per tier, the block (crown, pavilion, girdle) its angle puts it in.
    pub blocks: Vec<Block>,
    /// Per tier, its canonical code ("P1", "C2", "G1", "T", "Culet").
    pub codes: Vec<String>,
    /// Per tier, the planes it contributes as a range into [`Self::planes`].
    pub plane_ranges: Vec<Range<usize>>,
    /// Per tier, the corners of the stone cut before it that it can be cut to (the stone's own
    /// order). Corners with an unnamed tier are in it; `depth_candidates` skips them.
    pub corners: Vec<Vec<PickCorner>>,
    /// Per crown or pavilion tier, the pivot of its first live facet on the girdle.
    pub hinges: BTreeMap<usize, TierHinge>,
    /// Shape, yield, facet and tier figures of the solved stone.
    pub shape: ShapeFigures,
    /// The yield report.
    pub yield_report: YieldReport,
    /// The material the run rates in.
    pub material: MaterialFacts,
    /// The sensing result, once sensing has run.
    pub sense: Option<SenseResult>,
}

impl BaseAnalysis {
    /// Analyses `design` for a run in `material`, the carat estimate made at
    /// `specific_gravity` ([`super::search::ExploreRun::specific_gravity`]).
    ///
    /// `None` when the design does not solve, a tier's solve failed, the solid does not close or
    /// the meet walk cannot run. Costs one solve, one solid, one meet walk and one corner walk, so
    /// a caller with a large design runs it off the UI thread. `sense` is `None`.
    #[must_use]
    pub fn build(
        design: &Design,
        material: &GemMaterial,
        specific_gravity: Option<f64>,
    ) -> Option<Self> {
        Self::build_while(design, material, specific_gravity, &AtomicBool::new(false))
    }

    /// Builds the same complete analysis, stopping as soon as the caller cancels.
    #[must_use]
    pub fn build_while(
        design: &Design,
        material: &GemMaterial,
        specific_gravity: Option<f64>,
        cancel: &AtomicBool,
    ) -> Option<Self> {
        let cancelled = || cancel.load(AtomicOrdering::Acquire);
        let solved = design.solve_while(cancel).ok()?;
        if solved
            .iter()
            .any(|tier| tier.strategy == SolveStrategy::Failed)
        {
            return None;
        }
        let masts = AlignedMasts::new(design, &solved)?;
        let reading = read_stone(design, &solved)?;
        if cancelled() {
            return None;
        }
        let walk = design.stone_walk(&solved)?;
        let cut_meets = walk.cut_meets();
        if cancelled() {
            return None;
        }
        let floating = floating_tiers(&cut_meets, design);
        let girdle_level =
            design.girdle_level_in(&solved, &reading.planes, &reading.mesh, &reading.metrics);
        let plane_ranges = tier_plane_ranges_aligned(design, &masts);
        let girdle_band = girdle_band_in(design, &plane_ranges, &reading.planes, &reading.mesh);
        let warnings = check_manufacturability_flat_with_geometry(
            design,
            &solved,
            Some(&reading.mesh),
            Some(&reading.metrics),
            DEFAULT_MIN_FACET_AREA_FRACTION_OF_W2,
        );
        if cancelled() {
            return None;
        }
        let yield_report = design.yield_report_at(&solved, specific_gravity);
        let shape = measure_shape(design, &reading, &plane_ranges, girdle_level.as_ref())
            .with_yield(&yield_report);
        let corners = walk.pick_corners_by_tier();
        drop(walk);
        let hinges = tier_hinges_in(design, &masts, &reading.planes, &reading.mesh);
        drop(masts);
        if cancelled() {
            return None;
        }
        let analysis = Self {
            planes_hash: planes_hash(&reading.planes),
            girdle_thickness: reading.metrics.girdle_thickness,
            outline: outline_of(design, &solved),
            cutting_order: design.cutting_order(),
            warning_counts: warning_counts(&warnings),
            orbit_complete: orbit_flags(design),
            blocks: classify_blocks(&design.meet_tier_inputs()),
            codes: tier_codes(design),
            design: design.clone(),
            planes: reading.planes,
            solved,
            cut_meets,
            floating,
            girdle_level,
            girdle_band,
            warnings,
            plane_ranges,
            corners,
            hinges,
            shape,
            yield_report,
            material: MaterialFacts::of(material),
            sense: None,
        };
        (!cancelled()).then_some(analysis)
    }

    /// This analysis with the sensing result stored.
    #[must_use]
    pub fn with_sense(mut self, sense: SenseResult) -> Self {
        self.sense = Some(sense);
        self
    }

    /// The number of flat tiers of the design.
    #[must_use]
    pub const fn tier_count(&self) -> usize {
        self.design.tiers.len()
    }

    /// Whether no tier floats: every tier meets a point or sets a dimension.
    #[must_use]
    pub const fn is_meet_point_design(&self) -> bool {
        self.floating.is_empty()
    }

    /// The girdle state of the base: no girdle tier, level, or not level.
    #[must_use]
    pub const fn girdle_state(&self) -> GirdleState {
        girdle_state_of(self.girdle_level.as_ref())
    }

    /// The corners of the stone cut before `tier` that it can be cut to, unsorted and unfiltered
    /// (the stone's own order). Empty for an unknown tier. [`super::helpers::depth_candidates`]
    /// is the sorted, filtered list.
    #[must_use]
    pub fn corners_of(&self, tier: usize) -> &[PickCorner] {
        self.corners.get(tier).map_or(&[], Vec::as_slice)
    }

    /// The block of `tier`, `None` for an unknown tier.
    #[must_use]
    pub fn block_of(&self, tier: usize) -> Option<Block> {
        self.blocks.get(tier).copied()
    }

    /// The canonical code of `tier`, `None` for an unknown tier.
    #[must_use]
    pub fn code_of(&self, tier: usize) -> Option<&str> {
        self.codes.get(tier).map(String::as_str)
    }

    /// The tiers of `block`, ascending.
    #[must_use]
    pub fn tiers_of_block(&self, block: Block) -> Vec<usize> {
        self.blocks
            .iter()
            .enumerate()
            .filter(|&(_, &held)| held == block)
            .map(|(tier, _)| tier)
            .collect()
    }
}

/// A solved stone read once: its planes, its closed mesh and its measurements.
pub(super) struct Reading {
    /// `Design::planes_from_aligned` of the design.
    pub planes: Vec<(DVec3, f64)>,
    /// The closed solid.
    pub mesh: SolidMesh,
    /// Its measurements.
    pub metrics: SolidMetrics,
}

/// The planes, the closed mesh and the measurements of `design` solved as `solved`.
///
/// `None` when `solved` is not aligned with the tiers or the solid does not close.
pub(super) fn read_stone(design: &Design, solved: &[SolvedTier]) -> Option<Reading> {
    let masts = AlignedMasts::new(design, solved)?;
    let planes = design.planes_from_aligned(&masts);
    let (SolidStatus::Closed(mesh), Some(metrics)) = build_solid_mesh_and_measure(&planes) else {
        return None;
    };
    Some(Reading {
        planes,
        mesh,
        metrics,
    })
}

/// The tiers of `meets` that float, in cutting order.
pub(super) fn floating_tiers(meets: &CutMeets, design: &Design) -> Vec<usize> {
    meets
        .floating(design)
        .into_iter()
        .map(|(tier, _miss)| tier)
        .collect()
}

/// The girdle state a level reading stands for.
pub(super) const fn girdle_state_of(level: Option<&GirdleLevel>) -> GirdleState {
    match level {
        None => GirdleState::None,
        Some(reading) if reading.is_level() => GirdleState::Level,
        Some(_) => GirdleState::NotLevel,
    }
}

/// The canonical code of every tier, in stored order.
pub(super) fn tier_codes(design: &Design) -> Vec<String> {
    compute_tier_labels(&design.tiers)
        .into_iter()
        .map(|label| label.code)
        .collect()
}

/// The 32-bit rounding of a plane component, with `-0.0` read as `0.0`.
///
/// The renderer holds planes as `f32`; the hash identifies the stone as it is drawn.
fn rounded_bits(value: f64) -> u32 {
    let single = pleochroma::cast::f64_to_f32(value);
    if single == 0.0 { 0 } else { single.to_bits() }
}

/// A hash of the planes as the renderer holds them: every normal and offset rounded to `f32`.
///
/// The key of the per-run score cache and the witness that an adoption moves nothing. It uses
/// the hasher with fixed keys, so it is the same on every run of one build; it is never stored.
#[must_use]
pub fn planes_hash(planes: &[(DVec3, f64)]) -> u64 {
    let mut hasher = DefaultHasher::new();
    planes.len().hash(&mut hasher);
    for &(normal, offset) in planes {
        for value in [normal.x, normal.y, normal.z, offset] {
            rounded_bits(value).hash(&mut hasher);
        }
    }
    hasher.finish()
}

/// The largest extent of the solid, the scale the meet tolerances are measured against.
pub(super) fn stone_size(mesh: &SolidMesh) -> f64 {
    let (low, high) = mesh.positions.iter().fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(low, high), point| (low.min(*point), high.max(*point)),
    );
    let extent = (high - low).max_element();
    if extent.is_finite() && extent > 0.0 {
        extent
    } else {
        1.0
    }
}

/// Whether `ring` is on a plane of any of `ranges` and has an area.
fn is_tier_facet(plane: usize, ring: &[DVec3], ranges: &[Range<usize>]) -> bool {
    ring.len() >= 3 && ranges.iter().any(|range| range.contains(&plane))
}

/// The smallest facet's area as a fraction of the width squared, and the side of a square of that
/// area in design units.
fn smallest_facet(mesh: &SolidMesh, ranges: &[Range<usize>], width: f64) -> Option<(f64, f64)> {
    let area = mesh
        .rings
        .iter()
        .filter(|(plane, ring)| is_tier_facet(*plane, ring, ranges))
        .map(|(_, ring)| polygon_area(ring))
        .min_by(f64::total_cmp)?;
    (width > 0.0).then_some((area / (width * width), area.sqrt()))
}

/// The width of the table facet: the smaller of its two horizontal extents.
fn table_width(design: &Design, mesh: &SolidMesh, ranges: &[Range<usize>]) -> Option<f64> {
    let table = design
        .tiers
        .iter()
        .position(|tier| tier.angle_deg == 0.0 && tier.angle_deg.is_sign_positive())?;
    let range = ranges.get(table)?;
    let (_, ring) = mesh
        .rings
        .iter()
        .find(|(plane, ring)| range.contains(plane) && ring.len() >= 3)?;
    let (low, high) = ring.iter().fold(
        (DVec3::splat(f64::INFINITY), DVec3::splat(f64::NEG_INFINITY)),
        |(low, high), point| (low.min(*point), high.max(*point)),
    );
    Some((high.x - low.x).min(high.z - low.z))
}

/// The shape and cutting figures of a solved, closed stone; the yield stays empty.
pub(super) fn measure_shape(
    design: &Design,
    reading: &Reading,
    ranges: &[Range<usize>],
    level: Option<&GirdleLevel>,
) -> ShapeFigures {
    let metrics = &reading.metrics;
    let width = metrics.width_axis;
    let usable = width.is_finite() && width > 0.0;
    let percent = |value: f64| usable.then_some(100.0 * value / width);
    let smallest = smallest_facet(&reading.mesh, ranges, width);
    let mm_per_unit = design
        .girdle_diameter_mm
        .filter(|diameter| diameter.is_finite() && *diameter > 0.0)
        .filter(|_| usable)
        .map(|diameter| diameter / width);
    ShapeFigures {
        volumetric_yield: None,
        carat_weight: None,
        depth_pct: percent(metrics.total_height),
        table_width_pct: table_width(design, &reading.mesh, ranges).and_then(percent),
        crown_height_pct: metrics.crown_height.and_then(percent),
        pavilion_depth_pct: metrics.pavilion_depth.and_then(percent),
        girdle_thickness_pct: level.and_then(|held| {
            let (thin, thick) = held.thickness;
            Some((percent(thin)?, percent(thick)?))
        }),
        facet_count: reading
            .mesh
            .rings
            .iter()
            .filter(|(plane, ring)| is_tier_facet(*plane, ring, ranges))
            .count(),
        tier_count: design.tiers.len(),
        smallest_facet_area_w2: smallest.map(|(fraction, _)| fraction),
        smallest_facet_mm: smallest
            .zip(mm_per_unit)
            .map(|((_, side), per_unit)| side * per_unit),
    }
}

/// How two index lists compare, element by element with `total_cmp`, then by length.
pub(super) fn compare_indices(left: &[f64], right: &[f64]) -> Ordering {
    left.iter()
        .zip(right)
        .map(|(a, b)| a.total_cmp(b))
        .find(|order| order.is_ne())
        .unwrap_or_else(|| left.len().cmp(&right.len()))
}

/// The girdle walls of a solved design: depth and sorted indices, in a fixed order.
pub(super) fn outline_of(design: &Design, solved: &[SolvedTier]) -> Vec<OutlineWall> {
    let mut walls: Vec<OutlineWall> = design
        .tiers
        .iter()
        .zip(solved)
        .filter(|(tier, _)| is_girdle_angle(tier.angle_deg))
        .map(|(tier, held)| {
            let mut indices = tier.indices.clone();
            indices.sort_by(f64::total_cmp);
            OutlineWall {
                mast: held.mast.abs(),
                indices,
            }
        })
        .collect();
    walls.sort_by(|a, b| {
        a.mast
            .total_cmp(&b.mast)
            .then_with(|| compare_indices(&a.indices, &b.indices))
    });
    walls
}

/// Whether two outlines are the same walls at the same depths.
pub(super) fn outline_equal(left: &[OutlineWall], right: &[OutlineWall]) -> bool {
    left.len() == right.len()
        && left.iter().zip(right).all(|(a, b)| {
            (a.mast - b.mast).abs() <= OUTLINE_TOLERANCE * a.mast.abs().max(1.0)
                && a.indices.len() == b.indices.len()
                && a.indices
                    .iter()
                    .zip(&b.indices)
                    .all(|(p, q)| (p - q).abs() <= OUTLINE_TOLERANCE)
        })
}

/// The counts of the warnings the gate compares, per tier id.
pub(super) fn warning_counts(
    warnings: &[ManufacturabilityWarning],
) -> BTreeMap<TierId, WarningCounts> {
    let mut counts: BTreeMap<TierId, WarningCounts> = BTreeMap::new();
    for warning in warnings {
        match warning {
            ManufacturabilityWarning::VanishingFacet { tier_id, .. } => {
                counts.entry(*tier_id).or_default().vanishing += 1;
            }
            ManufacturabilityWarning::UndersizedFacet { tier_id, .. } => {
                counts.entry(*tier_id).or_default().undersized += 1;
            }
            ManufacturabilityWarning::FractionalIndex { tier_id, .. } => {
                counts.entry(*tier_id).or_default().fractional += 1;
            }
            ManufacturabilityWarning::OutOfOrderMeet { tier_id, .. } => {
                counts.entry(*tier_id).or_default().out_of_order += 1;
            }
            _ => {}
        }
    }
    counts
}

/// Per tier, whether its index set is a complete orbit under the design's symmetry and mirror.
pub(super) fn orbit_flags(design: &Design) -> Vec<bool> {
    design
        .tiers
        .iter()
        .map(|tier| {
            orbit_units(&tier.indices, &design.meta)
                .iter()
                .all(OrbitUnit::is_complete)
        })
        .collect()
}
