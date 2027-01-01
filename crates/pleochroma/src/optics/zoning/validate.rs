//! Shape validation of a zone ([`ZoneShape::validate`]).

use super::{MAX_PRISM_SIDES, MIN_PRISM_SIDES, ZoneShape, ZoningError, mesh};
use glam::DVec3;

/// `Ok` when `ok`, otherwise [`ZoningError::NotFinite`] for `zone`.
const fn require_finite(zone: usize, ok: bool, what: &'static str) -> Result<(), ZoningError> {
    if ok {
        Ok(())
    } else {
        Err(ZoningError::NotFinite {
            zone: Some(zone),
            what,
        })
    }
}

/// `Ok` when `v` is a finite unit vector, otherwise [`ZoningError::NotUnit`] for `zone`.
fn require_unit(zone: usize, v: DVec3, what: &'static str) -> Result<(), ZoningError> {
    if v.is_finite() && (v.length() - 1.0).abs() <= 1e-6 {
        Ok(())
    } else {
        Err(ZoningError::NotUnit { zone, what })
    }
}

/// The inner and outer radius of a tube or prism: `0 <= r_in < r_out`.
fn require_radii(zone: usize, r_in: f64, r_out: f64) -> Result<(), ZoningError> {
    if r_in < 0.0 || r_in >= r_out {
        return Err(ZoningError::BadRadii { zone });
    }
    Ok(())
}

impl ZoneShape {
    pub(super) fn validate(&self, zone: usize) -> Result<(), ZoningError> {
        match self {
            Self::HalfSpace { normal, offset } => {
                require_finite(zone, normal.is_finite() && offset.is_finite(), "half space")?;
                require_unit(zone, *normal, "normal")
            }
            Self::Slab {
                normal,
                offset_min,
                offset_max,
            } => {
                require_finite(
                    zone,
                    normal.is_finite() && offset_min.is_finite() && offset_max.is_finite(),
                    "slab",
                )?;
                require_unit(zone, *normal, "normal")?;
                if offset_min >= offset_max {
                    return Err(ZoningError::BadSlab { zone });
                }
                Ok(())
            }
            Self::CoaxialCylinder {
                axis_point,
                axis_dir,
                r_in,
                r_out,
            } => {
                require_finite(
                    zone,
                    axis_point.is_finite() && r_in.is_finite() && r_out.is_finite(),
                    "cylinder",
                )?;
                require_unit(zone, *axis_dir, "axis_dir")?;
                require_radii(zone, *r_in, *r_out)
            }
            Self::CoaxialPrism {
                axis_point,
                axis_dir,
                n_sides,
                r_in,
                r_out,
                phase,
            } => {
                require_finite(
                    zone,
                    axis_point.is_finite()
                        && r_in.is_finite()
                        && r_out.is_finite()
                        && phase.is_finite(),
                    "prism",
                )?;
                require_unit(zone, *axis_dir, "axis_dir")?;
                if !(MIN_PRISM_SIDES..=MAX_PRISM_SIDES).contains(n_sides) {
                    return Err(ZoningError::BadSideCount {
                        zone,
                        n_sides: *n_sides,
                    });
                }
                require_radii(zone, *r_in, *r_out)
            }
            Self::Sector {
                axis_point,
                axis_dir,
                angle_from,
                angle_to,
            } => {
                require_finite(
                    zone,
                    axis_point.is_finite() && angle_from.is_finite() && angle_to.is_finite(),
                    "sector",
                )?;
                require_unit(zone, *axis_dir, "axis_dir")?;
                let span = angle_to - angle_from;
                if span <= 0.0 || span > std::f64::consts::TAU + 1e-9 {
                    return Err(ZoningError::BadAngles { zone });
                }
                Ok(())
            }
            Self::MeshShell {
                vertices,
                triangles,
            } => mesh::check(vertices, triangles)
                .map_err(|problem| ZoningError::BadMesh { zone, problem }),
        }
    }
}
