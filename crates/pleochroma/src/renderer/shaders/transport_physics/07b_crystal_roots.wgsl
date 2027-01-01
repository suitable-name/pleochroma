// Fixed tangential wavevector, normal wave numbers of a symmetric dielectric.
// Roots are stored in vector lanes so no function-scope arrays are needed.

struct CrystalRootSet {
    re: vec4<f32>,
    im: vec4<f32>,
}

struct CrystalQuartic {
    k: vec3<f32>,
    z: vec3<f32>,
    delta: vec3<f32>,
    mid: f32,
    tangent2: f32,
    monic: vec4<f32>,
    bound: f32,
}

fn crystal_quartic(n: vec3<f32>, axes: mat3x3<f32>, t: vec2<f32>) -> CrystalQuartic {
    let n2 = n * n;
    let adj = n2.yzx * n2.zxy;
    let trace_adj = dot(adj, vec3<f32>(1.0));
    let k = transpose(axes) * vec3<f32>(t, 0.0);
    let z = transpose(axes) * vec3<f32>(0.0, 0.0, 1.0);
    let k2 = dot(t, t);
    let e0 = dot(k * k, n2);
    let e1 = 2.0 * dot(k * z, n2);
    let e2 = dot(z * z, n2);
    let m = vec4<f32>(
        e1,
        e0 + k2 * e2 + dot(z * z, adj) - trace_adj,
        k2 * e1 + 2.0 * dot(k * z, adj),
        n2.x * n2.y * n2.z - k2 * trace_adj + dot(k * k, adj) + k2 * e0,
    ) / e2;
    return CrystalQuartic(k, z, n2 - vec3<f32>(n2.y), n2.y, k2, m, 2.0 * max(n.x, max(n.y, n.z)));
}

// Shift the dispersion determinant by n_beta squared, keeping all cancellation at
// the scale of the actual splitting. The error bound is used only at stationary points.
fn crystal_quartic_value(m: CrystalQuartic, x: f32) -> vec2<f32> {
    let k = m.k + x * m.z;
    let l = fma(x, x, m.tangent2 - m.mid);
    let a = m.delta.x;
    let c = m.delta.z;
    let terms = vec3<f32>(
        (m.mid + a + c) * l * l,
        -l * (fma(a + c, m.tangent2 + x * x, a * c) - dot(k * k, m.delta)),
        a * c * k.y * k.y,
    );
    let error = 9.536743e-7 * (dot(abs(terms), vec3<f32>(1.0))
        + m.mid * m.mid * (abs(l) + 1.1920929e-7 * m.mid));
    return vec2<f32>(dot(terms, vec3<f32>(1.0)), error);
}

fn crystal_cubic(a: f32, b: f32, c: f32) -> vec4<f32> {
    let offset = a / 3.0;
    let p = fma(-offset, offset, b / 3.0);
    let q = 0.5 * fma(offset, 2.0 * offset * offset - b, c);
    if (p < 0.0) {
        let radius = sqrt(-p);
        let cosine = -q / (radius * radius * radius);
        if (abs(cosine) < 1.0) {
            let angle = acos(cosine) / 3.0;
            let x = 2.0943951;
            return vec4<f32>(2.0 * radius * cos(vec3<f32>(x + angle, x - angle, angle)) - vec3<f32>(offset), 3.0);
        }
    }
    let disc = sqrt(max(0.0, fma(q, q, p * p * p)));
    let w3 = -q - select(-disc, disc, q >= 0.0);
    let w = sign(w3) * pow(abs(w3), 1.0 / 3.0);
    var other = 0.0;
    if (w != 0.0) {
        other = -p / w;
    }
    return vec4<f32>(w + other - offset, 0.0, 0.0, 1.0);
}

fn crystal_bisect(m: CrystalQuartic, min_x: f32, max_x: f32) -> f32 {
    var lo = min_x;
    var hi = max_x;
    let negative = crystal_quartic_value(m, lo).x < 0.0;
    for (var i = 0u; i < 30u; i++) {
        let mid = 0.5 * (hi + lo);
        let f = crystal_quartic_value(m, mid).x;
        if (f == 0.0 || mid == lo || mid == hi) {
            return mid;
        }
        if ((f < 0.0) == negative) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    return 0.5 * (hi + lo);
}

// The two roots of x² + a x + b, interleaved as real/imaginary components.
fn crystal_quadratic(a: f32, b: f32) -> vec4<f32> {
    let center = -0.5 * a;
    let d = fma(center, center, -b);
    if (d < 0.0) {
        return vec4<f32>(center, -sqrt(-d), center, sqrt(-d));
    }
    let span = sqrt(d);
    let outer = center + select(-span, span, center >= 0.0);
    var inner = 0.0;
    if (outer != 0.0) {
        inner = b / outer;
    }
    return vec4<f32>(min(inner, outer), 0.0, max(inner, outer), 0.0);
}

fn crystal_resolvent(a: f32, b: f32, q_sq: f32) -> f32 {
    let disc = max(0.0, fma(a, a, -3.0 * b));
    let turning = max(0.0, (-a + sqrt(disc)) / 3.0);
    let turn_value = fma(fma(turning + a, turning, b), turning, -q_sq);
    var lo = bitcast<u32>(select(0.0, turning, turn_value <= 0.0));
    var hi = bitcast<u32>(1.0 + max(abs(a), max(abs(b), q_sq)));
    while (hi - lo > 1u) {
        let midpoint = lo + (hi - lo) / 2u;
        let x = bitcast<f32>(midpoint);
        if (fma(fma(x + a, x, b), x, -q_sq) < 0.0) {
            lo = midpoint;
        } else {
            hi = midpoint;
        }
    }
    return bitcast<f32>(hi);
}

fn crystal_factor(m: CrystalQuartic) -> CrystalRootSet {
    let a = m.monic.x;
    let a2 = a * a;
    let p = fma(-0.375, a2, m.monic.y);
    let q = fma(a, a2 / 8.0 - m.monic.y / 2.0, m.monic.z);
    let r = m.monic.w + a * (-m.monic.z / 4.0 + a * (m.monic.y / 16.0 - 3.0 * a2 / 256.0));
    let offset = -a / 4.0;
    if (q * q == 0.0) {
        let roots = crystal_quadratic(p, r);
        let x = cplx_sqrt_forward_branch(Cplx(roots.x, roots.y));
        let y = cplx_sqrt_forward_branch(Cplx(roots.z, roots.w));
        return CrystalRootSet(vec4<f32>(offset) + vec4<f32>(-x.re, x.re, -y.re, y.re), vec4<f32>(-x.im, x.im, -y.im, y.im));
    }
    let s = sqrt(crystal_resolvent(2.0 * p, p * p - 4.0 * r, q * q));
    let x = crystal_quadratic(s, 0.5 * (p + s * s - q / s));
    let y = crystal_quadratic(-s, 0.5 * (p + s * s + q / s));
    return CrystalRootSet(vec4<f32>(offset) + vec4<f32>(x.x, x.z, y.x, y.z), vec4<f32>(x.y, x.w, y.y, y.w));
}

// The stationary point `x` of the quartic after two Newton steps on its derivative.
fn crystal_newton_extremum(monic: vec4<f32>, x: f32) -> f32 {
    let a = 0.75 * monic.x;
    let b = 0.5 * monic.y;
    let c = 0.25 * monic.z;
    var root = x;
    for (var i = 0u; i < 2u; i++) {
        let slope = fma(fma(3.0, root, 2.0 * a), root, b);
        if (slope != 0.0) {
            root -= fma(fma(root + a, root, b), root, c) / slope;
        }
    }
    return root;
}

// The stationary point of the quartic near `x`, the answer of `crystal_cubic`. The graphics
// card's `acos` and `cos` leave `x` off by up to about 1e-4. Two roots closer together than that
// (next to an optic axis of a biaxial crystal) then lie both on one side of `x` and are lost, and
// a tangency reads as no root. So the polished point is taken where `x` is not on a zero of the
// quartic and the polished point is, or has the other sign. Else `x` is kept bit for bit.
// The CPU twin (`real_cubic_roots`) is in `f64` and needs no polishing.
fn crystal_extremum(m: CrystalQuartic, x: f32) -> f32 {
    let f = crystal_quartic_value(m, x);
    if (abs(f.x) <= f.y) {
        return x;
    }
    let polished = crystal_newton_extremum(m.monic, x);
    let g = crystal_quartic_value(m, polished);
    return select(x, polished, abs(g.x) <= g.y || (g.x < 0.0) != (f.x < 0.0));
}

fn crystal_biaxial_roots(m: CrystalQuartic) -> CrystalRootSet {
    let extrema = crystal_cubic(0.75 * m.monic.x, 0.5 * m.monic.y, 0.25 * m.monic.z);
    var real = vec4<f32>(0.0);
    var count = 0u;
    var lo = -m.bound;
    for (var i = 0u; i <= u32(extrema.w); i++) {
        var hi = m.bound;
        if (i < u32(extrema.w)) {
            hi = crystal_extremum(m, extrema[i]);
            if (abs(hi) >= m.bound) {
                continue;
            }
        }
        let f = crystal_quartic_value(m, lo);
        let g = crystal_quartic_value(m, hi);
        if (lo > -m.bound && abs(f.x) <= f.y && count <= 2u) {
            real[count] = lo;
            real[count + 1u] = lo;
            count += 2u;
        } else if (abs(f.x) > f.y && abs(g.x) > g.y && (f.x < 0.0) != (g.x < 0.0) && count < 4u) {
            real[count] = crystal_bisect(m, lo, hi);
            count += 1u;
        }
        lo = hi;
    }
    if (count == 4u) {
        return CrystalRootSet(real, vec4<f32>(0.0));
    }
    if (count == 2u) {
        let sum = real.x + real.y;
        let u = m.monic.x + sum;
        let v = fma(u, sum, m.monic.y - real.x * real.y);
        let pair = crystal_quadratic(u, v);
        return CrystalRootSet(vec4<f32>(real.x, real.y, pair.x, pair.z), vec4<f32>(0.0, 0.0, pair.y, pair.w));
    }
    return crystal_factor(m);
}

fn crystal_repeated_indices(n: vec3<f32>) -> bool {
    return n.x == n.y || n.y == n.z;
}

fn crystal_roots(n: vec3<f32>, axes: mat3x3<f32>, t: vec2<f32>) -> CrystalRootSet {
    if (!crystal_repeated_indices(n)) {
        return crystal_biaxial_roots(crystal_quartic(n, axes, t));
    }
    let n2 = n * n;
    let axis = select(axes[0], axes[2], n.x == n.y);
    let extraordinary = select(n2.x, n2.z, n.x == n.y);
    let delta = extraordinary - n2.y;
    let transverse = dot(t, axis.xy);
    let a = fma(delta, axis.z * axis.z, n2.y);
    let b = delta * axis.z * transverse;
    let c = fma(n2.y, dot(t, t) - extraordinary, delta * transverse * transverse);
    let ordinary = cplx_sqrt_forward_branch(Cplx(n2.y - dot(t, t), 0.0));
    let span = cplx_sqrt_forward_branch(Cplx(fma(b, b, -a * c), 0.0));
    let center = -b / a;
    return CrystalRootSet(
        vec4<f32>(-ordinary.re, center - span.re / a, ordinary.re, center + span.re / a),
        vec4<f32>(-ordinary.im, -span.im / a, ordinary.im, span.im / a),
    );
}
