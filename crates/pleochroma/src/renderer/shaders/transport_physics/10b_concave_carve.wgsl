
// A compensated parameter keeps the bits below the reported f32 hit. Close
// endpoints are compared at the precision of the compensated operations.
alias CtWide = vec2<f32>;

// The error-free transforms below (`ct_sum`, `ct_mul`) are exact only if the compiler keeps
// their rounding structure. WGSL cannot forbid contraction or reassociation, and Mesa's NIR folds
// `(x - (high - yy)) + (y - yy)` and `fma(x, y, -x * y)` to 0 (the low words were all 0 on
// RADV). Adding `CT_OPAQUE_ZERO` to the rounded head makes it a value the compiler cannot relate
// to its operands, so neither identity can be simplified. The zero is +0.0 at run time but is
// loaded from a uniform word, never a constant: a private variable that is never assigned is
// itself a constant and would be folded. Every entry that reaches these functions sets it first
// with `ct_opaque_init` (`intersect_ray`, the interior exit queries, `scene_any_tool_contains`,
// `wt_intersect`).
var<private> CT_OPAQUE_ZERO: f32;

// `word` is any uniform value below 2^31 whose bits the compiler cannot know. The sign bit of
// such a word is clear, so the result is +0.0.
fn ct_opaque_init(word: u32) {
    CT_OPAQUE_ZERO = bitcast<f32>(word & 0x80000000u);
}

fn ct_wide(x: f32) -> CtWide {
    return CtWide(x, 0.0);
}

fn ct_sum(x: f32, y: f32) -> CtWide {
    let high = (x + y) + CT_OPAQUE_ZERO;
    let yy = high - x;
    let low = (x - (high - yy)) + (y - yy);
    return CtWide(high, low);
}

fn ct_add(x: CtWide, y: CtWide) -> CtWide {
    let sum = ct_sum(x.x, y.x);
    return ct_sum(sum.x, sum.y + (x.y + y.y));
}

fn ct_mul(x: CtWide, y: CtWide) -> CtWide {
    let high = (x.x * y.x) + CT_OPAQUE_ZERO;
    return ct_sum(high, fma(x.x, y.x, -high) + (x.x * y.y + x.y * y.x));
}

fn ct_div(x: CtWide, y: CtWide) -> CtWide {
    let high = (x.x / y.x) + CT_OPAQUE_ZERO;
    let rest = ct_add(x, -ct_mul(ct_wide(high), y));
    return ct_sum(high, rest.x / y.x);
}

fn ct_sqrt(x: CtWide) -> CtWide {
    let high = sqrt(x.x) + CT_OPAQUE_ZERO;
    let error = ct_add(x, -ct_mul(ct_wide(high), ct_wide(high)));
    return ct_sum(high, error.x / (2.0 * high));
}

fn ct_cmp(x: CtWide, y: CtWide) -> i32 {
    let delta = ct_add(x, -y).x;
    let bound = 1.5e-14 * max(abs(x.x), abs(y.x));
    if (delta < -bound) { return -1; }
    if (delta > bound) { return 1; }
    return 0;
}

fn ct_min(x: CtWide, y: CtWide) -> CtWide {
    return select(y, x, ct_cmp(x, y) <= 0);
}

fn ct_max(x: CtWide, y: CtWide) -> CtWide {
    return select(y, x, ct_cmp(x, y) >= 0);
}

struct CtVec {
    x: CtWide,
    y: CtWide,
    z: CtWide,
}

fn ct_vec(x: vec3<f32>) -> CtVec {
    return CtVec(ct_wide(x.x), ct_wide(x.y), ct_wide(x.z));
}

fn ct_difference(x: vec3<f32>, y: vec3<f32>) -> CtVec {
    return CtVec(ct_sum(x.x, -y.x), ct_sum(x.y, -y.y), ct_sum(x.z, -y.z));
}

fn ct_dot(x: CtVec, y: CtVec) -> CtWide {
    return ct_add(ct_add(ct_mul(x.x, y.x), ct_mul(x.y, y.y)), ct_mul(x.z, y.z));
}

fn ct_at(x: CtVec, d: CtVec, time: CtWide) -> CtVec {
    return CtVec(ct_add(x.x, ct_mul(d.x, time)), ct_add(x.y, ct_mul(d.y, time)),
        ct_add(x.z, ct_mul(d.z, time)));
}

fn ct_negative(x: CtVec) -> CtVec {
    return CtVec(-x.x, -x.y, -x.z);
}

fn ct_cross(x: CtVec, y: CtVec) -> CtVec {
    return CtVec(
        ct_add(ct_mul(x.y, y.z), -ct_mul(x.z, y.y)),
        ct_add(ct_mul(x.z, y.x), -ct_mul(x.x, y.z)),
        ct_add(ct_mul(x.x, y.y), -ct_mul(x.y, y.x)));
}

fn ct_float(x: CtVec) -> vec3<f32> {
    return vec3<f32>(x.x.x, x.y.x, x.z.x);
}

fn ct_plane_distance(n: vec3<f32>, d: f32, origin: vec3<f32>, dir: vec3<f32>) -> CtWide {
    let normal = ct_vec(n);
    let side = ct_add(ct_dot(normal, ct_vec(origin)), ct_wide(d));
    return ct_div(-side, ct_dot(normal, ct_vec(dir)));
}
// ---- ray intervals: geometry::tool::interval ----

fn ct_ball_interval(o: CtVec, dir: CtVec, radius: f32) -> CtInterval {
    let a = ct_dot(dir, dir);
    if (a.x == 0.0) { return ct_none(); }
    let offset = ct_div(-ct_dot(o, dir), a);
    let near = ct_at(o, dir, offset);
    let r = ct_wide(radius);
    var half = ct_wide(0.0);
    if (radius < 1e-14 || radius > 1e14) {
        // Form the discriminant in radius units when geometric squares would
        // risk underflow or overflow. A coordinate already outside is a miss.
        if (max(abs(near.x.x), max(abs(near.y.x), abs(near.z.x))) > radius) { return ct_none(); }
        let scaled = CtVec(ct_div(near.x, r), ct_div(near.y, r), ct_div(near.z, r));
        let one = ct_wide(1.0);
        let sq = ct_dot(scaled, scaled);
        if (ct_cmp(sq, one) >= 0) { return ct_none(); }
        half = ct_mul(r, ct_sqrt(ct_div(ct_add(one, -sq), a)));
    } else {
        let r_sq = ct_mul(r, r);
        let near_sq = ct_dot(near, near);
        if (ct_cmp(r_sq, near_sq) <= 0) { return ct_none(); }
        half = ct_sqrt(ct_div(ct_add(r_sq, -near_sq), a));
    }
    return ct_some(ct_add(offset, -half), ct_add(offset, half));
}

fn ct_cap_range(z: CtWide, dz: CtWide, hl: f32) -> CtInterval {
    let h = ct_wide(hl);
    if (dz.x == 0.0) {
        if (ct_cmp(z, -h) >= 0 && ct_cmp(z, h) <= 0) {
            return ct_some(ct_wide(-CT_BIG), ct_wide(CT_BIG));
        }
        return ct_none();
    }
    let a = ct_div(ct_add(-h, -z), dz);
    let b = ct_div(ct_add(h, -z), dz);
    return ct_some(ct_min(a, b), ct_max(a, b));
}

fn ct_clip(lo: CtWide, hi: CtWide, caps: CtInterval) -> CtInterval {
    let l = ct_max(lo, caps.lo);
    let h = ct_min(hi, caps.hi);
    if (ct_cmp(l, h) < 0) { return ct_some(l, h); }
    return ct_none();
}

fn ct_radial_range(a: CtWide, b: CtWide, c: CtWide, caps: CtInterval) -> CtInterval {
    let lower = ct_wide(-CT_BIG);
    let upper = ct_wide(CT_BIG);
    if (a.x == 0.0) {
        if (b.x == 0.0) {
            if (c.x < 0.0) { return caps; }
            return ct_none();
        }
        let t = ct_div(-0.5 * c, b);
        if (b.x > 0.0) { return ct_clip(lower, t, caps); }
        return ct_clip(t, upper, caps);
    }
    let square = ct_mul(b, b);
    let product = ct_mul(a, c);
    if (ct_cmp(square, product) <= 0) {
        if (a.x < 0.0) { return caps; }
        return ct_none();
    }
    let disc = ct_sqrt(ct_add(square, -product));
    let q = -ct_add(b, select(disc, -disc, b.x < 0.0));
    let x = ct_div(q, a);
    let y = ct_div(c, q);
    let lo = ct_min(x, y);
    let hi = ct_max(x, y);
    if (a.x > 0.0) { return ct_clip(lo, hi, caps); }
    let left = ct_clip(lower, lo, caps);
    let right = ct_clip(hi, upper, caps);
    if (left.hit && right.hit) {
        // Only the physical nappe lies within the cap slab. If a rounded
        // tip admits both, keep the longer physical branch.
        if (ct_cmp(ct_add(left.hi, -left.lo), ct_add(right.hi, -right.lo)) >= 0) {
            return left;
        }
    } else if (left.hit) {
        return left;
    }
    return right;
}

fn ct_unit(v: CtVec) -> CtVec {
    let len = ct_sqrt(ct_dot(v, v));
    return CtVec(ct_div(v.x, len), ct_div(v.y, len), ct_div(v.z, len));
}

fn ct_normalized_frustum_interval(o: CtVec, dir: CtVec, pc: CtPiece) -> CtInterval {
    let axis = ct_unit(ct_vec(pc.a));
    let z = ct_dot(o, axis);
    let dz = ct_dot(dir, axis);
    let caps = ct_cap_range(z, dz, pc.hl);
    if (!caps.hit) { return caps; }
    let radial = ct_at(o, axis, -z);
    let motion = ct_at(dir, axis, -dz);
    let speed_sq = ct_dot(motion, motion);
    var offset = ct_wide(0.0);
    if (speed_sq.x > 0.0) {
        offset = ct_min(caps.hi, ct_max(caps.lo, ct_div(-ct_dot(radial, motion), speed_sq)));
    } else if (dz.x != 0.0) {
        offset = ct_div(-z, dz);
    }
    let p = ct_at(radial, motion, offset);
    let h = ct_wide(pc.hl);
    let local_z = ct_min(h, ct_max(-h, ct_add(z, ct_mul(dz, offset))));
    let slope = ct_div(ct_sum(pc.r1 * 0.5, -pc.r0 * 0.5), h);
    let radius = ct_add(ct_sum(pc.r0 * 0.5, pc.r1 * 0.5), ct_mul(slope, local_z));
    let rate = ct_mul(slope, dz);
    let a = ct_add(speed_sq, -ct_mul(rate, rate));
    let b = ct_add(ct_dot(p, motion), -ct_mul(rate, radius));
    let c = ct_add(ct_dot(p, p), -ct_mul(radius, radius));
    let iv = ct_radial_range(a, b, c,
        ct_some(ct_add(caps.lo, -offset), ct_add(caps.hi, -offset)));
    if (!iv.hit) { return iv; }
    return ct_some(ct_add(iv.lo, offset), ct_add(iv.hi, offset));
}

fn ct_frustum_interval(o: CtVec, dir: CtVec, pc: CtPiece) -> CtInterval {
    let magnitude = max(pc.hl, max(pc.r0, pc.r1));
    if (magnitude >= 1e-14 && magnitude <= 1e14) {
        return ct_normalized_frustum_interval(o, dir, pc);
    }
    // Normalize spatial quantities by a power of two before squaring.
    // The local ray t then uses the same units as the normalized shape.
    let exponent = bitcast<f32>(bitcast<u32>(magnitude) & 0x7f800000u);
    let scale = ct_wide(max(exponent, 1.17549435e-38));
    let local = CtVec(ct_div(o.x, scale), ct_div(o.y, scale), ct_div(o.z, scale));
    var scaled = pc;
    scaled.hl = pc.hl / scale.x;
    scaled.r0 = pc.r0 / scale.x;
    scaled.r1 = pc.r1 / scale.x;
    let iv = ct_normalized_frustum_interval(local, dir, scaled);
    if (!iv.hit) { return iv; }
    return ct_some(ct_mul(iv.lo, scale), ct_mul(iv.hi, scale));
}

fn ct_wedge_face(n: CtVec, e: CtWide, o: CtVec, dir: CtVec, iv: CtInterval) -> CtInterval {
    let denom = ct_dot(n, dir);
    let side = ct_add(ct_dot(n, o), e);
    if (denom.x < 0.0) {
        return ct_some(ct_max(iv.lo, ct_div(-side, denom)), iv.hi);
    }
    if (denom.x > 0.0) {
        return ct_some(iv.lo, ct_min(iv.hi, ct_div(-side, denom)));
    }
    if (side.x > 0.0) { return ct_none(); }
    return iv;
}

fn ct_wedge_interval(o: CtVec, dir: CtVec, pc: CtPiece) -> CtInterval {
    let axis = ct_unit(ct_vec(pc.a));
    let guide = ct_vec(pc.d);
    let along = ct_unit(ct_at(guide, axis, -ct_dot(guide, axis)));
    let across = ct_cross(axis, along);
    let slope = ct_div(ct_sum(pc.r1 * 0.5, -pc.r0 * 0.5), ct_wide(pc.hl));
    let minus_r = -ct_sum(pc.r0, pc.r1) * 0.5;
    var iv = ct_some(ct_wide(-CT_BIG), ct_wide(CT_BIG));
    iv = ct_wedge_face(axis, ct_wide(-pc.hl), o, dir, iv);
    if (!iv.hit) { return iv; }
    iv = ct_wedge_face(ct_negative(axis), ct_wide(-pc.hl), o, dir, iv);
    if (!iv.hit) { return iv; }
    iv = ct_wedge_face(along, ct_wide(-pc.s), o, dir, iv);
    if (!iv.hit) { return iv; }
    iv = ct_wedge_face(ct_negative(along), ct_wide(-pc.s), o, dir, iv);
    if (!iv.hit) { return iv; }
    iv = ct_wedge_face(ct_at(across, axis, -slope), minus_r, o, dir, iv);
    if (!iv.hit) { return iv; }
    iv = ct_wedge_face(ct_at(ct_negative(across), axis, -slope), minus_r, o, dir, iv);
    if (ct_cmp(iv.lo, iv.hi) < 0) { return iv; }
    return ct_none();
}

fn ct_piece_interval(pc: CtPiece, origin: vec3<f32>, dir: vec3<f32>) -> CtInterval {
    var o = ct_difference(origin, pc.c);
    let d = ct_vec(dir);
    if (pc.z_shift.x != 0.0) {
        o = ct_at(o, ct_unit(ct_vec(pc.a)), -pc.z_shift);
    }
    if (pc.d_shift != 0.0) {
        let axis = ct_unit(ct_vec(pc.a));
        let guide = ct_vec(pc.d);
        let along = ct_unit(ct_at(guide, axis, -ct_dot(guide, axis)));
        o = ct_at(o, along, ct_wide(-pc.d_shift));
    }
    if (pc.shape == 0u) { return ct_ball_interval(o, d, pc.r0); }
    if (pc.shape == 1u) { return ct_frustum_interval(o, d, pc); }
    return ct_wedge_interval(o, d, pc);
}


// ---- the carve ----
//
// The stone is `[a, b]` (the polyhedron's slab interval along the ray) minus the union of
// the tool intervals. `ct_carve_begin` starts at `CT_T_FLOOR` (or at `a` when the ray
// starts outside the slab); each `ct_carve_step` takes one scan of the tools at `pos` and
// either settles the answer or moves `pos` to the end of the tool union covering it.

fn ct_scan_init() -> CtScan {
    var s = CtScan();
    s.covered = false;
    s.cover_end = ct_wide(-CT_BIG);
    s.cover_k = 0u;
    s.next_c = ct_wide(CT_BIG);
    s.next_k = 0u;
    s.tied = false;
    s.tie_k = 0u;
    return s;
}

// Folds tool `k`'s interval into the scan at position `pos`. A tool covers `pos` when
// `lo <= pos < hi`; the covering tool with the largest `hi` ends the blocked stretch. A
// tool starting after `pos` is a candidate for the next entry; the earliest wins.
//
// Tie rule: a surface shared by several tools belongs to the lowest tool index, whatever the
// ray's start and the scan order. Tools are folded in ascending index, so an equal `hi` or `lo`
// keeps the earlier (lower) tool. A tool that ends exactly at `pos` was not covering when the
// stretch began, so the scan records the lowest such tool (`tied`), and `ct_carve_step` lets it
// own the exit surface when it is lower than the tool that ended the stretch.
fn ct_scan_add(s_in: CtScan, k: u32, iv: CtInterval, pos: CtWide) -> CtScan {
    var s = s_in;
    if (!iv.hit || ct_cmp(iv.lo, iv.hi) >= 0) {
        return s;
    }
    if (ct_cmp(iv.lo, pos) <= 0 && ct_cmp(pos, iv.hi) < 0) {
        if (!s.covered || ct_cmp(iv.hi, s.cover_end) > 0) {
            s.cover_end = iv.hi;
            s.cover_k = k;
        }
        s.covered = true;
    } else if (ct_cmp(iv.lo, pos) > 0) {
        if (ct_cmp(iv.lo, s.next_c) < 0) {
            s.next_c = iv.lo;
            s.next_k = k;
        }
    } else if (ct_cmp(iv.hi, pos) == 0 && !s.tied) {
        s.tied = true;
        s.tie_k = k;
    }
    return s;
}

fn ct_carve_begin(a: CtWide, b: CtWide) -> CtCarve {
    var st = CtCarve();
    st.state = CT_STATE_SCAN;
    st.pos = ct_wide(CT_T_FLOOR);
    st.start_kind = 0u;
    st.start_k = 0u;
    st.hit_t = ct_wide(0.0);
    st.hit_k = 0u;
    st.entering = false;
    if (ct_cmp(a, b) >= 0 || ct_cmp(st.pos, b) >= 0) {
        st.state = CT_STATE_MISS;
    } else if (ct_cmp(st.pos, a) < 0) {
        // Outside the slab: the stone can only begin at the near plane or later.
        st.pos = a;
        st.start_kind = 1u;
    }
    return st;
}

fn ct_carve_step(st_in: CtCarve, acc: CtScan, b: CtWide) -> CtCarve {
    var st = st_in;
    if (acc.covered) {
        // Blocked by a tool: the stone resumes where the tool union ends.
        st.pos = acc.cover_end;
        st.start_kind = 2u;
        st.start_k = acc.cover_k;
        if (ct_cmp(st.pos, b) >= 0) {
            st.state = CT_STATE_MISS;
        }
        return st;
    }
    if (st.start_kind == 1u) {
        // Air to material at the near plane.
        st.state = CT_STATE_HIT_NEAR;
        st.hit_t = st.pos;
        st.entering = true;
        return st;
    }
    if (st.start_kind == 2u) {
        st.state = CT_STATE_HIT_TOOL;
        st.hit_t = st.pos;
        st.hit_k = select(st.start_k, acc.tie_k, acc.tied && acc.tie_k < st.start_k);
        // Cavity to material where the tool union ends.
        st.entering = true;
        return st;
    }
    // The ray starts inside the material: it leaves at the earlier of the far plane and the
    // next tool entry.
    if (ct_cmp(acc.next_c, b) < 0) {
        st.state = CT_STATE_HIT_TOOL;
        st.hit_t = acc.next_c;
        st.hit_k = acc.next_k;
        // Material to cavity at the next tool entry.
        st.entering = false;
        return st;
    }
    st.state = CT_STATE_HIT_FAR;
    st.hit_t = b;
    st.entering = false;
    return st;
}

// ---- the per-ray tool mask ----
//
// The tools that can still matter to one ray's carve, one bit per tool in four `u32` words
// (128 tools). A carve tests every tool's bounding sphere once, then each scan visits only the
// tools whose bit is set and clears the bit of a tool that lies behind the scan position
// (positions only grow). No array, no dynamic vector index.

struct CtMask {
    w0: u32,
    w1: u32,
    w2: u32,
    w3: u32,
}

fn ct_mask_empty() -> CtMask {
    return CtMask(0u, 0u, 0u, 0u);
}

fn ct_mask_set(m_in: CtMask, k: u32) -> CtMask {
    var m = m_in;
    let bit = 1u << (k & 31u);
    let w = k >> 5u;
    if (w == 0u) {
        m.w0 = m.w0 | bit;
    } else if (w == 1u) {
        m.w1 = m.w1 | bit;
    } else if (w == 2u) {
        m.w2 = m.w2 | bit;
    } else {
        m.w3 = m.w3 | bit;
    }
    return m;
}

fn ct_mask_clear(m_in: CtMask, k: u32) -> CtMask {
    var m = m_in;
    let bit = ~(1u << (k & 31u));
    let w = k >> 5u;
    if (w == 0u) {
        m.w0 = m.w0 & bit;
    } else if (w == 1u) {
        m.w1 = m.w1 & bit;
    } else if (w == 2u) {
        m.w2 = m.w2 & bit;
    } else {
        m.w3 = m.w3 & bit;
    }
    return m;
}

fn ct_mask_word(m: CtMask, w: u32) -> u32 {
    if (w == 0u) {
        return m.w0;
    }
    if (w == 1u) {
        return m.w1;
    }
    if (w == 2u) {
        return m.w2;
    }
    return m.w3;
}

fn ct_mask_count(m: CtMask) -> u32 {
    return countOneBits(m.w0) + countOneBits(m.w1) + countOneBits(m.w2) + countOneBits(m.w3);
}

// ---- the backward carve: `intersect_stone::lost_interior_exit` ----
//
// An interior ray the forward carve loses has its exit within `CT_T_FLOOR` of the origin. The
// exit is the end of the last stretch of material at or before `CT_T_FLOOR`. The walk starts at
// `min(b, CT_T_FLOOR)` and moves back over every tool interval that covers the position
// (`lo < pos <= hi`), to that interval's `lo`; a position no tool covers settles the answer.

struct CtExit {
    pos: CtWide,
    // 0 none (the walk started inside the slab), 1 the far plane, 2 the tool `k`.
    kind: u32,
    k: u32,
    settled: bool,
}

struct CtBackScan {
    covered: bool,
    lo: CtWide,
    k: u32,
    // The lowest-index tool whose interval starts exactly at `pos` (it no longer covers it).
    tied: bool,
    tie_k: u32,
}

fn ct_exit_begin(b: CtWide) -> CtExit {
    var e = CtExit();
    e.pos = ct_wide(CT_T_FLOOR);
    e.kind = 0u;
    e.k = 0u;
    e.settled = false;
    if (ct_cmp(b, e.pos) <= 0) {
        e.pos = b;
        e.kind = 1u;
    }
    return e;
}

fn ct_exit_scan_init() -> CtBackScan {
    var s = CtBackScan();
    s.covered = false;
    s.lo = ct_wide(CT_BIG);
    s.k = 0u;
    s.tied = false;
    s.tie_k = 0u;
    return s;
}

// Folds tool `k`'s interval into the backward scan at `pos`: a tool covers `pos` when
// `lo < pos <= hi`; the covering tool with the smallest `lo` ends the blocked stretch.
fn ct_exit_scan_add(s_in: CtBackScan, k: u32, iv: CtInterval, e: CtExit) -> CtBackScan {
    var s = s_in;
    if (!iv.hit) {
        return s;
    }
    let start = ct_cmp(iv.lo, e.pos);
    let end = ct_cmp(e.pos, iv.hi);
    // At the restart floor inspect the right-hand occupancy first. Later
    // scans inspect the left so touching cutter intervals stay joined.
    let covers = select(start < 0 && end <= 0, start <= 0 && end < 0, e.kind == 0u);
    if (covers) {
        if (!s.covered || ct_cmp(iv.lo, s.lo) < 0) {
            s.lo = iv.lo;
            s.k = k;
        }
        s.covered = true;
    } else if (iv.hit && ct_cmp(iv.lo, e.pos) == 0 && !s.tied) {
        // The same tie rule as the forward scan: a surface shared by several tools belongs to
        // the lowest index, so a tool that starts exactly at `pos` may own the exit.
        s.tied = true;
        s.tie_k = k;
    }
    return s;
}

fn ct_exit_step(e_in: CtExit, acc: CtBackScan) -> CtExit {
    var e = e_in;
    if (acc.covered) {
        e.pos = acc.lo;
        e.kind = 2u;
        e.k = acc.k;
    } else {
        e.settled = true;
        if (e.kind == 2u && acc.tied && acc.tie_k < e.k) {
            e.k = acc.tie_k;
        }
    }
    return e;
}

// `true` when a settled walk is a real exit: some boundary was reached, the stretch of
// material before it is non-empty (`pos > a`) and the boundary is within `1e-4` of the origin.
fn ct_exit_found(e: CtExit, a: CtWide) -> bool {
    return e.settled && e.kind != 0u && ct_cmp(e.pos, a) > 0 && ct_cmp(e.pos, ct_wide(-CT_T_FLOOR)) >= 0;
}
