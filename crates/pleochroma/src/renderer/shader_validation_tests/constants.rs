//! Pins of the shader constants against the CPU values they mirror.
//!
//! This is a child of `shader_validation_tests`, which holds the unit validation.

use super::copies::{
    TRANSPORT_BOUNCE_PIECE_SOURCES, TRANSPORT_PHYSICS_PIECE_SOURCES, extract_top_level_fns,
};
use crate::shader_fixtures::shader_test_source;

mod zone_scratch;

/// The zone units keep scratch in initialized private storage with segment-local producers.
#[test]
fn the_zone_tables_are_reset_before_use() {
    zone_scratch::check_zone_tables();
}

/// The tile error kernel treats a non-finite pixel error as maximal. `pixel_error >
/// max_error` is false for NaN, so the loop must flag `!finite(pixel_error)` itself and the tile
/// write must then answer `MAX_FINITE`; the compare alone does not. No GPU test injects
/// such a value: `tone_map` returns black for a non-finite total and `encode_channel` clamps
/// every channel, so Lab and CIEDE2000 only ever see finite inputs and a non-finite pixel error
/// is unreachable from the buffers. The test therefore pins the guard in the shader text.
#[test]
fn the_tile_error_kernel_treats_a_non_finite_pixel_error_as_maximal() {
    let source = include_str!("../shaders/adaptive_tile_error.wgsl").replace("\r\n", "\n");
    let flag = source
        .find("if (!finite(pixel_error)) {\n                non_finite = true;")
        .expect("the loop flags a non-finite pixel error");
    let compare = source
        .find("if (pixel_error > max_error) {")
        .expect("the loop keeps the maximum");
    assert!(flag < compare, "the flag must not depend on the compare");
    let write = source
        .find("if (pixels < 0.5 || non_finite) {\n        tile_noise_out[slot] = MAX_FINITE;")
        .expect("a flagged tile is written as MAX_FINITE");
    assert!(compare < write);
}

/// The luminance normaliser the integrators divide by is `CIE_1931_Y_INTEGRAL_5NM`. The two
/// shaders that write it as a literal (`furnace.wgsl` and
/// `transport_physics/05_nee_env_sampling.wgsl`) carry the same f32, bit for bit.
#[test]
fn the_shader_luminance_normaliser_literals_equal_the_cie_constant() {
    let sources = [
        ("furnace.wgsl", include_str!("../shaders/furnace.wgsl")),
        (
            "transport_physics/05_nee_env_sampling.wgsl",
            include_str!("../shaders/transport_physics/05_nee_env_sampling.wgsl"),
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

/// Parses `const NAME: u32 = 0xHEXu;` (or a decimal literal) for `name` out of `src`: the first
/// definition only. Every definition in every WGSL file is checked by
/// `every_definition_of_a_stream_salt_equals_the_cpu_constant`.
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
    // The polished-path draw is the plain salted hash, as
    // `optics::raytracer::sampling::discrete_draw` states it.
    let megakernel = super::module_cache::validated(
        "spectral_transport",
        shader_test_source!("spectral_transport.generated.wgsl"),
    );
    assert!(
        draws_the_salted_hash(&megakernel.0),
        "`discrete_draw` does not return hash(seed ^ hash(bounce ^ stream))"
    );
}

/// Whether `discrete_draw` of `module` returns `hash_u32(rng_seed ^ hash_u32(bounce ^ stream))`,
/// read from its Naga IR.
fn draws_the_salted_hash(module: &naga::Module) -> bool {
    use naga::{BinaryOperator, Expression, Statement};
    let Some((_, draw)) = module
        .functions
        .iter()
        .find(|(_, function)| function.name.as_deref() == Some("discrete_draw"))
    else {
        return false;
    };
    let mut calls = Vec::new();
    let mut returned = None;
    super::module_cache::visit_statements(&draw.body, &mut |statement| match *statement {
        Statement::Call {
            function,
            ref arguments,
            result: Some(result),
        } if module.functions[function].name.as_deref() == Some("hash_u32") => {
            calls.push((arguments.clone(), result));
        }
        Statement::Return { value } => returned = value,
        _ => {}
    });
    let argument = |name: &str| {
        draw.expressions
            .iter()
            .find(|(_, expression)| {
                matches!(**expression, Expression::FunctionArgument(index)
                    if usize::try_from(index)
                        .ok()
                        .and_then(|index| draw.arguments.get(index))
                        .is_some_and(|argument| argument.name.as_deref() == Some(name)))
            })
            .map(|(handle, _)| handle)
    };
    let xor = |value, a, b| {
        matches!(draw.expressions[value], Expression::Binary { op: BinaryOperator::ExclusiveOr, left, right }
            if Some(left) == a && Some(right) == b)
    };
    let [(inner, inner_result), (outer, outer_result)] = calls.as_slice() else {
        return false;
    };
    let ([inner], [outer]) = (inner.as_slice(), outer.as_slice()) else {
        return false;
    };
    xor(*inner, argument("bounce"), argument("stream"))
        && xor(*outer, argument("rng_seed"), Some(*inner_result))
        && returned == Some(*outer_result)
}

/// The end of the run of ASCII digits in `bytes` that starts at `start`.
fn digits_end(bytes: &[u8], start: usize) -> usize {
    bytes
        .get(start..)
        .unwrap_or_default()
        .iter()
        .position(|byte| !byte.is_ascii_digit())
        .map_or(bytes.len(), |count| start + count)
}

/// The decimal float literals of one line of WGSL code without its comment (`1.5`, `.5`, `2e3`,
/// `3.4e38` of `3.4e38f`). Integers, hex literals and digits inside identifiers are none.
fn wgsl_decimal_floats(code: &str) -> Vec<&str> {
    let bytes = code.as_bytes();
    let mut found = Vec::new();
    let mut at = 0;
    while let Some(&byte) = bytes.get(at) {
        let after_word = at
            .checked_sub(1)
            .and_then(|before| bytes.get(before))
            .is_some_and(|before| before.is_ascii_alphanumeric() || matches!(before, b'_' | b'.'));
        let digit_next = bytes.get(at + 1).is_some_and(u8::is_ascii_digit);
        if after_word || !(byte.is_ascii_digit() || (byte == b'.' && digit_next)) {
            at += 1;
            continue;
        }
        let start = at;
        let mut end = digits_end(bytes, at);
        let mut float = false;
        if bytes.get(end) == Some(&b'.') {
            float = true;
            end = digits_end(bytes, end + 1);
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let exponent = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
            if bytes.get(exponent).is_some_and(u8::is_ascii_digit) {
                float = true;
                end = digits_end(bytes, exponent);
            }
        }
        if float {
            found.push(&code[start..end]);
        }
        // A suffix (`f`, `h`, `u`, `i`) or the rest of a hex literal (`0x7f7fffffu`) ends the
        // token.
        at = end;
        while bytes
            .get(at)
            .is_some_and(|next| next.is_ascii_alphanumeric() || *next == b'_')
        {
            at += 1;
        }
    }
    found
}

/// The scanner of the test below finds the literals it must and nothing else.
#[test]
fn the_wgsl_float_scanner_reads_literals_only() {
    let code = "vec3<f32>(3.402823466e38) + .5 * 2e-3f + 0x7f7fffffu + 7u + x1e5 + 1.0h";
    assert_eq!(
        wgsl_decimal_floats(code),
        ["3.402823466e38", ".5", "2e-3", "1.0"]
    );
}

/// Every `.wgsl` file under `src/renderer/shaders`, in the folders below it too.
fn wgsl_source_files() -> Vec<std::path::PathBuf> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/renderer/shaders");
    let mut folders = vec![root];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        let entries = std::fs::read_dir(&folder)
            .unwrap_or_else(|e| panic!("cannot list {}: {e}", folder.display()));
        for entry in entries {
            let path = entry
                .unwrap_or_else(|e| panic!("cannot list {}: {e}", folder.display()))
                .path();
            if path.is_dir() {
                folders.push(path);
            } else if path
                .extension()
                .is_some_and(|extension| extension == "wgsl")
            {
                files.push(path);
            }
        }
    }
    files
}

/// Every decimal float literal of the WGSL sources lies inside the finite f32 range. naga rounds
/// a literal such as `3.4028235e38` (how Rust prints `f32::MAX`, a decimal just above it) down
/// to `f32::MAX`, but the browser's WGSL compiler (Tint) refuses it as "cannot be represented as
/// 'f32'", so the web app lost its GPU renderer while every native check passed.
#[test]
fn every_wgsl_float_literal_fits_in_an_f32() {
    let files = wgsl_source_files();
    assert!(files.len() > 20, "only {} WGSL files found", files.len());
    let mut too_large = Vec::new();
    for file in &files {
        let text = std::fs::read_to_string(file)
            .unwrap_or_else(|e| panic!("cannot read {}: {e}", file.display()));
        for (index, line) in text.lines().enumerate() {
            let code = line.split_once("//").map_or(line, |(code, _)| code);
            for literal in wgsl_decimal_floats(code) {
                let value: f64 = literal
                    .parse()
                    .unwrap_or_else(|e| panic!("{}: `{literal}`: {e}", file.display()));
                if value.abs() > f64::from(f32::MAX) {
                    too_large.push(format!("{}:{}: {literal}", file.display(), index + 1));
                }
            }
        }
    }
    assert!(
        too_large.is_empty(),
        "WGSL float literals above f32::MAX (write 3.402823466e38): {too_large:#?}"
    );
}

/// The validator offers a shader only the capabilities the devices request (none), not
/// `Capabilities::all()`. A cube array texture needs `CUBE_ARRAY_TEXTURES`: it validates under
/// `Capabilities::all()` and fails under the device set, so a shader that used one would fail
/// here, not on the first device without it.
#[test]
fn shader_validation_offers_only_the_capabilities_the_devices_request() {
    use super::module_cache::checked;
    use naga::valid::Capabilities;
    let source = "@group(0) @binding(0) var cube: texture_cube_array<f32>;\n\
                  @compute @workgroup_size(1) fn main() { _ = textureNumLayers(cube); }";
    assert!(
        checked("cube array, every capability", source, Capabilities::all()).is_ok(),
        "the snippet must validate when every capability is on"
    );
    assert!(
        checked("cube array", source, super::device_capabilities()).is_err(),
        "the device capability set accepted a capability no device requests"
    );
}

/// The calls of `name` in the comment-free text of `source`: `name(` at an identifier boundary
/// that is not the declaration `fn name(`.
pub(super) fn wgsl_calls_of(source: &str, name: &str) -> usize {
    let code = super::perf_pins::code(source);
    let code: &str = &code;
    let needle = format!("{name}(");
    code.match_indices(&needle)
        .filter(|&(at, _)| {
            let before = &code[..at];
            !before.ends_with("fn ")
                && before
                    .chars()
                    .next_back()
                    .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'))
        })
        .count()
}

/// SOLVE4 / TF38: every function of the full-wave units (`transport_physics/06_*.wgsl` and
/// `07_*.wgsl`) is called in the generated megakernel, so no dead code ships in the production
/// text, and the generated 4x4 solve (`solve4`) is in no production unit: not in the megakernel,
/// not in any event wavefront kernel, not in the staged or sorted units. The 4x4 solve is a CPU
/// test reference only.
#[test]
fn every_function_of_the_fullwave_units_is_called() {
    let shader = |wanted: &str| -> &'static str {
        super::SHADERS
            .iter()
            .find(|(name, _)| *name == wanted)
            .unwrap_or_else(|| panic!("no `{wanted}` among the validated shaders"))
            .1
    };
    let megakernel = shader("spectral_transport.generated.wgsl");
    let mut checked = 0;
    for &(label, source) in TRANSPORT_PHYSICS_PIECE_SOURCES {
        if !(label.starts_with("transport_physics/06_")
            || label.starts_with("transport_physics/07_"))
        {
            continue;
        }
        for (name, _) in extract_top_level_fns(source) {
            checked += 1;
            assert!(
                wgsl_calls_of(megakernel, &name) > 0,
                "{label}: `fn {name}` is never called in the generated megakernel"
            );
        }
    }
    assert!(
        checked >= 30,
        "only {checked} functions of the full-wave units found"
    );

    let mut units: Vec<(&str, &str)> = super::SHADERS
        .iter()
        .copied()
        .filter(|(name, _)| {
            matches!(
                *name,
                "spectral_transport.generated.wgsl"
                    | "wavefront_transport.generated.wgsl"
                    | "spectral_transport_staged.generated.wgsl"
            ) || name.starts_with("ew_")
        })
        .collect();
    assert_eq!(
        units.len(),
        3 + 18,
        "the megakernel, two transports and every EW kernel"
    );
    units.push((
        "sorted_wavefront.generated.wgsl",
        shader_test_source!("sorted_wavefront.generated.wgsl"),
    ));
    units.push((
        "sorted_prepare.generated.wgsl",
        shader_test_source!("sorted_prepare.generated.wgsl"),
    ));
    for (label, source) in units {
        let index = super::module_cache::declaration_index(label, source);
        assert!(
            !index.declares_any("solve4") && !index.declares_any("Solve4"),
            "{label} still declares the generated 4x4 solve"
        );
    }
}
