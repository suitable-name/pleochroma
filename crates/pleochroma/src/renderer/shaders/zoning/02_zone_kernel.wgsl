// ---------------------------------------------------------------------------------
// Zoned absorption, unit 2 of 3: the path-length kernel.
//
// A function-by-function port of `k32` in `optics/zoning/kernels.rs` (the f32 kernel, itself
// the same source as the f64 reference). Same operation order, breakpoint sizes, insertion sort
// and smoothstep; the Gauss-Legendre nodes and weights come from the host table
// (`material.zones.gauss`). Where the Rust writes `a * b + c` this does too, with
// no explicit `fma`; the shader compiler may contract it and may reassociate a sum, so a GPU
// result can differ from `k32` by the bound `KERNEL_TWIN_ULPS` documents
// (`gpu_backend/zoned_tests.rs`).
//
// Computes how much of the segment `from -> to` lies in each zone. Index 0 is the base zone,
// 1..=4 the shaped zones in order; a later zone overrides an earlier one, and the lengths
// partition the segment. Sharp boundaries are cut analytically per shape; soft boundaries
// (`softness > 0`) integrate a smoothstep weight with Gauss-Legendre pieces.
//
// MeshShell zones are not supported: the host declines such a material (`gpu_zoning_decline`).
//
// Reads `material.zones`, the `GpuZoneTable` of 01_zone_table.wgsl (a field of `GpuGemMaterial`).
// ---------------------------------------------------------------------------------

// The "no limit" sentinel of `k32` (f32::MAX).
const ZONE_F32_MAX: f32 = 3.4028234e38;
// Breakpoint capacity: BP_SOFT = 2 + MAX_ZONES * (2 * SPAN_CAP * 2 + 1) = 38 (>= BP_SHARP = 18).
const ZONE_BP_CAP: u32 = 38u;
// Most sides of a prism zone (`optics::zoning::MAX_PRISM_SIDES`) and the most Gauss-Legendre
// pieces of one soft band; a corrupt table value cannot make a loop longer than these.
const ZONE_MAX_SIDES: u32 = 12u;
const ZONE_MAX_SUBDIV: u32 = 64u;
// The softness range `validate` accepts (`optics::zoning::MIN_SOFTNESS_MM`, `MAX_SOFTNESS_MM`).
const ZONE_MIN_SOFTNESS: f32 = 1.0e-6;
const ZONE_MAX_SOFTNESS: f32 = 1.0e3;

// Per-segment table, filled once by `zone_fractions_soft` before any kernel function reads it.
// `ZONE_Q[j]` is `(q0.x, q0.y, qd.x, qd.y)` of the segment about the axis of zone `j` (soft
// kernel only). Private, so no function-scope array is passed around. The side normals of a
// prism zone are not computed here: the host puts them into the zone table (`sides`), read by
// `zone_side`.
var<private> ZONE_Q: array<vec4<f32>, 4> = array<vec4<f32>, 4>();

// Scratch tables of the lengths kernel; a private table is scratch, never constant data (the
// quadrature constants come from the zone table, `gauss`). No function-scope array exists in
// these units (a loop indexed local array crashes AMD Vulkan and FXC), and no function returns
// an array. One writer per invocation; every function that uses a table resets the entries it
// reads before it reads them, so nothing relies on the implicit zero-init.
//   ZONE_BP    the sorted breakpoints (`bp` of `k32`), 38 entries.
//   ZONE_SPANS the sharp spans of every zone.
//   ZONE_W     the soft weight of every zone at one quadrature node.
//   ZONE_FRAC  the per-zone fractions of the segment, written by `zone_fractions_*`.
//   ZONE_LEN   the per-zone lengths in the zone frame, the result of `zone_lengths`.
var<private> ZONE_BP: array<f32, 38> = array<f32, 38>();
var<private> ZONE_SPANS: array<ZSpans, 4> = array<ZSpans, 4>();
var<private> ZONE_W: array<f32, 4> = array<f32, 4>();
var<private> ZONE_FRAC: array<f32, ZONE_SLOTS> = array<f32, ZONE_SLOTS>();
var<private> ZONE_LEN: array<f32, ZONE_SLOTS> = array<f32, ZONE_SLOTS>();

// ---- spans: up to two sorted, disjoint spans of the segment parameter t in [0, 1] ----

struct ZSpans {
    n: u32,
    a: vec2<f32>,
    b: vec2<f32>,
}

fn zs_empty() -> ZSpans {
    return ZSpans(0u, vec2<f32>(0.0, 0.0), vec2<f32>(0.0, 0.0));
}

fn zs_get(s: ZSpans, i: u32) -> vec2<f32> {
    if (i == 0u) {
        return s.a;
    }
    return s.b;
}

fn zs_push(s: ptr<function, ZSpans>, lo: f32, hi: f32) {
    if ((*s).n < 2u) {
        if ((*s).n == 0u) {
            (*s).a = vec2<f32>(lo, hi);
        } else {
            (*s).b = vec2<f32>(lo, hi);
        }
        (*s).n = (*s).n + 1u;
    }
}

// The span [lo, hi] clipped to [0, 1]; empty when it has no length.
fn zs_one(lo_in: f32, hi_in: f32) -> ZSpans {
    let lo = max(lo_in, 0.0);
    let hi = min(hi_in, 1.0);
    var out = zs_empty();
    if (hi > lo) {
        out.a = vec2<f32>(lo, hi);
        out.n = 1u;
    }
    return out;
}

fn zs_full() -> ZSpans {
    return zs_one(0.0, 1.0);
}

fn zs_intersect(x: ZSpans, y: ZSpans) -> ZSpans {
    var out = zs_empty();
    for (var i: u32 = 0u; i < x.n; i = i + 1u) {
        let xi = zs_get(x, i);
        for (var j: u32 = 0u; j < y.n; j = j + 1u) {
            let yj = zs_get(y, j);
            let lo = max(xi.x, yj.x);
            let hi = min(xi.y, yj.y);
            if (hi > lo) {
                zs_push(&out, lo, hi);
            }
        }
    }
    return out;
}

fn zs_subtract_one(x: ZSpans, lo: f32, hi: f32) -> ZSpans {
    if (hi <= lo) {
        return x;
    }
    var out = zs_empty();
    for (var i: u32 = 0u; i < x.n; i = i + 1u) {
        let xi = zs_get(x, i);
        let a = xi.x;
        let b = xi.y;
        let left_hi = min(b, lo);
        if (left_hi > a) {
            zs_push(&out, a, left_hi);
        }
        let right_lo = max(a, hi);
        if (b > right_lo) {
            zs_push(&out, right_lo, b);
        }
    }
    return out;
}

fn zs_subtract(x: ZSpans, y: ZSpans) -> ZSpans {
    var cur = x;
    for (var j: u32 = 0u; j < y.n; j = j + 1u) {
        let yj = zs_get(y, j);
        cur = zs_subtract_one(cur, yj.x, yj.y);
    }
    return cur;
}

// { t in [0, 1] : a + b t >= 0 }
fn zone_ge0(a: f32, b: f32, closed: bool) -> ZSpans {
    if (b == 0.0) {
        if (a > 0.0 || (closed && a == 0.0)) {
            return zs_full();
        }
        return zs_empty();
    }
    let t = -a / b;
    if (b > 0.0) {
        return zs_one(t, 1.0);
    }
    return zs_one(0.0, t);
}

// { t : |q0 + t qd| <= r }, solved about the closest approach (no cancellation).
fn zone_disc(q0: vec2<f32>, qd: vec2<f32>, r: f32, closed: bool) -> ZSpans {
    if (r <= 0.0) {
        return zs_empty();
    }
    let a = qd.x * qd.x + qd.y * qd.y;
    if (a == 0.0) {
        let c = sqrt(q0.x * q0.x + q0.y * q0.y);
        if (c < r || (closed && c == r)) {
            return zs_full();
        }
        return zs_empty();
    }
    let tc = -(q0.x * qd.x + q0.y * qd.y) / a;
    let cx = q0.x + tc * qd.x;
    let cy = q0.y + tc * qd.y;
    let rem = r * r - (cx * cx + cy * cy);
    if (rem <= 0.0) {
        return zs_empty();
    }
    let half_len = sqrt(rem / a);
    return zs_one(tc - half_len, tc + half_len);
}

// The `(cos, sin)` of side `k` of prism zone `zi`, read from the zone table: the host computed
// it with the f32 expression of `ZoneKernelF32` (`phase + 2 pi k / n_sides`), two sides to a
// 16-byte entry (.xy for even k, .zw for odd k).
fn zone_side(zi: u32, k: u32) -> vec2<f32> {
    let pair = material.zones.sides[zi * (ZONE_MAX_SIDES / 2u) + k / 2u];
    if ((k & 1u) == 0u) {
        return pair.xy;
    }
    return pair.zw;
}

// Fills `ZONE_Q` with the segment's 2-D position about the axis of every axial zone, once per
// segment.
fn zone_prepare_q(p0: vec3<f32>, dv: vec3<f32>, count: u32) {
    for (var j: u32 = 0u; j < count; j = j + 1u) {
        let z = material.zones.shapes[j];
        if (z.kind == ZONE_KIND_CYL || z.kind == ZONE_KIND_PRISM || z.kind == ZONE_KIND_SECTOR) {
            let qq = zone_q_of(z, p0, dv);
            ZONE_Q[j] = vec4<f32>(qq.q0.x, qq.q0.y, qq.qd.x, qq.qd.y);
        }
    }
}

// { t : gauge(q0 + t qd) <= r } for the regular polygon of apothem r of zone `zi`.
fn zone_polygon(q0: vec2<f32>, qd: vec2<f32>, zi: u32, n_sides: u32, r: f32, closed: bool) -> ZSpans {
    if (r <= 0.0) {
        return zs_empty();
    }
    var s = zs_full();
    for (var k: u32 = 0u; k < min(n_sides, ZONE_MAX_SIDES); k = k + 1u) {
        let side = zone_side(zi, k);
        let ca = side.x;
        let sa = side.y;
        let m0 = ca * q0.x + sa * q0.y;
        let md = ca * qd.x + sa * qd.y;
        s = zs_intersect(s, zone_ge0(r - m0, -md, closed));
    }
    return s;
}

fn zone_polygon_gauge(q: vec2<f32>, zi: u32, n_sides: u32) -> f32 {
    var g = -ZONE_F32_MAX;
    for (var k: u32 = 0u; k < min(n_sides, ZONE_MAX_SIDES); k = k + 1u) {
        let side = zone_side(zi, k);
        let m = side.x * q.x + side.y * q.y;
        if (m > g) {
            g = m;
        }
    }
    return g;
}

fn zone_cross2(a: vec2<f32>, b: vec2<f32>) -> f32 {
    return a.x * b.y - a.y * b.x;
}

struct ZoneQ {
    q0: vec2<f32>,
    qd: vec2<f32>,
}

// The segment's 2-D position about the zone axis: q(t) = q0 + t qd.
fn zone_q_of(z: GpuZoneShape, p0: vec3<f32>, dv: vec3<f32>) -> ZoneQ {
    let r0 = p0 - z.p.xyz;
    return ZoneQ(
        vec2<f32>(dot(r0, z.u.xyz), dot(r0, z.v.xyz)),
        vec2<f32>(dot(dv, z.u.xyz), dot(dv, z.v.xyz)),
    );
}

// { t in [0, 1] : depth_z(p(t)) >= c }; c = 0 is the sharp zone.
fn zone_spans(z: GpuZoneShape, zi: u32, p0: vec3<f32>, dv: vec3<f32>, c: f32) -> ZSpans {
    let x0 = z.x.x;
    let x1 = z.x.y;
    if (z.kind == ZONE_KIND_HALF) {
        return zone_ge0(dot(z.d.xyz, p0) - x0 - c, dot(z.d.xyz, dv), true);
    }
    if (z.kind == ZONE_KIND_SLAB) {
        let np = dot(z.d.xyz, p0);
        let nd = dot(z.d.xyz, dv);
        return zs_intersect(zone_ge0(np - x0 - c, nd, true), zone_ge0(x1 - np - c, -nd, true));
    }
    if (z.kind == ZONE_KIND_CYL || z.kind == ZONE_KIND_PRISM) {
        let qq = zone_q_of(z, p0, dv);
        var outer = zs_empty();
        if (z.kind == ZONE_KIND_CYL) {
            outer = zone_disc(qq.q0, qq.qd, x1 - c, true);
        } else {
            outer = zone_polygon(qq.q0, qq.qd, zi, z.n_sides, x1 - c, true);
        }
        if (x0 > 0.0 && x0 + c > 0.0) {
            var inner = zs_empty();
            if (z.kind == ZONE_KIND_CYL) {
                inner = zone_disc(qq.q0, qq.qd, x0 + c, false);
            } else {
                inner = zone_polygon(qq.q0, qq.qd, zi, z.n_sides, x0 + c, false);
            }
            return zs_subtract(outer, inner);
        }
        return outer;
    }
    if (z.kind == ZONE_KIND_SECTOR) {
        if ((z.flags & ZONE_FLAG_FULL) != 0u) {
            return zs_full();
        }
        let qq = zone_q_of(z, p0, dv);
        let e0 = z.e.xy;
        let e1 = z.e.zw;
        if ((z.flags & ZONE_FLAG_WIDE) != 0u) {
            // Complement of the convex wedge from angle_to round to angle_from.
            let w = zs_intersect(
                zone_ge0(zone_cross2(e1, qq.q0) + c, zone_cross2(e1, qq.qd), false),
                zone_ge0(zone_cross2(qq.q0, e0) + c, zone_cross2(qq.qd, e0), false),
            );
            return zs_subtract(zs_full(), w);
        }
        return zs_intersect(
            zone_ge0(zone_cross2(e0, qq.q0) - c, zone_cross2(e0, qq.qd), true),
            zone_ge0(zone_cross2(qq.q0, e1) - c, zone_cross2(qq.qd, e1), true),
        );
    }
    return zs_empty();
}

// Signed depth into zone `zi` at p(t) (positive inside, zero on the boundary). Reads `ZONE_Q`,
// so `zone_prepare_q` runs first, and the side normals of the zone table (`zone_side`).
fn zone_depth(z: GpuZoneShape, zi: u32, p0: vec3<f32>, dv: vec3<f32>, t: f32) -> f32 {
    let x0 = z.x.x;
    let x1 = z.x.y;
    if (z.kind == ZONE_KIND_HALF) {
        let p = vec3<f32>(p0.x + t * dv.x, p0.y + t * dv.y, p0.z + t * dv.z);
        return dot(z.d.xyz, p) - x0;
    }
    if (z.kind == ZONE_KIND_SLAB) {
        let p = vec3<f32>(p0.x + t * dv.x, p0.y + t * dv.y, p0.z + t * dv.z);
        let s = dot(z.d.xyz, p);
        return min(s - x0, x1 - s);
    }
    if (z.kind == ZONE_KIND_CYL || z.kind == ZONE_KIND_PRISM) {
        let qv = ZONE_Q[zi];
        let q = vec2<f32>(qv.x + t * qv.z, qv.y + t * qv.w);
        var g: f32 = 0.0;
        if (z.kind == ZONE_KIND_CYL) {
            g = sqrt(q.x * q.x + q.y * q.y);
        } else {
            g = zone_polygon_gauge(q, zi, z.n_sides);
        }
        let outer = x1 - g;
        if (x0 > 0.0) {
            return min(outer, g - x0);
        }
        return outer;
    }
    if (z.kind == ZONE_KIND_SECTOR) {
        if ((z.flags & ZONE_FLAG_FULL) != 0u) {
            return ZONE_F32_MAX;
        }
        let qv = ZONE_Q[zi];
        let q = vec2<f32>(qv.x + t * qv.z, qv.y + t * qv.w);
        let e0 = z.e.xy;
        let e1 = z.e.zw;
        if ((z.flags & ZONE_FLAG_WIDE) != 0u) {
            return -min(zone_cross2(e1, q), zone_cross2(q, e0));
        }
        return min(zone_cross2(e0, q), zone_cross2(q, e1));
    }
    return -ZONE_F32_MAX;
}

fn zone_smoothstep_weight(sd: f32, inv_width: f32) -> f32 {
    // The clamp keeps the F32_MAX sentinels (full sector / unused slot) from overflowing
    // the product; it changes nothing for any depth below a kilometre.
    let sdc = clamp(sd, -1.0e6, 1.0e6);
    let x = clamp(sdc * inv_width + 0.5, 0.0, 1.0);
    return x * x * (3.0 - 2.0 * x);
}

// Insertion sort of the first nb entries, ascending (the fixed sort of `k32`).
fn zone_sort_bp(nb: u32) {
    for (var i: u32 = 1u; i < nb; i = i + 1u) {
        var j: u32 = i;
        loop {
            if (j == 0u) {
                break;
            }
            let lo = ZONE_BP[j - 1u];
            let hi = ZONE_BP[j];
            if (!(lo > hi)) {
                break;
            }
            ZONE_BP[j - 1u] = hi;
            ZONE_BP[j] = lo;
            j = j - 1u;
        }
    }
}

// Zeroes `ZONE_FRAC`, the accumulator both fraction kernels add to.
fn zone_reset_fractions() {
    for (var i: u32 = 0u; i < ZONE_SLOTS; i = i + 1u) {
        ZONE_FRAC[i] = 0.0;
    }
}

// Geometry partition for sharp zones, reused by absorption and free flight.
fn zone_prepare_sharp(p0: vec3<f32>, dv: vec3<f32>, count: u32) -> u32 {
    // `ZONE_BP[0]`, the segment start, is read without ever being written below; set it here.
    ZONE_BP[0] = 0.0;
    ZONE_BP[1] = 1.0;
    var nb: u32 = 2u;
    for (var j: u32 = 0u; j < count; j = j + 1u) {
        ZONE_SPANS[j] = zone_spans(material.zones.shapes[j], j, p0, dv, 0.0);
        for (var i: u32 = 0u; i < ZONE_SPANS[j].n; i = i + 1u) {
            let sp = zs_get(ZONE_SPANS[j], i);
            ZONE_BP[nb] = sp.x;
            ZONE_BP[nb + 1u] = sp.y;
            nb = nb + 2u;
        }
    }
    zone_sort_bp(nb);
    return nb;
}

fn zone_sharp_owner(count: u32, a: f32, b: f32) -> u32 {
    // Test coverage of the entire open interval. An f32 midpoint can round
    // onto an adjacent boundary when a thin layer has no representable midpoint.
    var owner = 0u;
    for (var j: u32 = 0u; j < count; j = j + 1u) {
        for (var i: u32 = 0u; i < ZONE_SPANS[j].n; i = i + 1u) {
            let span = zs_get(ZONE_SPANS[j], i);
            if (span.x <= a && b <= span.y) {
                owner = j + 1u;
            }
        }
    }
    return owner;
}

// Sharp lengths as fractions of the segment, in the zone frame, into `ZONE_FRAC`.
fn zone_fractions_sharp(p0: vec3<f32>, dv: vec3<f32>, count: u32) {
    zone_reset_fractions();
    let nb = zone_prepare_sharp(p0, dv, count);
    for (var i: u32 = 0u; i + 1u < nb; i = i + 1u) {
        let a = max(ZONE_BP[i], 0.0);
        let b = min(ZONE_BP[i + 1u], 1.0);
        if (b <= a) {
            continue;
        }
        let idx = zone_sharp_owner(count, a, b);
        ZONE_FRAC[idx] = ZONE_FRAC[idx] + (b - a);
    }
}

// Breakpoints of the continuous soft field; also prepares the axial projections.
fn zone_prepare_soft(p0: vec3<f32>, dv: vec3<f32>, count: u32) -> u32 {
    // `validate` bounds the softness to this range; the clamp keeps a corrupt table value from
    // making `inv_width` infinite.
    let softness = clamp(material.zones.header.softness, ZONE_MIN_SOFTNESS, ZONE_MAX_SOFTNESS);
    let half_w = 0.5 * softness;
    zone_prepare_q(p0, dv, count);
    // `ZONE_BP[0]` is read without being written below; set it here.
    ZONE_BP[0] = 0.0;
    ZONE_BP[1] = 1.0;
    var nb: u32 = 2u;
    for (var j: u32 = 0u; j < count; j = j + 1u) {
        let z = material.zones.shapes[j];
        for (var level: u32 = 0u; level < 2u; level = level + 1u) {
            var c = -half_w;
            if (level == 1u) {
                c = half_w;
            }
            let s = zone_spans(z, j, p0, dv, c);
            for (var i: u32 = 0u; i < s.n; i = i + 1u) {
                let sp = zs_get(s, i);
                ZONE_BP[nb] = sp.x;
                ZONE_BP[nb + 1u] = sp.y;
                nb = nb + 2u;
            }
        }
        // Kinks of the signed depth.
        if (z.kind == ZONE_KIND_SLAB) {
            let nd = dot(z.d.xyz, dv);
            if (nd != 0.0) {
                let t = (0.5 * (z.x.x + z.x.y) - dot(z.d.xyz, p0)) / nd;
                if (t > 0.0 && t < 1.0) {
                    ZONE_BP[nb] = t;
                    nb = nb + 1u;
                }
            }
        } else if (z.kind == ZONE_KIND_CYL) {
            let qv = ZONE_Q[j];
            let a = qv.z * qv.z + qv.w * qv.w;
            if (a > 0.0) {
                let t = -(qv.x * qv.z + qv.y * qv.w) / a;
                if (t > 0.0 && t < 1.0) {
                    ZONE_BP[nb] = t;
                    nb = nb + 1u;
                }
            }
        }
    }
    zone_sort_bp(nb);

    return nb;
}

// Soft lengths as fractions of the segment, in the zone frame, into `ZONE_FRAC`.
fn zone_fractions_soft(p0: vec3<f32>, dv: vec3<f32>, count: u32) {
    let softness = clamp(material.zones.header.softness, ZONE_MIN_SOFTNESS, ZONE_MAX_SOFTNESS);
    let half_w = 0.5 * softness;
    let inv_width = 1.0 / softness;
    zone_reset_fractions();
    let nb = zone_prepare_soft(p0, dv, count);
    let subdiv = clamp(material.zones.header.soft_subdiv, 1u, ZONE_MAX_SUBDIV);
    // `ZONE_FRAC` was zeroed above: it is read-modify-written from its first use.
    for (var i: u32 = 0u; i + 1u < nb; i = i + 1u) {
        let a = max(ZONE_BP[i], 0.0);
        let b = min(ZONE_BP[i + 1u], 1.0);
        if (b <= a) {
            continue;
        }
        let mid = 0.5 * (a + b);
        var banded = false;
        for (var j: u32 = 0u; j < count; j = j + 1u) {
            if (abs(zone_depth(material.zones.shapes[j], j, p0, dv, mid)) < half_w) {
                banded = true;
            }
        }
        var parts: u32 = 1u;
        if (banded) {
            parts = subdiv;
        }
        let h = (b - a) / f32(parts);
        for (var part: u32 = 0u; part < parts; part = part + 1u) {
            let centre = a + h * f32(part) + 0.5 * h;
            for (var g: u32 = 0u; g < ZONE_GL_POINTS; g = g + 1u) {
                let q = material.zones.gauss[g];
                let t = centre + 0.5 * h * q.x;
                let wgt = 0.5 * h * q.y;
                // Only `ZONE_W[0..count]` is ever read, and every one of those is written here
                // first.
                for (var j: u32 = 0u; j < count; j = j + 1u) {
                    ZONE_W[j] = zone_smoothstep_weight(
                        zone_depth(material.zones.shapes[j], j, p0, dv, t),
                        inv_width,
                    );
                }
                var rest: f32 = 1.0;
                for (var jj: u32 = count; jj > 0u; jj = jj - 1u) {
                    let j = jj - 1u;
                    ZONE_FRAC[j + 1u] = ZONE_FRAC[j + 1u] + wgt * ZONE_W[j] * rest;
                    rest = rest * max(1.0 - ZONE_W[j], 0.0);
                }
                ZONE_FRAC[0] = ZONE_FRAC[0] + wgt * rest;
            }
        }
    }
}

// Per-zone lengths of the segment p0 -> p0 + dv, both in the zone frame, into `ZONE_LEN`.
fn zone_lengths_local(p0: vec3<f32>, dv: vec3<f32>) {
    // Explicit zeros: the degenerate-segment return leaves them all.
    for (var i: u32 = 0u; i < ZONE_SLOTS; i = i + 1u) {
        ZONE_LEN[i] = 0.0;
    }
    let len = sqrt(dot(dv, dv));
    if (!(len > 0.0)) {
        return;
    }
    // The host validates the table (`GpuZoneTable::encode`); the clamp keeps a corrupt count
    // from indexing the fixed four-entry scratch tables out of range.
    let count = min(material.zones.header.zone_count, ZONE_MAX);
    // Both branches zero `ZONE_FRAC` themselves before they add to it.
    if (material.zones.header.softness > 0.0) {
        zone_fractions_soft(p0, dv, count);
    } else {
        zone_fractions_sharp(p0, dv, count);
    }
    for (var i: u32 = 0u; i < ZONE_SLOTS; i = i + 1u) {
        ZONE_LEN[i] = ZONE_FRAC[i] * len;
    }
}

// The sum of the per-zone lengths `zone_lengths` left in `ZONE_LEN`, in slot order.
fn zone_len_total() -> f32 {
    var total: f32 = ZONE_LEN[0];
    for (var i: u32 = 1u; i < ZONE_SLOTS; i = i + 1u) {
        total = total + ZONE_LEN[i];
    }
    return total;
}

fn zone_to_local(p: vec3<f32>) -> vec3<f32> {
    let h = material.zones.header;
    let r = p - h.origin.xyz;
    return vec3<f32>(dot(h.row0.xyz, r), dot(h.row1.xyz, r), dot(h.row2.xyz, r));
}

// `ZoneKernelF32::lengths`: per-zone lengths of the segment seg_a -> seg_b given in the
// frame the zone frame is relative to (stone millimetres). The five lengths are left in
// `ZONE_LEN`.
fn zone_lengths(seg_a: vec3<f32>, seg_b: vec3<f32>) {
    let a = zone_to_local(seg_a);
    let b = zone_to_local(seg_b);
    zone_lengths_local(a, vec3<f32>(b.x - a.x, b.y - a.y, b.z - a.z));
}
