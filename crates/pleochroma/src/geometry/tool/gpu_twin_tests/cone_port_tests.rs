//! The legacy f32 cone solver, retained as a control on well-conditioned rays, against the CPU.
//! A child of [`super`], which holds the shared constants and generators.

use super::*;

fn port_quadratic_roots(a: f32, b: f32, c: f32) -> Option<(f32, f32)> {
    let disc = b.mul_add(b, -(a * c));
    if disc <= 1e-7 * b.mul_add(b, (a * c).abs()) {
        return None;
    }
    // The f32 discriminant carries `EPSILON * (b^2 + |ac|)` of error, which
    // moves a root by that over `2 sqrt(disc) |a|`. Roots whose error exceeds the 1e-5 the cone
    // test compares to are refused as ill-conditioned (the current WGSL conditions them with
    // compensated pairs instead; this legacy control only judges well-conditioned rays).
    let scale = b.mul_add(b, (a * c).abs());
    if f32::EPSILON * scale / (2.0 * disc.sqrt() * a.abs()) > 1e-5 {
        return None;
    }
    let q = -(b + disc.sqrt().copysign(b));
    let (r1, r2) = (q / a, c / q);
    Some(if r1 <= r2 { (r1, r2) } else { (r2, r1) })
}

fn port_clip(lo: f32, hi: f32, s0: f32, s1: f32) -> Option<(f32, f32)> {
    let (l, h) = (lo.max(s0), hi.min(s1));
    (l <= h).then_some((l, h))
}

/// The former WGSL frustum solver, before conditioning the local roots.
fn port_frustum_interval(
    ray: Ray,
    centre: Vec3,
    axis: Vec3,
    hl: f32,
    r0: f32,
    r1: f32,
    refused: &mut bool,
) -> Option<(f32, f32)> {
    let from_centre = ray.origin - centre;
    let z0 = from_centre.dot(axis);
    let dz = ray.dir.dot(axis);
    // `ct_cap_range`.
    let (s0, s1) = if dz.abs() > 1e-7 {
        let (t1, t2) = ((-hl - z0) / dz, (hl - z0) / dz);
        if t1 <= t2 { (t1, t2) } else { (t2, t1) }
    } else if z0.abs() <= hl {
        (-BIG, BIG)
    } else {
        return None;
    };
    // The WGSL statement is `0.5 * (r0 + r1)`; the plain sum keeps its rounding.
    let radius_sum = r0 + r1;
    let rm = 0.5 * radius_sum;
    let slope = (r1 - r0) / (2.0 * hl);
    let perp_origin = from_centre - axis * z0;
    let perp_dir = ray.dir - axis * dz;
    let rz0 = slope.mul_add(z0, rm);
    let rate = slope * dz;
    let qa = rate.mul_add(-rate, perp_dir.dot(perp_dir));
    let qb = (-rate).mul_add(rz0, perp_origin.dot(perp_dir));
    let qc = rz0.mul_add(-rz0, perp_origin.dot(perp_origin));
    if qa.abs() <= 1e-7 {
        if qb.abs() <= 1e-7 {
            return (qc <= 0.0).then_some((s0, s1));
        }
        let root = -qc / (2.0 * qb);
        return if qb > 0.0 {
            port_clip(-BIG, root, s0, s1)
        } else {
            port_clip(root, BIG, s0, s1)
        };
    }
    let Some((lo, hi)) = port_quadratic_roots(qa, qb, qc) else {
        // The G4 branch: a ray steeper than the cone never leaves the double cone.
        *refused = true;
        return (qa < 0.0).then_some((s0, s1));
    };
    if qa > 0.0 {
        return port_clip(lo, hi, s0, s1);
    }
    match (port_clip(-BIG, lo, s0, s1), port_clip(hi, BIG, s0, s1)) {
        (Some(x), Some(y)) => Some((x.0.min(y.0), x.1.max(y.1))),
        (x, y) => x.or(y),
    }
}

/// `ct_tool_ray_interval` for tools made of frusta: the hull of the pieces' intervals.
/// The flag is `true` when any piece's roots were refused (the port's G4 branch).
fn port_frustum_tool_interval(
    tool: &ToolPrimitive,
    ray: Ray,
    refused: &mut bool,
) -> Option<(f32, f32)> {
    let pieces = tool.pieces().expect("a known tool kind");
    let mut out: Option<(f32, f32)> = None;
    for piece in pieces.as_slice() {
        let piece::Piece::Frustum { c, a, hl, r0, r1 } = *piece else {
            panic!("the port covers frustum pieces only");
        };
        let c = (tool.centre().as_dvec3() + c).as_vec3();
        let hl = crate::cast::f64_to_f32(hl);
        if let Some((lo, hi)) = port_frustum_interval(ray, c, a.as_vec3(), hl, r0, r1, refused) {
            out = Some(out.map_or((lo, hi), |(l, h)| (l.min(lo), h.max(hi))));
        }
    }
    out
}

/// The well-conditioned legacy cone cases keep their distances. Small and grazing roots
/// are covered independently by the analytic fixtures and the production WGSL probe.
///
/// The legacy f32 port refuses the roots of rays within the band beside the
/// axis and answers the whole cap range there (`cone 0 -> 0.4, offset 1e-5`: port 1.5, true
/// entry 1.500025). Where it refuses, the CPU value is checked against the analytic span (the
/// ray runs along the axis through a tool of length 1 centred at the origin, so the interval
/// lies inside `[1.5, 2.5]`); where it accepts its roots, CPU and port are compared.
#[test]
fn the_cone_interval_port_matches_the_cpu_on_and_beside_the_axis() {
    let cases = tests::on_axis_cone_cases();
    assert!(cases.len() >= 40);
    let mut compared = 0_u32;
    for (label, tool, ray) in cases {
        let cpu = tool.ray_interval(ray);
        let mut refused = false;
        let port = port_frustum_tool_interval(&tool, ray, &mut refused);
        if refused {
            let Some((cl, ch)) = cpu else {
                panic!("{label}: CPU {cpu:?} has no interval");
            };
            assert!(
                cl >= 1.5 - 1e-5 && ch <= 2.5 + 1e-5 && cl < ch,
                "{label}: CPU {cpu:?} outside the analytic span [1.5, 2.5]"
            );
            continue;
        }
        match (cpu, port) {
            (Some((cl, ch)), Some((pl, ph))) => assert!(
                (cl - pl).abs() < 1e-5 && (ch - ph).abs() < 1e-5,
                "{label}: CPU {cpu:?} vs port {port:?}"
            ),
            _ => panic!("{label}: CPU {cpu:?} vs port {port:?}"),
        }
        compared += 1;
    }
    assert!(compared > 0, "the port accepted no case");
}
