//! Source facts of the headers, units and limits of the shaders.
//! Each test reads the text of the file that settles one point and pins the
//! mechanism there; the behaviour tests of the other points live beside their code (named in
//! each doc line). Paths are relative to the `pleochroma` crate root.

use std::path::PathBuf;

/// The text of a crate file, with CRLF folded to LF.
fn source(path: &str) -> String {
    let full = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(&full)
        .unwrap_or_else(|e| panic!("reading {}: {e}", full.display()))
        .replace("\r\n", "\n")
}

/// The text of the WGSL function `name` (from `fn name(` to the first `\n}\n`).
fn wgsl_fn<'a>(text: &'a str, name: &str) -> &'a str {
    let marker = format!("fn {name}(");
    let start = text
        .find(&marker)
        .unwrap_or_else(|| panic!("`{marker}` is missing"));
    let body = &text[start..];
    &body[..body.find("\n}\n").map_or(body.len(), |end| end + 3)]
}

const SHADERS: &str = "src/renderer/shaders";

/// The struct copy of the layout echo copies `num_tools` at its place
/// and carries no `_pad_head_shadow1` padding name.
#[test]
fn the_layout_echo_copies_num_tools_and_no_stale_padding() {
    let echo = source(&format!("{SHADERS}/phase2_layout_echo.wgsl"));
    assert!(echo.contains("out_params.num_tools = in_params.num_tools;"));
    assert!(!echo.contains("_pad_head_shadow1"));
}

/// The header comments of the scene bindings and of the
/// camera unit name the checks that exist: `layout_check` against the generated echo units, and
/// the `camera_ray.wgsl` probe whose body the same-name pin holds equal; neither claims a check
/// that cannot see what it says.
#[test]
fn the_shader_header_comments_name_the_checks_that_exist() {
    let bindings = source(&format!(
        "{SHADERS}/transport_bounce/02_scene_bindings.wgsl"
    ));
    assert!(bindings.contains("`renderer::gpu::layout_check`"));
    assert!(bindings.contains("echo units `build.rs` generates"));
    assert!(!bindings.contains("the layout echo tests check"));
    let camera = source(&format!(
        "{SHADERS}/transport_bounce/07_camera_and_mode_selection.wgsl"
    ));
    assert!(camera.contains("`shaders/camera_ray.wgsl`) runs a `generate_camera_ray` whose body"));
    assert!(camera.contains("same-name pin in `shader_validation_tests`"));
    assert!(!camera.contains("is checked by `gpu::camera_check`"));
}

/// The white-balance quadrature kernel is
/// absent from the environment shader, and the harness calls no check of it.
#[test]
fn the_white_balance_quadrature_check_is_gone_from_shader_and_harness() {
    let environment = source(&format!("{SHADERS}/environment.wgsl"))
        + &source(&format!("{SHADERS}/environment_sun.wgsl"))
        + &source(&format!("{SHADERS}/environment_b.wgsl"));
    assert!(!environment.contains("white_balance_main"));
    let harness = source("examples/gpu_equivalence_harness/phase0_1_geometry_environment.rs");
    assert!(!harness.contains("run_white_balance"));
}

/// Reads the filenames declared inside the named build block, in source order.
fn declared_pieces<'a>(build: &'a str, block: &str) -> Vec<&'a str> {
    let list = build
        .split_once(block)
        .and_then(|(_, tail)| tail.split_once('}'))
        .unwrap_or_else(|| panic!("missing build declaration {block:?}"))
        .0;
    list.lines()
        .map(str::trim)
        .filter_map(|line| line.strip_prefix('"')?.strip_suffix("\","))
        .collect()
}

/// FILE-SPLITS: the environment and transport units keep each part within 760 lines.
/// The splits fall between whole items and the build declarations keep their source order.
#[test]
fn the_split_units_concatenate_in_declared_order() {
    let environment = ["environment.wgsl", "environment_sun.wgsl", "environment_b.wgsl"];
    let pairs = [
        (
            environment[0],
            environment[1],
            "@group(0) @binding(4) var<storage, read> studio_cases:",
        ),
        (environment[1], environment[2], "struct HdrEnvDims {"),
        (
            "transport_bounce/08b_extend_scatter.wgsl",
            "transport_bounce/08b2_extend_scatter_commit.wgsl",
            "// Moves the ray to the scatter point",
        ),
    ];
    for (first, second, opening) in pairs {
        let a = source(&format!("{SHADERS}/{first}"));
        let b = source(&format!("{SHADERS}/{second}"));
        assert!(a.lines().count() <= 760, "{first} is over 760 lines");
        assert!(b.lines().count() <= 760, "{second} is over 760 lines");
        assert!(
            a.ends_with("}\n\n"),
            "{first} must end after a closed item and a blank line"
        );
        assert!(
            b.starts_with(opening),
            "{second} must open with `{opening}`"
        );
    }

    let standalone = source("build/cie_tables.rs");
    assert_eq!(
        declared_pieces(&standalone, "if name == \"environment\" {"),
        environment
    );
    let build = source("build/shader_inputs.rs");
    let individual = declared_pieces(&build, "INDIVIDUAL {");
    assert!(
        individual
            .windows(environment.len())
            .any(|pieces| pieces == environment.as_slice()),
        "the individual shader declaration must list the three environment pieces together in order"
    );
    assert_eq!(
        individual
            .iter()
            .filter(|piece| environment.contains(*piece))
            .count(),
        environment.len(),
        "the individual shader declaration must list each environment piece exactly once"
    );
    let at = |piece: &str| {
        build
            .find(&format!("\"transport_bounce/{piece}\","))
            .unwrap_or_else(|| panic!("build/shader_inputs.rs does not list {piece}"))
    };
    assert!(at("08b_extend_scatter.wgsl") < at("08b2_extend_scatter_commit.wgsl"));
    assert!(at("08b2_extend_scatter_commit.wgsl") < at("08c_surface.wgsl"));
}

/// `hg_clamped_asymmetry` turns NaN into 0 (`g == g` is false for NaN) and limits
/// `|g|` to the CPU's 0.999 (`scattering::hg::MAX_ASYMMETRY`). The width guard of the HDR lookup
/// is a GPU check (`environment_check::run_hdr_env_zero_width`).
#[test]
fn the_wgsl_guard_of_the_hg_asymmetry_is_in_the_shaders() {
    let scattering = source(&format!("{SHADERS}/transport_physics/04_scattering.wgsl"));
    let asymmetry = wgsl_fn(&scattering, "hg_clamped_asymmetry");
    assert!(
        asymmetry.contains("select(0.0, clamp(g, -HG_MAX_ASYMMETRY, HG_MAX_ASYMMETRY), g == g)")
    );
    assert!(scattering.contains("const HG_MAX_ASYMMETRY: f32 = 0.999;"));
    let cpu = source("src/optics/raytracer/scattering/hg.rs");
    assert!(cpu.contains("const MAX_ASYMMETRY: f32 = 0.999;"));
}

/// `ew_surface.wgsl` repeats the interior absorption for a biaxial
/// stone through `is_biaxial` alone; the beta-ray flag of the material block is not read there.
#[test]
fn the_event_wavefront_surface_kernel_gates_the_biaxial_repeat_on_is_biaxial_only() {
    let surface = source(&format!("{SHADERS}/event_wavefront/ew_surface.wgsl"));
    assert!(!surface.contains("has_beta_ray"));
    assert!(surface.contains("if (is_biaxial) {"));
}

/// `ZONE_BP_CAP` is 38, the value its comment states
/// (`2 + MAX_ZONES * (2 * SPAN_CAP * 2 + 1)`); `zoned_tests` pins the formula against the host.
#[test]
fn the_zone_breakpoint_capacity_is_the_value_its_comment_states() {
    let kernel = source(&format!("{SHADERS}/zoning/02_zone_kernel.wgsl"));
    assert!(kernel.contains("= 38 (>= BP_SHARP = 18)."));
    assert!(kernel.contains("const ZONE_BP_CAP: u32 = 38u;"));
}

/// The module doc of `gpu/frame/mod.rs` names the gated self-test functions
/// (`run_chunk_equivalence` and its siblings, built only with `gpu-self-test`) in plain
/// backticks, not as intra-doc links, so rustdoc without the feature has no unresolved link.
#[test]
fn the_frame_module_doc_does_not_link_to_the_gated_self_tests() {
    let text = source("src/renderer/gpu/frame/mod.rs");
    for gated in [
        "run_chunk_equivalence",
        "run_pipeline_equivalence",
        "run_specialisation_equivalence",
        "run_wavefront_determinism",
        "run_event_wavefront_equivalence",
        "diagnose_event_wavefront",
    ] {
        assert!(
            !text.contains(&format!("[`{gated}`]")),
            "`{gated}` is gated: write it in plain backticks"
        );
    }
    assert!(text.contains("`run_chunk_equivalence`"));
}
