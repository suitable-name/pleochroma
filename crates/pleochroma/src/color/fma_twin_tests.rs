//! Tests of the fused (`mul_add`) tone-map sites that have a WGSL twin.
//! Declared from `color/mod.rs`.
//!
//! `renderer/shaders/adaptive_tile_error.wgsl` is a port of `tonemap_pixel_unquantized`, with an
//! explicit `fma(` at the same statements as the `mul_add` calls of `space.rs` and `gamut.rs`.

/// One fused CPU statement and the WGSL statement that is its twin.
struct FusedSite {
    name: &'static str,
    cpu: &'static str,
    cpu_needle: &'static str,
    wgsl: &'static str,
    wgsl_needle: &'static str,
}

const SPACE: &str = include_str!("space.rs");
const GAMUT: &str = include_str!("gamut.rs");
const TILE_WGSL: &str = include_str!("../renderer/shaders/adaptive_tile_error.wgsl");

const fn site(
    name: &'static str,
    cpu: &'static str,
    cpu_needle: &'static str,
    wgsl_needle: &'static str,
) -> FusedSite {
    FusedSite {
        name,
        cpu,
        cpu_needle,
        wgsl: TILE_WGSL,
        wgsl_needle,
    }
}

/// The CPU/WGSL twin sites of the tone-map `mul_add` code. The ACES luminance curve (the one
/// `fma(` line not listed here) is pinned by `every_fused_per_ray_site_has_its_fma_twin`.
const SITES: [FusedSite; 10] = [
    site(
        "xyz_to_linear red",
        SPACE,
        "m[0][0].mul_add(xyz.x, m[0][1].mul_add(xyz.y, m[0][2] * xyz.z))",
        "fma(params.rgb_r.x, xyz.x, fma(params.rgb_r.y, xyz.y, params.rgb_r.z * xyz.z))",
    ),
    site(
        "xyz_to_linear green",
        SPACE,
        "m[1][0].mul_add(xyz.x, m[1][1].mul_add(xyz.y, m[1][2] * xyz.z))",
        "fma(params.rgb_g.x, xyz.x, fma(params.rgb_g.y, xyz.y, params.rgb_g.z * xyz.z))",
    ),
    site(
        "xyz_to_linear blue",
        SPACE,
        "m[2][0].mul_add(xyz.x, m[2][1].mul_add(xyz.y, m[2][2] * xyz.z))",
        "fma(params.rgb_b.x, xyz.x, fma(params.rgb_b.y, xyz.y, params.rgb_b.z * xyz.z))",
    ),
    site(
        "Srgb encode",
        SPACE,
        "1.055f32.mul_add(linear.powf(1.0 / 2.4), -0.055)",
        "fma(1.055, exp(log(linear) * (1.0 / 2.4)), -0.055)",
    ),
    site(
        "gamut chromaticity x",
        GAMUT,
        "(white_x - x).mul_add(t, x)",
        "fma(wx - x, t, x)",
    ),
    site(
        "gamut chromaticity y",
        GAMUT,
        "(white_y - y).mul_add(t, y)",
        "fma(wy - y, t, y)",
    ),
    site(
        "gamut channel bound h0",
        GAMUT,
        "(-luminance).mul_add(n0[c], max * y)",
        "fma(-luminance, n0[c], upper * y)",
    ),
    site(
        "gamut channel bound h1",
        GAMUT,
        "(-luminance).mul_add(n1[c], max * white_y)",
        "fma(-luminance, n1[c], upper * wy)",
    ),
    site(
        "keep-color smoothstep",
        GAMUT,
        "t * t * 2.0f32.mul_add(-t, 3.0)",
        "t * t * fma(2.0, -t, 3.0)",
    ),
    site(
        "keep-color scale",
        GAMUT,
        "whiten.mul_add(1.0 - fit, fit)",
        "fma(whiten, 1.0 - fit, fit)",
    ),
];

/// The text without any whitespace, so line breaks and spacing do not matter.
fn flat(text: &str) -> String {
    text.split_whitespace().collect()
}

/// Every fused tone-map statement of
/// `space.rs` and `gamut.rs` is the CPU half of a twin. Each site is a statement in the CPU
/// file and a matching `fma` statement in `adaptive_tile_error.wgsl`, so a site cannot lose
/// its twin (or change its operand order) on one side without this test failing. The count of
/// `fma(` statements of the shader (except the ACES curve, pinned in the raytracer table)
/// equals the number of rows, so a new shader `fma` needs a row.
#[test]
fn every_fused_tonemap_site_has_its_fma_twin() {
    for site in &SITES {
        assert!(
            flat(site.cpu).contains(&flat(site.cpu_needle)),
            "{}: the CPU statement `{}` is gone",
            site.name,
            site.cpu_needle
        );
        assert!(
            flat(site.wgsl).contains(&flat(site.wgsl_needle)),
            "{}: the WGSL twin `{}` is gone",
            site.name,
            site.wgsl_needle
        );
    }
    let shader_statements = TILE_WGSL
        .lines()
        .filter(|line| line.contains("fma(") && !line.trim_start().starts_with("//"))
        .filter(|line| !line.contains("fma(2.51"))
        .count();
    assert_eq!(
        shader_statements,
        SITES.len(),
        "adaptive_tile_error.wgsl has an fma( statement without a row (or a row lost its statement)"
    );
}
