// ---------------------------------------------------------------------------------
// Concave tools: the WGSL twin of `geometry::tool` (pieces, signed distance, outward
// normal), `geometry::tool::interval` (closed-form ray intervals) and the carve of
// `optics::raytracer::intersect_stone`. Both paths use the same geometry. The
// CPU uses f64 for local roots and boundary ordering. WGSL uses compensated
// f32 pairs and keeps both components until it reports the hit:
//
//   * No arrays. A tool decomposes into at most six convex pieces; `ct_piece(tool, i)`
//     rebuilds piece `i` from the tool record on demand, in the same order as
//     `ToolPrimitive::pieces`, so there is no function-scope array to spill or to
//     crash a driver that dislikes them.
//   * No sort. The CPU `carve` sorts every boundary of `[a, b] \ union([c_k, d_k])`.
//     The GPU instead scans the tools once per pass for "is `pos` inside a tool, where
//     does that tool union end, where is the next tool entry" (`CtScan`) and walks
//     `pos` forward (`ct_carve_step`). The result is the same first change of the
//     "inside the stone" state past `CT_T_FLOOR`, with coincident boundaries
//     applied before reporting a transition.
//
// Everything here is pure (no bindings). The tool records live in the `planes` storage binding
// after the planes (see `transport_bounce/02_scene_bindings.wgsl`), five `vec4`s per tool:
//   v0 = (kind, sweep_kind, 0, 0)   as exact small floats, not bit-cast integers
//   v1 = (origin.xyz, rim radius)
//   v2 = (axis.xyz, half length)
//   v3 = (r_neg, r_pos, half stroke, 0)
//   v4 = (sweep_dir.xyz, 0)
// The Rust side packs these records.
// ---------------------------------------------------------------------------------

const CT_RECORD_VECS: u32 = 5u;
// `intersect_stone::T_FLOOR`: hits at or before this parameter are the ray's own origin.
const CT_T_FLOOR: f32 = 1e-4;
const CT_BIG: f32 = 1e30;

const CT_STATE_SCAN: u32 = 0u;
const CT_STATE_MISS: u32 = 1u;
const CT_STATE_HIT_NEAR: u32 = 2u;
const CT_STATE_HIT_FAR: u32 = 3u;
const CT_STATE_HIT_TOOL: u32 = 4u;

struct CtTool {
    kind: u32,
    sweep_kind: u32,
    origin: vec3<f32>,
    rim: f32,
    axis: vec3<f32>,
    half_len: f32,
    r_neg: f32,
    r_pos: f32,
    stroke: f32,
    sweep_dir: vec3<f32>,
}

// One convex piece: shape 0 ball (`c`, radius in `r0`), 1 frustum (`c`, `a`, `hl`, `r0`,
// `r1`), 2 wedge (`c`, `a`, `d`, `hl`, `s`, `r0`, `r1`).
struct CtPiece {
    shape: u32,
    c: vec3<f32>,
    a: vec3<f32>,
    d: vec3<f32>,
    hl: f32,
    s: f32,
    z_shift: CtWide,
    d_shift: f32,
    r0: f32,
    r1: f32,
}

struct CtInterval {
    hit: bool,
    lo: CtWide,
    hi: CtWide,
}

struct CtSd {
    sd: f32,
    n: vec3<f32>,
}

struct CtScan {
    covered: bool,
    cover_end: CtWide,
    cover_k: u32,
    next_c: CtWide,
    next_k: u32,
    // The lowest-index tool whose interval ends exactly at `pos` (it no longer covers `pos`).
    tied: bool,
    tie_k: u32,
}

struct CtCarve {
    state: u32,
    pos: CtWide,
    start_kind: u32,
    start_k: u32,
    hit_t: CtWide,
    hit_k: u32,
    // Valid in a `CT_STATE_HIT_*` state: true for an entry into the material, false for an exit.
    // The CPU `carve` returns the same `now_inside` with its hit. The bounce adopts it rather
    // than toggling `inside_gem` (see `bounce_extend`, `transport_bounce/08b_extend_scatter.wgsl`).
    entering: bool,
}

fn ct_tool_from_vecs(v0: vec4<f32>, v1: vec4<f32>, v2: vec4<f32>, v3: vec4<f32>, v4: vec4<f32>) -> CtTool {
    var t = CtTool();
    t.kind = u32(v0.x);
    t.sweep_kind = u32(v0.y);
    t.origin = v1.xyz;
    t.rim = v1.w;
    t.axis = v2.xyz;
    t.half_len = v2.w;
    t.r_neg = v3.x;
    t.r_pos = v3.y;
    t.stroke = v3.z;
    t.sweep_dir = v4.xyz;
    return t;
}

fn ct_copysign(x: f32, s: f32) -> f32 {
    return bitcast<f32>((bitcast<u32>(x) & 0x7fffffffu) | (bitcast<u32>(s) & 0x80000000u));
}

fn ct_none() -> CtInterval {
    var r = CtInterval();
    r.hit = false;
    r.lo = ct_wide(0.0);
    r.hi = ct_wide(0.0);
    return r;
}

fn ct_some(lo: CtWide, hi: CtWide) -> CtInterval {
    var r = CtInterval();
    r.hit = true;
    r.lo = lo;
    r.hi = hi;
    return r;
}

// ---- decomposition: `ToolPrimitive::pieces` ----

fn ct_is_swept(t: CtTool) -> bool {
    return t.sweep_kind != 0u && t.stroke > 0.0;
}

fn ct_raw_point(t: CtTool, i: u32) -> vec2<f32> {
    if (t.kind == 3u && i == 1u) { return vec2<f32>(0.0, t.rim); }
    var r = t.rim;
    if (t.kind >= 2u) { r = select(t.r_pos, t.r_neg, i == 0u); }
    return vec2<f32>(select(t.half_len, -t.half_len, i == 0u), r);
}

fn ct_raw_count(t: CtTool) -> u32 {
    return select(2u, 3u, t.kind == 3u);
}

struct CtPeak {
    first: u32,
    last: u32,
    radius: f32,
}

fn ct_peak(t: CtTool) -> CtPeak {
    var peak = CtPeak(0u, 0u, ct_raw_point(t, 0u).y);
    for (var i = 1u; i < ct_raw_count(t); i = i + 1u) {
        let r = ct_raw_point(t, i).y;
        if (r > peak.radius) {
            peak = CtPeak(i, i, r);
        } else if (r == peak.radius) {
            peak.last = i;
        }
    }
    return peak;
}

fn ct_axial_count(t: CtTool) -> u32 {
    let n = ct_raw_count(t);
    if (!ct_is_swept(t) || t.sweep_kind != 1u) { return n; }
    let peak = ct_peak(t);
    return n + 1u - (peak.last - peak.first);
}

struct CtProfilePoint {
    z: CtWide,
    r: f32,
}

fn ct_axial_point(t: CtTool, i: u32) -> CtProfilePoint {
    if (!ct_is_swept(t) || t.sweep_kind != 1u) {
        let v = ct_raw_point(t, i);
        return CtProfilePoint(ct_wide(v.x), v.y);
    }
    let peak = ct_peak(t);
    if (i <= peak.first) {
        let v = ct_raw_point(t, i);
        return CtProfilePoint(ct_sum(v.x, -t.stroke), v.y);
    }
    let v = ct_raw_point(t, i + peak.last - peak.first - 1u);
    return CtProfilePoint(ct_sum(v.x, t.stroke), v.y);
}

fn ct_piece_count(t: CtTool) -> u32 {
    if (t.kind > 3u || t.sweep_kind > 2u) { return 0u; }
    if (t.kind == 0u) { return select(1u, 3u, ct_is_swept(t)); }
    let n = ct_axial_count(t) - 1u;
    return select(n, 3u * n, ct_is_swept(t) && t.sweep_kind == 2u);
}

fn ct_piece(t: CtTool, i: u32) -> CtPiece {
    var p = CtPiece();
    p.shape = 0u;
    p.c = t.origin;
    p.a = t.axis;
    p.d = vec3<f32>(0.0, 0.0, 0.0);
    p.hl = 0.0;
    p.s = 0.0;
    p.z_shift = ct_wide(0.0);
    p.d_shift = 0.0;
    p.r0 = 0.0;
    p.r1 = 0.0;
    let swept = ct_is_swept(t);
    if (t.kind == 0u) {
        let r = t.rim;
        if (swept) {
            var dir = t.axis;
            if (t.sweep_kind == 2u) {
                let axis = ct_unit(ct_vec(t.axis));
                let guide = ct_vec(t.sweep_dir);
                dir = ct_float(ct_unit(ct_at(guide, axis, -ct_dot(guide, axis))));
            }
            if (i == 0u) {
                p.a = dir;
                p.z_shift = ct_wide(-t.stroke);
                p.r0 = r;
            } else if (i == 1u) {
                p.a = dir;
                p.z_shift = ct_wide(t.stroke);
                p.r0 = r;
            } else {
                p.shape = 1u;
                p.c = t.origin;
                p.a = dir;
                p.hl = t.stroke;
                p.r0 = r;
                p.r1 = r;
            }
        } else {
            p.r0 = r;
        }
        return p;
    }
    var seg_index = i;
    var sub = 0u;
    if (swept && t.sweep_kind == 2u) {
        seg_index = i / 3u;
        sub = i % 3u;
    }
    let lo_pt = ct_axial_point(t, seg_index);
    let to = ct_axial_point(t, seg_index + 1u);
    p.a = t.axis;
    p.z_shift = ct_add(lo_pt.z * 0.5, to.z * 0.5);
    p.hl = ct_add(to.z * 0.5, -lo_pt.z * 0.5).x;
    p.r0 = lo_pt.r;
    p.r1 = to.r;
    p.shape = 1u;
    if (!swept || t.sweep_kind != 2u) {
        return p;
    }
    p.d = t.sweep_dir;
    if (sub == 0u) {
        p.d_shift = -t.stroke;
    } else if (sub == 1u) {
        p.d_shift = t.stroke;
    } else {
        p.shape = 2u;
        p.s = t.stroke;
    }
    return p;
}

// ---- signed distance estimate and normal: `Piece::sd_normal` ----

// glam's `Vec3::any_orthonormal_vector`.
fn ct_any_orthonormal(v: vec3<f32>) -> vec3<f32> {
    let sgn = ct_copysign(1.0, v.z);
    let a = -1.0 / (sgn + v.z);
    let b = v.x * v.y * a;
    return vec3<f32>(b, sgn + v.y * v.y * a, -v.y);
}

// ---- whole-tool queries ----

// `ToolPrimitive::ray_interval`: `[min c, max d]` over the pieces.
fn ct_tool_ray_interval(t: CtTool, o: vec3<f32>, dir: vec3<f32>) -> CtInterval {
    var out = ct_none();
    let n = ct_piece_count(t);
    for (var i: u32 = 0u; i < n; i = i + 1u) {
        let iv = ct_piece_interval(ct_piece(t, i), o, dir);
        if (iv.hit && ct_cmp(iv.lo, iv.hi) < 0) {
            if (!out.hit) {
                out = iv;
            } else {
                out.lo = ct_min(out.lo, iv.lo);
                out.hi = ct_max(out.hi, iv.hi);
            }
        }
    }
    return out;
}

// The outer caps and the supporting sides of the actual profile own its
// normals. Caps of neighboring decomposition pieces are interior seams.
fn ct_surface_length(v: vec3<f32>) -> f32 {
    let magnitude = max(abs(v.x), max(abs(v.y), abs(v.z)));
    if (magnitude > 1e14 || (magnitude > 0.0 && magnitude < 1e-14)) {
        return magnitude * length(v / magnitude);
    }
    return length(v);
}

// `z_wide` is the point's axial coordinate with its low word: the CPU compares the end caps
// and the sides at the unrounded point, so a hit on an apex (radius 0, `z` at the tip) must not
// lose the bits below the f32 `z`, or the side wins the tie the cap wins on the CPU.
fn ct_tool_surface_relative(t: CtTool, rel: vec3<f32>, z_wide: CtWide) -> CtSd {
    let swept = ct_is_swept(t);
    let axis = normalize(t.axis);
    let n = ct_axial_count(t);
    var sweep = axis;
    if (t.sweep_kind == 2u) {
        sweep = normalize(t.sweep_dir - axis * dot(t.sweep_dir, axis));
    }
    if (t.kind == 0u) {
        var q = rel;
        if (swept) { q = q - sweep * clamp(dot(q, sweep), -t.stroke, t.stroke); }
        let r = ct_surface_length(q);
        var normal = vec3<f32>(0.0, 0.0, 1.0);
        if (r > 0.0) { normal = q / r; }
        return CtSd(r - t.rim, normal);
    }
    let z = z_wide.x;
    var q = rel - axis * z;
    if (swept && t.sweep_kind == 2u) {
        q = q - sweep * clamp(dot(q, sweep), -t.stroke, t.stroke);
    }
    let r = ct_surface_length(q);
    let first = ct_axial_point(t, 0u);
    let last = ct_axial_point(t, n - 1u);
    var best = CtSd(ct_add(first.z, -z_wide).x, -axis);
    let far = ct_add(z_wide, -last.z).x;
    if (far > best.sd) { best = CtSd(far, axis); }
    var radial = ct_any_orthonormal(axis);
    if (r > 0.0) { radial = q / r; }
    // On the axis (`r == 0`) a side has no radial direction, so a side that beats the end cap
    // by rounding noise only (an apex, where the two tie exactly on the CPU, which keeps the
    // cap) must not replace it with an arbitrary radial normal.
    var best_is_cap = true;
    let apex_tie = 1e-6 * max(t.half_len, t.rim);
    for (var i = 1u; i < n; i = i + 1u) {
        let lo = ct_axial_point(t, i - 1u);
        let hi = ct_axial_point(t, i);
        let dz = ct_add(hi.z, -lo.z).x;
        if (dz <= 0.0) { continue; }
        let dr = hi.r - lo.r;
        let profile_side = normalize(vec2<f32>(dz, dr) / max(dz, abs(dr)));
        let dz_from_lo = ct_add(z_wide, -lo.z).x;
        // The CPU's `mul_add(-(z - lo) * r)`: the rounded product keeps its error word, so
        // the two products of an apex cancel exactly when `s == -r`.
        let neg_dz = -dz_from_lo;
        let product = neg_dz * profile_side.y;
        let product_error = fma(neg_dz, profile_side.y, -product);
        let sd = fma(r - lo.r, profile_side.x, product) + product_error;
        let tied_cap = best_is_cap && r == 0.0 && sd - best.sd <= apex_tie;
        if (sd > best.sd && !tied_cap) {
            best = CtSd(sd, radial * profile_side.x - axis * profile_side.y);
            best_is_cap = false;
        }
    }
    return best;
}

fn ct_tool_surface(t: CtTool, p: vec3<f32>) -> CtSd {
    let rel = p - t.origin;
    return ct_tool_surface_relative(t, rel, ct_wide(dot(rel, normalize(t.axis))));
}

fn ct_tool_ray_normal(t: CtTool, origin: vec3<f32>, dir: vec3<f32>, time: CtWide) -> vec3<f32> {
    let point = ct_at(ct_difference(origin, t.origin), ct_vec(dir), time);
    let z_wide = ct_dot(point, ct_vec(normalize(t.axis)));
    return ct_tool_surface_relative(t, ct_float(point), z_wide).n;
}

fn ct_tool_contains(t: CtTool, p: vec3<f32>) -> bool {
    return ct_piece_count(t) != 0u && ct_tool_surface(t, p).sd <= 0.0;
}

// Radius of a sphere about `origin` that holds the whole (swept) tool, with a little slack.
// Every piece lies within `half_len + stroke` along the axis and `max radius + stroke`
// across it (an along-axis sweep shifts a piece by `stroke` along the axis, an across-axis
// one by `stroke` across it).
fn ct_reach(t: CtTool) -> f32 {
    let rmax = max(t.rim, max(t.r_neg, t.r_pos));
    let stroke = max(t.stroke, 0.0);
    let ext_a = t.half_len + stroke;
    let ext_r = rmax + stroke;
    return sqrt(fma(ext_a, ext_a, ext_r * ext_r)) * 1.001 + 1e-4;
}

// A conservative reject: `false` only when the whole line misses the bounding sphere, so
// no piece interval can exist. Skips the piece math for most tools on most rays.
fn ct_ray_may_hit(t: CtTool, o: vec3<f32>, dir: vec3<f32>) -> bool {
    if (ct_piece_count(t) == 0u) {
        return false;
    }
    let reach = ct_reach(t);
    let w = cross(o - t.origin, dir);
    let magnitude = length(abs(o) + abs(t.origin));
    let slack = 1e-6 * magnitude;
    return !(length(w) > (reach + slack) * length(dir));
}

// A conservative reject for a point: `false` only when `p` is outside the bounding sphere.
fn ct_point_may_be_inside(t: CtTool, p: vec3<f32>) -> bool {
    if (ct_piece_count(t) == 0u) {
        return false;
    }
    let reach = ct_reach(t);
    let q = p - t.origin;
    return dot(q, q) <= reach * reach;
}
