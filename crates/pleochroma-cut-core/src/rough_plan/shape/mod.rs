//! Geometric rough model: base shapes, cuts, and solid measurements.
//!
//! Provides the [`RoughModel`] representation of unworked or preformed gem rough,
//! supporting blocks, cylinders, and water-worn pebbles with flat chamfers, corner cuts,
//! and arbitrary face cuts.

pub mod base;
pub mod cuts;
pub mod hull;
pub mod inclusions;
pub mod mesh;
#[cfg(test)]
pub(crate) mod mesh_fixture;
mod pebble_offsets;
pub mod primitives;
pub mod sampling;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_error_mapping;
#[cfg(test)]
mod tests_geometry;
#[cfg(test)]
mod tests_hull;
#[cfg(test)]
mod tests_inclusion;
#[cfg(test)]
mod tests_inclusion_recipes;
#[cfg(test)]
mod tests_inclusions_analytic;
#[cfg(test)]
mod tests_inclusions_lock;
#[cfg(test)]
mod tests_inclusions_primitives;
#[cfg(test)]
mod tests_inclusions_refusal;
#[cfg(test)]
mod tests_pebble;
#[cfg(test)]
mod tests_timing_inclusion;
#[cfg(test)]
mod tests_validation;

use std::{cmp::Ordering, fmt, sync::Arc};

use glam::DVec3;
use pleochroma::geometry::stone_metrics::{
    SolidIncompleteReason, measure_solid_with_vertices_checked,
};

use crate::crystal_axis::CrystalOrientation;

pub use base::RoughBase;
pub use cuts::{BoxFace, RoughCut};
pub use hull::{HullError, MAX_HULL_PLANES, import_hull, import_mesh};
pub use inclusions::{InclusionFault, InclusionSet};
pub use mesh::{
    BoxState, ClippedSurface, MAX_MESH_TRIANGLES, MeshError, MeshParts, RayHit, RoughMesh,
    SurfaceCap,
};
pub use primitives::{PrimitivePose, PrimitiveShape, primitive_mesh};
pub use sampling::{sphere_directions, unit_circle};

/// The modelled rough: a starting base shape plus an ordered sequence of planar cuts.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RoughModel {
    /// The starting unworked base shape.
    pub base: RoughBase,
    /// The planar cuts applied to the base shape.
    pub cuts: Vec<RoughCut>,
    /// The inclusions of a block, cylinder or pebble, in the frame of the uncut base (empty
    /// for every other rough: an imported mesh keeps its inclusions in its own mesh). See the
    /// [`inclusions`] module; edit it through
    /// [`with_inclusions_added`](Self::with_inclusions_added) and
    /// [`with_inclusion_removed`](Self::with_inclusion_removed).
    pub inclusions: InclusionSet,
    /// The crystal's orientation in the rough frame (the Crystal Axis, and the Second Axis of a
    /// biaxial stone), `None` while it is Unknown (every rough until the cutter sets it). It is
    /// part of the model, so it is in the shape undo stack; no rule is ever applied without it.
    pub orientation: Option<CrystalOrientation>,
}

/// Physical measurements of the modelled rough solid.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RoughMeasure {
    /// Total volume of the cut polytope in cubic millimetres. For a mesh rough with
    /// inclusions this is the GROSS volume, the rough as it is held (the inclusions
    /// counted as material); the weight, Fit to weight and the yield read it.
    pub volume_mm3: f64,
    /// How many inclusions the mesh rough has (0 for every other rough).
    pub inclusion_count: usize,
    /// The part of `volume_mm3` that is inclusions, within the cuts, in cubic millimetres.
    pub inclusion_mm3: f64,
    /// Real bounding box extents `[x, y, z]` of the cut polytope in mm.
    pub extents_mm: [f64; 3],
    /// Total number of halfspace planes bounding the solid.
    pub plane_count: usize,
    /// Number of feasible 3D vertices forming the solid's convex polyhedron.
    pub vertex_count: usize,
}

/// Why a rough model could not produce a usable solid.
#[derive(Debug, Clone, PartialEq)]
pub enum ShapeError {
    /// A base length is less than or equal to 0 or not finite.
    NonPositiveSize,
    /// A base length exceeds 2000 mm.
    TooLarge,
    /// Edge or corner cut attempted on a non-block base.
    CutNotForBase {
        /// 0-based index of the invalid cut.
        index: usize,
    },
    /// Faces specified for an edge or corner cut are invalid or repeated.
    BadFaces {
        /// 0-based index of the invalid cut.
        index: usize,
    },
    /// Setback is non-positive, not finite, or exceeds the face extent.
    BadSetback {
        /// 0-based index of the invalid cut.
        index: usize,
        /// The offending setback in mm as given.
        setback_mm: f64,
        /// The length of the face the setback is measured along, in mm.
        face_mm: f64,
    },
    /// Cut face normal is zero or non-finite.
    BadNormal {
        /// 0-based index of the invalid cut.
        index: usize,
    },
    /// Depth is non-positive, not finite, or cuts through the entire rough.
    BadDepth {
        /// 0-based index of the invalid cut.
        index: usize,
        /// The offending depth in mm as given.
        depth_mm: f64,
        /// The rough's thickness along the cut normal in mm, when it was measured
        /// (`None` when the depth was rejected before the base was examined).
        thickness_mm: Option<f64>,
    },
    /// The cuts leave no remaining material, or only a sliver (less than a
    /// billionth of the base bounding box).
    NothingLeft,
    /// Reconstruction stopped before the rough could be measured or meshed.
    Incomplete(SolidIncompleteReason),
    /// The rough's outline is not available: an imported mesh whose hull is not registered, a
    /// pebble resolution without pinned offsets, or a face cut that was given no corners to
    /// measure from.
    OutlineUnavailable,
    /// The inset asked of the usable region is negative or not finite.
    BadInset {
        /// The offending inset in mm as given.
        inset_mm: f64,
    },
    /// An inclusion of a block, cylinder or pebble does not fit the rough as it is now (it
    /// lies outside the material, reaches the surface, or crosses another inclusion).
    Inclusion {
        /// 0-based index of the inclusion, in the order added.
        index: usize,
        /// What is wrong with it.
        reason: InclusionFault,
    },
}

/// The lengths `a` and `b` as text, with the fewest decimals (one to six) that tell them apart.
fn lengths_apart(a: f64, b: f64) -> (String, String) {
    for decimals in 1..=6 {
        let (first, second) = (format!("{a:.decimals$}"), format!("{b:.decimals$}"));
        if first != second {
            return (first, second);
        }
    }
    (format!("{a}"), format!("{b}"))
}

impl fmt::Display for ShapeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::NonPositiveSize => write!(f, "All dimensions must be positive and finite."),
            Self::TooLarge => write!(f, "Dimensions must not exceed 2000 mm."),
            Self::CutNotForBase { index } => {
                write!(
                    f,
                    "Cut {}: edge and corner cuts are only supported on block rough.",
                    index + 1
                )
            }
            Self::BadFaces { index } => {
                write!(f, "Cut {}: faces must be on different axes.", index + 1)
            }
            Self::BadSetback {
                index,
                setback_mm,
                face_mm,
            } => {
                if setback_mm.is_finite() && setback_mm > 0.0 {
                    let (setback, face) = lengths_apart(setback_mm, face_mm);
                    write!(
                        f,
                        "Cut {}: the setback {setback} mm is longer than the face ({face} mm).",
                        index + 1
                    )
                } else {
                    write!(
                        f,
                        "Cut {}: the setback ({setback_mm}) must be a positive, finite length.",
                        index + 1
                    )
                }
            }
            Self::BadNormal { index } => {
                write!(
                    f,
                    "Cut {}: normal vector must be non-zero and finite.",
                    index + 1
                )
            }
            Self::BadDepth {
                index,
                depth_mm,
                thickness_mm,
            } => match thickness_mm {
                Some(thickness) if depth_mm.is_finite() && depth_mm > 0.0 => write!(
                    f,
                    "Cut {}: the depth {depth_mm:.1} mm reaches through the rough ({thickness:.1} mm thick).",
                    index + 1
                ),
                _ => write!(
                    f,
                    "Cut {}: the depth ({depth_mm}) must be a positive, finite length.",
                    index + 1
                ),
            },
            Self::NothingLeft => write!(
                f,
                "Nothing is left of the rough: the cuts remove all material, or leave only a \
                 sliver."
            ),
            Self::Incomplete(reason) => {
                write!(f, "Rough reconstruction did not finish ({reason}).")
            }
            Self::OutlineUnavailable => write!(f, "The outline of the rough is not available."),
            Self::BadInset { inset_mm } => write!(
                f,
                "The inset ({inset_mm}) must be a non-negative, finite length."
            ),
            Self::Inclusion { index, reason } => match reason {
                InclusionFault::TooComplex | InclusionFault::Unusable => {
                    write!(f, "The inclusions cannot be used: {reason}.")
                }
                InclusionFault::NotForBase => write!(f, "The inclusions are wrong: {reason}."),
                InclusionFault::Outside
                | InclusionFault::ReachesSurface
                | InclusionFault::Overlap => write!(
                    f,
                    "Inclusion {}: {reason}. Move or shrink it, or remove it.",
                    index + 1
                ),
            },
        }
    }
}

impl std::error::Error for ShapeError {}

/// The smallest fraction of the base bounding box's volume a modelled solid may fill.
///
/// Anything thinner is a sliver left by cuts that all but meet, not a stone-sized piece of
/// rough; the planes that bound it are also too close for the vertex enumeration to
/// resolve reliably.
const SLIVER_FRACTION: f64 = 1e-9;

/// Whether a solid of `volume` mm^3 is a sliver of a base with bounding box `extents`.
const fn is_sliver(volume: f64, extents: [f64; 3]) -> bool {
    volume < SLIVER_FRACTION * (extents[0] * extents[1] * extents[2])
}

/// The total order on planes `(n, m)` by `(nx, ny, nz, m)` that makes plane lists
/// independent of the order the cuts were given in.
fn plane_order(a: &(DVec3, f64), b: &(DVec3, f64)) -> Ordering {
    a.0.x
        .total_cmp(&b.0.x)
        .then(a.0.y.total_cmp(&b.0.y))
        .then(a.0.z.total_cmp(&b.0.z))
        .then(a.1.total_cmp(&b.1))
}

/// Translates `planes` so `centre` becomes the origin and sorts them by [`plane_order`].
///
/// The polytope measurement sums per-plane terms and walks vertex rings whose start depends
/// on the plane order, so the last bits of its result depend on that order. Sorting first
/// makes equal plane sets (for example the same cuts listed in a different order) give
/// bit-identical measurements.
fn centred_sorted(planes: &[(DVec3, f64)], centre: DVec3) -> Vec<(DVec3, f64)> {
    let mut out: Vec<(DVec3, f64)> = planes
        .iter()
        .map(|&(n, m)| (n, m - n.dot(centre)))
        .collect();
    out.sort_by(plane_order);
    out
}

/// Moves every plane of `planes` inward by `inset_mm` (`m - inset_mm`).
///
/// # Errors
///
/// Returns [`ShapeError::BadInset`] if `inset_mm` is negative or not finite: a negative
/// inset would grow the region past the rough.
fn inset_planes(
    mut planes: Vec<(DVec3, f64)>,
    inset_mm: f64,
) -> Result<Vec<(DVec3, f64)>, ShapeError> {
    if !(inset_mm.is_finite() && inset_mm >= 0.0) {
        return Err(ShapeError::BadInset { inset_mm });
    }
    for (_, m) in &mut planes {
        *m -= inset_mm;
    }
    Ok(planes)
}

/// The cut rough polytope, measured once.
///
/// Every number comes from one vertex enumeration of the planes in canonical order (see
/// [`RoughModel::canonical_halfspaces`]), so equal cut sets give bit-identical values
/// whatever order the cuts were listed in.
#[derive(Debug, Clone, PartialEq)]
pub struct RoughSolid {
    /// The bounding halfspaces `(n, m)` (`n · p <= m`) in canonical order, in the rough frame.
    pub planes: Vec<(DVec3, f64)>,
    /// Volume of the polytope in cubic millimetres; the gross volume of a mesh rough with
    /// inclusions (see [`RoughMeasure::volume_mm3`]).
    pub volume_mm3: f64,
    /// How many inclusions the mesh rough has (0 for every other rough).
    pub inclusion_count: usize,
    /// The part of `volume_mm3` that is inclusions, in cubic millimetres.
    pub inclusion_mm3: f64,
    /// Minimum corner of the polytope's bounding box in the rough frame, in mm.
    pub bbox_min: DVec3,
    /// Extents of the polytope's bounding box in mm.
    pub bbox_extents: DVec3,
    /// Number of feasible 3D vertices of the polytope.
    pub vertex_count: usize,
}

impl RoughSolid {
    /// The polytope's planes in canonical order, moved inward by `inset_mm` (`m - inset_mm`).
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError::BadInset`] if `inset_mm` is negative or not finite.
    pub fn usable_planes(&self, inset_mm: f64) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        inset_planes(self.planes.clone(), inset_mm)
    }
}

impl RoughModel {
    /// The mesh the rough is made of, `None` for every convex rough (box, cylinder, pebble,
    /// hull, and an imported mesh that is its own hull) that has no inclusions.
    ///
    /// A block, cylinder or pebble with inclusions has the convex mesh of its base with the
    /// shells inside it (see the [`inclusions`] module). `None` also when that mesh cannot be
    /// built, so a reader never panics; [`mesh_checked`](Self::mesh_checked) says why.
    ///
    /// The planner works from the convex polytope of [`halfspaces`](Self::halfspaces) and
    /// asks the mesh only to reject or shrink what reaches into air.
    #[must_use]
    pub fn mesh(&self) -> Option<Arc<RoughMesh>> {
        match self.base {
            RoughBase::Hull { id, .. } => hull::mesh(id),
            _ => self.mesh_checked().ok().flatten(),
        }
    }

    /// Whether the rough has a mesh beside its convex outline: a scan that is not convex, or any
    /// rough with inclusions. Nothing is built to answer, so a window may ask it in a click.
    #[must_use]
    pub fn has_mesh(&self) -> bool {
        match self.base {
            RoughBase::Hull { .. } => self.base.has_mesh(),
            _ => !self.inclusions.is_empty(),
        }
    }

    /// Constructs a new model from a base shape and a list of cuts.
    #[must_use]
    pub const fn new(base: RoughBase, cuts: Vec<RoughCut>) -> Self {
        Self {
            base,
            cuts,
            inclusions: InclusionSet::EMPTY,
            orientation: None,
        }
    }

    /// The model with its crystal orientation set (`None` makes it Unknown again).
    #[must_use]
    pub const fn with_orientation(mut self, orientation: Option<CrystalOrientation>) -> Self {
        self.orientation = orientation;
        self
    }

    /// The model with every length multiplied by `factor`: the base sizes, the edge and
    /// corner setbacks and the face depths; face normals stay. Fitting a rough to its
    /// carat weight scales by the cube root of the carat ratio, a factor close to 1. The
    /// inclusions scale with it (their margins included).
    ///
    /// `None` when the model cannot be scaled as a whole: `factor` is not finite and positive,
    /// the base is an imported hull that is not registered or cannot be rebuilt, or an
    /// inclusion cannot be scaled. Nothing is then scaled in part.
    #[must_use]
    pub fn try_scaled(&self, factor: f64) -> Option<Self> {
        Some(Self {
            base: self.base.try_scaled(factor)?,
            cuts: self.cuts.iter().map(|cut| cut.scaled(factor)).collect(),
            inclusions: self.inclusions.try_scaled(factor)?,
            // A direction does not scale.
            orientation: self.orientation,
        })
    }

    /// Computes all bounding halfspaces `(n, m)` (`n · p <= m`) of the rough model in cut order.
    ///
    /// Returns the base halfspaces followed by one plane per cut. The order is the model's
    /// own (mesh facet ids index it); use [`canonical_halfspaces`](Self::canonical_halfspaces)
    /// where the result must not depend on the order the cuts were listed in.
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError`] if dimensions or cuts are invalid.
    pub fn halfspaces(&self) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        self.halfspaces_internal(false)
    }

    /// Computes coarse bounding halfspaces suitable for fast screening.
    ///
    /// The cut planes are the same as in [`halfspaces`](Self::halfspaces): they are
    /// positioned against the fine base, then appended to the coarse base planes.
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError`] if dimensions or cuts are invalid.
    pub fn coarse_halfspaces(&self) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        self.halfspaces_internal(true)
    }

    /// [`halfspaces`](Self::halfspaces) sorted into the canonical order: ascending by
    /// `(nx, ny, nz, m)` under the IEEE total order.
    ///
    /// Two models with the same planes in a different cut order give bit-identical lists, so
    /// anything that sums over the planes or depends on their order (the LP, the fit, the
    /// measurement) does too.
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError`] if dimensions or cuts are invalid.
    pub fn canonical_halfspaces(&self) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        let mut planes = self.halfspaces()?;
        planes.sort_by(plane_order);
        Ok(planes)
    }

    /// [`coarse_halfspaces`](Self::coarse_halfspaces) in the canonical order of
    /// [`canonical_halfspaces`](Self::canonical_halfspaces).
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError`] if dimensions or cuts are invalid.
    pub fn canonical_coarse_halfspaces(&self) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        let mut planes = self.coarse_halfspaces()?;
        planes.sort_by(plane_order);
        Ok(planes)
    }

    /// Computes the usable halfspaces inset inward by `inset_mm` (`m - inset_mm`), in cut order.
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError::BadInset`] if `inset_mm` is negative or not finite, or another
    /// [`ShapeError`] if halfspace generation fails.
    pub fn usable_halfspaces(&self, inset_mm: f64) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        inset_planes(self.halfspaces()?, inset_mm)
    }

    /// Computes coarse usable halfspaces inset inward by `inset_mm`, in cut order.
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError::BadInset`] if `inset_mm` is negative or not finite, or another
    /// [`ShapeError`] if coarse halfspace generation fails.
    pub fn coarse_usable_halfspaces(&self, inset_mm: f64) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        inset_planes(self.coarse_halfspaces()?, inset_mm)
    }

    /// [`usable_halfspaces`](Self::usable_halfspaces) in the canonical order of
    /// [`canonical_halfspaces`](Self::canonical_halfspaces).
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError::BadInset`] if `inset_mm` is negative or not finite, or another
    /// [`ShapeError`] if halfspace generation fails.
    pub fn canonical_usable_halfspaces(
        &self,
        inset_mm: f64,
    ) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        inset_planes(self.canonical_halfspaces()?, inset_mm)
    }

    /// [`coarse_usable_halfspaces`](Self::coarse_usable_halfspaces) in the canonical order of
    /// [`canonical_halfspaces`](Self::canonical_halfspaces).
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError::BadInset`] if `inset_mm` is negative or not finite, or another
    /// [`ShapeError`] if coarse halfspace generation fails.
    pub fn canonical_coarse_usable_halfspaces(
        &self,
        inset_mm: f64,
    ) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        inset_planes(self.canonical_coarse_halfspaces()?, inset_mm)
    }

    /// Measures the cut rough polytope once: volume, bounding box, vertex count and the
    /// canonical planes.
    ///
    /// Translates the canonical planes to the base centre before invoking vertex
    /// measurement. [`measure`](Self::measure) and the shaped planner's context both read
    /// their numbers from here, so they agree to the bit.
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError::NothingLeft`] if the solid is empty or a sliver (its volume
    /// under a billionth of the base bounding box's), or another [`ShapeError`] if model
    /// halfspaces cannot be generated.
    pub fn solid(&self) -> Result<RoughSolid, ShapeError> {
        self.solid_of_canonical(self.canonical_halfspaces()?)
    }

    /// The solid bounded by `planes`, which must already be in the canonical order of
    /// [`canonical_halfspaces`](Self::canonical_halfspaces). The one body behind
    /// [`solid`](Self::solid), [`measure`](Self::measure) and
    /// [`measure_with_halfspaces`](Self::measure_with_halfspaces).
    fn solid_of_canonical(&self, planes: Vec<(DVec3, f64)>) -> Result<RoughSolid, ShapeError> {
        let c = self.base.bounding_box_centre();
        let trans_planes = centred_sorted(&planes, c);

        let (metrics, trans_verts) = measure_solid_with_vertices_checked(&trans_planes)
            .map_err(ShapeError::Incomplete)?
            .ok_or(ShapeError::NothingLeft)?;
        if trans_verts.is_empty()
            || metrics.volume <= 0.0
            || !metrics.volume.is_finite()
            || is_sliver(metrics.volume, self.base.bounding_box_extents())
        {
            return Err(ShapeError::NothingLeft);
        }

        let mut min_p = DVec3::splat(f64::INFINITY);
        let mut max_p = DVec3::splat(f64::NEG_INFINITY);
        for &v in &trans_verts {
            let p = v + c;
            min_p = min_p.min(p);
            max_p = max_p.max(p);
        }

        // A mesh rough is measured by its mesh within the cuts; the polytope only bounds the
        // stones. Inclusions are material held, so they count in the volume (without them the
        // volume is the plain mesh volume). Inclusions that no longer fit make `mesh_checked`
        // fail here: nothing is dropped.
        let (volume_mm3, inclusion_count, inclusion_mm3) = match self.mesh_checked()? {
            Some(mesh) => {
                // The clipping adds its caps in the order of the planes it is given: the
                // canonical order makes the volumes independent of the order of the cuts.
                let mut cuts = self.cut_planes()?;
                cuts.sort_by(plane_order);
                let usable = mesh.volume_within(&cuts);
                let inclusions = if mesh.inclusion_count() == 0 {
                    0.0
                } else {
                    mesh.inclusion_volume_within(&cuts)
                };
                let volume = if mesh.inclusion_count() == 0 {
                    usable
                } else {
                    usable + inclusions
                };
                if !(volume.is_finite() && volume > 0.0 && usable > 0.0) {
                    return Err(ShapeError::NothingLeft);
                }
                (volume, mesh.inclusion_count(), inclusions)
            }
            None => (metrics.volume, 0, 0.0),
        };

        Ok(RoughSolid {
            planes,
            volume_mm3,
            inclusion_count,
            inclusion_mm3,
            bbox_min: min_p,
            bbox_extents: max_p - min_p,
            vertex_count: trans_verts.len(),
        })
    }

    /// Measures the physical properties of the cut rough polytope.
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError::NothingLeft`] if the solid is empty or a sliver, or another
    /// [`ShapeError`] if model halfspaces cannot be generated.
    pub fn measure(&self) -> Result<RoughMeasure, ShapeError> {
        self.measure_with_halfspaces(&self.halfspaces()?)
    }

    /// Measures the polytope of an already computed [`halfspaces`](Self::halfspaces)
    /// list, so a caller that needs the planes for something else (a mesh) computes them
    /// once.
    ///
    /// `planes` must be this model's own `halfspaces()` output (cut order or canonical
    /// order; it is put into canonical order here). The result is bit-identical to
    /// [`measure`](Self::measure), which is defined as this call.
    ///
    /// # Errors
    ///
    /// Returns [`ShapeError::NothingLeft`] for an empty solid or sliver, and
    /// [`ShapeError::Incomplete`] when reconstruction stops before measuring it.
    pub fn measure_with_halfspaces(
        &self,
        planes: &[(DVec3, f64)],
    ) -> Result<RoughMeasure, ShapeError> {
        let mut canonical = planes.to_vec();
        canonical.sort_by(plane_order);
        let solid = self.solid_of_canonical(canonical)?;
        Ok(RoughMeasure {
            volume_mm3: solid.volume_mm3,
            inclusion_count: solid.inclusion_count,
            inclusion_mm3: solid.inclusion_mm3,
            extents_mm: solid.bbox_extents.to_array(),
            plane_count: solid.planes.len(),
            vertex_count: solid.vertex_count,
        })
    }

    /// The base planes at the requested resolution followed by the cut planes.
    ///
    /// The cut planes do not depend on `coarse`: they are positioned once against the fine
    /// base (see [`cut_planes`](Self::cut_planes)), so a cut valid for the fine model is
    /// valid for the coarse region too.
    fn halfspaces_internal(&self, coarse: bool) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        let mut planes = self.base.to_halfspaces(coarse)?;
        planes.extend(self.cut_planes()?);
        Ok(planes)
    }

    /// One plane per cut, in cut order.
    ///
    /// A face cut's depth is measured from the rough's own surface: the fine base's vertices,
    /// or, for a scan whose base is a simplified outer outline, the scan's own outer vertices.
    /// That outline's corners lie outside the rough, and a depth measured from them would
    /// leave the cut shallower than the depth entered.
    fn cut_planes(&self) -> Result<Vec<(DVec3, f64)>, ShapeError> {
        let has_face_cut = self.cuts.iter().any(|c| matches!(c, RoughCut::Face { .. }));
        let scan = match self.base {
            RoughBase::Hull { id, .. } if has_face_cut => hull::scan_surface(id),
            _ => None,
        };
        let corners = if has_face_cut && scan.is_none() {
            self.base.vertices(false)?
        } else {
            Vec::new()
        };
        let surface = scan
            .as_deref()
            .map_or(corners.as_slice(), RoughMesh::outer_vertices);
        self.cuts
            .iter()
            .enumerate()
            .map(|(index, cut)| cut.to_halfspace(index, &self.base, surface))
            .collect()
    }
}
