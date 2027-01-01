//! The CPU twins of the explicit `fma(` sites of `phase_b.wgsl` are fused, bit for bit.

use glam::{Vec2, Vec3};

use super::{
    record::{COMB_NM, ExitRecord, depth_dot},
    shade::add_product,
};

/// One fused site: the CPU statement and the shader statement, each with the function it has to
/// stand in.
struct FusedSite {
    name: &'static str,
    cpu_file: &'static str,
    cpu_fn: &'static str,
    cpu: &'static str,
    shader_fn: &'static str,
    shader: &'static str,
}

const RECORD: &str = include_str!("record.rs");
const SHADE: &str = include_str!("shade.rs");
const SHADER: &str = include_str!("../shaders/path_cache/phase_b.wgsl");

/// The CPU hero-wavelength code shared with the megakernel twin (`wrapped_hero_wavelengths`, which
/// `shade.rs` calls); its CPU side is also pinned in `optics/raytracer/fma_twin_tests.rs`.
const TRANSPORT: &str = include_str!("../../optics/raytracer/transport/mod.rs");

const SITES: [FusedSite; 7] = [
    FusedSite {
        name: "hero wavelength",
        cpu_file: TRANSPORT,
        cpu_fn: "wrapped_hero_wavelengths",
        cpu: "let lambda_hero = hero_rand.mul_add(SPECTRUM_SPAN, 380.0);",
        shader_fn: "pcb_phase_b_main",
        shader: "let lambda_hero = fma(hero_rand, SPECTRUM_SPAN, SPECTRUM_MIN);",
    },
    FusedSite {
        name: "channel offset",
        cpu_file: TRANSPORT,
        cpu_fn: "wrapped_hero_wavelengths",
        cpu: "let offset = (k as f32).mul_add(channel_width, lambda_hero - 380.0);",
        shader_fn: "pcb_lambda",
        shader: "let offset = fma(f32(k), channel_width, lambda_hero - SPECTRUM_MIN);",
    },
    FusedSite {
        name: "oct_unpack",
        cpu_file: RECORD,
        cpu_fn: "oct_unpack",
        cpu: "Vec2::new(unit.x.mul_add(2.0, -1.0), unit.y.mul_add(2.0, -1.0))",
        shader_fn: "pcb_unpack_oct",
        shader: "return vec2<f32>(fma(x, 2.0, -1.0), fma(y, 2.0, -1.0));",
    },
    FusedSite {
        name: "weight_with",
        cpu_file: RECORD,
        cpu_fn: "weight_with",
        cpu: "value(lower).mul_add(1.0 - fraction, value(lower + 1) * fraction)",
        shader_fn: "pcb_weight_at",
        shader: "return fma(pcb_weight_slot(rec, lower), 1.0 - fraction, pcb_weight_slot(rec, lower + 1u) * fraction);",
    },
    FusedSite {
        name: "depth_dot",
        cpu_file: RECORD,
        cpu_fn: "depth_dot",
        cpu: "depth[0].mul_add(alphas[0], depth[1].mul_add(alphas[1], depth[2] * alphas[2]))",
        shader_fn: "pcb_optical_depth",
        shader: "return fma(d_o, alphas.x, fma(d_e, alphas.y, d_beta * alphas.z));",
    },
    FusedSite {
        name: "add_product, low half",
        cpu_file: SHADE,
        cpu_fn: "add_product",
        cpu: "*out = weight.mul_add(light, *out);",
        shader_fn: "pcb_position_radiance",
        shader: "radiance_lo[k] = fma(weight, env, radiance_lo[k]);",
    },
    FusedSite {
        name: "add_product, high half",
        cpu_file: SHADE,
        cpu_fn: "add_product",
        cpu: "*out = weight.mul_add(light, *out);",
        shader_fn: "pcb_position_radiance",
        shader: "radiance_hi[k - 4u] = fma(weight, env, radiance_hi[k - 4u]);",
    },
];

/// `source` without its comments (`//` to the end of the line, and `/* */`).
fn code_of(source: &str) -> String {
    let mut code = String::with_capacity(source.len());
    let mut rest = source;
    while let Some(start) = [rest.find("//"), rest.find("/*")]
        .into_iter()
        .flatten()
        .min()
    {
        code.push_str(&rest[..start]);
        let comment = &rest[start..];
        let end = if comment.starts_with("//") {
            comment.find('\n')
        } else {
            comment.find("*/").map(|at| at + 2)
        };
        rest = &comment[end.unwrap_or(comment.len())..];
    }
    code.push_str(rest);
    code
}

/// The braced body of the function `name` in comment-free `code`.
fn body_of<'c>(code: &'c str, name: &str) -> Option<&'c str> {
    let start = [format!("fn {name}("), format!("fn {name}<")]
        .iter()
        .find_map(|header| code.find(header.as_str()))?;
    let open = start + code[start..].find('{')?;
    let mut depth = 0_usize;
    for (at, byte) in code[open..].bytes().enumerate() {
        match byte {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(&code[open..=open + at]);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether `statement` is code of the function `name` of `source`.
fn stands_in(source: &str, name: &str, statement: &str) -> Result<(), String> {
    let code = code_of(source);
    let body = body_of(&code, name).ok_or_else(|| format!("there is no fn {name}"))?;
    if body.contains(statement) {
        Ok(())
    } else {
        Err(format!("`{statement}` is not in fn {name}"))
    }
}

/// The CPU and shader halves of `site` against the given sources.
fn check_site(site: &FusedSite, cpu: &str, shader: &str) -> Result<(), String> {
    stands_in(cpu, site.cpu_fn, site.cpu)
        .map_err(|error| format!("{}: CPU: {error}", site.name))?;
    stands_in(shader, site.shader_fn, site.shader)
        .map_err(|error| format!("{}: shader: {error}", site.name))
}

/// `source` with `statement` replaced by the unfused `split` behind a comment that repeats it,
/// and the statement moved into an unused helper.
fn relocated(source: &str, statement: &str, split: &str) -> String {
    let replaced = source.replacen(statement, &format!("/* {statement} */ {split}"), 1);
    format!("{replaced}\n// {statement}\nfn unused_helper() {{\n    {statement}\n}}\n")
}

/// A deterministic stream of values in [0.05, 2.05).
fn stream(seed: u32) -> impl Iterator<Item = f32> {
    let mut state = seed;
    std::iter::repeat_with(move || {
        state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let scaled = (state >> 8) as f32 / 16_777_216.0 * 2.0;
        0.05 + scaled
    })
}

/// `depth_dot` is the nested fused step of `pcb_optical_depth`. A search finds inputs where
/// the fused and the plain form differ, and the result is the fused bits there.
#[test]
fn depth_dot_is_fused_like_its_shader_twin() {
    let mut values = stream(7);
    let mut found = 0;
    for _ in 0..2000 {
        let mut next = || values.next().expect("endless");
        let depth = [next(), next(), next()];
        let alphas = [next(), next(), next()];
        let fused = depth[0].mul_add(alphas[0], depth[1].mul_add(alphas[1], depth[2] * alphas[2]));
        let (first, second, third) = (
            depth[0] * alphas[0],
            depth[1] * alphas[1],
            depth[2] * alphas[2],
        );
        let plain = first + (second + third);
        assert_eq!(depth_dot(&depth, &alphas).to_bits(), fused.to_bits());
        found += usize::from(fused.to_bits() != plain.to_bits());
    }
    assert!(
        found > 0,
        "the search must find inputs that tell fused from plain"
    );
}

/// The merged weight is the fused step of `pcb_weight_at`; a search over wavelengths finds
/// points where it differs from the plain form, and `weight_at` gives the fused bits there.
#[test]
fn weight_with_is_fused_like_its_shader_twin() {
    let weight = [0.1, 0.4, 0.9, 0.7, 0.3, 0.2, 0.05, 0.6];
    let record = ExitRecord::new(Vec3::Z, Vec2::ZERO, weight, 0, 0);
    let stored = record.weights();
    let mut found = 0;
    for step in 0..500 {
        let offset = 0.7 * step as f32;
        let lambda = 400.0 + offset;
        let position = ((lambda - COMB_NM[0]) / 50.0).clamp(0.0, 7.0);
        let lower_whole = position.floor().min(6.0);
        let fraction = position - lower_whole;
        let lower = crate::cast::f32_to_usize(lower_whole);
        let fused = stored[lower].mul_add(1.0 - fraction, stored[lower + 1] * fraction);
        let below = stored[lower] * (1.0 - fraction);
        let above = stored[lower + 1] * fraction;
        let plain = below + above;
        assert_eq!(
            record.weight_at(lambda).to_bits(),
            fused.to_bits(),
            "{lambda}"
        );
        found += usize::from(fused.to_bits() != plain.to_bits());
    }
    assert!(
        found > 0,
        "the search must find wavelengths that tell fused from plain"
    );
}

/// Every fused phase B site has its fma twin, each statement in the
/// function that runs it.
#[test]
fn every_fused_phase_b_site_has_its_fma_twin() {
    for site in &SITES {
        assert_eq!(check_site(site, site.cpu_file, SHADER), Ok(()));
    }
}

/// Moving a fused statement to an unused helper and splitting it where it was
/// keeps the file totals and a comment copy, and still fails for that function, on either side.
/// Fails when the check searches the whole file or only counts.
#[test]
fn a_relocated_fused_statement_fails_its_function() {
    for site in &SITES {
        let moved = relocated(site.cpu_file, site.cpu, "a * b + c;");
        assert!(moved.contains(site.cpu), "{}: still in the file", site.name);
        let error = check_site(site, &moved, SHADER).expect_err(site.name);
        assert!(
            error.contains("CPU") && error.ends_with(&format!("is not in fn {}", site.cpu_fn)),
            "{error}"
        );
        let moved = relocated(SHADER, site.shader, "a * b + c;");
        assert!(
            moved.contains(site.shader),
            "{}: still in the file",
            site.name
        );
        let error = check_site(site, site.cpu_file, &moved).expect_err(site.name);
        assert!(
            error.contains("shader")
                && error.ends_with(&format!("is not in fn {}", site.shader_fn)),
            "{error}"
        );
    }
}

/// `add_product` is the fused step of the radiance sum; a search finds inputs where the
/// plain form differs.
#[test]
fn add_product_is_fused_like_its_shader_twin() {
    let mut values = stream(11);
    let mut found = 0;
    for _ in 0..2000 {
        let mut next = || values.next().expect("endless");
        let (weight, light, sum) = (next(), next(), next());
        let fused = weight.mul_add(light, sum);
        let product = weight * light;
        let mut out = sum;
        add_product(&mut out, weight, light);
        assert_eq!(out.to_bits(), fused.to_bits());
        found += usize::from(fused.to_bits() != (product + sum).to_bits());
    }
    assert!(
        found > 0,
        "the search must find inputs that tell fused from plain"
    );
}

/// The count of fused sites in the twin files is pinned in both directions, so a new
/// `mul_add` in `record.rs` or `shade.rs` without a twin, a twin written plain (one `fma(` less)
/// and a new `fma(` without a CPU twin each change a count and fail here. `record.rs` holds
/// `oct_unpack` (2), `depth_dot` (2) and `weight_with` (1); `shade.rs` holds `add_product` (1);
/// the shader holds those six plus the two hero-wavelength sites and the two radiance halves.
#[test]
fn the_fused_sites_of_the_twin_files_are_counted() {
    assert_eq!(
        RECORD.matches("mul_add(").count(),
        5,
        "record.rs mul_add sites"
    );
    assert_eq!(
        SHADE.matches("mul_add(").count(),
        1,
        "shade.rs mul_add sites"
    );
    assert_eq!(SHADER.matches("fma(").count(), 9, "phase_b.wgsl fma sites");
}
