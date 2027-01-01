//! Axial cross-sections of a revolved cutter, shared by tracing and tessellation.

use super::{ToolKind, ToolPrimitive, ToolSweep};
use glam::{DVec3, Vec3};

/// A concave radius polyline has one connected maximum, possibly a point.
/// In a translated window entirely to one side of that maximum the nearest
/// window end wins. When the window meets the maximum the full plateau wins.
impl ToolPrimitive {
    pub(super) fn cutting_profile(&self) -> AxialProfile {
        let Some(kind) = self.kind() else {
            return AxialProfile::default();
        };
        if kind == ToolKind::Ball {
            return AxialProfile::default();
        }
        let stroke = if self.sweep() == Some(ToolSweep::AlongAxis) {
            f64::from(self.profile[2].max(0.0))
        } else {
            0.0
        };
        self.axial_profile(kind, stroke)
    }

    pub(in crate::geometry) fn across_dir(&self, axis: DVec3) -> DVec3 {
        let d = self.sweep_dir_vec().as_dvec3();
        (d - axis * d.dot(axis)).normalize()
    }

    pub(super) fn surface(&self, profile: &AxialProfile, rel: DVec3) -> (f64, Vec3) {
        let axis = self.axis_vec().as_dvec3().normalize();
        let mut stroke = f64::from(self.profile[2].max(0.0));
        let dir = match self.sweep() {
            Some(ToolSweep::AlongAxis) => axis,
            Some(ToolSweep::AcrossAxis) => self.across_dir(axis),
            _ => {
                stroke = 0.0;
                axis
            }
        };
        if self.kind() == Some(ToolKind::Ball) {
            let q = rel - dir * rel.dot(dir).clamp(-stroke, stroke);
            let sd = q.length() - f64::from(self.origin[3]);
            return (sd, q.try_normalize().map_or(Vec3::Z, DVec3::as_vec3));
        }
        let z = rel.dot(axis);
        let mut radial = rel - axis * z;
        if self.sweep() == Some(ToolSweep::AcrossAxis) {
            radial -= dir * radial.dot(dir).clamp(-stroke, stroke);
        }
        profile.surface(z, radial, axis)
    }

    pub(in crate::geometry) fn axial_profile(&self, kind: ToolKind, stroke: f64) -> AxialProfile {
        let half = f64::from(self.axis[3]);
        let rim = f64::from(self.origin[3]);
        let rn = f64::from(self.profile[0]);
        let rp = f64::from(self.profile[1]);
        let cylinder = [(-half, rim), (half, rim)];
        let frustum = [(-half, rn), (half, rp)];
        let bicone = [(-half, rn), (0.0, rim), (half, rp)];
        let raw: &[(f64, f64)] = match kind {
            ToolKind::Ball | ToolKind::Cylinder => &cylinder,
            ToolKind::Frustum => &frustum,
            ToolKind::Bicone => &bicone,
        };
        let mut envelope = AxialProfile::default();
        if stroke == 0.0 {
            for &point in raw {
                envelope.push(point);
            }
            return envelope;
        }

        let peak = raw.iter().map(|&(_, r)| r).fold(0.0, f64::max);
        let first = raw.iter().position(|&(_, r)| r == peak).unwrap_or(0);
        let last = raw.iter().rposition(|&(_, r)| r == peak).unwrap_or(first);
        for &(z, r) in &raw[..first] {
            envelope.push((z - stroke, r));
        }
        envelope.push((raw[first].0 - stroke, peak));
        envelope.push((raw[last].0 + stroke, peak));
        for &(z, r) in &raw[last + 1..] {
            envelope.push((z + stroke, r));
        }
        envelope
    }
}

#[derive(Default)]
pub(in crate::geometry) struct AxialProfile {
    points: [(f64, f64); 4],
    len: usize,
}

impl AxialProfile {
    fn surface(&self, z: f64, radial: DVec3, axis: DVec3) -> (f64, Vec3) {
        let points = self.as_ref();
        let radius = radial.length();
        let radial = radial
            .try_normalize()
            .unwrap_or_else(|| axis.any_orthonormal_vector());
        let mut best = (points[0].0 - z, -axis);
        let end = z - points[points.len() - 1].0;
        if end > best.0 {
            best = (end, axis);
        }
        for pair in points.windows(2) {
            let [(lo, r0), (hi, r1)] = [pair[0], pair[1]];
            let span = hi - lo;
            let rise = r1 - r0;
            let length = span.hypot(rise);
            let (s, r) = (span / length, rise / length);
            let sd = (radius - r0).mul_add(s, -(z - lo) * r);
            if sd > best.0 {
                best = (sd, radial * s - axis * r);
            }
        }
        (best.0, best.1.as_vec3())
    }

    fn push(&mut self, point: (f64, f64)) {
        // A stroke smaller than the precision of the endpoint can round away.
        if self.as_ref().last().is_none_or(|last| last.0 < point.0) {
            self.points[self.len] = point;
            self.len += 1;
        }
    }
}

impl AsRef<[(f64, f64)]> for AxialProfile {
    fn as_ref(&self) -> &[(f64, f64)] {
        &self.points[..self.len]
    }
}
