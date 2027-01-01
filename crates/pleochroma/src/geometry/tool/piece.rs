//! The convex pieces a (possibly swept) tool decomposes into, split out of the parent
//! module for readability: the piece types, their ray intervals and signed distances.

use super::interval::{WedgeShape, ball_interval, frustum_interval, wedge_interval};
#[cfg(test)]
use crate::cast::f64_to_f32;
use glam::DVec3;
#[cfg(test)]
use glam::Vec3;

/// One convex piece of a (possibly swept) tool.
///
/// Every tool decomposes into at most [`MAX_PIECES`] of these whose union is
/// the tool, which is how sweeps stay closed-form. Centers are offsets from
/// the source tool origin.
#[derive(Debug, Clone, Copy)]
pub(super) enum Piece {
    Ball {
        c: DVec3,
        r: f32,
    },
    /// Frustum about `a` through `c`, radius `r0` at `-hl` and `r1` at `+hl`.
    Frustum {
        c: DVec3,
        a: DVec3,
        hl: f64,
        r0: f32,
        r1: f32,
    },
    /// The straight part of a stadium-section sweep: `|axial| <= hl`,
    /// `|along d| <= s`, `|across| <= r(axial)`.
    Wedge {
        c: DVec3,
        a: DVec3,
        d: DVec3,
        hl: f64,
        s: f64,
        r0: f32,
        r1: f32,
    },
}

/// Most pieces any tool needs (a bicone swept across: two frusta, twice, plus
/// two wedges).
const MAX_PIECES: usize = 6;

/// Fixed-capacity piece list, so decomposing a tool never allocates.
pub(super) struct Pieces {
    items: [Piece; MAX_PIECES],
    len: usize,
}

impl Pieces {
    pub(super) const fn new() -> Self {
        Self {
            items: [Piece::Ball {
                c: DVec3::ZERO,
                r: 0.0,
            }; MAX_PIECES],
            len: 0,
        }
    }

    pub(super) fn push(&mut self, p: Piece) {
        assert!(
            self.len < MAX_PIECES,
            "tool decomposes into too many pieces"
        );
        self.items[self.len] = p;
        self.len += 1;
    }

    pub(super) fn as_slice(&self) -> &[Piece] {
        &self.items[..self.len]
    }
}

impl Piece {
    /// Entry/exit parameters of `ray` inside the piece.
    pub(super) fn interval(&self, origin: DVec3, dir: DVec3) -> Option<(f64, f64)> {
        match *self {
            Self::Ball { c, r } => ball_interval(origin - c, dir, r),
            Self::Frustum { c, a, hl, r0, r1 } => frustum_interval(origin - c, dir, a, hl, r0, r1),
            Self::Wedge {
                c,
                a,
                d,
                hl,
                s,
                r0,
                r1,
            } => wedge_interval(
                origin - c,
                dir,
                WedgeShape {
                    axis: a,
                    dir: d,
                    half_length: hl,
                    stroke: s,
                    r0,
                    r1,
                },
            ),
        }
    }

    /// A signed distance estimate (negative inside, zero on the surface; never
    /// larger in magnitude than the true distance for a point inside, and the
    /// correct sign everywhere) and the outward unit normal of the face that
    /// attains it.
    #[cfg(test)]
    pub(super) fn sd_normal(&self, p: DVec3) -> (f32, Vec3) {
        match *self {
            Self::Ball { c, r } => {
                let q = p - c;
                let len = q.length();
                (
                    f64_to_f32(len - f64::from(r)),
                    if len > 1e-12 {
                        (q / len).as_vec3()
                    } else {
                        Vec3::Z
                    },
                )
            }
            Self::Frustum {
                c: centre,
                a: axis,
                hl,
                r0,
                r1,
            } => {
                let q = p - centre;
                let z = q.dot(axis);
                let perp = q - axis * z;
                let rho = perp.length();
                let rho_hat = if rho > 1e-12 {
                    perp / rho
                } else {
                    axis.any_orthonormal_vector()
                };
                let (cap_sd, cap_n) = if z >= 0.0 {
                    (z - hl, axis)
                } else {
                    (-z - hl, -axis)
                };
                let (r0, r1) = (f64::from(r0), f64::from(r1));
                let dr = r1 - r0;
                let len = (4.0 * hl).mul_add(hl, dr * dr).sqrt();
                let rm = f64::midpoint(r0, r1);
                let side_sd = z.mul_add(-dr, (rho - rm) * 2.0 * hl) / len;
                let side_n = rho_hat * (2.0 * hl / len) - axis * (dr / len);
                if side_sd > cap_sd {
                    (f64_to_f32(side_sd), side_n.as_vec3())
                } else {
                    (f64_to_f32(cap_sd), cap_n.as_vec3())
                }
            }
            Self::Wedge {
                c: centre,
                a: axis,
                d: dir,
                hl,
                s: stroke,
                r0,
                r1,
            } => {
                let rel = p - centre;
                let side = axis.cross(dir);
                let axial = rel.dot(axis);
                let along_d = rel.dot(dir);
                let across = rel.dot(side);
                let (r0, r1) = (f64::from(r0), f64::from(r1));
                let slope = (r1 - r0) / (2.0 * hl);
                let rm = f64::midpoint(r0, r1);
                let kappa = 1.0 / slope.mul_add(slope, 1.0).sqrt();
                let mut best = if axial >= 0.0 {
                    (axial - hl, axis)
                } else {
                    (-axial - hl, -axis)
                };
                let along = if along_d >= 0.0 {
                    (along_d - stroke, dir)
                } else {
                    (-along_d - stroke, -dir)
                };
                if along.0 > best.0 {
                    best = along;
                }
                // Unfused product, named so the rounding stays the pinned one.
                let slope_axial = slope * axial;
                let slant_pos = (
                    (across - rm - slope_axial) * kappa,
                    (side - axis * slope) * kappa,
                );
                if slant_pos.0 > best.0 {
                    best = slant_pos;
                }
                let slant_neg = (
                    (-across - rm - slope_axial) * kappa,
                    (-side - axis * slope) * kappa,
                );
                if slant_neg.0 > best.0 {
                    best = slant_neg;
                }
                (f64_to_f32(best.0), best.1.as_vec3())
            }
        }
    }
}
