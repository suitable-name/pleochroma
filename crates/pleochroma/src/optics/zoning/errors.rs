//! The validation error types of a [`ZonedAbsorption`](super::ZonedAbsorption).

use super::{MAX_PRISM_SIDES, MAX_SOFTNESS_MM, MAX_ZONES, MIN_PRISM_SIDES, MIN_SOFTNESS_MM};

/// Why a [`ZonedAbsorption`](super::ZonedAbsorption) is invalid.
///
/// `zone` is `None` for the base zone and the 1-based zone index otherwise (the same index
/// the length arrays use).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ZoningError {
    /// More than [`MAX_ZONES`] shaped zones.
    TooManyZones {
        /// The number given.
        count: usize,
    },
    /// A parameter is NaN or infinite.
    NotFinite {
        /// Which zone.
        zone: Option<usize>,
        /// Which parameter group.
        what: &'static str,
    },
    /// A direction is not a unit vector (tolerance 1e-6).
    NotUnit {
        /// Which zone (1-based).
        zone: usize,
        /// Which direction.
        what: &'static str,
    },
    /// The zone's unit is not [`AbsorptionUnit::PerMm`](crate::optics::materials::AbsorptionUnit::PerMm).
    NotPerMm {
        /// Which zone.
        zone: Option<usize>,
    },
    /// An absorption band has a non-finite value, a non-positive width or a negative peak.
    BadBands {
        /// Which zone.
        zone: Option<usize>,
    },
    /// A slab with `offset_min >= offset_max`.
    BadSlab {
        /// Which zone (1-based).
        zone: usize,
    },
    /// A cylinder or prism with `r_in < 0` or `r_in >= r_out`.
    BadRadii {
        /// Which zone (1-based).
        zone: usize,
    },
    /// A prism with fewer than 3 or more than 12 sides.
    BadSideCount {
        /// Which zone (1-based).
        zone: usize,
        /// The number given.
        n_sides: u32,
    },
    /// A sector whose span is not in `(0, 2 pi]`.
    BadAngles {
        /// Which zone (1-based).
        zone: usize,
    },
    /// The softness width is neither 0 nor within [`MIN_SOFTNESS_MM`] to [`MAX_SOFTNESS_MM`].
    BadSoftness,
    /// The frame rotation is not a finite unit quaternion, or the translation is not finite.
    BadFrame,
    /// A mesh shell is present and `boundary_softness_mm > 0` (mesh edges are sharp only).
    SoftMeshShell,
    /// The mesh shell is not a valid closed, consistently wound triangle mesh.
    BadMesh {
        /// Which zone (1-based).
        zone: usize,
        /// What is wrong.
        problem: MeshProblem,
    },
}

/// What is wrong with a [`ZoneShape::MeshShell`](super::ZoneShape::MeshShell).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeshProblem {
    /// Fewer than 4 triangles.
    TooFewTriangles,
    /// More than [`MAX_MESH_TRIANGLES`](super::MAX_MESH_TRIANGLES) triangles.
    TooManyTriangles,
    /// A triangle index is outside the vertex list.
    IndexOutOfRange,
    /// A vertex is NaN or infinite.
    NotFinite,
    /// A triangle repeats a vertex or has no area.
    DegenerateTriangle,
    /// Some edge has no opposite partner: the shell has a hole.
    NotClosed,
    /// Two triangles use the same directed edge (flipped neighbour, or an edge shared by
    /// more than two triangles).
    InconsistentWinding,
    /// The enclosed volume is zero.
    ZeroVolume,
}

fn zone_label(zone: Option<usize>) -> String {
    zone.map_or_else(|| "base zone".to_owned(), |i| format!("zone {i}"))
}

impl core::fmt::Display for ZoningError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::TooManyZones { count } => {
                write!(f, "{count} zones given, at most {MAX_ZONES} are allowed")
            }
            Self::NotFinite { zone, what } => {
                write!(f, "{}: {what} has a non-finite value", zone_label(*zone))
            }
            Self::NotUnit { zone, what } => {
                write!(f, "zone {zone}: {what} is not a unit vector")
            }
            Self::NotPerMm { zone } => {
                write!(
                    f,
                    "{}: zoned absorption must be per millimeter",
                    zone_label(*zone)
                )
            }
            Self::BadBands { zone } => write!(
                f,
                "{}: an absorption band has a non-finite value, a non-positive width or a negative peak",
                zone_label(*zone)
            ),
            Self::BadSlab { zone } => {
                write!(f, "zone {zone}: slab offset_min must be below offset_max")
            }
            Self::BadRadii { zone } => {
                write!(f, "zone {zone}: radii must satisfy 0 <= r_in < r_out")
            }
            Self::BadSideCount { zone, n_sides } => write!(
                f,
                "zone {zone}: a prism has {MIN_PRISM_SIDES} to {MAX_PRISM_SIDES} sides, not {n_sides}"
            ),
            Self::BadAngles { zone } => {
                write!(f, "zone {zone}: sector span must be in (0, 2 pi]")
            }
            Self::BadSoftness => write!(
                f,
                "boundary softness must be 0 or between {MIN_SOFTNESS_MM} and {MAX_SOFTNESS_MM} mm"
            ),
            Self::BadFrame => write!(
                f,
                "zone frame must be a finite unit rotation and translation"
            ),
            Self::SoftMeshShell => {
                write!(
                    f,
                    "a mesh shell has sharp edges only; set the boundary softness to 0"
                )
            }
            Self::BadMesh { zone, problem } => {
                write!(f, "zone {zone}: mesh shell problem {problem:?}")
            }
        }
    }
}

impl std::error::Error for ZoningError {}
