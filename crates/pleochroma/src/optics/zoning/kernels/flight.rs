//! Ordered geometric pieces of one ray segment, shared by every optical-depth query.

use super::{ZoneKernel, k64::SoftLine, visit_partition};
use crate::optics::zoning::MAX_ZONES;
use glam::DVec3;

#[cfg(test)]
thread_local! {
    pub static FLIGHT_GEOMETRY_PASSES: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// One nonempty interval of the normalized ray parameter.
#[derive(Clone, Copy)]
pub struct ProfilePanel {
    pub(crate) lo: f64,
    pub(crate) hi: f64,
    /// The one owner of a sharp interval. Soft intervals use blended point weights.
    pub(crate) zone: Option<usize>,
}

/// Geometry prepared once for one segment. Its intervals cover the segment in order.
pub struct SegmentProfile<'a> {
    pub(crate) panels: Vec<ProfilePanel>,
    soft: Option<SoftLine<'a>>,
}

impl ZoneKernel {
    pub(crate) fn segment_profile(&self, from: DVec3, to: DVec3) -> SegmentProfile<'_> {
        #[cfg(test)]
        FLIGHT_GEOMETRY_PASSES.with(|passes| passes.set(passes.get() + 1));
        let (p0, dv) = self.flat.local(from.to_array(), to.to_array());
        if self.flat.softness() > 0.0 && !self.has_mesh {
            let (breakpoints, count) = self.flat.soft_breakpoints(p0, dv);
            let mut panels = Vec::with_capacity(count - 1);
            for pair in breakpoints[..count].windows(2) {
                if pair[1] > pair[0] {
                    panels.push(ProfilePanel {
                        lo: pair[0],
                        hi: pair[1],
                        zone: None,
                    });
                }
            }
            return SegmentProfile {
                panels,
                soft: Some(self.flat.soft_line(p0, dv)),
            };
        }

        let panels = if self.has_mesh {
            self.mesh_profile(p0, dv)
        } else {
            let n = self.meshes.len();
            let spans: [_; MAX_ZONES] = std::array::from_fn(|j| {
                if j < n {
                    self.flat.zone_spans_arr(j, p0, dv)
                } else {
                    Default::default()
                }
            });
            let slices: [&[(f64, f64)]; MAX_ZONES] =
                std::array::from_fn(|j| &spans[j].0[..spans[j].1]);
            sharp_panels(&slices[..n])
        };
        SegmentProfile { panels, soft: None }
    }

    fn mesh_profile(&self, p0: [f64; 3], dv: [f64; 3]) -> Vec<ProfilePanel> {
        let spans = self.sharp_spans(p0, dv);
        let slices: [&[(f64, f64)]; MAX_ZONES] = std::array::from_fn(|j| spans[j].as_slice());
        sharp_panels(&slices[..self.meshes.len()])
    }
}

fn sharp_panels(spans: &[&[(f64, f64)]]) -> Vec<ProfilePanel> {
    let capacity = 1 + 2 * spans.iter().map(|span| span.len()).sum::<usize>();
    let mut panels: Vec<ProfilePanel> = Vec::with_capacity(capacity);
    visit_partition(spans, |lo, hi, zone| {
        let zone = Some(zone);
        if let Some(last) = panels.last_mut()
            && last.zone == zone
        {
            last.hi = hi;
        } else {
            panels.push(ProfilePanel { lo, hi, zone });
        }
    });
    panels
}

impl SegmentProfile<'_> {
    pub(crate) fn weights(&self, t: f64) -> [f64; MAX_ZONES + 1] {
        self.soft
            .as_ref()
            .expect("soft panel has a prepared field")
            .weights(t)
    }
}
