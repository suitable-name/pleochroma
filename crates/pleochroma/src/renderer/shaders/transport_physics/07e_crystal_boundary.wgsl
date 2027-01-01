// Unit-normal-flux outgoing modes and their Stokes responses, including coherent s/p.

struct CrystalNormalized {
    mode: CrystalMode,
    amp_s: Cplx,
    amp_p: Cplx,
    // The mode is an outgoing channel. A tangent wave has no flux and is open only when the
    // energy balance gives it a share.
    open: bool,
}

struct CrystalChannel {
    k: vec3<f32>,
    s: vec3<f32>,
    e: vec3<f32>,
    second: bool,
    is_coherent: bool,
    valid: bool,
    jss: Cplx,
    jsp: Cplx,
    jps: Cplx,
    jpp: Cplx,
    azimuth: vec2<f32>,
}

// How `crystal_boundary` ended (`CrystalBoundary.outcome`). Only `CRYSTAL_SOLVED` has outgoing
// channels; the other two drop the incident channel's light (the CPU twin is `BoundaryFailure` in
// `refraction/boundary.rs`). `CRYSTAL_INCIDENT_NOT_FINITE` is a non-finite incident wave: a
// finite one without incident flux is reflected into itself and solved.
const CRYSTAL_SOLVED: u32 = 0u;
const CRYSTAL_SOLVE_FAILED: u32 = 1u;
const CRYSTAL_INCIDENT_NOT_FINITE: u32 = 2u;

struct CrystalBoundary {
    air: CrystalChannel,
    first: CrystalChannel,
    second: CrystalChannel,
    single_input: bool,
    outcome: u32,
}

// A boundary without outgoing channels: `outcome` says why.
fn crystal_dropped(outcome: u32) -> CrystalBoundary {
    return CrystalBoundary(CrystalChannel(), CrystalChannel(), CrystalChannel(), false, outcome);
}

fn crystal_normalize_output(m: CrystalMode, a: CrystalAmplitudes, i: u32, input: CrystalIncidentModes) -> CrystalNormalized {
    let fs = sqrt(abs(m.power) / input.pair.a.power);
    let fp = sqrt(abs(m.power) / input.pair.b.power);
    return CrystalNormalized(m, Cplx(a.sr[i] * fs, a.si[i] * fs), Cplx(a.pr[i] * fp, a.pi[i] * fp), m.power != 0.0);
}

// The outgoing modes in the column order of the solve: air, air, crystal, crystal.
struct CrystalFour {
    a0: CrystalNormalized,
    a1: CrystalNormalized,
    g0: CrystalNormalized,
    g1: CrystalNormalized,
}

// Two crystal modes with one wave normal and one energy direction are one coherent wave.
fn crystal_one_wave(a: CrystalMode, b: CrystalMode) -> bool {
    return length(a.wave.re - b.wave.re) < 9.536743e-7
        && length(normalize(crystal_flux(a.e, a.h)) - normalize(crystal_flux(b.e, b.h))) < 1.9073486e-6;
}

// One (in z or w) for the modes that take the difference to a sum of one: the propagating crystal
// wave with the weakest normal flux, or both modes of one coherent wave; none when no crystal wave
// propagates.
fn crystal_takers(a: CrystalMode, b: CrystalMode, shares: vec4<f32>) -> vec4<f32> {
    let a_real = a.wave.im.z == 0.0;
    let b_real = b.wave.im.z == 0.0;
    if (a_real && b_real && crystal_one_wave(a, b)) {
        return vec4<f32>(0.0, 0.0, 1.0, 1.0);
    }
    let weaker = abs(a.power) < abs(b.power) || (abs(a.power) == abs(b.power) && shares.z >= shares.w);
    let first = a_real && (!b_real || weaker);
    return vec4<f32>(0.0, 0.0, select(0.0, 1.0, first), select(0.0, 1.0, b_real && !first));
}

// The amplitudes of one incident polarization (column 0 real parts, column 1 imaginary parts),
// set to a sum of shares of one. `raw` are the solved field amplitudes, whose phase a wave keeps.
fn crystal_conserve_input(
    re: vec4<f32>, im: vec4<f32>, raw_re: vec4<f32>, raw_im: vec4<f32>, takes: vec4<f32>,
) -> mat2x4<f32> {
    let shares = re * re + im * im;
    if (dot(takes, vec4<f32>(1.0)) == 0.0) {
        // Only the air carries light.
        let sum = dot(shares, vec4<f32>(1.0));
        if (sum > 0.0) {
            let norm = inverseSqrt(sum);
            return mat2x4<f32>(re * norm, im * norm);
        }
        return mat2x4<f32>(re, im);
    }
    let kept = vec4<f32>(1.0) - takes;
    let held = dot(shares, takes);
    let others = dot(shares, kept);
    let goal = max(0.0, 1.0 - others);
    var rest = 1.0;
    if (others > 1.0) {
        rest = inverseSqrt(others);
    }
    var base_re = re;
    var base_im = im;
    var gain = 0.0;
    if (held > 0.0) {
        gain = inverseSqrt(held) * sqrt(goal);
    } else {
        let weights = dot(raw_re * raw_re + raw_im * raw_im, takes);
        if (weights > 0.0) {
            base_re = raw_re;
            base_im = raw_im;
            gain = inverseSqrt(weights) * sqrt(goal);
        } else {
            // The first taker alone.
            base_re = select(vec4<f32>(0.0, 0.0, 0.0, 1.0), vec4<f32>(0.0, 0.0, 1.0, 0.0), takes.z > 0.0);
            base_im = vec4<f32>(0.0);
            gain = sqrt(goal);
        }
    }
    return mat2x4<f32>(re * rest * kept + base_re * gain * takes, im * rest * kept + base_im * gain * takes);
}

fn crystal_balanced(re: vec4<f32>, im: vec4<f32>) -> bool {
    return abs(dot(re * re + im * im, vec4<f32>(1.0)) - 1.0) <= 1e-3;
}

// Nothing is absorbed at the boundary: for each incident polarization the outgoing shares add up
// to one. A solve within 1e-3 is returned unchanged. The CPU twin is refraction/boundary_shares.rs.
fn crystal_conserve(four: CrystalFour, a: CrystalAmplitudes, single: bool) -> CrystalFour {
    var result = four;
    let s_re = vec4<f32>(four.a0.amp_s.re, four.a1.amp_s.re, four.g0.amp_s.re, four.g1.amp_s.re);
    let s_im = vec4<f32>(four.a0.amp_s.im, four.a1.amp_s.im, four.g0.amp_s.im, four.g1.amp_s.im);
    if (!crystal_balanced(s_re, s_im)) {
        let takes = crystal_takers(four.g0.mode, four.g1.mode, s_re * s_re + s_im * s_im);
        let next = crystal_conserve_input(s_re, s_im, a.sr, a.si, takes);
        result.a0.amp_s = Cplx(next[0].x, next[1].x);
        result.a1.amp_s = Cplx(next[0].y, next[1].y);
        result.g0.amp_s = Cplx(next[0].z, next[1].z);
        result.g1.amp_s = Cplx(next[0].w, next[1].w);
        let given = dot(next[0] * next[0] + next[1] * next[1], takes) > 0.0;
        result.g0.open = result.g0.open || (given && takes.z > 0.0);
        result.g1.open = result.g1.open || (given && takes.w > 0.0);
    }
    if (single) {
        return result;
    }
    let p_re = vec4<f32>(four.a0.amp_p.re, four.a1.amp_p.re, four.g0.amp_p.re, four.g1.amp_p.re);
    let p_im = vec4<f32>(four.a0.amp_p.im, four.a1.amp_p.im, four.g0.amp_p.im, four.g1.amp_p.im);
    if (!crystal_balanced(p_re, p_im)) {
        let takes = crystal_takers(four.g0.mode, four.g1.mode, p_re * p_re + p_im * p_im);
        let next = crystal_conserve_input(p_re, p_im, a.pr, a.pi, takes);
        result.a0.amp_p = Cplx(next[0].x, next[1].x);
        result.a1.amp_p = Cplx(next[0].y, next[1].y);
        result.g0.amp_p = Cplx(next[0].z, next[1].z);
        result.g1.amp_p = Cplx(next[0].w, next[1].w);
        let given = dot(next[0] * next[0] + next[1] * next[1], takes) > 0.0;
        result.g0.open = result.g0.open || (given && takes.z > 0.0);
        result.g1.open = result.g1.open || (given && takes.w > 0.0);
    }
    return result;
}

fn crystal_transverse_s(k: vec3<f32>) -> vec3<f32> {
    return normalize(vec3<f32>(0.0, 1.0, 0.0) - k.y * k);
}

fn crystal_world_channel(a: CrystalNormalized, frame: mat3x3<f32>) -> CrystalChannel {
    var channel = CrystalChannel();
    if (!a.open) {
        return channel;
    }
    let mode = a.mode;
    channel.valid = true;
    channel.k = frame * normalize(mode.wave.re);
    channel.s = frame * normalize(crystal_flux(mode.e, mode.h));
    channel.e = frame * normalize(mode.e.re);
    return channel;
}

fn crystal_coherent(a: CrystalNormalized, b: CrystalNormalized, frame: mat3x3<f32>) -> CrystalChannel {
    var channel = crystal_world_channel(a, frame);
    if (!channel.valid) {
        return channel;
    }
    let k = normalize(a.mode.wave.re);
    let s = crystal_transverse_s(k);
    let p = cross(k, s);
    channel.is_coherent = true;
    channel.jss = cplx_add(cplx_scale(a.amp_s, dot(a.mode.e.re, s)), cplx_scale(b.amp_s, dot(b.mode.e.re, s)));
    channel.jsp = cplx_add(cplx_scale(a.amp_p, dot(a.mode.e.re, s)), cplx_scale(b.amp_p, dot(b.mode.e.re, s)));
    channel.jps = cplx_add(cplx_scale(a.amp_s, dot(a.mode.e.re, p)), cplx_scale(b.amp_s, dot(b.mode.e.re, p)));
    channel.jpp = cplx_add(cplx_scale(a.amp_p, dot(a.mode.e.re, p)), cplx_scale(b.amp_p, dot(b.mode.e.re, p)));
    return channel;
}

fn crystal_distinct(a: CrystalNormalized, frame: mat3x3<f32>, second: bool) -> CrystalChannel {
    var channel = crystal_world_channel(a, frame);
    if (!channel.valid) {
        return channel;
    }
    let k = normalize(a.mode.wave.re);
    let s = crystal_transverse_s(k);
    let p = cross(k, s);
    channel.azimuth = normalize(vec2<f32>(dot(a.mode.e.re, s), dot(a.mode.e.re, p)));
    channel.second = second;
    channel.jss = a.amp_s;
    channel.jsp = a.amp_p;
    return channel;
}

fn crystal_affinity(a: CrystalNormalized, n: vec3<f32>, axes: mat3x3<f32>, ordinary_extraordinary: bool) -> f32 {
    let index = length(a.mode.wave.re);
    let target_index = crystal_natural(n, axes, a.mode.wave.re / index, ordinary_extraordinary).n;
    let delta = abs(index - target_index);
    return delta.x - delta.y;
}

fn crystal_outputs(
    n: vec3<f32>, frame: mat3x3<f32>, axes: mat3x3<f32>, ordinary_extraordinary: bool,
    air: CrystalChannel, a: CrystalNormalized, b: CrystalNormalized, single: bool,
) -> CrystalBoundary {
    var result = CrystalBoundary(air, CrystalChannel(), CrystalChannel(), single, CRYSTAL_SOLVED);
    let have_a = a.open;
    let have_b = b.open;
    if (have_a && have_b && crystal_one_wave(a.mode, b.mode)) {
        result.first = crystal_coherent(a, b, frame);
        return result;
    }
    if (have_a && have_b) {
        if (crystal_affinity(a, n, axes, ordinary_extraordinary) > crystal_affinity(b, n, axes, ordinary_extraordinary)) {
            result.first = crystal_distinct(b, frame, false);
            result.second = crystal_distinct(a, frame, true);
        } else {
            result.first = crystal_distinct(a, frame, false);
            result.second = crystal_distinct(b, frame, true);
        }
        return result;
    }
    if (have_a || have_b) {
        var mode = a;
        if (have_b) {
            mode = b;
        }
        if (crystal_affinity(mode, n, axes, ordinary_extraordinary) <= 0.0) {
            result.first = crystal_distinct(mode, frame, false);
        } else {
            result.second = crystal_distinct(mode, frame, true);
        }
    }
    return result;
}

// No incident flux is the flat limit of the boundary: the reflectance is one, into the wave itself,
// which keeps its wave normal, energy direction, field and all of its light.
fn crystal_reflected_into_itself(
    input: CrystalIncidentModes, frame: mat3x3<f32>, inside: bool, second: bool,
) -> CrystalBoundary {
    let one = Cplx(1.0, 0.0);
    let zero = Cplx(0.0, 0.0);
    let a = CrystalNormalized(input.pair.a, one, zero, true);
    let b = CrystalNormalized(input.pair.b, zero, Cplx(select(1.0, 0.0, input.single), 0.0), true);
    var result = CrystalBoundary(CrystalChannel(), CrystalChannel(), CrystalChannel(), input.single, CRYSTAL_SOLVED);
    if (!inside) {
        result.air = crystal_coherent(a, b, frame);
    } else if (!input.single) {
        result.first = crystal_coherent(a, b, frame);
    } else if (second) {
        result.second = crystal_distinct(a, frame, true);
    } else {
        result.first = crystal_distinct(a, frame, false);
    }
    return result;
}

fn crystal_boundary(
    direction: vec3<f32>, frame: mat3x3<f32>, n: vec3<f32>, axes_world: mat3x3<f32>,
    inside: bool, second: bool, ordinary_extraordinary: bool, carried_e: vec3<f32>,
) -> CrystalBoundary {
    let axes = transpose(frame) * axes_world;
    let input = crystal_incident(transpose(frame) * direction, n, axes, inside, second, ordinary_extraordinary, transpose(frame) * carried_e);
    if (!(abs(input.pair.a.power) < 3.402823e38 && abs(input.pair.b.power) < 3.402823e38)) {
        return crystal_dropped(CRYSTAL_INCIDENT_NOT_FINITE);
    }
    if (!(input.pair.a.power > 0.0 && input.pair.b.power > 0.0)) {
        return crystal_reflected_into_itself(input, frame, inside, second);
    }
    let t = input.pair.a.wave.re.xy;
    var air_q = cplx_sqrt_forward_branch(Cplx(1.0 - dot(t, t), 0.0));
    if (!inside) {
        // An air-borne incident wave is the air pair's own mirror: its normal component is the
        // reflected wave's, bit for bit. Recomputing it as `sqrt(1 - t.t)` cancels at grazing
        // incidence (cos 4e-4 loses a third of its digits), and the reflected flux then
        // normalizes against a different cosine than the incident one.
        air_q = Cplx(abs(input.pair.a.wave.re.z), 0.0);
    }
    let sign_air = select(-1.0, 1.0, inside);
    let air = crystal_iso_pair(crystal_wave(t, sign_air * air_q.re, sign_air * air_q.im), 1.0);
    let gem = crystal_outgoing(n, axes, t, -sign_air);
    if (gem.count != 2u) {
        return crystal_dropped(CRYSTAL_SOLVE_FAILED);
    }
    let columns = CrystalColumns(
        sign_air * mat4x4<f32>(-crystal_components_re(air.a), -crystal_components_re(air.b), crystal_components_re(gem.a), crystal_components_re(gem.b)),
        sign_air * mat4x4<f32>(-crystal_components_im(air.a), -crystal_components_im(air.b), crystal_components_im(gem.a), crystal_components_im(gem.b)),
    );
    let a = crystal_linear_solve(columns, input);
    if (!a.valid) {
        return crystal_dropped(CRYSTAL_SOLVE_FAILED);
    }
    let solved = CrystalFour(
        crystal_normalize_output(air.a, a, 0u, input),
        crystal_normalize_output(air.b, a, 1u, input),
        crystal_normalize_output(gem.a, a, 2u, input),
        crystal_normalize_output(gem.b, a, 3u, input),
    );
    let four = crystal_conserve(solved, a, input.single);
    return crystal_outputs(n, frame, axes, ordinary_extraordinary, crystal_coherent(four.a0, four.a1, frame), four.g0, four.g1, input.single);
}

fn crystal_coherence(a: Cplx2W, b: Cplx2W, input: vec4<f32>, single: bool) -> Cplx {
    let first = cplx_mul(a.x, cplx_conj(b.x));
    if (single) {
        return cplx_scale(first, input.x);
    }
    let second = cplx_mul(a.y, cplx_conj(b.y));
    let sp = Cplx(0.5 * input.z, -0.5 * input.w);
    let cross_sp = cplx_mul(cplx_mul(a.x, cplx_conj(b.y)), sp);
    let cross_ps = cplx_mul(cplx_mul(a.y, cplx_conj(b.x)), cplx_conj(sp));
    return cplx_add(cplx_add(cplx_scale(first, 0.5 * (input.x + input.y)), cplx_scale(second, 0.5 * (input.x - input.y))), cplx_add(cross_sp, cross_ps));
}

fn crystal_stokes(channel: CrystalChannel, input: vec4<f32>, single: bool) -> vec4<f32> {
    if (!channel.valid) {
        return vec4<f32>(0.0);
    }
    let a = Cplx2W(channel.jss, channel.jsp);
    let ss = crystal_coherence(a, a, input, single).re;
    if (!channel.is_coherent) {
        let v = channel.azimuth;
        return ss * vec4<f32>(1.0, fma(v.x, v.x, -v.y * v.y), 2.0 * v.x * v.y, 0.0);
    }
    let b = Cplx2W(channel.jps, channel.jpp);
    let pp = crystal_coherence(b, b, input, single).re;
    let sp = crystal_coherence(a, b, input, single);
    return vec4<f32>(ss + pp, ss - pp, 2.0 * sp.re, -2.0 * sp.im);
}
