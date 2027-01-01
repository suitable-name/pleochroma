//! The conditioning of the zone-kernel twin test (`zoned_tests`): a segment that grazes a prism
//! side amplifies the one-ulp difference of the side-plane numerator, and a soft boundary sums up
//! to `soft_sum_nodes` shares whose rounding depends on where the pieces are cut. The tolerance
//! of the twin test grows with both, up to `GRAZING_FACTOR_CAP`. Nothing here needs a device.

use super::zoned_tests::{fixture_seed, kernel_segments};
use crate::{
    optics::zoning::{ExportedKernel, ExportedZone, K_PRISM, SPAN_CAP, ZoneKernelF32},
    renderer::{
        buffers::{GPU_SOFT_SUBDIV, ZONE_GAUSS_POINTS},
        gpu::zoned_cases::{ZonedImageCase, kernel_branch_fixtures},
    },
};
use glam::Vec3;

/// The largest conditioning factor (grazing plus soft sum) the twin tolerance may use: the
/// tolerance never exceeds 16 x 4 ulp of the segment.
pub(super) const GRAZING_FACTOR_CAP: f32 = 16.0;

/// One conditioned unit of a segment: `f32::EPSILON` times its length times the conditioning
/// factor (`grazing_factor` plus `soft_sum_factor`), capped at `GRAZING_FACTOR_CAP`. Never zero,
/// so a division by it is defined.
fn twin_unit(from: [f32; 3], to: [f32; 3], factor: f32) -> f32 {
    let len = (Vec3::from_array(to) - Vec3::from_array(from)).length();
    f32::EPSILON * len * factor.min(GRAZING_FACTOR_CAP)
}

/// The GPU-versus-k32 difference of one segment in conditioned ulp (see `twin_unit`).
pub(super) fn twin_conditioned_ulp(
    (from, to): ([f32; 3], [f32; 3]),
    got: f32,
    want: f32,
    factor: f32,
) -> f32 {
    (got - want).abs() / twin_unit(from, to, factor).max(f32::MIN_POSITIVE)
}

/// The verdict of the zone-kernel twin test for one segment and zone: `None` when the GPU length
/// `got` is within `ulps` conditioned ulp of the k32 length `want`, else the failure message.
/// The bound is `ulps * f32::EPSILON * len * min(factor, GRAZING_FACTOR_CAP)`: a segment whose
/// raw factor is above the cap is judged under the capped bound, never skipped. A non-finite
/// difference fails. `site` is the fixture label, the segment index and the zone.
pub(super) fn twin_difference_failure(
    (label, index, zone): (&str, usize, usize),
    (from, to): ([f32; 3], [f32; 3]),
    (got, want): (f32, f32),
    factor: f32,
    ulps: f32,
) -> Option<String> {
    let diff = (got - want).abs();
    if diff.is_finite() && diff <= ulps * twin_unit(from, to, factor) {
        return None;
    }
    let capped = if factor > GRAZING_FACTOR_CAP {
        format!(
            "; conditioning factor {factor:.3} is above the cap {GRAZING_FACTOR_CAP}: the bound was capped"
        )
    } else {
        String::new()
    };
    let ulp = twin_conditioned_ulp((from, to), got, want, factor);
    Some(format!(
        "{label}: segment {index}, zone {zone} of {from:?} -> {to:?}: GPU {got} vs k32 {want} \
         differ by {ulp} conditioned ulp of the segment (limit {ulps}); raw conditioning \
         factor {factor:.3}{capped}; a twin bug shows large ulp at a factor near 1, a grazing \
         prism segment or a long soft sum only at a large factor"
    ))
}

fn dot3(lhs: [f32; 3], rhs: [f32; 3]) -> f32 {
    let along_x = lhs[0] * rhs[0];
    let along_y = lhs[1] * rhs[1];
    let along_z = lhs[2] * rhs[2];
    along_x + along_y + along_z
}

fn dot2(a: [f32; 2], b: [f32; 2]) -> f32 {
    let x = a[0] * b[0];
    let y = a[1] * b[1];
    x + y
}

/// The segment in the zone frame (start point, `to - from`), the way the kernel localises it.
fn localise(export: &ExportedKernel, from: [f32; 3], to: [f32; 3]) -> ([f32; 3], [f32; 3]) {
    let point = |p: [f32; 3]| {
        let r = [
            p[0] - export.origin[0],
            p[1] - export.origin[1],
            p[2] - export.origin[2],
        ];
        [
            dot3(export.rows[0], r),
            dot3(export.rows[1], r),
            dot3(export.rows[2], r),
        ]
    };
    let a = point(from);
    let b = point(to);
    (a, [b[0] - a[0], b[1] - a[1], b[2] - a[2]])
}

/// The segment's 2-D position about the zone axis, `(q0, qd)` (the kernel's `q_of`).
fn plane_position(zone: &ExportedZone, p0: [f32; 3], dv: [f32; 3]) -> ([f32; 2], [f32; 2]) {
    let r0 = [p0[0] - zone.p[0], p0[1] - zone.p[1], p0[2] - zone.p[2]];
    (
        [dot3(r0, zone.u), dot3(r0, zone.v)],
        [dot3(dv, zone.u), dot3(dv, zone.v)],
    )
}

/// How much one rounding difference of `r - side . q0` grows in a cut point of the segment
/// (which is divided by `|side . qd|`): the largest `max(|r|, |c q0.x|, |s q0.y|) / |side . qd|`
/// over the prism sides and the two radii (outer, and inner when positive) the segment crosses
/// strictly inside `0 < t < 1`, and at least 1. Fixtures without a prism give 1. The radii are
/// the zone's own `r_in` and `r_out`; the soft boundary offsets move the cuts by the softness
/// only and are not part of the measure. The value is the raw measure; the twin test bounds the
/// tolerance by `min(factor, GRAZING_FACTOR_CAP)` (see `twin_difference_failure`).
pub(super) fn grazing_factor(export: &ExportedKernel, from: [f32; 3], to: [f32; 3]) -> f32 {
    let (p0, dv) = localise(export, from, to);
    let mut factor = 1.0f32;
    for zone in export
        .zones
        .iter()
        .take(export.count)
        .filter(|zone| zone.kind == K_PRISM)
    {
        let (q0, qd) = plane_position(zone, p0, dv);
        let sides = usize::try_from(zone.n_sides).expect("a side count is small");
        let radii = [Some(zone.x[1]), (zone.x[0] > 0.0).then_some(zone.x[0])];
        for side in &zone.sides[..sides] {
            let m0 = dot2(*side, q0);
            let b = dot2(*side, qd);
            if b.abs() <= 0.0 {
                continue;
            }
            let cx = side[0] * q0[0];
            let sy = side[1] * q0[1];
            for r in radii.into_iter().flatten() {
                let t = (r - m0) / b;
                if t > 0.0 && t < 1.0 {
                    let kappa = r.abs().max(cx.abs()).max(sy.abs()) / b.abs();
                    factor = factor.max(kappa);
                }
            }
        }
    }
    factor
}

/// The most quadrature nodes the soft kernel adds into one zone's fraction for one segment of a
/// kernel with `count` shaped zones: the Gauss-Legendre points, times the parts of a banded
/// piece, times the most pieces the breakpoint table holds (both ends, and per zone two spans
/// at each of the two band levels plus one kink).
pub(super) fn soft_sum_nodes(count: usize) -> u16 {
    let pieces = 1 + count * (2 * SPAN_CAP * 2 + 1);
    let parts = usize::try_from(GPU_SOFT_SUBDIV).expect("a small count");
    u16::try_from(ZONE_GAUSS_POINTS * parts * pieces).expect("at most 4736 nodes")
}

/// How much the rounding of the soft quadrature sum adds to the conditioning factor of one
/// zone's length. Every add of a share into the zone's fraction rounds by at most half an ulp
/// of that fraction, so two kernels that cut the segment into different pieces differ by at
/// most `nodes * f32::EPSILON * zone_length`; this is that bound in units of `ulps` ulp of the
/// segment. Zero for a sharp kernel, and small for a zone that holds little of the segment.
pub(super) fn soft_sum_factor(
    export: &ExportedKernel,
    zone_length: f32,
    len: f32,
    ulps: f32,
) -> f32 {
    if export.softness > 0.0 && len > 0.0 {
        f32::from(soft_sum_nodes(export.count)) * zone_length / (ulps * len)
    } else {
        0.0
    }
}

/// The cut point `t` of the segment with one prism side plane at apothem `radius` (the kernel's
/// `ge0(r - side . q0, -(side . qd))`), with the numerator and `side . qd` evaluated as k32 does
/// (`fused` false) or the way the GPU driver evaluated them (`fused` true: the numerator
/// reassociated and fused, `side . qd` fused on its second product).
fn side_cut(side: [f32; 2], radius: f32, q0: [f32; 2], qd: [f32; 2], fused: bool) -> f32 {
    let [c, s] = side;
    let (a, md) = if fused {
        (
            (-c).mul_add(q0[0], (-s).mul_add(q0[1], radius)),
            s.mul_add(qd[1], c * qd[0]),
        )
    } else {
        let (px, py) = (c * q0[0], s * q0[1]);
        let (mx, my) = (c * qd[0], s * qd[1]);
        (radius - (px + py), mx + my)
    };
    let b = -md;
    -a / b
}

/// The base-zone length of a segment that enters the outer prism through the side `enter` and
/// leaves it through the side `leave`, without reaching the inner prism: the sharp kernel's two
/// base pieces `[0, lo]` and `[hi, 1]`, added in that order, times the segment length. `fused`
/// selects the evaluation of the two cuts (see [`side_cut`]) and of the length (plain dot as
/// k32, or a fused dot as the GPU driver).
fn base_length(
    (enter, leave): ([f32; 2], [f32; 2]),
    radius: f32,
    (q0, qd): ([f32; 2], [f32; 2]),
    dv: [f32; 3],
    fused: bool,
) -> f32 {
    let len_sq = if fused {
        dv[2].mul_add(dv[2], dv[1].mul_add(dv[1], dv[0] * dv[0]))
    } else {
        dot3(dv, dv)
    };
    // `ge0` with a positive `-(side . qd)` keeps `[t, 1]`, with a negative one `[0, t]`.
    let lo = side_cut(enter, radius, q0, qd, fused).max(0.0);
    let hi = side_cut(leave, radius, q0, qd, fused).min(1.0);
    let before = lo - 0.0;
    let after = 1.0 - hi;
    (before + after) * len_sq.sqrt()
}

/// Dichroic rim 5.19 ulp: segment 141 of the `DichroicRim` fixture grazes prism side 1
/// (`side . qd` is 0.04 of the segment length). The k32 and the GPU evaluations of the same cut
/// differ by 1.5 eps in the numerator, which the division by `|side . qd|` turns into more than
/// 4 ulp of the segment: the flat bound cannot hold, the conditioned one does.
///
/// The `q0`, `qd`, side normal and radius below are the values of that segment from the
/// diagnosis replay (`q0` (-3.1358423, -1.4926064), `qd` (2.890617, 4.299762), side 1
/// (-0.79777676, 0.6029529), `r_out` 1.8); the segment itself is rebuilt from the twin test's
/// generator, so the fixture and the numbers must agree.
#[test]
fn a_grazing_prism_side_amplifies_one_numerator_ulp() {
    let index = ZonedImageCase::ALL
        .iter()
        .position(|case| *case == ZonedImageCase::DichroicRim)
        .expect("the dichroic rim is an image case");
    let segments = kernel_segments(fixture_seed(index));
    let segment = &segments[141];
    let from = [segment.from[0], segment.from[1], segment.from[2]];
    let to = [segment.to[0], segment.to[1], segment.to[2]];
    let zoning = ZonedImageCase::DichroicRim.zoning();
    let kernel = ZoneKernelF32::new(&zoning).expect("the fixture has no mesh shell");
    let export = kernel.export();
    let zone = export
        .zones
        .iter()
        .take(export.count)
        .find(|zone| zone.kind == K_PRISM)
        .expect("the dichroic rim is a prism tube");
    let (p0, dv) = localise(&export, from, to);
    let (q0, qd) = plane_position(zone, p0, dv);
    let side = zone.sides[1];
    let radius = zone.x[1];

    // The fixture is the one the numbers above were taken from.
    for (got, want) in [
        (q0[0], -3.135_842_3_f32),
        (q0[1], -1.492_606_4),
        (qd[0], 2.890_617),
        (qd[1], 4.299_762),
        (side[0], -0.797_776_76),
        (side[1], 0.602_952_9),
        (radius, 1.8),
    ] {
        assert!((got - want).abs() <= 1e-5, "{got} vs {want}");
    }

    // The segment enters the outer prism through side 2 and leaves it through the grazed side 1;
    // side 0 and the inner prism do not cut it.
    let cuts = (zone.sides[2], side);
    let plain = base_length(cuts, radius, (q0, qd), dv, false);
    let gpu = base_length(cuts, radius, (q0, qd), dv, true);
    // The model is the kernel's own result for the plain evaluation.
    assert_eq!(
        plain.to_bits(),
        kernel.lengths(from.into(), to.into())[0].to_bits()
    );
    assert_eq!(plain.to_bits(), 2.485_708_5_f32.to_bits());
    assert_eq!(gpu.to_bits(), 2.485_713_2_f32.to_bits());

    let len = dot3(dv, dv).sqrt();
    let unit = f32::EPSILON * len;
    let diff = (gpu - plain).abs();
    assert!(diff > 4.0 * unit, "{} ulp of the segment", diff / unit);
    let factor = grazing_factor(&export, from, to);
    assert!((8.0..9.0).contains(&factor), "grazing factor {factor}");
    assert!(
        diff <= 4.0 * unit * factor,
        "{} conditioned ulp",
        diff / (unit * factor)
    );
}

/// The kernel's signed depth into a prism tube at the plane position `q` (`depth_with`).
fn prism_depth(zone: &ExportedZone, q: [f32; 2]) -> f32 {
    let sides = usize::try_from(zone.n_sides).expect("a side count is small");
    let mut gauge = -f32::MAX;
    for side in &zone.sides[..sides] {
        let m = dot2(*side, q);
        if m > gauge {
            gauge = m;
        }
    }
    let outer = zone.x[1] - gauge;
    if zone.x[0] > 0.0 {
        outer.min(gauge - zone.x[0])
    } else {
        outer
    }
}

/// The kernel's `smoothstep_weight`.
fn smoothstep_weight(sd: f32, inv_width: f32) -> f32 {
    let scaled = sd.clamp(-1.0e6, 1.0e6) * inv_width;
    let x = (scaled + 0.5).clamp(0.0, 1.0);
    let slope = 2.0 * x;
    x * x * (3.0 - slope)
}

/// The base-zone length of a segment of a one-prism soft kernel whose only breakpoint is `cut`,
/// summed the way k32 sums it (pieces `[0, cut]` and `[cut, 1]`, a banded piece in
/// `GPU_SOFT_SUBDIV` parts, eight Gauss-Legendre nodes each), and the same f32 shares summed in
/// f64: the sum without its rounding.
fn soft_base_length(
    zone: &ExportedZone,
    softness: f32,
    (q0, qd): ([f32; 2], [f32; 2]),
    cut: f32,
    len: f32,
) -> (f32, f64) {
    let half = 0.5 * softness;
    let inv_width = 1.0 / softness;
    let depth_at = |t: f32| {
        let (moved_x, moved_y) = (t * qd[0], t * qd[1]);
        prism_depth(zone, [q0[0] + moved_x, q0[1] + moved_y])
    };
    let subdiv = u16::try_from(GPU_SOFT_SUBDIV).expect("a small count");
    let mut acc = 0.0f32;
    let mut exact = 0.0f64;
    for (lo, hi) in [(0.0f32, cut), (cut, 1.0)] {
        let mid = f32::midpoint(lo, hi);
        let parts = if depth_at(mid).abs() < half {
            subdiv
        } else {
            1
        };
        let h = (hi - lo) / f32::from(parts);
        let half_h = 0.5 * h;
        for part in 0..parts {
            let part_offset = h * f32::from(part);
            let centre = lo + part_offset + half_h;
            for (node, weight) in ZoneKernelF32::GAUSS_NODES
                .iter()
                .zip(ZoneKernelF32::GAUSS_WEIGHTS)
            {
                let offset = half_h * node;
                let t = centre + offset;
                let wgt = half_h * weight;
                let rest = (1.0 - smoothstep_weight(depth_at(t), inv_width)).max(0.0);
                let share = wgt * rest;
                acc += share;
                exact += f64::from(share);
            }
        }
    }
    (acc * len, exact * f64::from(len))
}

/// Soft six-sided prism tube, 6.36 ulp: segment 184 runs nearly along the prism axis and enters
/// the outer band through side 2 at a grazing angle. The k32 and the GPU evaluations of that
/// cut differ by 14 ulp of the segment. The integral is the same to 0.2 ulp (the weight is flat
/// at the band edge), but the 128 shares of the banded piece are added to a fraction near 1,
/// and their rounding differs by more than 4 ulp of the segment: the flat bound cannot hold,
/// the bound with the soft sum factor does.
///
/// The `q0`, `qd` and side normal below are the values of that segment from the diagnosis
/// replay; the segment itself is rebuilt from the twin test's generator.
#[test]
fn a_moved_soft_breakpoint_changes_the_rounding_of_the_quadrature_sum() {
    let fixtures = kernel_branch_fixtures();
    let at = fixtures
        .iter()
        .position(|fixture| fixture.label == "soft six-sided prism tube")
        .expect("the soft six-sided prism tube is a branch fixture");
    let segments = kernel_segments(fixture_seed(ZonedImageCase::ALL.len() + at));
    let segment = &segments[184];
    let from = [segment.from[0], segment.from[1], segment.from[2]];
    let to = [segment.to[0], segment.to[1], segment.to[2]];
    let kernel = ZoneKernelF32::new(&fixtures[at].zoning).expect("the fixture has no mesh shell");
    let export = kernel.export();
    let zone = &export.zones[0];
    let (p0, dv) = localise(&export, from, to);
    let (q0, qd) = plane_position(zone, p0, dv);
    let side = zone.sides[2];

    // The fixture is the one the numbers above were taken from.
    for (got, want) in [
        (q0[0], -1.728_386_9_f32),
        (q0[1], 1.365_734_3),
        (qd[0], 0.469_316_84),
        (qd[1], 0.319_948_43),
        (side[0], -0.662_086_07),
        (side[1], 0.749_427_8),
        (export.softness, 0.8),
    ] {
        assert!((got - want).abs() <= 1e-5, "{got} vs {want}");
    }

    // The only breakpoint: side 2 at the outer band edge, apothem `r_out + softness / 2`.
    // Halving is exact, so the fused form rounds like the kernel's sum.
    let radius = 0.5f32.mul_add(export.softness, zone.x[1]);
    let cut_plain = side_cut(side, radius, q0, qd, false);
    let cut_gpu = side_cut(side, radius, q0, qd, true);
    assert_eq!(cut_plain.to_bits(), 0.956_448_2_f32.to_bits());
    assert_eq!(cut_gpu.to_bits(), 0.956_449_87_f32.to_bits());

    let len = dot3(dv, dv).sqrt();
    let len_gpu = dv[2]
        .mul_add(dv[2], dv[1].mul_add(dv[1], dv[0] * dv[0]))
        .sqrt();
    let position = (q0, qd);
    let (plain, plain_exact) = soft_base_length(zone, export.softness, position, cut_plain, len);
    let (gpu, gpu_exact) = soft_base_length(zone, export.softness, position, cut_gpu, len_gpu);
    // The model is the kernel's own result for the plain evaluation.
    let lengths = kernel.lengths(from.into(), to.into());
    assert_eq!(plain.to_bits(), lengths[0].to_bits());
    assert_eq!(plain.to_bits(), 3.146_428_3_f32.to_bits());
    assert_eq!(gpu.to_bits(), 3.146_430_7_f32.to_bits());

    // The integral is the same; the difference is the rounding of the sum.
    let unit = f64::from(f32::EPSILON * len);
    assert!((plain_exact - gpu_exact).abs() < 0.5 * unit);
    let own = (f64::from(plain) - plain_exact) / unit;
    assert!((-5.5..-5.0).contains(&own), "k32 sum rounding {own} ulp");

    let ulps = 4.0f32;
    let location = ("soft six-sided prism tube", 184, 0);
    let grazing = grazing_factor(&export, from, to);
    assert_eq!(grazing.to_bits(), 1.0f32.to_bits());
    assert_eq!(soft_sum_nodes(export.count), 1280);
    // The flat bound fails, the bound with the soft sum factor holds.
    assert!(twin_difference_failure(location, (from, to), (gpu, plain), grazing, ulps).is_some());
    let factor = grazing + soft_sum_factor(&export, plain, len, ulps);
    assert!((320.0..322.0).contains(&factor), "factor {factor}");
    assert_eq!(
        twin_difference_failure(location, (from, to), (gpu, plain), factor, ulps),
        None
    );
    // The short prism zone of the same segment keeps the flat bound.
    let short = grazing + soft_sum_factor(&export, lengths[1], len, ulps);
    assert!(short < 1.001, "factor {short}");
    // A sharp kernel has no soft sum.
    let (_, sharp, ..) = rim_segment(141);
    assert_eq!(
        soft_sum_factor(&sharp, 1.0, 1.0, ulps).to_bits(),
        0.0f32.to_bits()
    );
}

/// The dichroic rim fixture's kernel, its export and the segment `index` of its twin-test set.
fn rim_segment(index: usize) -> (ZoneKernelF32, ExportedKernel, [f32; 3], [f32; 3]) {
    let case = ZonedImageCase::ALL
        .iter()
        .position(|case| *case == ZonedImageCase::DichroicRim)
        .expect("the dichroic rim is an image case");
    let segments = kernel_segments(fixture_seed(case));
    let segment = &segments[index];
    let zoning = ZonedImageCase::DichroicRim.zoning();
    let kernel = ZoneKernelF32::new(&zoning).expect("the fixture has no mesh shell");
    let export = kernel.export();
    let from = [segment.from[0], segment.from[1], segment.from[2]];
    let to = [segment.to[0], segment.to[1], segment.to[2]];
    (kernel, export, from, to)
}

/// A segment of the dichroic rim fixture that crosses prism side 1 strictly inside and grazes it:
/// the direction is turned toward the side plane by a fixed list of 1000 angles until the raw
/// grazing factor is in `(100, 1000)`. The segment is built in the zone frame (the plane
/// position `q`, the way `plane_position` reads it) and mapped back to model space (the rows of
/// the zone frame are orthonormal, so `p = origin + rows^T local`).
fn grazing_rim_segment(export: &ExportedKernel) -> ([f32; 3], [f32; 3], f32) {
    let zone = export
        .zones
        .iter()
        .take(export.count)
        .find(|zone| zone.kind == K_PRISM)
        .expect("the dichroic rim is a prism tube");
    let side = zone.sides[1];
    let radius = zone.x[1];
    let tangent = [-side[1], side[0]];
    let model = |q: [f32; 2]| -> [f32; 3] {
        let local: [f32; 3] =
            std::array::from_fn(|k| zone.v[k].mul_add(q[1], zone.u[k].mul_add(q[0], zone.p[k])));
        std::array::from_fn(|k| {
            export.rows[2][k].mul_add(
                local[2],
                export.rows[1][k].mul_add(
                    local[1],
                    export.rows[0][k].mul_add(local[0], export.origin[k]),
                ),
            )
        })
    };
    let length = 3.0f32;
    for step in 1..=1000u16 {
        let angle = 1e-4 * f32::from(step);
        let (sin, cos) = angle.sin_cos();
        // The segment's middle is the cut point on the side plane; `qd . side = length sin`.
        let middle = [
            tangent[0].mul_add(0.5, side[0] * radius),
            tangent[1].mul_add(0.5, side[1] * radius),
        ];
        let qd = [
            length * side[0].mul_add(sin, tangent[0] * cos),
            length * side[1].mul_add(sin, tangent[1] * cos),
        ];
        let from = model([
            qd[0].mul_add(-0.5, middle[0]),
            qd[1].mul_add(-0.5, middle[1]),
        ]);
        let to = model([qd[0].mul_add(0.5, middle[0]), qd[1].mul_add(0.5, middle[1])]);
        let factor = grazing_factor(export, from, to);
        if (100.0f32..1000.0).contains(&factor) {
            return (from, to, factor);
        }
    }
    panic!("no grazing segment with a factor in (100, 1000) among the 1000 angles");
}

/// The twin tolerance never exceeds `GRAZING_FACTOR_CAP` x 4 ulp of the segment. A segment
/// whose raw grazing factor is above the cap is judged under the capped bound, and the failure
/// names the segment and the raw factor; a difference an uncapped bound (4 ulp x raw
/// factor) would forgive fails. The measure is `twin_difference_failure`, which the GPU twin test
/// calls per segment and zone, so this runs without a device.
#[test]
fn a_segment_above_the_grazing_cap_fails_the_twin_bound() {
    // The kernel twin's limit, `KERNEL_TWIN_ULPS` of `zoned_tests`.
    let ulps = 4.0f32;
    assert_eq!(GRAZING_FACTOR_CAP.to_bits(), 16.0f32.to_bits());
    let site = ("dichroic rim", 7, 0);

    let (kernel, export, ..) = rim_segment(141);
    let (from, to, factor) = grazing_rim_segment(&export);
    assert!(
        factor > 4.0 * GRAZING_FACTOR_CAP,
        "the grazing fixture has factor {factor}, not above the cap"
    );
    let want = kernel.lengths(from.into(), to.into())[0];
    let len = (Vec3::from_array(to) - Vec3::from_array(from)).length();
    let capped_bound = ulps * f32::EPSILON * len * GRAZING_FACTOR_CAP;

    // A: twice the capped bound, far inside an uncapped bound `4 ulp x factor`: it fails.
    let got = 2.0f32.mul_add(capped_bound, want);
    let message = twin_difference_failure(site, (from, to), (got, want), factor, ulps)
        .expect("a difference above the capped bound fails");
    for part in [
        "dichroic rim",
        "segment 7",
        "above the cap 16",
        &format!("{factor:.3}"),
    ] {
        assert!(message.contains(part), "`{part}` missing from: {message}");
    }
    // B: half the capped bound passes.
    let got = 0.5f32.mul_add(capped_bound, want);
    assert_eq!(
        twin_difference_failure(site, (from, to), (got, want), factor, ulps),
        None
    );

    // C: segment 141 has factor 8..9, below the cap, so its bound is the conditioned one.
    let (kernel, export, from, to) = rim_segment(141);
    let factor = grazing_factor(&export, from, to);
    assert!((8.0..9.0).contains(&factor), "grazing factor {factor}");
    let want = kernel.lengths(from.into(), to.into())[0];
    let len = (Vec3::from_array(to) - Vec3::from_array(from)).length();
    let unit = f32::EPSILON * len * factor;
    let got = 3.9f32.mul_add(unit, want);
    assert_eq!(
        twin_difference_failure(site, (from, to), (got, want), factor, ulps),
        None
    );
    let got = 4.5f32.mul_add(unit, want);
    let message = twin_difference_failure(site, (from, to), (got, want), factor, ulps)
        .expect("4.5 conditioned ulp fails");
    assert!(!message.contains("above the cap"), "{message}");

    // D: a segment without a grazing cut (factor 1) is held to 4 ulp of the segment.
    let unit = f32::EPSILON * len;
    let got = 5.0f32.mul_add(unit, want);
    assert!(twin_difference_failure(site, (from, to), (got, want), 1.0, ulps).is_some());

    // E: a non-finite GPU length fails.
    assert!(twin_difference_failure(site, (from, to), (f32::NAN, want), 1.0, ulps).is_some());
}
