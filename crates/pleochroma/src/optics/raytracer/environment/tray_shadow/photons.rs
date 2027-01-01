//! Forward photons carrying the redirected fraction to the tray.
use super::{
    TRAY_SHADOW_BANDS,
    geometry::{StoneFrame, StoneHit},
    lights::LightTable,
    rng::SplitMix64,
    zoned::ZonedAbsorptionMap,
};
use crate::{
    optics::raytracer::MAX_TRACER_BOUNCES,
    renderer::whitted::{
        fresnel::{fresnel_unpolarised_f32, reflect, refract},
        tint::BinnedAbsorption,
    },
};
use glam::Vec3;

/// One spectral photon landing before the ordered bilinear splat.
pub(super) struct Deposit {
    /// Landing x coordinate.
    pub(super) x: f32,
    /// Landing z coordinate.
    pub(super) z: f32,
    /// Spectral band index.
    pub(super) band: u8,
    /// Radiant weight of this landing.
    pub(super) weight: f32,
}
/// Immutable transport inputs shared by photon chunks.
pub(super) struct PhotonCtx<'a> {
    /// Emission sphere and receiving plane.
    pub(super) frame: &'a StoneFrame,
    /// Stone intersection accelerator.
    pub(super) stone: &'a StoneHit<'a>,
    /// Incident-flux distribution.
    pub(super) table: &'a LightTable,
    /// Refractive index at each band centre.
    pub(super) n: [f32; TRAY_SHADOW_BANDS],
    /// Absorption coefficients for the same bands.
    pub(super) absorption: &'a BinnedAbsorption,
    /// The zone-resolved absorption of a zoned material; when set it replaces `absorption`.
    pub(super) zoned: Option<&'a ZonedAbsorptionMap>,
    /// Haze coefficient per model unit, as the scattering code reads it. Every interior segment
    /// of a photon is attenuated by `exp(-sigma_s * length)` in all bands alike.
    pub(super) sigma_s: f32,
    /// Whether the stone has no tools, so an outward ray never re-meets it.
    pub(super) convex: bool,
    /// Maximum internal surface interactions.
    pub(super) max_bounces: u32,
    /// Incident flux per emitted photon.
    pub(super) weight: f32,
}

/// Transmittance averaged over the two absorption bins and optical modes of one band.
fn transmittance_at(abs: &BinnedAbsorption, dir: Vec3, length: f32, band: usize) -> f32 {
    if abs.modes == 0 {
        return 1.0;
    }
    let axial = abs.axial(dir, length);
    let modes = usize::from(abs.modes);
    let mut sum = 0.0;
    for m in 0..modes {
        for bin in [2 * band, 2 * band + 1] {
            let along = abs.p[m][bin] * length;
            let across = abs.q[m][bin] * axial;
            sum += (-(along + across)).exp();
        }
    }
    sum / (2 * modes) as f32
}

#[cfg(test)]
pub(super) fn band_transmittance(
    abs: &BinnedAbsorption,
    dir: Vec3,
    length: f32,
) -> [f32; TRAY_SHADOW_BANDS] {
    std::array::from_fn(|band| transmittance_at(abs, dir, length, band))
}

/// Fresnel branching is sampled at the traced wavelength, so either branch carries unit
/// conditional weight. A refraction failure at the critical angle also reflects.
pub(super) fn interface(dir: Vec3, normal: Vec3, eta: f32, draw: f32) -> (Vec3, bool) {
    if draw >= fresnel_unpolarised_f32(-dir.dot(normal), eta)
        && let Some(transmitted) = refract(dir, normal, eta)
    {
        return (transmitted, false);
    }
    (reflect(dir, normal), true)
}

fn land(
    ctx: &PhotonCtx<'_>,
    point: Vec3,
    dir: Vec3,
    band: usize,
    tau: f32,
    out: &mut Vec<Deposit>,
) {
    if tau <= 0.0 {
        return;
    }
    let Some([x, z]) = ctx.frame.plane_hit(point, dir) else {
        return;
    };
    out.push(Deposit {
        x,
        z,
        band: u8::try_from(band).expect("band is below 20"),
        weight: ctx.weight * tau,
    });
}

pub(super) const PHOTON_CHUNK: u64 = 4_096;

/// Traces incident samples in contiguous 20-photon strata. Each stratum rotates the
/// band order randomly, giving even a partial stratum selection probability 1/20 per band.
pub(super) fn trace_chunk(
    ctx: &PhotonCtx<'_>,
    chunk: u64,
    first: u64,
    count: u64,
    out: &mut Vec<Deposit>,
    mut cancelled: impl FnMut(u64) -> bool,
) -> bool {
    let mut emission_rng = SplitMix64::for_chunk(chunk);
    let mut band_rng = SplitMix64::for_band(chunk);
    let mut rotation = 0;
    for index in 0..count {
        if index % PHOTON_CHUNK == 0 && cancelled(index) {
            return false;
        }
        let band = stratified_band(index, &mut rotation, &mut band_rng);
        if let Some((point, dir, normal)) = incident_sample(ctx, &mut emission_rng) {
            let mut rng = SplitMix64::for_path(chunk, first + index);
            trace_band(
                ctx,
                (point, dir, normal),
                band,
                TRAY_SHADOW_BANDS as f32,
                &mut rng,
                out,
            );
        }
    }
    true
}

pub(super) fn stratified_band(index: u64, rotation: &mut usize, rng: &mut SplitMix64) -> usize {
    let count = u64::try_from(TRAY_SHADOW_BANDS).expect("band count fits u64");
    let slot = usize::try_from(index % count).expect("band index fits usize");
    if slot == 0 {
        let limit = u64::MAX - u64::MAX % count;
        let mut draw = rng.next_u64();
        while draw >= limit {
            draw = rng.next_u64();
        }
        *rotation = usize::try_from(draw % count).expect("band index fits usize");
    }
    (slot + *rotation) % TRAY_SHADOW_BANDS
}

/// Deterministic reference sampling all wavelengths at each incident point and direction.
#[cfg(test)]
pub(super) fn trace_all_bands(ctx: &PhotonCtx<'_>, seed: u64, count: u64, out: &mut Vec<Deposit>) {
    let mut emission_rng = SplitMix64::for_chunk(seed);
    for photon in 0..count {
        if let Some(incident) = incident_sample(ctx, &mut emission_rng) {
            for band in 0..TRAY_SHADOW_BANDS {
                let mut rng =
                    SplitMix64::for_path(seed, photon * TRAY_SHADOW_BANDS as u64 + band as u64);
                trace_band(ctx, incident, band, 1.0, &mut rng, out);
            }
        }
    }
}

fn incident_sample(ctx: &PhotonCtx<'_>, rng: &mut SplitMix64) -> Option<(Vec3, Vec3, Vec3)> {
    let omega = ctx.table.sample(rng.next_f64(), rng);
    let (a, b) = omega.any_orthonormal_pair();
    let r = ctx.frame.sphere_radius * rng.next_f32().sqrt();
    let phi = std::f32::consts::TAU * rng.next_f32();
    let (sin_phi, cos_phi) = phi.sin_cos();
    let origin = ctx.frame.sphere_center
        + r * (a * cos_phi + b * sin_phi)
        + 2.0 * ctx.frame.sphere_radius * omega;
    let dir = -omega;
    ctx.stone
        .first_hit(origin, dir)
        .map(|(_, pos, normal)| (pos, dir, normal))
}

pub(super) fn trace_band(
    ctx: &PhotonCtx<'_>,
    (mut pos, incident, normal): (Vec3, Vec3, Vec3),
    band: usize,
    band_weight: f32,
    rng: &mut SplitMix64,
    out: &mut Vec<Deposit>,
) {
    let n = ctx.n[band];
    let (mut dir, reflected) = interface(incident, normal, 1.0 / n, rng.next_f32());
    let mut inside = !reflected;
    let mut tau = 1.0;
    for bounce in 0..=ctx.max_bounces.min(MAX_TRACER_BOUNCES) {
        if !inside && ctx.convex {
            land(ctx, pos, dir, band, tau * band_weight, out);
            break;
        }
        let start = if bounce == 0 && inside {
            pos
        } else {
            pos + dir * ctx.frame.lift
        };
        let Some((_, hit, normal, entering)) = ctx.stone.next_boundary(start, dir) else {
            if !inside {
                land(ctx, pos, dir, band, tau * band_weight, out);
            }
            break;
        };
        if bounce == ctx.max_bounces.min(MAX_TRACER_BOUNCES) {
            break;
        }
        // An entry hit can follow another entry across a thin gap hidden by the ray's
        // self-hit floor. The side of the actual boundary determines the medium we crossed.
        if !entering {
            let length = pos.distance(hit);
            let attenuation = ctx.zoned.map_or_else(
                || transmittance_at(ctx.absorption, dir, length, band),
                |zoned| zoned.transmittance_at(pos, hit, dir, length, band),
            );
            tau *= attenuation * (-ctx.sigma_s * length).exp();
        }
        let (facing, eta) = if entering {
            (normal, 1.0 / n)
        } else {
            (-normal, n)
        };
        let (outgoing, reflected) = interface(dir, facing, eta, rng.next_f32());
        inside = entering != reflected;
        dir = outgoing;
        pos = hit;
        if inside && bounce >= 7 {
            let q = tau.min(1.0);
            if rng.next_f32() >= q {
                break;
            }
            tau /= q;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The precompute's optical depth is the plain `p * length + q * axial` (two
    /// roundings), never a fused `mul_add`: the transmittance matches the two-step reference bit
    /// for bit, and the inputs are chosen so that a fused depth would give other bits.
    #[test]
    fn the_band_transmittance_uses_plain_multiply_add_arithmetic() {
        let mut absorption = BinnedAbsorption::NONE;
        absorption.modes = 2;
        for (mode, row) in absorption.p.iter_mut().enumerate() {
            for (bin, value) in row.iter_mut().enumerate() {
                *value = (1137 + 371 * bin + 290 * mode) as f32 * 1e-5;
            }
        }
        for (mode, row) in absorption.q.iter_mut().enumerate() {
            for (bin, value) in row.iter_mut().enumerate() {
                *value = (713 + 193 * bin + 70 * (2 - mode)) as f32 * 1e-5;
            }
        }
        let mut fused_differs = 0;
        for step in 0..64_usize {
            let length = (1730 + 917 * step) as f32 * 1e-4;
            let dir = Vec3::new(0.3, (8000 + step) as f32 * 1e-4, 0.2).normalize();
            let axial = absorption.axial(dir, length);
            let got = band_transmittance(&absorption, dir, length);
            for (b, &value) in got.iter().enumerate() {
                let mut plain = 0.0_f32;
                let mut fused = 0.0_f32;
                for m in 0..2 {
                    for bin in [2 * b, 2 * b + 1] {
                        let along = absorption.p[m][bin] * length;
                        let across = absorption.q[m][bin] * axial;
                        plain += (-(along + across)).exp();
                        fused += (-absorption.p[m][bin].mul_add(length, across)).exp();
                    }
                }
                assert_eq!(
                    value.to_bits(),
                    (plain / 4.0).to_bits(),
                    "step {step} band {b}"
                );
                fused_differs += usize::from(fused.to_bits() != plain.to_bits());
            }
        }
        assert!(
            fused_differs > 0,
            "the inputs must tell a fused depth from a plain one"
        );
    }

    #[test]
    fn matched_indices_transmit_and_true_tir_reflects_at_every_draw() {
        let dir = Vec3::new(1.0, -0.1, 0.0).normalize();
        for draw in [0.0, 0.5, 1.0 - f32::EPSILON] {
            let (transmitted, reflected) = interface(dir, Vec3::Y, 1.0, draw);
            assert!(!reflected);
            assert!((transmitted - dir).length() < 1e-6);
            let (outgoing, reflected) = interface(dir, Vec3::Y, 1.5, draw);
            assert!(reflected);
            assert!((outgoing - Vec3::new(dir.x, -dir.y, dir.z)).length() < 1e-6);
        }
    }
}
