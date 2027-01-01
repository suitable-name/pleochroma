// Complex Maxwell nullspaces and outgoing conditions for the crystal boundary.

struct CrystalField {
    re: vec3<f32>,
    im: vec3<f32>,
}

struct CrystalMode {
    wave: CrystalField,
    e: CrystalField,
    h: CrystalField,
    power: f32,
}

struct CrystalModePair {
    a: CrystalMode,
    b: CrystalMode,
    count: u32,
}

struct CrystalIncidentModes {
    pair: CrystalModePair,
    single: bool,
}

struct CrystalNaturalModes {
    n: vec2<f32>,
    e0: vec3<f32>,
    e1: vec3<f32>,
    repeated: bool,
}

fn crystal_real(v: vec3<f32>) -> CrystalField {
    return CrystalField(v, vec3<f32>(0.0));
}

fn crystal_cross(a: CrystalField, b: CrystalField) -> CrystalField {
    return CrystalField(cross(a.re, b.re) - cross(a.im, b.im), cross(a.re, b.im) + cross(a.im, b.re));
}

fn crystal_field_norm2(v: CrystalField) -> f32 {
    return dot(v.re, v.re) + dot(v.im, v.im);
}

fn crystal_field_unit(v: CrystalField) -> CrystalField {
    let n2 = crystal_field_norm2(v);
    if (!(n2 > 0.0)) {
        return CrystalField();
    }
    let factor = inverseSqrt(n2);
    return CrystalField(v.re * factor, v.im * factor);
}

fn crystal_flux(e: CrystalField, h: CrystalField) -> vec3<f32> {
    return cross(e.re, h.re) + cross(e.im, h.im);
}

fn crystal_mode(q: CrystalField, e: CrystalField) -> CrystalMode {
    let h = crystal_cross(q, e);
    let propagates = q.im.z == 0.0;
    return CrystalMode(q, e, h, select(0.0, crystal_flux(e, h).z, propagates));
}

fn crystal_wave(t: vec2<f32>, re: f32, im: f32) -> CrystalField {
    return CrystalField(vec3<f32>(t, re), vec3<f32>(0.0, 0.0, im));
}

fn crystal_iso_pair(q: CrystalField, index: f32) -> CrystalModePair {
    let ey = vec3<f32>(0.0, 1.0, 0.0);
    let s = crystal_real(normalize(ey - q.re.y * q.re / dot(q.re, q.re)));
    let p = crystal_cross(q, s);
    return CrystalModePair(crystal_mode(q, s), crystal_mode(q, CrystalField(p.re / index, p.im / index)), 2u);
}

fn crystal_matrix_column(q: CrystalField, epsilon: mat3x3<f32>, i: u32) -> CrystalField {
    var axis = vec3<f32>(0.0);
    axis[i] = 1.0;
    let re_sq = dot(q.re, q.re) - dot(q.im, q.im);
    let im_sq = 2.0 * dot(q.re, q.im);
    return CrystalField(
        epsilon[i] - re_sq * axis + q.re[i] * q.re - q.im[i] * q.im,
        -im_sq * axis + q.re[i] * q.im + q.im[i] * q.re,
    );
}

fn crystal_degenerate_fields(q: CrystalField, row: CrystalField) -> CrystalModePair {
    let seed = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(row.re.x) < 0.8 * length(row.re));
    let e0 = crystal_field_unit(crystal_cross(row, crystal_real(seed)));
    let e1 = crystal_field_unit(crystal_cross(row, e0));
    let m0 = crystal_mode(q, e0);
    let m1 = crystal_mode(q, e1);
    if (q.im.z != 0.0) {
        return CrystalModePair(m0, m1, 2u);
    }
    let mixed = 0.5 * (crystal_flux(e0, m1.h).z + crystal_flux(e1, m0.h).z);
    var phi = 0.0;
    if (mixed != 0.0 || m0.power != m1.power) {
        phi = 0.5 * atan2(2.0 * mixed, m0.power - m1.power);
    }
    let cs = cos(phi);
    let sn = sin(phi);
    return CrystalModePair(
        crystal_mode(q, crystal_real(cs * e0.re + sn * e1.re)),
        crystal_mode(q, crystal_real(cs * e1.re - sn * e0.re)),
        2u,
    );
}

fn crystal_eigenfields(q: CrystalField, epsilon: mat3x3<f32>, repeated: bool) -> CrystalModePair {
    let a = crystal_matrix_column(q, epsilon, 0u);
    let b = crystal_matrix_column(q, epsilon, 1u);
    let c = crystal_matrix_column(q, epsilon, 2u);
    var largest = crystal_cross(a, b);
    let bc = crystal_cross(b, c);
    let ca = crystal_cross(c, a);
    if (crystal_field_norm2(bc) > crystal_field_norm2(largest)) {
        largest = bc;
    }
    if (crystal_field_norm2(ca) > crystal_field_norm2(largest)) {
        largest = ca;
    }
    let scale = max(crystal_field_norm2(a), max(crystal_field_norm2(b), crystal_field_norm2(c)));
    let bound = 9.536743e-7 * scale;
    if (!repeated || crystal_field_norm2(largest) > bound * bound) {
        let mode = crystal_mode(q, crystal_field_unit(largest));
        return CrystalModePair(mode, CrystalMode(), 1u);
    }
    return crystal_degenerate_fields(q, crystal_strongest_row(a, b, c));
}

// The longest row of the wave matrix: the normal of the field plane when its rank is one.
fn crystal_strongest_row(a: CrystalField, b: CrystalField, c: CrystalField) -> CrystalField {
    var row = a;
    if (crystal_field_norm2(b) > crystal_field_norm2(row)) {
        row = b;
    }
    if (crystal_field_norm2(c) > crystal_field_norm2(row)) {
        row = c;
    }
    return row;
}

fn crystal_pair_push(pair: ptr<function, CrystalModePair>, mode: CrystalMode) {
    if ((*pair).count == 0u) {
        (*pair).a = mode;
        (*pair).count = 1u;
    } else if ((*pair).count == 1u) {
        (*pair).b = mode;
        (*pair).count = 2u;
    }
}

fn crystal_consider_outgoing(
    mode: CrystalMode, repeated: bool, side: f32, index_max: f32,
    result: ptr<function, CrystalModePair>, tangent: ptr<function, CrystalModePair>,
) {
    if (repeated && mode.wave.im.z == 0.0 && abs(mode.power) <= 1.9073486e-6 * index_max) {
        var limit = mode;
        limit.power = 0.0;
        crystal_pair_push(tangent, limit);
    } else if (mode.wave.im.z * side > 0.0 || mode.power * side > 0.0) {
        crystal_pair_push(result, mode);
    }
}

fn crystal_outgoing(n: vec3<f32>, axes: mat3x3<f32>, t: vec2<f32>, side: f32) -> CrystalModePair {
    if (n.x == n.y && n.y == n.z) {
        let z = cplx_sqrt_forward_branch(Cplx(fma(n.y, n.y, -dot(t, t)), 0.0));
        return crystal_iso_pair(crystal_wave(t, side * z.re, side * z.im), n.y);
    }
    let n2 = n * n;
    let epsilon = mat3x3<f32>(axes[0] * n2.x, axes[1] * n2.y, axes[2] * n2.z) * transpose(axes);
    let roots = crystal_roots(n, axes, t);
    let nmax = max(n.x, max(n.y, n.z));
    let accuracy = 9.536743e-7 * nmax;
    var limit = CrystalModePair();
    var result = CrystalModePair();
    for (var i = 0u; i < 4u; i++) {
        let root = vec2<f32>(roots.re[i], roots.im[i]);
        var used = false;
        var repeated = false;
        for (var j = 0u; j < 4u; j++) {
            let other = vec2<f32>(roots.re[j], roots.im[j]);
            if (i != j && length(root - other) <= accuracy) {
                used = used || j < i;
                repeated = true;
            }
        }
        if (used || root.y * side < 0.0) {
            continue;
        }
        let fields = crystal_eigenfields(crystal_wave(t, root.x, root.y), epsilon, repeated);
        crystal_consider_outgoing(fields.a, repeated, side, nmax, &result, &limit);
        if (fields.count == 2u) {
            crystal_consider_outgoing(fields.b, repeated, side, nmax, &result, &limit);
        }
    }
    if (limit.count > 0u) {
        crystal_pair_push(&result, limit.a);
    }
    if (limit.count > 1u) {
        crystal_pair_push(&result, limit.b);
    }
    if (result.count < 2u) {
        return crystal_outgoing_by_construction(roots, t, side, epsilon, nmax);
    }
    return result;
}

// The fields of a real root that two roots share: two of one wave (flux above the fraction
// TANGENT_PAIR_FLUX = 0.05 of the largest index, or a rank-one matrix), or one tangent field.
// Twin of `coincident_fields` in refraction/boundary_modes.rs.
fn crystal_coincident(q: CrystalField, epsilon: mat3x3<f32>, nmax: f32) -> CrystalModePair {
    var fields = crystal_eigenfields(q, epsilon, true);
    if (fields.count == 2u) {
        return fields;
    }
    if (abs(fields.a.power) <= 0.05 * nmax) {
        fields.a.power = 0.0;
        return fields;
    }
    let row = crystal_strongest_row(
        crystal_matrix_column(q, epsilon, 0u),
        crystal_matrix_column(q, epsilon, 1u),
        crystal_matrix_column(q, epsilon, 2u),
    );
    return crystal_degenerate_fields(q, row);
}

// Keeps the two modes with the largest flux towards `side`, the first found before an equal one.
fn crystal_keep_strongest(best: ptr<function, CrystalModePair>, mode: CrystalMode, side: f32) {
    let outward = mode.power * side;
    if ((*best).count == 0u || outward > (*best).a.power * side) {
        if ((*best).count > 0u) {
            (*best).b = (*best).a;
        }
        (*best).a = mode;
        (*best).count = min((*best).count + 1u, 2u);
    } else if ((*best).count == 1u || outward > (*best).b.power * side) {
        (*best).b = mode;
        (*best).count = 2u;
    }
}

// A tangent field whose rounded flux points back is the limit of an outgoing one.
fn crystal_push_outward(result: ptr<function, CrystalModePair>, mode: CrystalMode, side: f32) {
    var outward = mode;
    if (outward.power * side < 0.0) {
        outward.power = 0.0;
    }
    crystal_pair_push(result, outward);
}

// The second pass of `crystal_outgoing`: the decaying waves of the side, then the real waves in
// order of outward flux. Twin of `outgoing_by_construction` in refraction/boundary_modes.rs.
fn crystal_outgoing_by_construction(
    roots: CrystalRootSet, t: vec2<f32>, side: f32, epsilon: mat3x3<f32>, nmax: f32,
) -> CrystalModePair {
    let accuracy = 9.536743e-7 * nmax;
    var result = CrystalModePair();
    var best = CrystalModePair();
    var used = 0u;
    for (var i = 0u; i < 4u; i++) {
        if ((used & (1u << i)) != 0u) {
            continue;
        }
        let root = vec2<f32>(roots.re[i], roots.im[i]);
        var twin = false;
        for (var j = i + 1u; j < 4u; j++) {
            let other = vec2<f32>(roots.re[j], roots.im[j]);
            if (!twin && (used & (1u << j)) == 0u && length(other - root) <= accuracy) {
                twin = true;
                used |= 1u << j;
            }
        }
        let q = crystal_wave(t, root.x, root.y);
        if (root.y != 0.0) {
            if (root.y * side > 0.0) {
                let decaying = crystal_eigenfields(q, epsilon, twin);
                crystal_pair_push(&result, decaying.a);
                if (decaying.count == 2u) {
                    crystal_pair_push(&result, decaying.b);
                }
            }
            continue;
        }
        var fields = CrystalModePair();
        if (twin) {
            fields = crystal_coincident(q, epsilon, nmax);
        } else {
            fields = crystal_eigenfields(q, epsilon, false);
        }
        crystal_keep_strongest(&best, fields.a, side);
        if (fields.count == 2u) {
            crystal_keep_strongest(&best, fields.b, side);
        }
    }
    if (best.count > 0u) {
        crystal_push_outward(&result, best.a, side);
    }
    if (best.count > 1u) {
        crystal_push_outward(&result, best.b, side);
    }
    return result;
}

fn crystal_natural(n: vec3<f32>, axes: mat3x3<f32>, direction: vec3<f32>, ordinary_extraordinary: bool) -> CrystalNaturalModes {
    let k = transpose(axes) * direction;
    let seed = select(vec3<f32>(0.0, 1.0, 0.0), vec3<f32>(1.0, 0.0, 0.0), abs(k.x) < 0.8);
    let s = normalize(cross(k, seed));
    let p = cross(s, k);
    let b = vec3<f32>(1.0) / (n * n);
    let delta = (vec3<f32>(n.y) - n) * (vec3<f32>(n.y) + n) * b * b.y;
    let ss = dot(s * s, delta);
    let pp = dot(p * p, delta);
    let sp = dot(s * p, delta);
    let radius = length(vec2<f32>(ss - pp, 2.0 * sp));
    var phi = 0.0;
    if (radius > 0.0) {
        phi = 0.5 * atan2(2.0 * sp, ss - pp);
    }
    let cs = cos(phi);
    let sn = sin(phi);
    let mid = b.y + 0.5 * (ss + pp);
    let indices = inverseSqrt(vec2<f32>(mid) + vec2<f32>(0.5, -0.5) * radius);
    let e0 = normalize(axes * (b * (s * cs + p * sn)));
    let e1 = normalize(axes * (b * (p * cs - s * sn)));
    var repeated = radius <= 9.536743e-7 * max(abs(delta.x), abs(delta.z));
    if (crystal_repeated_indices(n)) {
        let optic = select(axes[0], axes[2], n.x == n.y);
        repeated = length(cross(direction, optic)) <= 9.536743e-7;
        if (ordinary_extraordinary && (n.y > n.x || n.y > n.z)) {
            return CrystalNaturalModes(indices.yx, e1, e0, repeated);
        }
    }
    return CrystalNaturalModes(indices, e0, e1, repeated);
}

fn crystal_incident(
    direction: vec3<f32>, n: vec3<f32>, axes: mat3x3<f32>,
    inside: bool, second: bool, ordinary_extraordinary: bool, carried_e: vec3<f32>,
) -> CrystalIncidentModes {
    if (!inside) {
        return CrystalIncidentModes(crystal_iso_pair(crystal_real(direction), 1.0), false);
    }
    let natural = crystal_natural(n, axes, direction, ordinary_extraordinary);
    let index = select(natural.n.x, natural.n.y, second);
    let q = crystal_real(index * direction);
    if ((n.x == n.y && n.y == n.z) || (natural.repeated && crystal_repeated_indices(n))) {
        return CrystalIncidentModes(crystal_iso_pair(q, index), false);
    }
    var e = select(natural.e0, natural.e1, second);
    if (natural.repeated && dot(carried_e, carried_e) > 0.0) {
        e = normalize(carried_e);
    }
    let mode = crystal_mode(q, crystal_real(e));
    return CrystalIncidentModes(CrystalModePair(mode, mode, 2u), true);
}
