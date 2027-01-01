//! The fused (`mul_add`) sites of the Ray-Traced CPU path and the environment map.
//! Declared from `whitted/mod.rs`.
//!
//! The sites of the per-bounce loop stay fused, not plain `a * b + c`: each is the CPU half of a
//! WGSL twin that uses `fma`, and unfusing one
//! side moves bits between the CPU and the GPU frame (a texel choice can flip at an exact
//! boundary). The WGSL half is a text fact on the body of the named WGSL function. The CPU half
//! is tested one operation at a time: a model of the production function rounds every fused
//! operation once, computed here without `mul_add`, and can split any single one. Production
//! must return the model's words on an input where splitting that operation alone changes them.
//! A fused site without a WGSL twin is listed in the crate's shared fused/plain table
//! (`tests/rules/fused_inventory.rs`); the one of the tint that sums in `f64` has its witness
//! here too. The wavelength of a 5 nm step (`step * 5 + 380`) is exact either way, so no input
//! can tell its fused form from the plain one.

use glam::Vec3;

use super::{
    fresnel::{dot, fresnel_unpolarised_f32, refract, scale_add},
    tint::{ABSORPTION_BINS, BinnedAbsorption, bin_sums, illuminant},
};
use crate::{
    color::cie1931::cie_1931_cmf,
    optics::{
        absorption::AbsorptionBand,
        raytracer::{EnvironmentSource, LightingPreset},
    },
    render_setup::MODEL_UNIT_FACE_UP_PATH,
    renderer::env_map::{EnvRotation, EnvironmentMap},
    simd::exp_f32x8,
};

const BINDINGS_WGSL: &str = include_str!("../shaders/whitted/00_bindings.wgsl");
const ENVIRONMENT_WGSL: &str = include_str!("../shaders/whitted/30_environment.wgsl");

/// One fused statement of the WGSL twin: the function that holds it and the statement.
struct FusedSite {
    name: &'static str,
    wgsl: &'static str,
    wgsl_fn: &'static str,
    wgsl_needle: &'static str,
}

const fn site(
    name: &'static str,
    wgsl: &'static str,
    wgsl_fn: &'static str,
    wgsl_needle: &'static str,
) -> FusedSite {
    FusedSite {
        name,
        wgsl,
        wgsl_fn,
        wgsl_needle,
    }
}

const SITES: [FusedSite; 20] = [
    site(
        "Fresnel sin2",
        BINDINGS_WGSL,
        "wt_fresnel",
        "max(fma(-ci, ci, 1.0), 0.0)",
    ),
    site(
        "Fresnel discriminant",
        BINDINGS_WGSL,
        "wt_fresnel",
        "fma(-(eta * eta), sin2, 1.0)",
    ),
    site(
        "Fresnel power",
        BINDINGS_WGSL,
        "wt_fresnel",
        "0.5 * fma(rs, rs, rp * rp)",
    ),
    site(
        "refraction sin2",
        BINDINGS_WGSL,
        "wt_refract",
        "max(fma(-ci, ci, 1.0), 0.0)",
    ),
    site(
        "refraction discriminant",
        BINDINGS_WGSL,
        "wt_refract",
        "fma(-(eta * eta), sin2, 1.0)",
    ),
    site(
        "refraction shift",
        BINDINGS_WGSL,
        "wt_refract",
        "fma(eta, ci, -sqrt(k))",
    ),
    site(
        "dot",
        BINDINGS_WGSL,
        "wt_dot",
        "fma(a.x, b.x, fma(a.y, b.y, a.z * b.z))",
    ),
    site(
        "scale_add",
        BINDINGS_WGSL,
        "wt_scale_add",
        "fma(v, vec3<f32>(scale), add)",
    ),
    site(
        "tint exponent",
        BINDINGS_WGSL,
        "wt_transmission",
        "fma(wt.depth_p[slot], vec4<f32>(length), wt.depth_q[slot] * axial)",
    ),
    site(
        "tint weight sum, first lane",
        BINDINGS_WGSL,
        "wt_transmission",
        "fma(wt.bin_weights[bin].xyz, vec3<f32>(exp_poly(-depth.x)), sum)",
    ),
    site(
        "tint weight sum, second lane",
        BINDINGS_WGSL,
        "wt_transmission",
        "fma(wt.bin_weights[bin + 1u].xyz, vec3<f32>(exp_poly(-depth.y)), sum)",
    ),
    site(
        "tint weight sum, third lane",
        BINDINGS_WGSL,
        "wt_transmission",
        "fma(wt.bin_weights[bin + 2u].xyz, vec3<f32>(exp_poly(-depth.z)), sum)",
    ),
    site(
        "tint weight sum, fourth lane",
        BINDINGS_WGSL,
        "wt_transmission",
        "fma(wt.bin_weights[bin + 3u].xyz, vec3<f32>(exp_poly(-depth.w)), sum)",
    ),
    site(
        "map texel u",
        ENVIRONMENT_WGSL,
        "wt_hdr",
        "fma(uv.x, f32(wt_dims.x), -0.5)",
    ),
    site(
        "map texel v",
        ENVIRONMENT_WGSL,
        "wt_hdr",
        "fma(clamp(uv.y, 0.0, 1.0), f32(wt_dims.y), -0.5)",
    ),
    site(
        "bilinear blend in u, upper row",
        ENVIRONMENT_WGSL,
        "wt_hdr",
        "fma(b, vec3<f32>(tx), a * (1.0 - tx))",
    ),
    site(
        "bilinear blend in u, lower row",
        ENVIRONMENT_WGSL,
        "wt_hdr",
        "fma(d2, vec3<f32>(tx), c * (1.0 - tx))",
    ),
    site(
        "bilinear blend in v",
        ENVIRONMENT_WGSL,
        "wt_hdr",
        "fma(bottom, vec3<f32>(ty), top * (1.0 - ty))",
    ),
    site(
        "rotation x",
        ENVIRONMENT_WGSL,
        "hdr_world_to_map",
        "fma(rot.x, dir.x, -(rot.y * dir.z))",
    ),
    site(
        "rotation z",
        ENVIRONMENT_WGSL,
        "hdr_world_to_map",
        "fma(rot.x, dir.z, rot.y * dir.x)",
    ),
];

/// The text of the WGSL function `name` in `source`: from its `fn` line to the next line that
/// starts with `fn ` (or the end).
fn wgsl_fn_body<'a>(source: &'a str, name: &str) -> &'a str {
    let header = format!("fn {name}(");
    let start = source
        .find(&header)
        .unwrap_or_else(|| panic!("the WGSL source has no `{header}`"));
    let rest = &source[start..];
    let end = rest[1..].find("\nfn ").map_or(rest.len(), |at| at + 1);
    &rest[..end]
}

/// Every fused site of the Ray-Traced WGSL twin stays fused inside its own function, and
/// the body finder reads one function at a time.
#[test]
fn every_fused_ray_traced_site_stays_fused_with_its_fma_twin() {
    assert_eq!(SITES.len(), 20);
    for site in &SITES {
        assert!(
            wgsl_fn_body(site.wgsl, site.wgsl_fn).contains(site.wgsl_needle),
            "{}: the WGSL twin `{}` is gone from `{}`",
            site.name,
            site.wgsl_needle,
            site.wgsl_fn
        );
    }
    let sample = "fn a() {\n x\n}\nfn b() {\n y\n}\nfn c() {\n z\n}";
    let middle = wgsl_fn_body(sample, "b");
    assert!(middle.contains('y') && !middle.contains('x') && !middle.contains('z'));
    assert!(wgsl_fn_body(sample, "c").contains('z'));
}

/// `sum`, rounded to odd: when `error` (the exact rest) is not zero and the last bit of `sum` is
/// even, the neighbor on the side of the exact value.
fn round_to_odd(sum: f64, error: f64) -> f64 {
    if error == 0.0 || sum.to_bits() & 1 == 1 {
        return sum;
    }
    let away_from_zero = (error > 0.0) == (sum > 0.0);
    f64::from_bits(if away_from_zero {
        sum.to_bits() + 1
    } else {
        sum.to_bits() - 1
    })
}

/// `a + b` and its exact rounding error (Knuth's two-sum).
fn two_sum(a: f64, b: f64) -> (f64, f64) {
    let sum = a + b;
    let second = sum - a;
    let first = sum - second;
    (sum, (a - first) + (b - second))
}

/// `a * b + c` of `f32` values rounded once. The product is exact in `f64` (48 bits of 53), the
/// `f64` sum is rounded to odd, and 53 bits are at least 24 + 2, so the last rounding to `f32`
/// is the only one that counts (Boldo and Melquiond).
fn once(a: f32, b: f32, c: f32) -> f32 {
    let product = f64::from(a) * f64::from(b);
    let (sum, error) = two_sum(product, f64::from(c));
    crate::cast::f64_to_f32(round_to_odd(sum, error))
}

/// The two halves of `a`, 26 bits each (Veltkamp).
fn halves(a: f64) -> (f64, f64) {
    let scaled = a * 134_217_729.0;
    let carried = scaled - a;
    let high = scaled - carried;
    (high, a - high)
}

/// `a * b` and its exact rounding error (Dekker's two-product).
fn two_product(a: f64, b: f64) -> (f64, f64) {
    let product = a * b;
    let (left, right) = (halves(a), halves(b));
    let [top, outer, inner, bottom] = [
        left.0 * right.0,
        left.0 * right.1,
        left.1 * right.0,
        left.1 * right.1,
    ];
    let error = ((top - product) + outer + inner) + bottom;
    (product, error)
}

/// `a * b + c` of `f64` values rounded once, from error-free transformations and one rounding to
/// odd (Boldo and Melquiond, the fused multiply-add emulation).
fn once_f64(a: f64, b: f64, c: f64) -> f64 {
    let (product, product_error) = two_product(a, b);
    let (high, high_error) = two_sum(c, product);
    let (low, low_error) = two_sum(product_error, high_error);
    high + round_to_odd(low, low_error)
}

/// The fused operations of the CPU path, one per source operation (per component for vectors).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    FresnelSin2,
    FresnelDisc,
    FresnelPower,
    RefractSin2,
    RefractDisc,
    RefractShift,
    DotInner,
    DotOuter,
    ScaleAddX,
    ScaleAddY,
    ScaleAddZ,
    TintExponent,
    TintSumX,
    TintSumY,
    TintSumZ,
    TexelU,
    TexelV,
    BlendTop,
    BlendBottom,
    BlendV,
    RotationX,
    RotationZ,
}

/// The arithmetic of a model: every operation rounded once, except the split one.
#[derive(Clone, Copy)]
struct Model(Option<Op>);

impl Model {
    fn mad(self, op: Op, a: f32, b: f32, c: f32) -> f32 {
        if self.0 == Some(op) {
            let product = a * b;
            product + c
        } else {
            once(a, b, c)
        }
    }
}

/// For each of `ops`: on the first input where splitting that operation alone changes the
/// model's words, `production` returns the single-rounded words. On `coincident`, an input every
/// rounding agrees on, production, the model and every split model return the same words.
fn witnesses<I, O: PartialEq + std::fmt::Debug>(
    ops: &[Op],
    inputs: &[I],
    coincident: &I,
    model: impl Fn(Model, &I) -> O,
    production: impl Fn(&I) -> O,
) {
    let exact = model(Model(None), coincident);
    assert_eq!(production(coincident), exact, "{ops:?}: coincident input");
    for &op in ops {
        assert_eq!(
            model(Model(Some(op)), coincident),
            exact,
            "{op:?} on the coincident input"
        );
        let input = inputs
            .iter()
            .find(|input| model(Model(Some(op)), input) != model(Model(None), input))
            .unwrap_or_else(|| panic!("no input tells {op:?} from its split form"));
        assert_eq!(production(input), model(Model(None), input), "{op:?}");
    }
}

/// Deterministic values in `[0.25, 1.25)` (xorshift), `N` per draw.
fn draws<const N: usize>() -> Vec<[f32; N]> {
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    (0..4096)
        .map(|_| {
            std::array::from_fn(|_| {
                state ^= state << 13;
                state ^= state >> 7;
                state ^= state << 17;
                let mantissa = u32::try_from(state >> 41).expect("23 bits fit u32");
                f32::from_bits(0x3F80_0000 | mantissa) - 0.75
            })
        })
        .collect()
}

fn bits3(v: Vec3) -> [u32; 3] {
    v.to_array().map(f32::to_bits)
}

fn dot_model(m: Model, a: Vec3, b: Vec3) -> f32 {
    let inner = m.mad(Op::DotInner, a.y, b.y, a.z * b.z);
    m.mad(Op::DotOuter, a.x, b.x, inner)
}

fn scale_add_model(m: Model, v: Vec3, scale: f32, add: Vec3) -> Vec3 {
    Vec3::new(
        m.mad(Op::ScaleAddX, v.x, scale, add.x),
        m.mad(Op::ScaleAddY, v.y, scale, add.y),
        m.mad(Op::ScaleAddZ, v.z, scale, add.z),
    )
}

/// `fresnel_unpolarised_f32` with its three fused statements through the model.
fn fresnel_model(m: Model, cos_i: f32, eta: f32) -> f32 {
    let cos_i = cos_i.abs().clamp(0.0, 1.0);
    let sin2_i = m.mad(Op::FresnelSin2, -cos_i, cos_i, 1.0).max(0.0);
    let cos2_t = m.mad(Op::FresnelDisc, -(eta * eta), sin2_i, 1.0);
    if cos2_t <= 0.0 {
        return 1.0;
    }
    let cos_trans = cos2_t.sqrt();
    let eta_cos_i = eta * cos_i;
    let eta_cos_t = eta * cos_trans;
    let rs = (eta_cos_i - cos_trans) / (eta_cos_i + cos_trans);
    let rp = (cos_i - eta_cos_t) / (cos_i + eta_cos_t);
    (0.5 * m.mad(Op::FresnelPower, rs, rs, rp * rp)).clamp(0.0, 1.0)
}

/// `fresnel::refract` through the model.
fn refract_model(m: Model, dir: Vec3, normal: Vec3, eta: f32) -> Option<[u32; 3]> {
    let cos_i = (-dot_model(m, dir, normal)).clamp(0.0, 1.0);
    let sin2_i = m.mad(Op::RefractSin2, -cos_i, cos_i, 1.0).max(0.0);
    let discriminant = m.mad(Op::RefractDisc, -(eta * eta), sin2_i, 1.0);
    if discriminant < 0.0 {
        return None;
    }
    let shift = m.mad(Op::RefractShift, eta, cos_i, -discriminant.sqrt());
    Some(bits3(scale_add_model(m, normal, shift, dir * eta)))
}

fn vector_sites() {
    let pairs: Vec<(Vec3, Vec3)> = draws::<6>()
        .into_iter()
        .map(|d| (Vec3::new(d[0], d[1], d[2]), Vec3::new(d[3], d[4], d[5])))
        .collect();
    witnesses(
        &[Op::DotInner, Op::DotOuter],
        &pairs,
        &(Vec3::new(1.0, 2.0, 3.0), Vec3::new(4.0, 5.0, 6.0)),
        |m, &(a, b)| dot_model(m, a, b).to_bits(),
        |&(a, b)| dot(a, b).to_bits(),
    );
    let triples: Vec<(Vec3, f32, Vec3)> = draws::<7>()
        .into_iter()
        .map(|d| {
            (
                Vec3::new(d[0], d[1], d[2]),
                d[3],
                Vec3::new(d[4], d[5], d[6]),
            )
        })
        .collect();
    witnesses(
        &[Op::ScaleAddX, Op::ScaleAddY, Op::ScaleAddZ],
        &triples,
        &(Vec3::new(1.0, 2.0, 3.0), 2.0, Vec3::ONE),
        |m, &(v, scale, add)| bits3(scale_add_model(m, v, scale, add)),
        |&(v, scale, add)| bits3(scale_add(v, scale, add)),
    );
}

fn fresnel_sites() {
    let inputs: Vec<(f32, f32)> = draws::<2>()
        .into_iter()
        .map(|d| (d[0] - 0.25, d[1] + 0.4))
        .collect();
    // At normal incidence with eta 0.5 the two amplitudes have one magnitude.
    witnesses(
        &[Op::FresnelSin2, Op::FresnelDisc, Op::FresnelPower],
        &inputs,
        &(1.0, 0.5),
        |m, &(cos_i, eta)| fresnel_model(m, cos_i, eta).to_bits(),
        |&(cos_i, eta)| fresnel_unpolarised_f32(cos_i, eta).to_bits(),
    );
    let rays: Vec<(Vec3, Vec3, f32)> = draws::<7>()
        .into_iter()
        .map(|d| {
            let dir = (Vec3::new(d[0], d[1], d[2]) - Vec3::splat(0.75)).normalize();
            let normal = (Vec3::new(d[3], d[4], d[5]) - Vec3::splat(0.75)).normalize();
            let facing = if dir.dot(normal) > 0.0 {
                -normal
            } else {
                normal
            };
            (dir, facing, d[6])
        })
        .collect();
    witnesses(
        &[Op::RefractSin2, Op::RefractDisc, Op::RefractShift],
        &rays,
        &(Vec3::NEG_Y, Vec3::Y, 0.5),
        |m, &(dir, normal, eta)| refract_model(m, dir, normal, eta),
        |&(dir, normal, eta)| refract(dir, normal, eta).map(bits3),
    );
}

/// A one-mode tint with two seen bins, and the lengths of one path.
fn two_bin_tint(d: &[f32; 12]) -> (BinnedAbsorption, f32, f32) {
    let mut tint = BinnedAbsorption {
        modes: 1,
        ..BinnedAbsorption::NONE
    };
    tint.p[0][0] = d[0];
    tint.p[0][1] = d[1];
    tint.q[0][0] = d[2];
    tint.q[0][1] = d[3];
    tint.weights[0] = Vec3::new(d[4], d[5], d[6]);
    tint.weights[1] = Vec3::new(d[7], d[8], d[9]);
    (tint, d[10], d[11])
}

/// `BinnedAbsorption::transmission` through the model. The exponential is the production one:
/// it is not one of these operations.
fn transmission_model(m: Model, tint: &BinnedAbsorption, length: f32, axial: f32) -> Vec3 {
    let mut sum = Vec3::ZERO;
    for mode in 0..usize::from(tint.modes) {
        for first in (0..ABSORPTION_BINS).step_by(8) {
            let exponents: [f32; 8] = std::array::from_fn(|lane| {
                let bin = first + lane;
                let across = tint.q[mode][bin] * axial;
                -m.mad(Op::TintExponent, tint.p[mode][bin], length, across)
            });
            for (lane, transmitted) in exp_f32x8(exponents).into_iter().enumerate() {
                let weight = tint.weights[first + lane];
                sum = Vec3::new(
                    m.mad(Op::TintSumX, weight.x, transmitted, sum.x),
                    m.mad(Op::TintSumY, weight.y, transmitted, sum.y),
                    m.mad(Op::TintSumZ, weight.z, transmitted, sum.z),
                );
            }
        }
    }
    sum * (1.0 / f32::from(tint.modes))
}

fn tint_sites() {
    // No absorption and short binary weights: nothing to round.
    let coincident = [
        0.0, 0.0, 0.0, 0.0, 0.5, 0.5, 0.5, 0.25, 0.25, 0.25, 1.0, 1.0,
    ];
    witnesses(
        &[Op::TintExponent, Op::TintSumX, Op::TintSumY, Op::TintSumZ],
        &draws::<12>(),
        &coincident,
        |m, d| {
            let (tint, length, axial) = two_bin_tint(d);
            bits3(transmission_model(m, &tint, length, axial))
        },
        |d| {
            let (tint, length, axial) = two_bin_tint(d);
            bits3(tint.transmission(length, axial))
        },
    );
}

/// The transmitted sum of every bin, each 5 nm step added with one rounding, or with two when
/// `split`.
fn transmitted_bits(
    bands: &[AbsorptionBand],
    path_scale: f32,
    environment: EnvironmentSource<'_>,
    split: bool,
) -> [u64; ABSORPTION_BINS] {
    let mut transmitted = [0.0_f64; ABSORPTION_BINS];
    for step in 0_u16..=80 {
        let wavelength = f32::from(step) * 5.0;
        let wavelength = wavelength + 380.0;
        let cmf = cie_1931_cmf(wavelength);
        let weight = f64::from(illuminant(environment, wavelength) * (cmf[0] + cmf[1] + cmf[2]));
        let coefficient: f32 = bands.iter().map(|band| band.evaluate(wavelength)).sum();
        let depth = f64::from(coefficient.max(0.0) * path_scale * MODEL_UNIT_FACE_UP_PATH);
        // 10 nm bins; 780 nm joins the last.
        let bin = usize::from(step / 2).min(ABSORPTION_BINS - 1);
        let through = (-depth).exp();
        transmitted[bin] = if split {
            let product = weight * through;
            product + transmitted[bin]
        } else {
            once_f64(weight, through, transmitted[bin])
        };
    }
    transmitted.map(f64::to_bits)
}

/// The `f64` accumulation of the bin depths (no WGSL twin: the CPU computes it once per scene).
fn bin_sum_site() {
    let environment = LightingPreset::Daylight.studio(1.0, 0.85, 0.95);
    let bands = [AbsorptionBand::new(450.0, 30.0, 1.0)];
    let production = |bands: &[AbsorptionBand], scale: f32| {
        bin_sums(bands, scale, environment).1.map(f64::to_bits)
    };
    let scale = (1_u16..200)
        .map(|k| f32::from(k) * 0.01)
        .find(|&scale| {
            transmitted_bits(&bands, scale, environment, true)
                != transmitted_bits(&bands, scale, environment, false)
        })
        .expect("no path scale tells the f64 sum from its split form");
    assert_eq!(
        production(&bands, scale),
        transmitted_bits(&bands, scale, environment, false),
        "bin sum"
    );
    // Nothing absorbs: every step adds its weight times one, which both forms round alike.
    let clear = transmitted_bits(&[], 1.0, environment, false);
    assert_eq!(clear, transmitted_bits(&[], 1.0, environment, true));
    assert_eq!(production(&[], 1.0), clear);
}

/// `EnvironmentMap::radiance_rgb` with the texel coordinates and the bilinear blend through the
/// model.
fn lookup_model(m: Model, map: &EnvironmentMap, dir: Vec3) -> [u32; 3] {
    let (u, v) = EnvironmentMap::direction_to_uv(dir);
    let (width, height) = (map.width(), map.height());
    let fx = m.mad(Op::TexelU, u.rem_euclid(1.0), width as f32, -0.5);
    let fy = m.mad(Op::TexelV, v.clamp(0.0, 1.0), height as f32, -0.5);
    let (x0, y0) = (fx.floor(), fy.floor());
    let (tx, ty) = (fx - x0, fy - y0);
    let width_i = i64::try_from(width).expect("the width fits i64");
    let height_i = i64::try_from(height).expect("the height fits i64");
    let x0 = glam::Vec2::splat(x0).as_i64vec2().x;
    let y0 = glam::Vec2::splat(y0).as_i64vec2().x;
    let column = |x: i64| usize::try_from(x.rem_euclid(width_i)).expect("a column");
    let row = |y: i64| usize::try_from(y.clamp(0, height_i - 1)).expect("a row");
    let texel = |x: i64, y: i64| map.texels()[row(y) * width + column(x)];
    let (p00, p10) = (texel(x0, y0), texel(x0 + 1, y0));
    let (p01, p11) = (texel(x0, y0 + 1), texel(x0 + 1, y0 + 1));
    std::array::from_fn(|c| {
        let top = m.mad(Op::BlendTop, p10[c], tx, p00[c] * (1.0 - tx));
        let bottom = m.mad(Op::BlendBottom, p11[c], tx, p01[c] * (1.0 - tx));
        m.mad(Op::BlendV, bottom, ty, top * (1.0 - ty)).to_bits()
    })
}

fn rotation_model(m: Model, rotation: EnvRotation, dir: Vec3) -> [u32; 3] {
    let [cos, sin] = rotation.cos_sin();
    bits3(Vec3::new(
        m.mad(Op::RotationX, cos, dir.x, -(sin * dir.z)),
        dir.y,
        m.mad(Op::RotationZ, cos, dir.z, sin * dir.x),
    ))
}

fn environment_sites() {
    let directions: Vec<Vec3> = draws::<3>()
        .into_iter()
        .map(|d| (Vec3::new(d[0], d[1], d[2]) - Vec3::splat(0.75)).normalize())
        .collect();
    // Sides that are no power of two, so the texel coordinates round.
    let pixels: Vec<[f32; 3]> = draws::<3>().into_iter().take(35).collect();
    let map = EnvironmentMap::from_rgb(7, 5, pixels).expect("a 7 x 5 map");
    let black = EnvironmentMap::from_rgb(7, 5, vec![[0.0; 3]; 35]).expect("a black map");
    let lookups: Vec<(&EnvironmentMap, Vec3)> = directions.iter().map(|&dir| (&map, dir)).collect();
    witnesses(
        &[
            Op::TexelU,
            Op::TexelV,
            Op::BlendTop,
            Op::BlendBottom,
            Op::BlendV,
        ],
        &lookups,
        &(&black, Vec3::Z),
        |m, &(map, dir)| lookup_model(m, map, dir),
        |&(map, dir)| map.radiance_rgb(dir).map(f32::to_bits),
    );
    let turned = EnvRotation::from_yaw(0.37);
    let turns: Vec<(EnvRotation, Vec3)> = directions.iter().map(|&dir| (turned, dir)).collect();
    witnesses(
        &[Op::RotationX, Op::RotationZ],
        &turns,
        &(EnvRotation::from_yaw(0.0), Vec3::Z),
        |m, &(rotation, dir)| rotation_model(m, rotation, dir),
        |&(rotation, dir)| bits3(rotation.to_map(dir)),
    );
}

/// Each fused CPU operation is fused on its own: splitting any single one into a multiply
/// and an add changes the words of its witness, and production returns the once-rounded words.
#[test]
fn every_fused_cpu_site_returns_the_bits_of_its_fused_formula() {
    vector_sites();
    fresnel_sites();
    tint_sites();
    bin_sum_site();
    environment_sites();
}
