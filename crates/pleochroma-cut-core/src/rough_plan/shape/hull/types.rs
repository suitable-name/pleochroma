//! The error and the source frame of a registered hull.

use std::fmt;

use glam::DVec3;

use super::{MAX_HULL_PLANES, inclusion};
use crate::rough_plan::shape::{InclusionFault, mesh::MeshError};

/// Why a point cloud is not a usable rough.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HullError {
    /// Fewer than four points, or all of them on one plane.
    Flat,
    /// A coordinate is not finite.
    NotFinite,
    /// The hull has this many triangular faces, which means more than [`MAX_HULL_PLANES`]
    /// planes. [`import_hull`](super::import_hull) and [`import_mesh`](super::import_mesh) both report the face count of the points'
    /// convex hull here, the second only when the points have no faces to keep as a mesh.
    TooComplex(usize),
    /// The outline has more than [`MAX_HULL_PLANES`] planes (this many triangular faces) and
    /// the faces cannot be used as a mesh, so a simplified outline would plan stones into
    /// air. Repair or simplify the scan.
    ScanUnusable {
        /// Triangular faces of the points' convex hull.
        faces: usize,
        /// Why the mesh cannot be used.
        reason: MeshError,
    },
    /// The mesh kept beside the hull could not be moved or scaled with it (it would
    /// enclose no volume).
    Mesh,
    /// An inclusion can only be added to, or removed from, a rough imported from a mesh
    /// file (a [`RoughBase::Hull`](super::super::RoughBase::Hull)), and this base is not one (or is not registered).
    NotHull,
    /// The inclusion cannot be used: it does not lie inside the material, reaches the
    /// surface, crosses another inclusion, or is not a closed mesh.
    Inclusion(MeshError),
    /// The inclusion fits without its margin but not with it: it is closer to the surface (or
    /// to another inclusion) than the margin.
    InclusionTooClose,
    /// The margin of an inclusion is negative or not a number.
    BadMargin,
    /// The rough has no inclusion with this number.
    NoInclusion,
    /// A rough may have at most [`MAX_INCLUSIONS`](inclusion::MAX_INCLUSIONS) inclusions.
    TooManyInclusions,
    /// The rough's own mesh, read back with its inclusions, cannot be used.
    OuterUnusable(MeshError),
    /// An inclusion the rough already has no longer fits it (a size edit or Fit to weight
    /// pushed it out), so no other can be added before it is moved or removed.
    ExistingInclusion {
        /// 0-based index of that inclusion, in the order added.
        index: usize,
        /// What is wrong with it.
        reason: InclusionFault,
    },
    /// The rough's base cannot be used (a size is not valid), so no inclusion can be checked
    /// against it.
    BaseInvalid,
}

impl fmt::Display for HullError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Flat => write!(f, "the mesh has no volume (its points lie on one plane)"),
            Self::NotFinite => write!(f, "the mesh has a coordinate that is not a number"),
            Self::TooComplex(n) => write!(
                f,
                "the mesh's convex outline has {n} faces; at most {MAX_HULL_PLANES} are \
                 supported, so simplify the mesh first"
            ),
            Self::ScanUnusable { faces, reason } => write!(
                f,
                "the scan's convex outline has {faces} faces and the scan itself cannot be \
                 used ({reason}), so it has no usable outline; repair or simplify the scan"
            ),
            Self::Mesh => write!(f, "the mesh could not be moved with its outline"),
            Self::NotHull => write!(
                f,
                "inclusions can only be added to a rough imported from a mesh file"
            ),
            Self::Inclusion(reason) => write!(f, "{reason}"),
            Self::InclusionTooClose => write!(
                f,
                "the inclusion is closer to the surface (or to another inclusion) than its \
                 margin allows: lower the margin, or cut the inclusion away as a notch in the \
                 rough's own mesh"
            ),
            Self::BadMargin => write!(
                f,
                "the inclusion margin must be a length of zero or more, in mm"
            ),
            Self::NoInclusion => write!(f, "the rough has no such inclusion"),
            Self::TooManyInclusions => write!(
                f,
                "a rough may have at most {} inclusions",
                inclusion::MAX_INCLUSIONS
            ),
            Self::OuterUnusable(reason) => {
                write!(f, "the rough's own mesh cannot be used ({reason})")
            }
            Self::ExistingInclusion { index, reason } => write!(
                f,
                "inclusion {} of the rough no longer fits ({reason}): move or shrink it, or \
                 remove it, before adding another",
                index + 1
            ),
            Self::BaseInvalid => write!(
                f,
                "the rough's base cannot be used, so an inclusion cannot be checked against it"
            ),
        }
    }
}

impl std::error::Error for HullError {}

/// How a point in the coordinates of the file a rough was imported from (in millimetres) maps
/// into the rough's own frame (bounding box at the origin): `p * scale + offset`.
///
/// The import moves the rough so that its bounding box starts at the origin, and Fit to weight
/// scales it; a second mesh from the same scene (an inclusion) is in the file's coordinates, so
/// it needs the same move. The frame is part of a rough's registry id (see `shape_id`, and
/// only when it is not the identity): two imports of one shape at different places in their
/// files are two roughs, each keeping its own frame, whichever registered first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SourceFrame {
    /// The factor the rough was scaled by since the import (1 until Fit to weight).
    pub scale: f64,
    /// The translation after the scaling, in mm.
    pub offset: DVec3,
}

impl SourceFrame {
    /// The frame of a rough whose file coordinates are its own: nothing to move.
    pub const IDENTITY: Self = Self {
        scale: 1.0,
        offset: DVec3::ZERO,
    };

    /// `point` of the file in the rough's frame.
    #[must_use]
    pub fn apply(&self, point: DVec3) -> DVec3 {
        point * self.scale + self.offset
    }

    /// This frame followed by a scaling of the rough by `factor`.
    pub(super) fn scaled(self, factor: f64) -> Self {
        Self {
            scale: self.scale * factor,
            offset: self.offset * factor,
        }
    }

    /// This frame followed by a translation of the rough by `by`.
    pub(super) fn shifted(self, by: DVec3) -> Self {
        Self {
            scale: self.scale,
            offset: self.offset + by,
        }
    }
}
