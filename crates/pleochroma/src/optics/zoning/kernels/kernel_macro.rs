// The kernel macro `zone_kernel_impl!`, instantiated in the parent module (`kernels`) as `k64` and
// `k32`; the names it uses (`FromF64`, `K_*`, `axis_reference`, ...) resolve there.

/// One source for the f64 reference and the f32 WGSL twin: no fma, fixed op order.
macro_rules! zone_kernel_impl {
    ($modname:ident, $f:ty, $pi:expr, $gl_x:expr, $gl_w:expr, { $($extra:item)* }) => {
        pub(super) mod $modname {
            use super::{
                FromF64, K_CYL, K_HALF, K_NONE, K_PRISM, K_SECTOR, K_SLAB, SOFT_SUBDIV, SPAN_CAP,
                axis_reference,
            };
            use crate::optics::zoning::{MAX_PRISM_SIDES, MAX_ZONES, ZoneShape, ZonedAbsorption};
            use glam::{DMat3, DVec3};

            type F = $f;
            pub(super) type V3 = [F; 3];

            const TWO_PI: F = 2.0 * $pi;

            /// 8-point Gauss-Legendre nodes on [-1, 1], ascending.
            pub(super) const GL_X: [F; 8] = $gl_x;
            /// The matching weights (sum 2).
            pub(super) const GL_W: [F; 8] = $gl_w;

            const MAX_SIDES: usize = MAX_PRISM_SIDES as usize;
            const BP_SHARP: usize = 2 + MAX_ZONES * SPAN_CAP * 2;
            const BP_SOFT: usize = 2 + MAX_ZONES * (2 * SPAN_CAP * 2 + 1);

            fn v3(v: DVec3) -> V3 {
                [F::from_f64(v.x), F::from_f64(v.y), F::from_f64(v.z)]
            }

            fn dot(a: V3, b: V3) -> F {
                let x = a[0] * b[0];
                let y = a[1] * b[1];
                let z = a[2] * b[2];
                x + y + z
            }

            fn dot2(a: [F; 2], b: [F; 2]) -> F {
                let x = a[0] * b[0];
                let y = a[1] * b[1];
                x + y
            }

            /// `base + t * step`, the product rounded first (no fused multiply-add).
            fn offset_by(base: F, t: F, step: F) -> F {
                let moved = t * step;
                base + moved
            }

            fn cross2(a: [F; 2], b: [F; 2]) -> F {
                let forward = a[0] * b[1];
                let backward = a[1] * b[0];
                forward - backward
            }

            /// Up to `SPAN_CAP` sorted, disjoint spans of the segment parameter `t` in [0, 1].
            #[derive(Clone, Copy)]
            pub(super) struct Spans {
                n: usize,
                s: [[F; 2]; SPAN_CAP],
            }

            impl Spans {
                const EMPTY: Self = Self {
                    n: 0,
                    s: [[0.0; 2]; SPAN_CAP],
                };

                /// The span `[lo, hi]` clipped to [0, 1]; empty when it has no length.
                fn one(lo: F, hi: F) -> Self {
                    let lo = lo.max(0.0);
                    let hi = hi.min(1.0);
                    if hi > lo {
                        let mut out = Self::EMPTY;
                        out.s[0] = [lo, hi];
                        out.n = 1;
                        out
                    } else {
                        Self::EMPTY
                    }
                }

                fn full() -> Self {
                    Self::one(0.0, 1.0)
                }

                const fn push(&mut self, lo: F, hi: F) {
                    if self.n < SPAN_CAP {
                        self.s[self.n] = [lo, hi];
                        self.n += 1;
                    }
                }

                fn intersect(self, other: Self) -> Self {
                    let mut out = Self::EMPTY;
                    for i in 0..self.n {
                        for j in 0..other.n {
                            let lo = self.s[i][0].max(other.s[j][0]);
                            let hi = self.s[i][1].min(other.s[j][1]);
                            if hi > lo {
                                out.push(lo, hi);
                            }
                        }
                    }
                    out
                }

                fn subtract_one(self, lo: F, hi: F) -> Self {
                    if hi <= lo {
                        return self;
                    }
                    let mut out = Self::EMPTY;
                    for i in 0..self.n {
                        let a = self.s[i][0];
                        let b = self.s[i][1];
                        let left_hi = b.min(lo);
                        if left_hi > a {
                            out.push(a, left_hi);
                        }
                        let right_lo = a.max(hi);
                        if b > right_lo {
                            out.push(right_lo, b);
                        }
                    }
                    out
                }

                fn subtract(self, other: Self) -> Self {
                    let mut cur = self;
                    for j in 0..other.n {
                        cur = cur.subtract_one(other.s[j][0], other.s[j][1]);
                    }
                    cur
                }

                fn covers(self, a: F, b: F) -> bool {
                    for i in 0..self.n {
                        if a >= self.s[i][0] && b <= self.s[i][1] {
                            return true;
                        }
                    }
                    false
                }
            }

            /// `{ t in [0, 1] : a + b t >= 0 }`.
            fn ge0(a: F, b: F, closed: bool) -> Spans {
                if b == 0.0 {
                    return if a > 0.0 || (closed && a == 0.0) {
                        Spans::full()
                    } else {
                        Spans::EMPTY
                    };
                }
                let t = -a / b;
                if b > 0.0 {
                    Spans::one(t, 1.0)
                } else {
                    Spans::one(0.0, t)
                }
            }

            /// `{ t : |q0 + t qd| <= r }`, solved about the closest approach (no cancellation).
            fn disc(q0: [F; 2], qd: [F; 2], r: F, closed: bool) -> Spans {
                if r <= 0.0 {
                    return Spans::EMPTY;
                }
                let a = dot2(qd, qd);
                let r_sq = r * r;
                if a == 0.0 {
                    let c = dot2(q0, q0).sqrt();
                    return if c < r || (closed && c == r) {
                        Spans::full()
                    } else {
                        Spans::EMPTY
                    };
                }
                let tc = -dot2(q0, qd) / a;
                let cx = offset_by(q0[0], tc, qd[0]);
                let cy = offset_by(q0[1], tc, qd[1]);
                let closest_sq = dot2([cx, cy], [cx, cy]);
                let rem = r_sq - closest_sq;
                if rem <= 0.0 {
                    return Spans::EMPTY;
                }
                let half = (rem / a).sqrt();
                Spans::one(tc - half, tc + half)
            }

            /// `{ t : gauge(q0 + t qd) <= r }` for the regular polygon of apothem `r`, whose side
            /// normals `(cos, sin)` are `sides`.
            fn polygon(q0: [F; 2], qd: [F; 2], sides: &[[F; 2]], r: F, closed: bool) -> Spans {
                if r <= 0.0 {
                    return Spans::EMPTY;
                }
                let mut s = Spans::full();
                for side in sides {
                    let m0 = dot2(*side, q0);
                    let md = dot2(*side, qd);
                    s = s.intersect(ge0(r - m0, -md, closed));
                }
                s
            }

            fn polygon_gauge(q: [F; 2], sides: &[[F; 2]]) -> F {
                let mut g = -F::MAX;
                for side in sides {
                    let m = dot2(*side, q);
                    if m > g {
                        g = m;
                    }
                }
                g
            }

            /// One zone, flattened: the form a GPU zone table holds.
            #[derive(Clone, Copy)]
            pub(super) struct Flat {
                kind: u32,
                n_sides: u32,
                /// Axis point.
                p: V3,
                /// Plane normal or axis direction.
                d: V3,
                /// Axis reference directions.
                u: V3,
                v: V3,
                /// Half space: offset. Slab: `offset_min`. Tube/prism: `r_in`.
                x0: F,
                /// Slab: `offset_max`. Tube/prism: `r_out`.
                x1: F,
                /// Prism: phase.
                x2: F,
                /// Sector: unit direction of `angle_from` and `angle_to` in the (u, v) plane.
                e0: [F; 2],
                e1: [F; 2],
                /// Sector: span above pi (the wedge is the complement of a convex one).
                wide: bool,
                /// Sector: span of a full turn.
                full: bool,
                /// Prism: the `(cos, sin)` of the side normal angles `phase + 2 pi k / n_sides`,
                /// evaluated once when the kernel is built.
                sides: [[F; 2]; MAX_SIDES],
            }

            impl Flat {
                const NONE: Self = Self {
                    kind: K_NONE,
                    n_sides: 0,
                    p: [0.0; 3],
                    d: [0.0; 3],
                    u: [0.0; 3],
                    v: [0.0; 3],
                    x0: 0.0,
                    x1: 0.0,
                    x2: 0.0,
                    e0: [0.0; 2],
                    e1: [0.0; 2],
                    wide: false,
                    full: false,
                    sides: [[0.0; 2]; MAX_SIDES],
                };

                /// The side normals of a prism zone (empty for every other kind).
                fn side_normals(&self) -> &[[F; 2]] {
                    &self.sides[..(self.n_sides as usize).min(MAX_SIDES)]
                }

                fn set_axis(&mut self, point: DVec3, dir: DVec3) {
                    let (u, v) = axis_reference(dir);
                    self.p = v3(point);
                    self.d = v3(dir);
                    self.u = v3(u);
                    self.v = v3(v);
                }

                fn from_shape(shape: &ZoneShape) -> Self {
                    let mut z = Self::NONE;
                    match shape {
                        ZoneShape::HalfSpace { normal, offset } => {
                            z.kind = K_HALF;
                            z.d = v3(*normal);
                            z.x0 = F::from_f64(*offset);
                        }
                        ZoneShape::Slab {
                            normal,
                            offset_min,
                            offset_max,
                        } => {
                            z.kind = K_SLAB;
                            z.d = v3(*normal);
                            z.x0 = F::from_f64(*offset_min);
                            z.x1 = F::from_f64(*offset_max);
                        }
                        ZoneShape::CoaxialCylinder {
                            axis_point,
                            axis_dir,
                            r_in,
                            r_out,
                        } => {
                            z.kind = K_CYL;
                            z.set_axis(*axis_point, *axis_dir);
                            z.x0 = F::from_f64(*r_in);
                            z.x1 = F::from_f64(*r_out);
                        }
                        ZoneShape::CoaxialPrism {
                            axis_point,
                            axis_dir,
                            n_sides,
                            r_in,
                            r_out,
                            phase,
                        } => {
                            z.kind = K_PRISM;
                            z.set_axis(*axis_point, *axis_dir);
                            z.n_sides = *n_sides;
                            z.x0 = F::from_f64(*r_in);
                            z.x1 = F::from_f64(*r_out);
                            z.x2 = F::from_f64(*phase);
                            for k in 0..(*n_sides as usize).min(MAX_SIDES) {
                                let ang = z.x2 + TWO_PI * (k as F) / F::from_f64(f64::from(*n_sides));
                                z.sides[k] = [ang.cos(), ang.sin()];
                            }
                        }
                        ZoneShape::Sector {
                            axis_point,
                            axis_dir,
                            angle_from,
                            angle_to,
                        } => {
                            z.kind = K_SECTOR;
                            z.set_axis(*axis_point, *axis_dir);
                            let span = *angle_to - *angle_from;
                            z.wide = span > std::f64::consts::PI;
                            z.full = span >= std::f64::consts::TAU - 1e-12;
                            z.e0 = [F::from_f64(angle_from.cos()), F::from_f64(angle_from.sin())];
                            z.e1 = [F::from_f64(angle_to.cos()), F::from_f64(angle_to.sin())];
                        }
                        ZoneShape::MeshShell { .. } => {}
                    }
                    z
                }
            }

            /// The segment's 2-D position about the zone axis: `(q0, qd)` with `q(t) = q0 + t qd`.
            fn q_of(z: &Flat, p0: V3, dv: V3) -> ([F; 2], [F; 2]) {
                let r0 = [p0[0] - z.p[0], p0[1] - z.p[1], p0[2] - z.p[2]];
                ([dot(r0, z.u), dot(r0, z.v)], [dot(dv, z.u), dot(dv, z.v)])
            }

            /// `{ t in [0, 1] : sd_z(p(t)) >= c }`; `c = 0` is the sharp zone.
            fn zone_spans(z: &Flat, p0: V3, dv: V3, c: F) -> Spans {
                match z.kind {
                    K_HALF => ge0(dot(z.d, p0) - z.x0 - c, dot(z.d, dv), true),
                    K_SLAB => {
                        let np = dot(z.d, p0);
                        let nd = dot(z.d, dv);
                        ge0(np - z.x0 - c, nd, true).intersect(ge0(z.x1 - np - c, -nd, true))
                    }
                    K_CYL | K_PRISM => {
                        let (q0, qd) = q_of(z, p0, dv);
                        let outer = if z.kind == K_CYL {
                            disc(q0, qd, z.x1 - c, true)
                        } else {
                            polygon(q0, qd, z.side_normals(), z.x1 - c, true)
                        };
                        if z.x0 > 0.0 && z.x0 + c > 0.0 {
                            let inner = if z.kind == K_CYL {
                                disc(q0, qd, z.x0 + c, false)
                            } else {
                                polygon(q0, qd, z.side_normals(), z.x0 + c, false)
                            };
                            outer.subtract(inner)
                        } else {
                            outer
                        }
                    }
                    K_SECTOR => {
                        if z.full {
                            return Spans::full();
                        }
                        let (q0, qd) = q_of(z, p0, dv);
                        if z.wide {
                            // Complement of the convex wedge from angle_to round to angle_from.
                            let w = ge0(cross2(z.e1, q0) + c, cross2(z.e1, qd), false)
                                .intersect(ge0(cross2(q0, z.e0) + c, cross2(qd, z.e0), false));
                            Spans::full().subtract(w)
                        } else {
                            ge0(cross2(z.e0, q0) - c, cross2(z.e0, qd), true)
                                .intersect(ge0(cross2(q0, z.e1) - c, cross2(qd, z.e1), true))
                        }
                    }
                    _ => Spans::EMPTY,
                }
            }

            /// The segment's 2-D position about the axis of an axial zone, `(q0, qd)`; zeros for a
            /// zone that has no axis. The input of [`depth_with`], so a caller that asks for many
            /// depths along one segment projects it once.
            fn segment_q(z: &Flat, p0: V3, dv: V3) -> ([F; 2], [F; 2]) {
                if matches!(z.kind, K_CYL | K_PRISM | K_SECTOR) {
                    q_of(z, p0, dv)
                } else {
                    ([0.0; 2], [0.0; 2])
                }
            }

            /// Signed depth into the zone at `p(t)` (positive inside, zero on the boundary).
            fn depth(z: &Flat, p0: V3, dv: V3, t: F) -> F {
                depth_with(z, p0, dv, segment_q(z, p0, dv), t)
            }

            /// [`depth`] with the segment's projection `q` (from [`segment_q`]) already computed.
            fn depth_with(z: &Flat, p0: V3, dv: V3, segment: ([F; 2], [F; 2]), t: F) -> F {
                let (q0, qd) = segment;
                match z.kind {
                    K_HALF => {
                        let p = [
                            offset_by(p0[0], t, dv[0]),
                            offset_by(p0[1], t, dv[1]),
                            offset_by(p0[2], t, dv[2]),
                        ];
                        dot(z.d, p) - z.x0
                    }
                    K_SLAB => {
                        let p = [
                            offset_by(p0[0], t, dv[0]),
                            offset_by(p0[1], t, dv[1]),
                            offset_by(p0[2], t, dv[2]),
                        ];
                        let s = dot(z.d, p);
                        (s - z.x0).min(z.x1 - s)
                    }
                    K_CYL | K_PRISM => {
                        let q = [offset_by(q0[0], t, qd[0]), offset_by(q0[1], t, qd[1])];
                        let g = if z.kind == K_CYL {
                            let len_sq = dot2(q, q);
                            len_sq.sqrt()
                        } else {
                            polygon_gauge(q, z.side_normals())
                        };
                        let outer = z.x1 - g;
                        if z.x0 > 0.0 {
                            outer.min(g - z.x0)
                        } else {
                            outer
                        }
                    }
                    K_SECTOR => {
                        if z.full {
                            return F::MAX;
                        }
                        let q = [offset_by(q0[0], t, qd[0]), offset_by(q0[1], t, qd[1])];
                        if z.wide {
                            -cross2(z.e1, q).min(cross2(q, z.e0))
                        } else {
                            cross2(z.e0, q).min(cross2(q, z.e1))
                        }
                    }
                    _ => -F::MAX,
                }
            }

            fn smoothstep_weight(sd: F, inv_width: F) -> F {
                // The same clamp as `zone_smoothstep_weight` in the WGSL twin; it keeps the
                // F::MAX sentinels from overflowing and changes nothing below a kilometre.
                let sdc = sd.clamp(-1.0e6, 1.0e6);
                let scaled = sdc * inv_width;
                let x = (scaled + 0.5).clamp(0.0, 1.0);
                let slope = 2.0 * x;
                x * x * (3.0 - slope)
            }

            fn sort_small(a: &mut [F]) {
                for i in 1..a.len() {
                    let mut j = i;
                    while j > 0 && a[j - 1] > a[j] {
                        a.swap(j - 1, j);
                        j -= 1;
                    }
                }
            }

            /// The whole kernel set for one `ZonedAbsorption`, flattened.
            #[derive(Clone, Copy)]
            pub(super) struct Kernel {
                zones: [Flat; MAX_ZONES],
                count: usize,
                softness: F,
                /// Rows of the transposed frame rotation: `local_i = rows[i] . (p - origin)`.
                rows: [V3; 3],
                origin: V3,
            }

            impl Kernel {
                pub(super) fn new(z: &ZonedAbsorption) -> Self {
                    let rot = DMat3::from_quat(z.frame.rotation.normalize());
                    let mut zones = [Flat::NONE; MAX_ZONES];
                    let count = z.zones.len().min(MAX_ZONES);
                    for i in 0..count {
                        zones[i] = Flat::from_shape(&z.zones[i].shape);
                    }
                    Self {
                        zones,
                        count,
                        softness: F::from_f64(f64::from(z.boundary_softness_mm)),
                        rows: [v3(rot.x_axis), v3(rot.y_axis), v3(rot.z_axis)],
                        origin: v3(z.frame.translation),
                    }
                }

                fn localise_point(&self, p: V3) -> V3 {
                    let r = [
                        p[0] - self.origin[0],
                        p[1] - self.origin[1],
                        p[2] - self.origin[2],
                    ];
                    [
                        dot(self.rows[0], r),
                        dot(self.rows[1], r),
                        dot(self.rows[2], r),
                    ]
                }

                /// The segment in the zone frame: start point and `to - from`.
                pub(super) fn local(&self, from: V3, to: V3) -> (V3, V3) {
                    let a = self.localise_point(from);
                    let b = self.localise_point(to);
                    (a, [b[0] - a[0], b[1] - a[1], b[2] - a[2]])
                }

                /// Point queries for `zoning::point`: the shaped zone count.
                pub(super) const fn zone_count(&self) -> usize {
                    self.count
                }

                pub(super) const fn softness(&self) -> F {
                    self.softness
                }

                pub(super) fn depth_at(&self, j: usize, p: V3) -> F {
                    let (p0, _) = self.local(p, p);
                    depth(&self.zones[j], p0, [0.0; 3], 0.0)
                }

                /// Lengths per zone (index 0 base) of the segment `from` to `to`, outer frame.
                pub(super) fn lengths(&self, from: V3, to: V3) -> [F; MAX_ZONES + 1] {
                    let (p0, dv) = self.local(from, to);
                    self.lengths_local(p0, dv)
                }

                pub(super) fn lengths_local(&self, p0: V3, dv: V3) -> [F; MAX_ZONES + 1] {
                    let mut out = [0.0; MAX_ZONES + 1];
                    let len = dot(dv, dv).sqrt();
                    if len <= 0.0 || len.is_nan() {
                        return out;
                    }
                    let frac = if self.softness > 0.0 {
                        self.fractions_soft(p0, dv)
                    } else {
                        self.fractions_sharp(p0, dv)
                    };
                    for i in 0..=MAX_ZONES {
                        out[i] = frac[i] * len;
                    }
                    out
                }

                fn fractions_sharp(&self, p0: V3, dv: V3) -> [F; MAX_ZONES + 1] {
                    let mut spans = [Spans::EMPTY; MAX_ZONES];
                    let mut bp: [F; BP_SHARP] = [0.0; BP_SHARP];
                    bp[1] = 1.0;
                    let mut nb = 2;
                    for j in 0..self.count {
                        spans[j] = zone_spans(&self.zones[j], p0, dv, 0.0);
                        for i in 0..spans[j].n {
                            bp[nb] = spans[j].s[i][0];
                            bp[nb + 1] = spans[j].s[i][1];
                            nb += 2;
                        }
                    }
                    sort_small(&mut bp[..nb]);
                    let mut out = [0.0; MAX_ZONES + 1];
                    for i in 0..nb - 1 {
                        let a = F::max(bp[i], 0.0);
                        let b = F::min(bp[i + 1], 1.0);
                        if b <= a {
                            continue;
                        }
                        let mut idx = 0;
                        for j in 0..self.count {
                            if spans[j].covers(a, b) {
                                idx = j + 1;
                            }
                        }
                        out[idx] += b - a;
                    }
                    out
                }

                pub(super) fn soft_breakpoints(&self, p0: V3, dv: V3) -> ([F; BP_SOFT], usize) {
                    let half = 0.5 * self.softness;
                    let mut bp: [F; BP_SOFT] = [0.0; BP_SOFT];
                    bp[1] = 1.0;
                    let mut nb = 2;
                    for j in 0..self.count {
                        let z = &self.zones[j];
                        for level in 0..2 {
                            let c = if level == 0 { -half } else { half };
                            let s = zone_spans(z, p0, dv, c);
                            for i in 0..s.n {
                                bp[nb] = s.s[i][0];
                                bp[nb + 1] = s.s[i][1];
                                nb += 2;
                            }
                        }
                        // Kinks of the signed depth.
                        if z.kind == K_SLAB {
                            let nd = dot(z.d, dv);
                            if nd != 0.0 {
                                let mid_offset = 0.5 * (z.x0 + z.x1);
                                let t = (mid_offset - dot(z.d, p0)) / nd;
                                if t > 0.0 && t < 1.0 {
                                    bp[nb] = t;
                                    nb += 1;
                                }
                            }
                        } else if z.kind == K_CYL {
                            let (q0, qd) = q_of(z, p0, dv);
                            let a = dot2(qd, qd);
                            if a > 0.0 {
                                let t = -dot2(q0, qd) / a;
                                if t > 0.0 && t < 1.0 {
                                    bp[nb] = t;
                                    nb += 1;
                                }
                            }
                        }
                    }
                    sort_small(&mut bp[..nb]);

                    (bp, nb)
                }

                fn fractions_soft(&self, p0: V3, dv: V3) -> [F; MAX_ZONES + 1] {
                    let half = 0.5 * self.softness;
                    let inv_width = 1.0 / self.softness;
                    let (bp, nb) = self.soft_breakpoints(p0, dv);
                    let mut segments = [([0.0; 2], [0.0; 2]); MAX_ZONES];
                    for j in 0..self.count {
                        segments[j] = segment_q(&self.zones[j], p0, dv);
                    }
                    let mut acc = [0.0; MAX_ZONES + 1];
                    for i in 0..nb - 1 {
                        let a = F::max(bp[i], 0.0);
                        let b = F::min(bp[i + 1], 1.0);
                        if b <= a {
                            continue;
                        }
                        let mid = 0.5 * (a + b);
                        let mut banded = false;
                        for j in 0..self.count {
                            if depth_with(&self.zones[j], p0, dv, segments[j], mid).abs() < half {
                                banded = true;
                            }
                        }
                        let parts = if banded { SOFT_SUBDIV } else { 1 };
                        let h = (b - a) / (parts as F);
                        for part in 0..parts {
                            let part_offset = h * (part as F);
                            let half_h = 0.5 * h;
                            let centre = a + part_offset + half_h;
                            for g in 0..8 {
                                let node = half_h * GL_X[g];
                                let t = centre + node;
                                let wgt = half_h * GL_W[g];
                                let mut w = [0.0; MAX_ZONES];
                                for j in 0..self.count {
                                    w[j] = smoothstep_weight(
                                        depth_with(&self.zones[j], p0, dv, segments[j], t),
                                        inv_width,
                                    );
                                }
                                let mut rest: F = 1.0;
                                for j in (0..self.count).rev() {
                                    let share = wgt * w[j] * rest;
                                    acc[j + 1] += share;
                                    rest *= (1.0 - w[j]).max(0.0);
                                }
                                let base_share = wgt * rest;
                                acc[0] += base_share;
                            }
                        }
                    }
                    acc
                }
            }

            // Items only one instantiation uses (passed by the caller, so the other one carries
            // no dead code).
            $($extra)*
        }
    };
}
