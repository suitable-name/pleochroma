//! Data types [`measure_solid`](super::measure_solid) and
//! [`build_solid_mesh`](super::build_solid_mesh) report.
//!
//! They are the measured figures
//! themselves ([`SolidMetrics`]), the printed proportions they're checked
//! against ([`ExternalProportions`]), and the mesh-building outcome
//! ([`SolidStatus`], [`SolidMesh`]).

use crate::observation::{Observation, ObservationCoverage, ObservationReason, ObservationStatus};

use glam::DVec3;

/// Everything [`measure_solid`](super::measure_solid) reports about one solid.
///
/// All figures are in the arrangement's own mast units; callers compare
/// dimensionless ratios (`volume / width^3`, `length / width`, ...) so the
/// unit never matters.
///
/// The Rough Planner caches the volume, height and caliper/axis extents in the
/// catalogue database; if the rule that measures them changes, bump
/// `pleochroma_vault::model::solid_extents::SOLID_EXTENTS_VERSION` (see
/// [`measure_solid`](super::measure_solid)).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SolidMetrics {
    /// Volume of the solid.
    pub volume: f64,
    /// Width: the smaller of the two axis-aligned horizontal (`x`/`z`) extents.
    pub width_axis: f64,
    /// Length: the larger of the two axis-aligned horizontal extents.
    pub length_axis: f64,
    /// Width by rotating calipers over the horizontal outline: the smallest
    /// directional extent over all outline-edge directions.
    pub width_caliper: f64,
    /// Length measured along the direction perpendicular to the caliper width.
    pub length_caliper: f64,
    /// Total height: full vertical (`y`) extent, table to culet, girdle included.
    pub total_height: f64,
    /// Crown height: top of the solid above the girdle band's top edge. `None`
    /// when the arrangement has no vertical girdle plane with a live facet.
    pub crown_height: Option<f64>,
    /// Pavilion depth: bottom of the solid below the girdle band's bottom edge.
    /// `None` when there is no live girdle facet.
    pub pavilion_depth: Option<f64>,
    /// Vertical extent of the girdle band itself. `None` without a live girdle.
    pub girdle_thickness: Option<f64>,
    /// Distinct vertices of the solid (after dedup).
    pub vertex_count: usize,
}

/// A printed figure at or below this is no figure: [`ExternalProportions`] skips it.
const MIN_PRINTED_FIGURE: f64 = 1e-9;

/// A design's printed proportion figures, as scraped into `diagram_details`.
///
/// Columns `volume`, `lw_ratio`, `cw_ratio`, `pw_ratio`, `hw_ratio`: the
/// external targets a candidate mast configuration must reproduce. Any subset
/// may be present.
///
/// Printed figures are compared with the **axis** width convention: `W` is the
/// smaller of the two axis-aligned horizontal extents. It matches printed
/// diagrams better than rotating calipers on every figure.
#[derive(Debug, Clone, Copy, Default)]
pub struct ExternalProportions {
    /// Printed `Vol/W^3`.
    pub vol_w3: Option<f64>,
    /// Printed `L/W`.
    pub lw: Option<f64>,
    /// Printed `C/W` (crown height over width).
    pub cw: Option<f64>,
    /// Printed `P/W` (pavilion depth over width).
    pub pw: Option<f64>,
    /// Printed `H/W` (total height over width).
    pub hw: Option<f64>,
}

impl ExternalProportions {
    const fn figures(&self) -> [Option<f64>; 5] {
        [self.vol_w3, self.lw, self.cw, self.pw, self.hw]
    }

    /// Whether at least one usable printed figure is available for comparison.
    #[must_use]
    pub fn has_printed_figure(&self) -> bool {
        self.figures().into_iter().flatten().any(usable_target)
    }

    pub(crate) fn expected_score_samples(&self) -> usize {
        self.figures().into_iter().flatten().count()
    }

    pub(crate) fn can_verify(&self) -> bool {
        self.has_printed_figure() && self.figures().into_iter().flatten().all(usable_target)
    }

    /// Mean relative deviation when every supplied figure can be compared.
    ///
    /// Use [`Self::combined_deviation_observed`] for the coverage and estimated overlap.
    #[must_use]
    pub fn combined_deviation(&self, metrics: &SolidMetrics) -> Option<f64> {
        self.combined_deviation_observed(metrics).measured_value()
    }

    /// Comparison of each supplied printed figure, with the original denominator and the
    /// number of usable comparisons. An incomplete overlap is estimated.
    #[must_use]
    pub fn combined_deviation_observed(&self, metrics: &SolidMetrics) -> Observation<f64> {
        let expected = self.expected_score_samples();
        if expected == 0 {
            return Observation::unavailable(ObservationReason::MissingReference, 0);
        }
        let nonfinite = || {
            Observation::new(
                None,
                ObservationCoverage::new(
                    ObservationStatus::Failed(ObservationReason::NonFinite),
                    0,
                    expected,
                ),
            )
        };
        let w = metrics.width_axis;
        if !w.is_finite() {
            return nonfinite();
        }
        if w < 1e-9 {
            return Observation::unavailable(ObservationReason::NoGeometry, expected);
        }
        let measured = [
            Some(metrics.volume / (w * w * w)),
            Some(metrics.length_axis / w),
            metrics.crown_height.map(|c| c / w),
            metrics.pavilion_depth.map(|p| p / w),
            Some(metrics.total_height / w),
        ];
        let mut sum = 0.0_f64;
        let mut valid = 0;
        let mut invalid_number = false;
        for (target, observed) in self.figures().into_iter().zip(measured) {
            if target.is_some_and(|target| !target.is_finite()) {
                invalid_number = true;
            }
            if let Some((t, v)) = target.filter(|&t| usable_target(t)).zip(observed) {
                let score = (v - t).abs() / t;
                if score.is_finite() {
                    sum += score;
                    valid += 1;
                } else {
                    invalid_number = true;
                }
            }
        }
        if !sum.is_finite() {
            return nonfinite();
        }
        if valid == 0 {
            return if invalid_number {
                nonfinite()
            } else {
                Observation::unavailable(ObservationReason::NoSamples, expected)
            };
        }
        let status = if valid == expected {
            ObservationStatus::Measured
        } else if invalid_number {
            ObservationStatus::Estimated(ObservationReason::NonFinite)
        } else {
            ObservationStatus::Estimated(ObservationReason::PartialCoverage)
        };
        Observation::new(
            Some(sum / valid as f64),
            ObservationCoverage::new(status, valid, expected),
        )
    }
}

fn usable_target(figure: f64) -> bool {
    figure.is_finite() && figure > MIN_PRINTED_FIGURE
}

/// Everything a caller needs to render or reason about the solid a plane
/// arrangement bounds -- or, when it doesn't yet bound one, which planes are
/// responsible.
///
/// An editor calls [`build_solid_mesh`](super::build_solid_mesh) after every
/// edit. Unlike [`measure_solid`](super::measure_solid)'s single `Option`, the
/// variants tell "not closed yet" apart from "closed, but numerically
/// degenerate". The first two are ordinary mid-edit states, not errors.
#[derive(Debug, Clone)]
pub enum SolidStatus {
    /// Reconstruction stopped before geometry could be classified or published.
    Incomplete {
        /// Why the reconstruction could not finish.
        reason: SolidIncompleteReason,
    },
    /// A finite, watertight solid.
    Closed(SolidMesh),
    /// At least one plane triple's intersection escapes to the bounding
    /// blank (see `BLANK_HALF_EXTENT`): the arrangement is missing
    /// whatever face(s) would have closed it up in that direction.
    ///
    /// `escaping` names the offending planes as indices into the slice
    /// [`build_solid_mesh`](super::build_solid_mesh) was called with (i.e.
    /// before this function's own internal plane-dedup call renumbers
    /// anything), sorted ascending and deduplicated, so the UI can say "plane
    /// 34 escapes the blank" instead of blanking the viewport.
    Unbounded {
        /// The offending plane indices, sorted ascending and deduplicated.
        escaping: Vec<usize>,
    },
    /// Bounded (no vertex reaches the blank) but not a valid solid: fewer
    /// than four distinct vertices, or a non-finite/non-positive volume.
    Degenerate {
        /// Distinct vertices found (see [`SolidMetrics::vertex_count`]).
        vertex_count: usize,
        /// `None` when the divergence-theorem sum itself was non-finite
        /// (NaN/infinite); `Some` (always `<= 0.0`, since a positive finite
        /// volume would have produced [`SolidStatus::Closed`] instead)
        /// when the sum was finite but not a real volume.
        volume: Option<f64>,
    },
}

/// Why the arrangement walk stopped without a full geometry result.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SolidIncompleteReason {
    /// A checked work, storage, allocation or output-index limit was reached.
    ResourceLimit,
}

impl std::fmt::Display for SolidIncompleteReason {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::ResourceLimit => "geometry resource limit reached",
        })
    }
}

/// A triangulated solid ready to hand to a renderer, plus the per-face
/// polygon rings an edge pass or picking wants instead of raw triangles.
///
/// Built by [`build_solid_mesh`](super::build_solid_mesh); see that
/// function's doc comment for the triangulation rule.
#[derive(Debug, Clone, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SolidMesh {
    /// One entry per mesh vertex. Vertices are duplicated across facets (see
    /// `normals`), so this is generally larger than the solid's true vertex
    /// count ([`SolidMetrics::vertex_count`]).
    pub positions: Vec<DVec3>,
    /// Per-vertex normal: exactly the owning facet's plane normal, repeated
    /// for every vertex of that facet's fan. Never averaged -- facets are
    /// flat by definition, and smooth-shading them would draw a stone that
    /// does not exist.
    pub normals: Vec<DVec3>,
    /// Per-vertex originating facet: an index into the slice
    /// [`build_solid_mesh`](super::build_solid_mesh) was called with. Gives
    /// hover/selection-by-facet for free, since every vertex already knows
    /// which facet it belongs to.
    pub facet_id: Vec<usize>,
    /// Triangle indices into `positions`/`normals`/`facet_id`, three per
    /// triangle. Each face is a centroid fan (see
    /// [`build_solid_mesh`](super::build_solid_mesh)).
    pub indices: Vec<u32>,
    /// Each face's ordered polygon ring in world space (the same ring
    /// `face_area` shoelaces internally), paired with that plane's index
    /// into the slice `build_solid_mesh` was called with. Omits faces cut
    /// away entirely (fewer than 3 vertices on the plane).
    pub rings: Vec<(usize, Vec<DVec3>)>,
    /// One outward normal per entry of `rings`; `None` on the planar path.
    ///
    /// A concave stone has several rings per `facet_id` (a facet is cut into
    /// convex pieces) and the pieces of a tool surface are curved, so the
    /// per-vertex flat normal does not say which way a *piece* faces. This
    /// is the exact normal there: the facet's plane normal for a flat piece,
    /// the negated outward normal of the exact tool (not its polytope) at the
    /// piece centroid for a tool piece.
    pub piece_normals: Option<Vec<DVec3>>,
    /// Per ring, per segment `i -> i + 1`: whether that edge is drawn. `None`
    /// on the planar path, where every ring edge is a facet boundary.
    ///
    /// On a concave stone most ring edges are seams of the convex
    /// decomposition or between two tessellation planes of one tool, both of
    /// which sit inside a single facet and must stay invisible. An edge is
    /// visible only when the two sides belong to different `facet_id`s.
    pub edge_visible: Option<Vec<Vec<bool>>>,
}
