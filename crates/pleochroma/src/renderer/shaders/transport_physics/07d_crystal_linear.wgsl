// Pivoted complex solve of the four tangential Maxwell continuity equations.

struct CrystalColumns {
    re: mat4x4<f32>,
    im: mat4x4<f32>,
}

struct CrystalAmplitudes {
    sr: vec4<f32>,
    si: vec4<f32>,
    pr: vec4<f32>,
    pi: vec4<f32>,
    valid: bool,
}

fn crystal_components_re(m: CrystalMode) -> vec4<f32> {
    return vec4<f32>(m.e.re.xy, m.h.re.xy);
}

fn crystal_components_im(m: CrystalMode) -> vec4<f32> {
    return vec4<f32>(m.e.im.xy, m.h.im.xy);
}

fn crystal_row_swap(v: vec4<f32>, a: u32, b: u32) -> vec4<f32> {
    var swapped = v;
    swapped[a] = v[b];
    swapped[b] = v[a];
    return swapped;
}

fn crystal_eliminate_col(
    re: vec4<f32>, im: vec4<f32>, inverse: Cplx, col: u32,
    scale_re: vec4<f32>, scale_im: vec4<f32>,
) -> mat2x4<f32> {
    let v = cplx_mul(Cplx(re[col], im[col]), inverse);
    var out_re = re - (v.re * scale_re - v.im * scale_im);
    var out_im = im - (v.re * scale_im + v.im * scale_re);
    out_re[col] = v.re;
    out_im[col] = v.im;
    return mat2x4<f32>(out_re, out_im);
}

// Gauss-Jordan elimination with partial pivoting of `columns . x = -(right side)`, for two right
// sides. `valid` is false for a zero or non-finite pivot.
fn crystal_eliminate(
    a: CrystalColumns, input_sr: vec4<f32>, input_si: vec4<f32>,
    input_pr: vec4<f32>, input_pi: vec4<f32>,
) -> CrystalAmplitudes {
    var columns = a;
    var sr = -input_sr;
    var si = -input_si;
    var pr = -input_pr;
    var pi = -input_pi;
    for (var c = 0u; c < 4u; c++) {
        let v_re = columns.re[c];
        let v_im = columns.im[c];
        let mag2 = v_re * v_re + v_im * v_im;
        var pivot = c;
        for (var r = c + 1u; r < 4u; r++) {
            if (mag2[r] > mag2[pivot]) {
                pivot = r;
            }
        }
        let norm2 = mag2[pivot];
        if (!(norm2 > 0.0 && norm2 < 3.402823e38)) {
            return CrystalAmplitudes();
        }
        for (var j = c; j < 4u; j++) {
            columns.re[j] = crystal_row_swap(columns.re[j], c, pivot);
            columns.im[j] = crystal_row_swap(columns.im[j], c, pivot);
        }
        let scale_re = columns.re[c];
        let scale_im = columns.im[c];
        let inverse = Cplx(scale_re[c] / norm2, -scale_im[c] / norm2);
        for (var j = c + 1u; j < 4u; j++) {
            let v = crystal_eliminate_col(columns.re[j], columns.im[j], inverse, c, scale_re, scale_im);
            columns.re[j] = v[0];
            columns.im[j] = v[1];
        }
        let s = crystal_eliminate_col(crystal_row_swap(sr, c, pivot), crystal_row_swap(si, c, pivot), inverse, c, scale_re, scale_im);
        sr = s[0];
        si = s[1];
        let p = crystal_eliminate_col(crystal_row_swap(pr, c, pivot), crystal_row_swap(pi, c, pivot), inverse, c, scale_re, scale_im);
        pr = p[0];
        pi = p[1];
    }
    return CrystalAmplitudes(sr, si, pr, pi, true);
}

// What the solution leaves over on the original columns, in the slots of the amplitudes.
fn crystal_residual(
    a: CrystalColumns, x: CrystalAmplitudes, input_sr: vec4<f32>, input_si: vec4<f32>,
    input_pr: vec4<f32>, input_pi: vec4<f32>,
) -> CrystalAmplitudes {
    let re_s = a.re * x.sr - a.im * x.si + input_sr;
    let im_s = a.re * x.si + a.im * x.sr + input_si;
    let re_p = a.re * x.pr - a.im * x.pi + input_pr;
    let im_p = a.re * x.pi + a.im * x.pr + input_pi;
    let scale = 1.0 + length(x.sr) + length(x.si) + length(x.pr) + length(x.pi);
    let residual = length(re_s) + length(im_s) + length(re_p) + length(im_p);
    return CrystalAmplitudes(re_s, im_s, re_p, im_p, residual <= 3.0517578e-5 * scale);
}

// The solve, with one step of iterative refinement when the residual is over the bound (the CPU
// twin is `match_fields` in refraction/boundary_math.rs).
fn crystal_linear_solve(a: CrystalColumns, input: CrystalIncidentModes) -> CrystalAmplitudes {
    let input_sr = crystal_components_re(input.pair.a);
    let input_si = crystal_components_im(input.pair.a);
    let input_pr = select(crystal_components_re(input.pair.b), vec4<f32>(0.0), input.single);
    let input_pi = select(crystal_components_im(input.pair.b), vec4<f32>(0.0), input.single);
    var x = crystal_eliminate(a, input_sr, input_si, input_pr, input_pi);
    if (!x.valid) {
        return CrystalAmplitudes();
    }
    let left = crystal_residual(a, x, input_sr, input_si, input_pr, input_pi);
    if (left.valid) {
        return x;
    }
    let correction = crystal_eliminate(a, left.sr, left.si, left.pr, left.pi);
    if (!correction.valid) {
        return CrystalAmplitudes();
    }
    x.sr += correction.sr;
    x.si += correction.si;
    x.pr += correction.pr;
    x.pi += correction.pi;
    x.valid = crystal_residual(a, x, input_sr, input_si, input_pr, input_pi).valid;
    return x;
}
