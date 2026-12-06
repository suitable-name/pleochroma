//! Energy compensation for the single-scatter GGX interface (Kulla-Conty style).
//!
//! A rough dielectric that samples one micro-normal per event loses the light the micro-surface
//! shadows or sends to the wrong side of the macro surface. At `α` 0.45 that is 10 to 15 % of the
//! energy, which would darken a rough girdle. The directional albedo `E(α, cosθ, η)` of the whole
//! event (reflection and transmission, with the exact Fresnel term at each micro-normal) is
//! tabulated once and every event is divided by it, so a lossless rough interface keeps its
//! energy. The table is indexed by the roughness, the cosine of the incidence angle and the index
//! ratio `n2 / n1`, which covers both sides of the interface (a ray entering and a ray leaving the
//! stone). Anisotropic lobes use their geometric-mean width.
//!
//! The table is a deterministic stratified quadrature over the visible-normal sampling square,
//! built lazily on first use. The GPU reads the same values from the `dist_func` buffer (see
//! `renderer::env_map_gpu`).

use std::sync::OnceLock;

use glam::Vec3;

use super::{
    ggx::GgxLobe,
    micro::{fresnel_unpolarized, reflect_about, refract_about},
};

/// The roughness nodes of the table.
pub const ALPHA_NODES: [f32; 10] = [0.05, 0.1, 0.2, 0.3, 0.4, 0.45, 0.5, 0.6, 0.8, 1.0];

/// The number of incidence-angle nodes (uniform in the angle, `0` to [`MAX_ANGLE_DEG`]).
const ANGLE_NODES: usize = 16;

/// The grazing end of the angle axis in degrees; beyond it the last node holds.
const MAX_ANGLE_DEG: f32 = 86.0;

/// The number of index-ratio nodes (logarithmic from `1/3` to `3`).
const ETA_NODES: usize = 17;

/// The ratio `3` at the end of the index axis.
const ETA_MAX: f32 = 3.0;

/// The grid of the quadrature per axis of the sampling square.
const QUADRATURE: usize = 40;

/// The lowest albedo a division is allowed to use, capping the boost at 20x.
const MIN_ALBEDO: f32 = 0.05;

#[expect(
    clippy::suboptimal_flops,
    reason = "the WGSL twin and the pinned goldens use this exact arithmetic"
)]
fn node_eta(index: usize) -> f32 {
    let t = index as f32 / (ETA_NODES - 1) as f32;
    ETA_MAX.powf(2.0 * t - 1.0)
}

fn node_angle_rad(index: usize) -> f32 {
    (MAX_ANGLE_DEG * index as f32 / (ANGLE_NODES - 1) as f32).to_radians()
}

/// The directional albedo of one interface event at `alpha`, `cos_i` and `eta_rel`, by quadrature.
///
/// The incidence cosine is `cos_i` and the index ratio `eta_rel = n2 / n1` (`n1 = 1`). The value
/// is the mean over the visible normals of `F G2/G1` for the reflected samples that stay above
/// the surface, plus `(1 − F) G2/G1` for the refracted samples that end below it.
#[must_use]
pub fn albedo_by_quadrature(alpha: f32, cos_i: f32, eta_rel: f32) -> f32 {
    let lobe = GgxLobe::isotropic(alpha);
    let cos_i = cos_i.clamp(1e-3, 1.0);
    let sin_i = cos_i.mul_add(-cos_i, 1.0).max(0.0).sqrt();
    let wi = Vec3::new(sin_i, 0.0, cos_i);
    let g1_i = lobe.g1(wi);
    let mut sum = 0.0f32;
    for a in 0..QUADRATURE {
        for b in 0..QUADRATURE {
            let u1 = (a as f32 + 0.5) / QUADRATURE as f32;
            let u2 = (b as f32 + 0.5) / QUADRATURE as f32;
            let m = lobe.sample_visible(wi, u1, u2);
            let c = wi.dot(m);
            if c <= 0.0 {
                continue;
            }
            let fresnel = fresnel_unpolarized(1.0, eta_rel, c);
            let o = reflect_about(wi, m);
            if o.z > 0.0 {
                sum += fresnel * lobe.g2(wi, o) / g1_i;
            }
            if let Some(o) = refract_about(wi, m, 1.0, eta_rel)
                && o.z < 0.0
            {
                sum += (1.0 - fresnel) * lobe.g2(wi, o) / g1_i;
            }
        }
    }
    sum / (QUADRATURE * QUADRATURE) as f32
}

/// The number of values in [`table_values`]: the GPU reads this many floats from the tail of the
/// `dist_func` buffer (`GROUND_TABLE_WORDS` in `13_surface_ggx.wgsl`).
pub const TABLE_LEN: usize = ALPHA_NODES.len() * ANGLE_NODES * ETA_NODES;

/// The table in the order the WGSL twin indexes it: `((alpha * 16 + angle) * 17 + eta)`.
///
/// Roughness nodes are [`ALPHA_NODES`], angle nodes are uniform from 0 to 86 degrees, and index
/// ratio nodes are logarithmic from 1/3 to 3. Built on first use.
#[must_use]
pub fn table_values() -> &'static [f32] {
    table()
}

fn table() -> &'static [f32] {
    static TABLE: OnceLock<Vec<f32>> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut values = Vec::with_capacity(ALPHA_NODES.len() * ANGLE_NODES * ETA_NODES);
        for alpha in ALPHA_NODES {
            for angle in 0..ANGLE_NODES {
                let cos_i = node_angle_rad(angle).cos();
                for eta in 0..ETA_NODES {
                    values.push(albedo_by_quadrature(alpha, cos_i, node_eta(eta)));
                }
            }
        }
        values
    })
}

/// The bracketing node index and the interpolation weight of `x` on an ascending node list.
fn bracket(nodes: &[f32], x: f32) -> (usize, f32) {
    let last = nodes.len() - 1;
    // A NaN passes both guards below and has no bracket: the first node holds.
    if x.is_nan() || x <= nodes[0] {
        return (0, 0.0);
    }
    if x >= nodes[last] {
        return (last - 1, 1.0);
    }
    let upper = nodes.partition_point(|&node| node <= x).min(last);
    let lower = upper - 1;
    (lower, (x - nodes[lower]) / (nodes[upper] - nodes[lower]))
}

/// The directional albedo of one interface event, by trilinear interpolation of the table.
///
/// The inputs are roughness `alpha`, incidence cosine `cos_i` and index ratio
/// `eta_rel = n2 / n1`. Never below [`MIN_ALBEDO`], so dividing by it stays bounded.
#[must_use]
#[expect(
    clippy::suboptimal_flops,
    clippy::manual_midpoint,
    reason = "the WGSL twin and the pinned goldens use this exact arithmetic"
)]
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the node coordinates are clamped to the table before they are floored"
)]
pub fn ground_albedo(alpha: f32, cos_i: f32, eta_rel: f32) -> f32 {
    let values = table();
    let (a0, ta) = bracket(&ALPHA_NODES, alpha);
    // The angle and index axes are uniform in their own coordinates.
    let angle =
        cos_i.clamp(0.0, 1.0).acos().to_degrees() / MAX_ANGLE_DEG * (ANGLE_NODES - 1) as f32;
    let angle = angle.clamp(0.0, (ANGLE_NODES - 1) as f32);
    let c0 = (angle.floor() as usize).min(ANGLE_NODES - 2);
    let tc = angle - c0 as f32;
    let eta = (eta_rel.max(1e-3).ln() / ETA_MAX.ln() + 1.0) * 0.5 * (ETA_NODES - 1) as f32;
    let eta = eta.clamp(0.0, (ETA_NODES - 1) as f32);
    let e0 = (eta.floor() as usize).min(ETA_NODES - 2);
    let te = eta - e0 as f32;
    let at = |ai: usize, ci: usize, ei: usize| values[(ai * ANGLE_NODES + ci) * ETA_NODES + ei];
    let mut total = 0.0f32;
    for (da, wa) in [(0, 1.0 - ta), (1, ta)] {
        for (dc, wc) in [(0, 1.0 - tc), (1, tc)] {
            for (de, we) in [(0, 1.0 - te), (1, te)] {
                total += wa * wc * we * at(a0 + da, c0 + dc, e0 + de);
            }
        }
    }
    total.max(MIN_ALBEDO)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The table value at node `(alpha, angle, eta)`, floored like [`ground_albedo`].
    fn node(alpha: usize, angle: usize, eta: usize) -> f32 {
        table_values()[(alpha * ANGLE_NODES + angle) * ETA_NODES + eta].max(MIN_ALBEDO)
    }

    /// The cosine of the incidence angle at the fractional angle node `index`.
    fn cos_at_angle_index(index: f32) -> f32 {
        (MAX_ANGLE_DEG * index / (ANGLE_NODES - 1) as f32)
            .to_radians()
            .cos()
    }

    /// The index ratio at the fractional eta node `index`.
    fn eta_at_index(index: f32) -> f32 {
        ETA_MAX.powf(2.0 * index / (ETA_NODES - 1) as f32 - 1.0)
    }

    /// Between nodes the albedo is the trilinear interpolation of the eight surrounding table
    /// values, whose weights are the fractional node coordinates: checked at a point 0.25 of the way
    /// along every axis, against an interpolation written out from the node layout.
    #[test]
    fn off_node_albedo_is_the_trilinear_interpolation_of_the_table() {
        // Roughness 0.225 lies a quarter of the way from the node 0.2 (index 2) to 0.3 (index 3);
        // angle index 3.25 and eta index 8.75 are quarter and three-quarter points of their axes.
        let (alpha, angle_index, eta_index) = (0.225f32, 3.25f32, 8.75f32);
        let got = ground_albedo(
            alpha,
            cos_at_angle_index(angle_index),
            eta_at_index(eta_index),
        );
        let (ta, tc, te) = (0.25f32, 0.25f32, 0.75f32);
        let mut expected = 0.0f32;
        for (da, wa) in [(0, 1.0 - ta), (1, ta)] {
            for (dc, wc) in [(0, 1.0 - tc), (1, tc)] {
                for (de, we) in [(0, 1.0 - te), (1, te)] {
                    expected = (wa * wc * we).mul_add(node(2 + da, 3 + dc, 8 + de), expected);
                }
            }
        }
        assert!(
            (got - expected).abs() < 2e-4,
            "interpolated {got} vs independent {expected}"
        );
    }

    /// The albedo never falls below [`MIN_ALBEDO`] (the 20x cap of the division), and at every node
    /// of the table it is that node's value, floored.
    #[test]
    fn the_albedo_is_floored_at_the_cap_and_exact_at_every_node() {
        const { assert!(MIN_ALBEDO > 0.0) };
        assert!(
            (1.0 / MIN_ALBEDO - 20.0).abs() < 1e-3,
            "the cap is the documented 20x"
        );
        for (a, &alpha) in ALPHA_NODES.iter().enumerate() {
            for c in 0..ANGLE_NODES {
                let cos_i = node_angle_rad(c).cos();
                for e in 0..ETA_NODES {
                    let got = ground_albedo(alpha, cos_i, node_eta(e));
                    assert!(
                        got >= MIN_ALBEDO,
                        "below the floor at ({a}, {c}, {e}): {got}"
                    );
                    assert!(
                        (got - node(a, c, e)).abs() < 1e-4,
                        "node ({a}, {c}, {e}): {got} vs {}",
                        node(a, c, e)
                    );
                }
            }
        }
    }

    /// Beyond the ends of an axis, and for a NaN, the nearest (or first) node holds: roughness
    /// below the first and above the last node, a cosine outside `[0, 1]`, and an index ratio
    /// outside the `[1/3, 3]` of the table.
    #[test]
    fn queries_past_the_table_edges_take_the_nearest_node() {
        let last_alpha = ALPHA_NODES.len() - 1;
        let eta_mid = (ETA_NODES - 1) / 2;
        // The roughness axis, at normal incidence and an index ratio of 1.
        for alpha in [0.0, 0.01, -1.0, f32::NAN] {
            assert_eq!(
                ground_albedo(alpha, 1.0, 1.0),
                node(0, 0, eta_mid),
                "alpha {alpha}"
            );
        }
        for alpha in [1.0, 2.0, 50.0] {
            assert_eq!(
                ground_albedo(alpha, 1.0, 1.0),
                node(last_alpha, 0, eta_mid),
                "alpha {alpha}"
            );
        }
        // The angle axis, at the first roughness node and an index ratio of 1: a cosine above 1
        // is normal incidence, one at or below 0 is the grazing end node.
        for cos_i in [1.0, 1.5, 7.0] {
            assert_eq!(
                ground_albedo(0.05, cos_i, 1.0),
                node(0, 0, eta_mid),
                "cos {cos_i}"
            );
        }
        for cos_i in [0.0, -0.2, -3.0] {
            assert_eq!(
                ground_albedo(0.05, cos_i, 1.0),
                node(0, ANGLE_NODES - 1, eta_mid),
                "cos {cos_i}"
            );
        }
        // The index axis, at the first roughness node and normal incidence.
        for eta in [1.0e-6, 1.0e-3, 0.0, -2.0] {
            assert_eq!(ground_albedo(0.05, 1.0, eta), node(0, 0, 0), "eta {eta}");
        }
        for eta in [3.0, 4.0, 1.0e3] {
            assert_eq!(
                ground_albedo(0.05, 1.0, eta),
                node(0, 0, ETA_NODES - 1),
                "eta {eta}"
            );
        }
    }
}
