//! Parses and validates every WGSL shader with `naga`, the same front end `wgpu`
//! uses at pipeline creation.
//!
//! The build script only concatenates the transport units; nothing validates WGSL
//! before a pipeline is created on a real device. These tests make a shader syntax
//! or type error a `cargo test` failure on any machine, GPU or not. The
//! generated units are read from `OUT_DIR` in GPU builds and assembled from the same
//! embedded inputs in CPU builds.

use crate::shader_fixtures::shader_test_source;
use naga::valid::Capabilities;

pub mod module_cache;

/// The shaders the crate compiles as standalone or generated units, by the name a failure should
/// report.
///
/// Validated by tests elsewhere, not listed here: `reduce_xyz_resident.wgsl` and
/// `adaptive_tile_error.wgsl` (`frame::resident` tests, through `validated`), the optics tables
/// and their check kernels (`optics::tables::tests`), the path cache's phase B and completion
/// units (`gpu::path_cache::source` tests), the sorted wavefront units (`shader_validation_sorted_tests`) and the
/// Ray-Traced kernel with its probe (`shader_validation_whitted_tests`).
pub(super) static SHADERS: std::sync::LazyLock<Vec<(&str, &str)>> =
    std::sync::LazyLock::new(|| {
        vec![
            (
                "spectral_transport.generated.wgsl",
                shader_test_source!("spectral_transport.generated.wgsl"),
            ),
            (
                "whitted.generated.wgsl",
                shader_test_source!("whitted.generated.wgsl"),
            ),
            (
                "transport_functions.generated.wgsl",
                shader_test_source!("transport_functions.generated.wgsl"),
            ),
            (
                "wavefront_transport.generated.wgsl",
                shader_test_source!("wavefront_transport.generated.wgsl"),
            ),
            (
                "spectral_transport_staged.generated.wgsl",
                shader_test_source!("spectral_transport_staged.generated.wgsl"),
            ),
            (
                "stage_prepare.wgsl",
                include_str!("shaders/stage_prepare.wgsl"),
            ),
            ("camera_ray.wgsl", include_str!("shaders/camera_ray.wgsl")),
            (
                "environment.generated.wgsl",
                shader_test_source!("environment.generated.wgsl"),
            ),
            (
                "furnace.generated.wgsl",
                shader_test_source!("furnace.generated.wgsl"),
            ),
            (
                "layout_echo.generated.wgsl",
                shader_test_source!("layout_echo.generated.wgsl"),
            ),
            (
                "phase1_layout_echo.generated.wgsl",
                shader_test_source!("phase1_layout_echo.generated.wgsl"),
            ),
            (
                "phase2_layout_echo.generated.wgsl",
                shader_test_source!("phase2_layout_echo.generated.wgsl"),
            ),
            (
                "zone_table_echo.generated.wgsl",
                shader_test_source!("zone_table_echo.generated.wgsl"),
            ),
            (
                "zone_kernel_echo.generated.wgsl",
                shader_test_source!("zone_kernel_echo.generated.wgsl"),
            ),
            ("reduce_xyz.wgsl", include_str!("shaders/reduce_xyz.wgsl")),
            (
                "reduce_xyz_live.wgsl",
                include_str!("shaders/reduce_xyz_live.wgsl"),
            ),
            (
                "rng_equivalence.wgsl",
                include_str!("shaders/rng_equivalence.wgsl"),
            ),
            (
                "self_determinism.wgsl",
                include_str!("shaders/self_determinism.wgsl"),
            ),
            (
                "shading_normal.wgsl",
                include_str!("shaders/shading_normal.wgsl"),
            ),
            (
                "ew_generate.generated.wgsl",
                shader_test_source!("ew_generate.generated.wgsl"),
            ),
            (
                "ew_extend.generated.wgsl",
                shader_test_source!("ew_extend.generated.wgsl"),
            ),
            (
                "ew_scatter.generated.wgsl",
                shader_test_source!("ew_scatter.generated.wgsl"),
            ),
            (
                "ew_scatter_oriented.generated.wgsl",
                shader_test_source!("ew_scatter_oriented.generated.wgsl"),
            ),
            (
                "ew_nee_hg.generated.wgsl",
                shader_test_source!("ew_nee_hg.generated.wgsl"),
            ),
            (
                "ew_surface.generated.wgsl",
                shader_test_source!("ew_surface.generated.wgsl"),
            ),
            (
                "ew_zoned_absorb.generated.wgsl",
                shader_test_source!("ew_zoned_absorb.generated.wgsl"),
            ),
            (
                "ew_arm_frosted.generated.wgsl",
                shader_test_source!("ew_arm_frosted.generated.wgsl"),
            ),
            (
                "ew_arm_tir.generated.wgsl",
                shader_test_source!("ew_arm_tir.generated.wgsl"),
            ),
            (
                "ew_arm_uni_entry.generated.wgsl",
                shader_test_source!("ew_arm_uni_entry.generated.wgsl"),
            ),
            (
                "ew_arm_uni_entry_transmit.generated.wgsl",
                shader_test_source!("ew_arm_uni_entry_transmit.generated.wgsl"),
            ),
            (
                "ew_arm_uni_entry_finish.generated.wgsl",
                shader_test_source!("ew_arm_uni_entry_finish.generated.wgsl"),
            ),
            (
                "ew_arm_uni_internal.generated.wgsl",
                shader_test_source!("ew_arm_uni_internal.generated.wgsl"),
            ),
            (
                "ew_arm_uni_internal_transmit.generated.wgsl",
                shader_test_source!("ew_arm_uni_internal_transmit.generated.wgsl"),
            ),
            (
                "ew_arm_generic.generated.wgsl",
                shader_test_source!("ew_arm_generic.generated.wgsl"),
            ),
            (
                "ew_split_resolve.generated.wgsl",
                shader_test_source!("ew_split_resolve.generated.wgsl"),
            ),
            (
                "ew_tail.generated.wgsl",
                shader_test_source!("ew_tail.generated.wgsl"),
            ),
            (
                "ew_finalize.generated.wgsl",
                shader_test_source!("ew_finalize.generated.wgsl"),
            ),
        ]
    });

/// The naga capabilities the shipped devices offer a shader: none. The devices are created with
/// no optional features except `PIPELINE_CACHE` (`context.rs`, `whitted/context.rs`), which adds
/// no shader capability, so a shader that needs a capability the devices do not request (a cube
/// array texture, push constants, 64-bit types) must fail validation here instead of on the
/// first device that lacks it.
pub fn device_capabilities() -> Capabilities {
    Capabilities::empty()
}

fn validate(name: &str, source: &str) -> Result<(), String> {
    module_cache::checked(name, source, device_capabilities()).map(|_| ())
}

#[test]
fn every_shader_parses_and_validates() {
    let failures: Vec<String> = SHADERS
        .iter()
        .filter_map(|(name, source)| validate(name, source).err())
        .collect();
    #[cfg(feature = "gpu")]
    let failures = {
        use crate::renderer::gpu::frame::material_class;
        let mut failures = failures;
        // The shadow, the mirror and both select the one tray variant; each combination with and
        // without the tables, ordinary and live, is validated.
        for tray in [
            material_class::TRAY_SHADOW,
            material_class::TRAY_MIRROR,
            material_class::TRAY_SHADOW | material_class::TRAY_MIRROR,
        ] {
            for tables in [false, true] {
                let class = tray
                    | if tables {
                        material_class::OPTICS_TABLES
                    } else {
                        0
                    };
                let source =
                    crate::renderer::gpu::frame::tray_shadow_source::megakernel_source_for(class)
                        .expect("tray source anchors match");
                let live =
                    crate::renderer::gpu::frame::tray_shadow_source::megakernel_live_source_for(
                        class,
                    )
                    .expect("live tray source anchors match");
                for (label, text) in [
                    ("tray megakernel", source.as_ref()),
                    ("tray live megakernel", live),
                ] {
                    if let Err(error) = validate(label, text) {
                        failures.push(error);
                    }
                }
            }
        }
        // The lookup twin kernel compiled on device: the lookup prefix (everything before
        // `ts_environment`, which needs the production parameters) plus the check kernel.
        let lookup = crate::renderer::gpu::frame::tray_shadow_source::TRAY_SHADOW_WGSL
            .split("fn ts_environment(")
            .next()
            .expect("lookup prefix");
        let check = format!(
            "{lookup}\n{}",
            include_str!("shaders/transport_functions/tray_shadow_check.wgsl")
        );
        if let Err(error) = validate("tray_shadow_check.wgsl", &check) {
            failures.push(error);
        }
        // The same prefix holds `tm_floor`, the Tray Reflection's floor twin kernel.
        let mirror_check = format!(
            "{lookup}\n{}",
            include_str!("shaders/transport_functions/tray_mirror_check.wgsl")
        );
        if let Err(error) = validate("tray_mirror_check.wgsl", &mirror_check) {
            failures.push(error);
        }
        failures
    };
    assert!(
        failures.is_empty(),
        "shader validation failed:\n{}",
        failures.join("\n\n")
    );
}

/// The concave-tool probe (`renderer::gpu::tool_check`) is appended to the megakernel unit
/// at run time; it must validate against the real bindings and tool functions.
#[test]
fn the_tool_probe_appended_to_the_megakernel_parses_and_validates() {
    let megakernel = SHADERS[0].1;
    let probe = include_str!("shaders/tool_probe.wgsl");
    let source = [megakernel, probe].join("\n");
    if let Err(message) = validate("spectral_transport + tool_probe.wgsl", &source) {
        panic!("shader validation failed:\n{message}");
    }
}

/// The WGSL twin of the tool packing (`transport_physics/10_concave_tools.wgsl`) and its
/// Rust producer (`geometry::tool::pack_planes_and_tools`) agree on the record layout. The
/// carve's restart floor equals Rust's `T_FLOOR`. The discrete root classifications
/// are checked by direct cutter probes.
#[test]
fn the_wgsl_tool_record_layout_and_constants_match_the_rust_producer() {
    let source = include_str!("shaders/transport_physics/10_concave_tools.wgsl");
    let constant = |name: &str| -> String {
        let prefix = format!("const {name}: ");
        source
            .lines()
            .find_map(|line| line.strip_prefix(&prefix))
            .unwrap_or_else(|| panic!("10_concave_tools.wgsl has no `{prefix}`"))
            .split('=')
            .nth(1)
            .unwrap_or_else(|| panic!("`{name}` has no value"))
            .trim()
            .trim_end_matches(';')
            .to_string()
    };
    assert_eq!(
        constant("CT_RECORD_VECS"),
        format!("{}u", crate::geometry::tool::TOOL_RECORD_VECS)
    );
    let bits = |name: &str| constant(name).parse::<f32>().unwrap().to_bits();
    assert_eq!(
        bits("CT_T_FLOOR"),
        crate::optics::raytracer::intersect_stone::T_FLOOR.to_bits()
    );
}

/// Every WGSL slab loop's `abs(denom) > <literal>` parallel guard equals the CPU's
/// `SLAB_PARALLEL_EPS` bit for bit.
#[test]
fn the_wgsl_slab_parallel_guards_match_the_cpu_constant() {
    let sources = [(
        "05_intersect_and_edge_rounding.wgsl",
        include_str!("shaders/transport_bounce/05_intersect_and_edge_rounding.wgsl"),
    )];
    let needle = "abs(denom) > ";
    for (name, source) in sources {
        let mut found = 0_usize;
        for (at, _) in source.match_indices(needle) {
            let rest = &source[at + needle.len()..];
            let literal = rest.split(')').next().unwrap_or_default().trim();
            assert_eq!(
                literal.parse::<f32>().unwrap().to_bits(),
                crate::optics::raytracer::intersect::SLAB_PARALLEL_EPS.to_bits(),
                "{name}: `abs(denom) > {literal}` differs from SLAB_PARALLEL_EPS"
            );
            found += 1;
        }
        assert!(found >= 1, "{name} has no `abs(denom) > ` slab guard");
    }
}

/// The shipped carve loops, not only their host port, test each tool's bounding
/// sphere once per ray (before the first `ct_carve_step`) and drop the tools behind the scan
/// from the mask. A text pin: it is the only check that the real shaders carry the new loop.
#[test]
fn the_wgsl_carve_loops_test_each_tool_once_and_clear_passed_tools_from_the_mask() {
    let megakernel = include_str!("shaders/transport_bounce/05_intersect_and_edge_rounding.wgsl");
    let whitted = include_str!("shaders/whitted/40_intersect.wgsl");
    let bodies = [
        (
            "intersect_ray_tools",
            &megakernel[megakernel
                .find("fn intersect_ray_tools(")
                .expect("intersect_ray_tools")..],
            "fn intersect_ray(",
            "ct_carve_step(",
        ),
        (
            "wt_intersect",
            &whitted[whitted.find("fn wt_intersect(").expect("wt_intersect")..],
            "\n}\n",
            "ct_carve_step(",
        ),
        (
            "interior_exit_hit_tools",
            &megakernel[megakernel
                .find("fn interior_exit_hit_tools(")
                .expect("interior_exit_hit_tools")..],
            "\n}\n",
            "ct_exit_step(",
        ),
    ];
    for (name, tail, end, step_call) in bodies {
        let body = &tail[..tail.find(end).unwrap_or(tail.len())];
        assert_eq!(
            body.matches("ct_ray_may_hit(").count(),
            1,
            "{name}: the bounding test runs once per tool"
        );
        let reach = body.find("ct_ray_may_hit(").expect("counted above");
        let step = body.find(step_call).expect("the carve step");
        assert!(reach < step, "{name}: the bounding test precedes the scans");
        assert!(body.contains("ct_mask_clear("), "{name}: no mask clearing");
    }
}

/// `bounce_extend` resolves a lost interior ray after `intersect_ray` (for a stone
/// without tools with `interior_exit_hit`, with tools with `interior_exit_hit_tools`), and both
/// bounce engines reach it through `bounce_extend`: the megakernel's bounce step
/// (`08f_dispatch_split_tail_step.wgsl`) and the event wavefront's extend kernel.
#[test]
fn both_bounce_engines_resolve_a_lost_interior_ray_in_bounce_extend() {
    let extend = include_str!("shaders/transport_bounce/08b_extend_scatter.wgsl");
    let body = &extend[extend.find("fn bounce_extend(").expect("bounce_extend")..];
    let intersect = body
        .find("intersect_ray(")
        .expect("bounce_extend intersects");
    let planar = body
        .find("interior_exit_hit(")
        .expect("the planar rule is called");
    let concave = body
        .find("interior_exit_hit_tools(")
        .expect("the concave rule is called");
    assert!(
        intersect < planar && intersect < concave,
        "the lost-ray rules follow the intersection"
    );
    for (name, source) in [
        (
            "08f_dispatch_split_tail_step.wgsl",
            include_str!("shaders/transport_bounce/08f_dispatch_split_tail_step.wgsl"),
        ),
        (
            "event_wavefront/ew_extend.wgsl",
            include_str!("shaders/event_wavefront/ew_extend.wgsl"),
        ),
    ] {
        assert!(
            source.contains("bounce_extend("),
            "{name} does not call bounce_extend"
        );
    }
}

/// Twin of `color::normalise_path_densities`: every bounce engine starts a bounce in
/// `bounce_extend`, whose body begins with `normalise_path_densities();`, and the prelude defines
/// the function as the division of every `RAY_PATH_PDF` entry by the hero's (channel 0).
#[test]
fn every_bounce_engine_rescales_the_densities_in_bounce_extend() {
    let extend = include_str!("shaders/transport_bounce/08b_extend_scatter.wgsl");
    let body = &extend[extend.find("fn bounce_extend(").expect("bounce_extend")..];
    let open = body.find(") -> u32 {").expect("the signature ends");
    let first = body[open + ") -> u32 {".len()..].trim_start();
    assert!(
        first.starts_with("normalise_path_densities();"),
        "bounce_extend does not rescale the densities first"
    );
    let physics = include_str!("shaders/transport_physics/05_nee_env_sampling.wgsl");
    let definition = &physics[physics
        .find("fn normalise_path_densities()")
        .expect("the prelude defines normalise_path_densities")..];
    let definition = &definition[..definition.find("\n}\n").expect("the function ends")];
    assert!(definition.contains("let hero = RAY_PATH_PDF[0];"));
    assert!(definition.contains("RAY_PATH_PDF[k] = RAY_PATH_PDF[k] / hero;"));
}

/// The legacy wavefront's bounce kernel reads the observer direction from the three
/// spare `.w` lanes of the ray record instead of regenerating the whole camera ray (random
/// draws, jitter, wavelengths) every bounce; only `wavefront_generate` generates a ray.
#[test]
fn the_legacy_wavefront_bounce_kernel_does_not_regenerate_the_camera_ray() {
    let source = include_str!("shaders/wavefront_transport.wgsl");
    let start = source
        .find("fn wavefront_bounce(")
        .expect("the bounce kernel is in the unit");
    let end = source[start..]
        .find("fn wavefront_compact_scan(")
        .map(|at| start + at)
        .expect("the compaction kernel follows the bounce kernel");
    let bounce = &source[start..end];
    assert!(
        !bounce.contains("transport_generate_ray("),
        "the bounce kernel regenerates the camera ray"
    );
    assert!(
        bounce.contains("vec3<f32>(origin4.w, dir4.w, k4.w)"),
        "the bounce kernel does not read the stored observer"
    );
    assert_eq!(source.matches("transport_generate_ray(").count(), 1);
}

/// The echo units `build.rs` assembles from the echo shaders and the production struct
/// declarations (`generate_echo_shaders`), the units `layout_check` compiles. They are validated
/// in [`SHADERS`]; this finds each by name and pins what it is built from.
fn echo_unit(name: &str) -> &'static str {
    SHADERS
        .iter()
        .find(|(unit, _)| *unit == name)
        .unwrap_or_else(|| panic!("`{name}` is not in SHADERS"))
        .1
}

/// The declaration `struct name { .. }` of the WGSL `text` (line endings as `\n`), from its header
/// to the closing brace at the start of a line.
fn struct_declaration(text: &str, name: &str) -> String {
    let text = text.replace("\r\n", "\n");
    let header = format!("struct {name} {{\n");
    let start = text
        .find(&header)
        .unwrap_or_else(|| panic!("no `struct {name}` in the text"));
    let end = text[start..]
        .find("\n}")
        .unwrap_or_else(|| panic!("`struct {name}` has no closing brace"));
    text[start..start + end + 2].to_owned()
}

/// An echo unit declares each production struct once, taken from the production file, and
/// copies the field the production struct names (`num_tools`, not a stale hand-copied name). The
/// declaration text in the unit is the production declaration itself: a hand copy that drifts in
/// one field, type or comment fails the equality, not only a copy that is added beside it.
/// (`GpuGemMaterial` gains its zone fields in the unit and is pinned by its field list below.)
#[test]
fn the_echo_units_are_built_from_the_production_declarations() {
    let production_scene = include_str!("shaders/transport_bounce/02_scene_bindings.wgsl");
    assert!(production_scene.contains("    num_tools: u32,"));
    let production = [
        (
            "GpuTransportParams",
            struct_declaration(production_scene, "GpuTransportParams"),
        ),
        (
            "AbsorptionBand",
            struct_declaration(
                include_str!("shaders/transport_physics/03_dispersion_absorption_frosted.wgsl"),
                "AbsorptionBand",
            ),
        ),
        (
            "GpuZoneTable",
            struct_declaration(
                include_str!("shaders/zoning/01_zone_table.wgsl"),
                "GpuZoneTable",
            ),
        ),
    ];
    for name in [
        "layout_echo.generated.wgsl",
        "phase1_layout_echo.generated.wgsl",
        "phase2_layout_echo.generated.wgsl",
        "zone_table_echo.generated.wgsl",
    ] {
        let unit = echo_unit(name).replace("\r\n", "\n");
        for (struct_name, declaration) in &production {
            if unit.contains(&format!("struct {struct_name} {{")) {
                assert_eq!(
                    unit.matches(declaration.as_str()).count(),
                    1,
                    "{name}: `{struct_name}` is not the production declaration, once"
                );
            }
        }
    }
    for name in [
        "layout_echo.generated.wgsl",
        "phase1_layout_echo.generated.wgsl",
        "phase2_layout_echo.generated.wgsl",
    ] {
        let unit = echo_unit(name);
        // The zoned material of every transport unit, not a placeholder for the zone table.
        assert_eq!(unit.matches("struct GpuGemMaterial {").count(), 1, "{name}");
        assert_eq!(unit.matches("zones: GpuZoneTable,").count(), 1, "{name}");
        assert_eq!(
            unit.matches("struct GpuTransportParams {").count(),
            1,
            "{name}"
        );
        assert_eq!(unit.matches("    num_tools: u32,").count(), 1, "{name}");
        assert!(!unit.contains("_pad_head_shadow1"), "{name}");
        assert!(!unit.contains("zones_skip"), "{name}");
    }
    let phase2 = echo_unit("phase2_layout_echo.generated.wgsl");
    for decl in [
        "struct GpuReduceParams {",
        "struct GpuWavefrontParams {",
        "struct GpuHdrEnvDims {",
        "struct GpuDistDims {",
    ] {
        assert_eq!(phase2.matches(decl).count(), 1, "{decl}");
    }
    for name in [
        "zone_table_echo.generated.wgsl",
        "zone_kernel_echo.generated.wgsl",
    ] {
        let unit = echo_unit(name);
        assert_eq!(unit.matches("struct AbsorptionBand {").count(), 1, "{name}");
        assert_eq!(unit.matches("struct GpuZoneTable {").count(), 1, "{name}");
    }
    assert_eq!(
        echo_unit("zone_kernel_echo.generated.wgsl")
            .matches("fn zone_lengths(")
            .count(),
        1
    );
}

/// The zoned-absorption units are in the megakernel and wavefront shader text (and their
/// two anchor patches applied), and never in the Tier 2 per-function unit. The Ray-Traced
/// (`whitted`) unit is not a transport unit and is deliberately absent from the list.
#[test]
fn the_generated_transport_shaders_hold_the_zoning_units() {
    const TRANSPORT_UNITS: [&str; 3] = [
        "spectral_transport.generated.wgsl",
        "transport_functions.generated.wgsl",
        "wavefront_transport.generated.wgsl",
    ];
    let units: Vec<_> = SHADERS
        .iter()
        .filter(|(name, _)| TRANSPORT_UNITS.contains(name))
        .collect();
    assert_eq!(
        units.len(),
        TRANSPORT_UNITS.len(),
        "a transport unit left SHADERS"
    );
    for (name, source) in units {
        let expected = !name.starts_with("transport_functions");
        assert_eq!(
            source.contains("fn zoned_interior_absorption("),
            expected,
            "{name}"
        );
        assert_eq!(source.contains("zones: GpuZoneTable,"), expected, "{name}");
        // The blocks appended after the zone table (offsets 3168 and 3248) are declared in
        // exactly the shaders that declare `zones`, in that order.
        assert_eq!(
            source.contains("zones: GpuZoneTable,\n    // Biaxial principal-index curves"),
            expected,
            "{name}"
        );
        assert_eq!(
            source.contains("biaxial_curves: GpuBiaxialCurves,"),
            expected,
            "{name}"
        );
        assert_eq!(
            source.contains("inclusions: GpuInclusionBlock,"),
            expected,
            "{name}"
        );
        assert_eq!(
            source.contains("fn zoned_interior_absorption(")
                && source.find("biaxial_curves: GpuBiaxialCurves,")
                    < source.find("inclusions: GpuInclusionBlock,"),
            expected,
            "{name}"
        );
        assert_eq!(
            source.contains("if (material.zones.header.zone_count > 0u"),
            expected,
            "{name}"
        );
    }
}

/// Whether the entry point `name` of `source` calls `ew_fill_planes_shared(local_index);` before
/// any other statement (the sorted kernels may first call `sw_reach();`, which only touches
/// bindings and returns).
fn fills_planes_shared_first(source: &str, name: &str) -> bool {
    let Some(start) = source.find(&format!("fn {name}(")) else {
        return false;
    };
    let after_name = &source[start..];
    let Some(open) = after_name.find(") {") else {
        return false;
    };
    for line in after_name[open + 3..].lines() {
        let statement = line.trim();
        if statement.is_empty() || statement.starts_with("//") || statement == "sw_reach();" {
            continue;
        }
        return statement == "ew_fill_planes_shared(local_index);";
    }
    false
}

/// Entry points that name `planes_shared` statically but never read it at run time:
/// `ew_split_resolve` reaches the plane loop only through the exit-split re-entry probe, which
/// passes `via_shared = false` and reads the `planes` binding (the Adreno 740 driver does not link
/// the kernel with a shared copy), so it keeps no shared fill.
const PLANES_SHARED_EXEMPT: [&str; 1] = ["ew_split_resolve"];

/// A kernel that reads `planes_shared` (directly or through `plane_at`) without first filling it
/// reads an unfilled workgroup cache: every such entry point of the event wavefront and the
/// sorted wavefront calls `ew_fill_planes_shared(local_index);` before anything else, except the
/// ones in [`PLANES_SHARED_EXEMPT`]. A failure here is a real bug in the kernel, not in the test.
#[test]
fn every_kernel_reading_planes_shared_fills_it_first() {
    let mut units: Vec<(&str, &str)> = SHADERS
        .iter()
        .filter(|(name, _)| name.starts_with("ew_"))
        .copied()
        .collect();
    units.push((
        "sorted_wavefront.generated.wgsl",
        shader_test_source!("sorted_wavefront.generated.wgsl"),
    ));
    let mut checked = 0usize;
    let mut failures = Vec::new();
    for (name, source) in units {
        let (module, info) = &*module_cache::validated(name, source);
        let Some((handle, _)) = module
            .global_variables
            .iter()
            .find(|(_, global)| global.name.as_deref() == Some("planes_shared"))
        else {
            continue;
        };
        for (index, entry) in module.entry_points.iter().enumerate() {
            if info.get_entry_point(index)[handle].is_empty()
                || PLANES_SHARED_EXEMPT.contains(&entry.name.as_str())
            {
                continue;
            }
            checked += 1;
            if !fills_planes_shared_first(source, &entry.name) {
                failures.push(format!("{name}: `{}`", entry.name));
            }
        }
    }
    assert_eq!(
        failures,
        [] as [String; 0],
        "kernels reading `planes_shared` before `ew_fill_planes_shared(local_index);`"
    );
    // The sorted wavefront alone has seven such entry points.
    assert!(checked >= 7, "only {checked} kernels read `planes_shared`");
}

// The cross-copy pins, the constant pins, the event wavefront checks (kernel binding tables,
// struct layouts, text invariants) live in their own files to keep this one under the 800-line
// rule.
pub mod array_rule;
mod constants;
mod copies;
mod ew;
mod ew_atomic;
mod halo_frame;
mod hoist_parts;
mod oriented_ir;
mod perf_pins;
mod scatter_units;
mod solver_docs;
mod text_pins;
mod tile_error;
mod zone_ir;
mod zone_slots;
