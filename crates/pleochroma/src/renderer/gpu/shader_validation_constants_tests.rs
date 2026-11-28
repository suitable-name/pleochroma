//! Pins of the constants and the zone kernel text against the CPU values they mirror.
//!
//! This is a child of `shader_validation_tests`, which holds the unit validation.

use super::copies::{
    TRANSPORT_BOUNCE_PIECE_SOURCES, TRANSPORT_PHYSICS_PIECE_SOURCES, extract_top_level_fns,
};

/// The zone kernel evaluates `sin` and `cos` of the polygon side angles once per segment, in
/// `zone_prepare_sides`, not once per side at every quadrature point.
#[test]
fn the_zone_kernel_hoists_the_polygon_side_trigonometry() {
    let kernel = include_str!("../shaders/zoning/02_zone_kernel.wgsl");
    let functions: std::collections::BTreeMap<String, String> =
        extract_top_level_fns(kernel).into_iter().collect();
    let body = |name: &str| -> &String {
        functions
            .get(name)
            .unwrap_or_else(|| panic!("02_zone_kernel.wgsl has no `fn {name}`"))
    };
    for (name, text) in &functions {
        let trigonometry = text.contains("sin(") || text.contains("cos(");
        assert_eq!(
            trigonometry,
            name == "zone_prepare_sides",
            "`{name}`: only `zone_prepare_sides` takes the sine and cosine of a side angle"
        );
    }
    assert_eq!(
        body("zone_lengths_local")
            .matches("zone_prepare_sides(")
            .count(),
        1
    );
    assert_eq!(
        body("zone_fractions_soft")
            .matches("zone_prepare_q(")
            .count(),
        1
    );
    // The table the per-point functions read is filled with the CPU kernel's angle expression.
    assert!(
        body("zone_prepare_sides").contains("z.x.z + ZONE_TWO_PI * f32(k) / f32(z.n_sides)"),
        "the side angle is `phase + 2 pi k / n_sides`, as in `optics::zoning::kernels`"
    );
}

/// The loop bounds the zone kernel clamps its table values to are the CPU's limits.
#[test]
fn the_zone_kernel_clamps_match_the_cpu_limits() {
    use crate::optics::zoning::{MAX_PRISM_SIDES, MAX_SOFTNESS_MM, MAX_ZONES, MIN_SOFTNESS_MM};
    let kernel = include_str!("../shaders/zoning/02_zone_kernel.wgsl");
    let table = include_str!("../shaders/zoning/01_zone_table.wgsl");
    assert_eq!(
        wgsl_u32_const(kernel, "ZONE_MAX_SIDES"),
        Some(MAX_PRISM_SIDES)
    );
    assert_eq!(
        wgsl_u32_const(table, "ZONE_MAX"),
        Some(u32::try_from(MAX_ZONES).expect("a small zone count"))
    );
    let f32_const = |name: &str| -> f32 {
        let needle = format!("const {name}: f32 = ");
        let start = kernel
            .find(&needle)
            .unwrap_or_else(|| panic!("no `{needle}` in 02_zone_kernel.wgsl"))
            + needle.len();
        let end = kernel[start..].find(';').expect("a closing `;`") + start;
        kernel[start..end].trim().parse().expect("an f32 literal")
    };
    assert_eq!(
        f32_const("ZONE_MIN_SOFTNESS").to_bits(),
        MIN_SOFTNESS_MM.to_bits()
    );
    assert_eq!(
        f32_const("ZONE_MAX_SOFTNESS").to_bits(),
        MAX_SOFTNESS_MM.to_bits()
    );
    for clamp in [
        "clamp(material.zones.header.softness, ZONE_MIN_SOFTNESS, ZONE_MAX_SOFTNESS)",
        "clamp(material.zones.header.soft_subdiv, 1u, ZONE_MAX_SUBDIV)",
        "min(material.zones.header.zone_count, ZONE_MAX)",
    ] {
        assert!(
            kernel.contains(clamp),
            "02_zone_kernel.wgsl lacks `{clamp}`"
        );
    }
}

/// The luminance normaliser the integrators divide by is `CIE_1931_Y_INTEGRAL_5NM`. The three
/// shaders that write it as a literal (`furnace.wgsl`, `transport_physics/05_nee_env_sampling.wgsl`
/// and `beam/fragments.wgsl`) carry the same f32, bit for bit.
#[test]
fn the_shader_luminance_normaliser_literals_equal_the_cie_constant() {
    let sources = [
        ("furnace.wgsl", include_str!("../shaders/furnace.wgsl")),
        (
            "transport_physics/05_nee_env_sampling.wgsl",
            include_str!("../shaders/transport_physics/05_nee_env_sampling.wgsl"),
        ),
        (
            "beam/fragments.wgsl",
            include_str!("../shaders/beam/fragments.wgsl"),
        ),
    ];
    for (label, source) in sources {
        let lines: Vec<&str> = source
            .lines()
            .map(str::trim)
            .filter(|line| !line.starts_with("//") && line.contains("(400.0 / "))
            .collect();
        assert_eq!(
            lines.len(),
            1,
            "{label}: expected one normalisation line `(400.0 / n) / <literal>`"
        );
        let (_, number) = lines[0]
            .rsplit_once("/ ")
            .unwrap_or_else(|| panic!("{label}: no `/ ` in `{}`", lines[0]));
        let literal: f32 = number
            .trim()
            .trim_end_matches(';')
            .parse()
            .unwrap_or_else(|e| panic!("{label}: `{number}` is not an f32: {e}"));
        assert_eq!(
            literal.to_bits(),
            crate::color::cie1931::CIE_1931_Y_INTEGRAL_5NM.to_bits(),
            "{label}: the literal {literal} is not CIE_1931_Y_INTEGRAL_5NM"
        );
    }
}

// ---------------------------------------------------------------------------------
// Stream-salt coverage: `rng_check`'s GPU/CPU equivalence self-test (`renderer::gpu::rng_check`)
// needs a live GPU adapter, so plain `cargo test` skips it. It hashes 6 of the 13 per-bounce
// stream salts; DISTANCE_SAMPLE_STREAM, PHASE_DIR_U/V_STREAM, NEE_ENV_DIR_U/V_STREAM and
// FROSTED_NEE_ENV_DIR_U/V_STREAM are not among them. This text-level stand-in needs no adapter:
// it parses each of those constants' WGSL literal out of the shared shader source and compares
// it with the CPU constant in `optics::raytracer::sampling`. It also pins the exit-collection
// flag bit as the megakernel prelude declares it, which the `rng_check` kernel's copies do not
// prove.
// ---------------------------------------------------------------------------------

/// Parses `const NAME: u32 = 0xHEXu;` (or a decimal literal) for `name` out of `src`.
fn wgsl_u32_const(src: &str, name: &str) -> Option<u32> {
    let needle = format!("const {name}:");
    let start = src.find(&needle)? + needle.len();
    let eq = src[start..].find('=')? + start + 1;
    let end = src[eq..].find(';')? + eq;
    let literal = src[eq..end].trim().trim_end_matches('u').trim();
    literal
        .strip_prefix("0x")
        .or_else(|| literal.strip_prefix("0X"))
        .map_or_else(
            || literal.parse().ok(),
            |hex| u32::from_str_radix(hex, 16).ok(),
        )
}

#[test]
fn stream_salts_and_flag_bits_match_between_cpu_and_wgsl() {
    use crate::{
        optics::raytracer::sampling::{
            BIREFRINGENT_SPLIT_STREAM, DISTANCE_SAMPLE_STREAM, FRESNEL_BRANCH_STREAM,
            FROSTED_DIR_U_STREAM, FROSTED_DIR_V_STREAM, FROSTED_NEE_ENV_DIR_U_STREAM,
            FROSTED_NEE_ENV_DIR_V_STREAM, HERO_WAVELENGTH_ROTATION_STREAM, MODE_COUPLING_STREAM,
            NEE_ENV_DIR_U_STREAM, NEE_ENV_DIR_V_STREAM, PHASE_DIR_U_STREAM, PHASE_DIR_V_STREAM,
            PIXEL_JITTER_X_ROTATION_STREAM, PIXEL_JITTER_Y_ROTATION_STREAM,
            RUSSIAN_ROULETTE_STREAM,
        },
        renderer::buffers::GpuTransportParams,
    };

    // Every `transport_physics` and `transport_bounce` piece concatenated: these constants are
    // declared in `01_prelude_polarization.wgsl`, `04_scattering.wgsl` and
    // `03_rng_and_spectral_tables.wgsl`, but concatenating every piece means this test does not
    // need updating if a future edit moves one.
    let physics_concat: String = TRANSPORT_PHYSICS_PIECE_SOURCES
        .iter()
        .chain(TRANSPORT_BOUNCE_PIECE_SOURCES)
        .map(|&(_, src)| src)
        .collect();

    let cases: &[(&str, u32)] = &[
        ("DISTANCE_SAMPLE_STREAM", DISTANCE_SAMPLE_STREAM),
        ("PHASE_DIR_U_STREAM", PHASE_DIR_U_STREAM),
        ("PHASE_DIR_V_STREAM", PHASE_DIR_V_STREAM),
        ("NEE_ENV_DIR_U_STREAM", NEE_ENV_DIR_U_STREAM),
        ("NEE_ENV_DIR_V_STREAM", NEE_ENV_DIR_V_STREAM),
        ("FROSTED_NEE_ENV_DIR_U_STREAM", FROSTED_NEE_ENV_DIR_U_STREAM),
        ("FROSTED_NEE_ENV_DIR_V_STREAM", FROSTED_NEE_ENV_DIR_V_STREAM),
        ("FRESNEL_BRANCH_STREAM", FRESNEL_BRANCH_STREAM),
        ("BIREFRINGENT_SPLIT_STREAM", BIREFRINGENT_SPLIT_STREAM),
        ("MODE_COUPLING_STREAM", MODE_COUPLING_STREAM),
        ("RUSSIAN_ROULETTE_STREAM", RUSSIAN_ROULETTE_STREAM),
        ("FROSTED_DIR_U_STREAM", FROSTED_DIR_U_STREAM),
        ("FROSTED_DIR_V_STREAM", FROSTED_DIR_V_STREAM),
        (
            "PIXEL_JITTER_X_ROTATION_STREAM",
            PIXEL_JITTER_X_ROTATION_STREAM,
        ),
        (
            "PIXEL_JITTER_Y_ROTATION_STREAM",
            PIXEL_JITTER_Y_ROTATION_STREAM,
        ),
        (
            "HERO_WAVELENGTH_ROTATION_STREAM",
            HERO_WAVELENGTH_ROTATION_STREAM,
        ),
        ("PARAMS_COLLECT_BIT", GpuTransportParams::COLLECT_BIT),
    ];
    for &(name, cpu_value) in cases {
        let wgsl_value = wgsl_u32_const(&physics_concat, name).unwrap_or_else(|| {
            panic!("{name}: not found as a `const {name}: u32 = ...;` in transport_physics/*.wgsl")
        });
        assert_eq!(
            wgsl_value, cpu_value,
            "{name}: WGSL literal 0x{wgsl_value:08x} disagrees with the CPU value \
             0x{cpu_value:08x}"
        );
    }
    // The polished-path draw is the plain salted hash, once, as
    // `optics::raytracer::sampling::discrete_draw` states it.
    assert_eq!(physics_concat.matches("fn discrete_draw(").count(), 1);
    assert!(physics_concat.contains("return hash_u32(rng_seed ^ hash_u32(bounce ^ stream));"));
}
