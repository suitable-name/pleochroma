//! Free flight from one prepared segment and one continuous extinction field.

use super::{NUM_CHANNELS, ZONE_SLOTS, ZoneAlphas};
use crate::{
    cast::f64_to_f32,
    optics::zoning::{ProfilePanel, SegmentProfile},
};

#[cfg(test)]
mod tests;

type Mass = [f64; ZONE_SLOTS];

/// A flight and all companion-channel depths and local rates at the same physical point.
#[derive(Clone, Copy)]
pub(in crate::optics::raytracer) struct FlightSample {
    pub(in crate::optics::raytracer) t_model: f32,
    pub(in crate::optics::raytracer) depths: [f64; NUM_CHANNELS],
    pub(in crate::optics::raytracer) local_rate: [f64; NUM_CHANNELS],
}

impl FlightSample {
    pub(in crate::optics::raytracer) fn event_weight(
        &self,
        hero: usize,
        k: usize,
        sigma_s: f64,
    ) -> f32 {
        if sigma_s == 0.0 || self.local_rate[hero] == 0.0 {
            return 0.0;
        }
        let log_ratio =
            sigma_s.ln() - self.local_rate[hero].ln() + self.depths[hero] - self.depths[k];
        f64_to_f32(log_ratio.exp())
    }

    pub(in crate::optics::raytracer) fn event_pdf(&self, k: usize) -> f32 {
        f64_to_f32(self.local_rate[k] * (-self.depths[k]).exp())
    }
}

/// Apply survival likelihood ratios with the exponent difference, before converting
/// either probability to f32. Clear companions remain correct at large hero depths.
pub(in crate::optics::raytracer) fn survival_weights(
    depths: [f64; NUM_CHANNELS],
    hero: usize,
    k: usize,
) -> (f32, f32) {
    (
        f64_to_f32((depths[hero] - depths[k]).exp()),
        f64_to_f32((-depths[k]).exp()),
    )
}

pub(in crate::optics::raytracer) struct SegmentExtinction<'a> {
    profile: SegmentProfile<'a>,
    rates: [[f64; NUM_CHANNELS]; ZONE_SLOTS],
    /// Cumulative optical depth at each panel boundary, with an initial zero row.
    prefix: Vec<[f64; NUM_CHANNELS]>,
    length_mm: f64,
    length_model: f64,
}

impl<'a> SegmentExtinction<'a> {
    pub(super) fn new(
        profile: SegmentProfile<'a>,
        length_model: f32,
        scale: f32,
        alphas: &ZoneAlphas,
        sigma: &[f64; NUM_CHANNELS],
    ) -> Self {
        let rates = alphas.map(|zone| std::array::from_fn(|k| f64::from(zone[k]) + sigma[k]));
        let length_model = f64::from(length_model);
        let mut segment = Self {
            prefix: Vec::with_capacity(profile.panels.len() + 1),
            profile,
            rates,
            length_model,
            length_mm: length_model * f64::from(scale),
        };
        let mut depth = [0.0; NUM_CHANNELS];
        segment.prefix.push(depth);
        for &panel in &segment.profile.panels {
            depth = segment.add_depth(panel, panel.hi, depth);
            segment.prefix.push(depth);
        }
        segment
    }

    pub(in crate::optics::raytracer) fn full_depths(&self) -> [f64; NUM_CHANNELS] {
        self.prefix.last().copied().unwrap_or([0.0; NUM_CHANNELS])
    }

    pub(in crate::optics::raytracer) fn depths_at(&self, t_model: f32) -> [f32; NUM_CHANNELS] {
        if t_model <= 0.0 {
            return [0.0; NUM_CHANNELS];
        }
        let fraction = (f64::from(t_model) / self.length_model).min(1.0);
        let index = self
            .profile
            .panels
            .partition_point(|panel| panel.hi <= fraction);
        self.profile.panels.get(index).map_or_else(
            || self.full_depths().map(f64_to_f32),
            |&panel| {
                self.add_depth(panel, fraction, self.prefix[index])
                    .map(f64_to_f32)
            },
        )
    }

    pub(in crate::optics::raytracer) fn invert(
        &self,
        hero: usize,
        target: f32,
    ) -> Option<FlightSample> {
        let target = f64::from(target);
        // Right ownership at a known depth is intentional. Equal prefix rows are
        // zero-rate plateaus and carry no sampling mass.
        let index = self
            .prefix
            .partition_point(|row| row[hero] <= target)
            .checked_sub(1)?;
        let panel = *self.profile.panels.get(index)?;
        let start = self.prefix[index];
        let (f, depths, local_rate) = panel.zone.map_or_else(
            || {
                let f = self.invert_soft(panel, hero, target - start[hero]);
                let weights = self.weighted(self.profile.weights(f));
                (f, self.add_depth(panel, f, start), weights)
            },
            |zone| {
                let per_fraction = self.rates[zone][hero] * self.length_mm;
                let offset =
                    ((target - start[hero]) / per_fraction).clamp(0.0, panel.hi - panel.lo);
                let depths = std::array::from_fn(|k| {
                    (self.rates[zone][k] * offset).mul_add(self.length_mm, start[k])
                });
                (panel.lo + offset, depths, self.rates[zone])
            },
        );
        Some(FlightSample {
            t_model: f64_to_f32(f * self.length_model),
            depths,
            local_rate,
        })
    }

    fn invert_soft(&self, panel: ProfilePanel, hero: usize, target: f64) -> f64 {
        let (mut lo, mut hi) = (panel.lo, panel.hi);
        for _ in 0..48 {
            let mid = f64::midpoint(lo, hi);
            let mass = integrate(&self.profile, panel.lo, mid);
            let depth: f64 = mass
                .iter()
                .zip(&self.rates)
                .map(|(weight, rates)| weight * rates[hero] * self.length_mm)
                .sum();
            if depth <= target {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        f64::midpoint(lo, hi)
    }

    fn add_depth(
        &self,
        panel: ProfilePanel,
        to: f64,
        start: [f64; NUM_CHANNELS],
    ) -> [f64; NUM_CHANNELS] {
        let depth = panel.zone.map_or_else(
            || self.weighted(integrate(&self.profile, panel.lo, to)),
            |zone| self.rates[zone].map(|rate| rate * (to - panel.lo)),
        );
        std::array::from_fn(|k| depth[k].mul_add(self.length_mm, start[k]))
    }

    fn weighted(&self, weights: Mass) -> [f64; NUM_CHANNELS] {
        std::array::from_fn(|k| {
            weights
                .iter()
                .zip(&self.rates)
                .map(|(weight, rates)| weight * rates[k])
                .sum()
        })
    }

    #[cfg(test)]
    pub(super) const fn storage_bytes(&self) -> [usize; 2] {
        let panel = std::mem::size_of::<ProfilePanel>();
        let prefix = std::mem::size_of::<[f64; NUM_CHANNELS]>();
        [
            self.profile.panels.len() * panel + self.prefix.len() * prefix,
            self.profile.panels.capacity() * panel + self.prefix.capacity() * prefix,
        ]
    }
}

fn integrate(profile: &SegmentProfile<'_>, lo: f64, hi: f64) -> Mass {
    if hi <= lo {
        return [0.0; ZONE_SLOTS];
    }
    SoftPanel {
        lo,
        hi,
        a: profile.weights(lo),
        mid: profile.weights(f64::midpoint(lo, hi)),
        b: profile.weights(hi),
    }
    .integrate(profile, 0)
}

/// Positive composite Simpson mass. The two-half estimate is compared with the
/// whole panel in each zone; subdivision carries endpoint values forward.
struct SoftPanel {
    lo: f64,
    hi: f64,
    a: Mass,
    mid: Mass,
    b: Mass,
}

impl SoftPanel {
    fn simpson(&self) -> Mass {
        let h = (self.hi - self.lo) / 6.0;
        // The WGSL twin (`zoned_simpson`) rounds the product and the sums separately.
        std::array::from_fn(|k| {
            let four_mid = 4.0 * self.mid[k];
            h * (self.a[k] + four_mid + self.b[k])
        })
    }

    fn integrate(self, profile: &SegmentProfile<'_>, level: u32) -> Mass {
        let middle = f64::midpoint(self.lo, self.hi);
        let left = Self {
            lo: self.lo,
            hi: middle,
            a: self.a,
            mid: profile.weights(f64::midpoint(self.lo, middle)),
            b: self.mid,
        };
        let right = Self {
            lo: middle,
            hi: self.hi,
            a: self.mid,
            mid: profile.weights(f64::midpoint(middle, self.hi)),
            b: self.b,
        };
        let coarse = self.simpson();
        let (l, r) = (left.simpson(), right.simpson());
        let fine: Mass = std::array::from_fn(|k| l[k] + r[k]);
        // Relative mass control is also relative depth control for nonnegative
        // rates. A small absolute monitor covers rounding near an exactly clear
        // channel. Even the whole mass at the depth bound is <= 2^-30.
        // Separate roundings, as in the WGSL twin (`zoned_panel_mass`).
        if level == 30
            || (0..ZONE_SLOTS).all(|k| {
                let relative = 2e-8 * fine[k];
                let absolute = 2e-14 * (self.hi - self.lo);
                (fine[k] - coarse[k]).abs() <= relative + absolute
            })
        {
            return fine;
        }
        let (l, r) = (
            left.integrate(profile, level + 1),
            right.integrate(profile, level + 1),
        );
        std::array::from_fn(|k| l[k] + r[k])
    }
}
