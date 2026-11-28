//! Parses and validates every WGSL shader with `naga`, the same front end `wgpu`
//! uses at pipeline creation.
//!
//! The build script only concatenates the transport units; nothing validates WGSL
//! before a pipeline is created on a real device. These tests make a shader syntax
//! or type error a `cargo test` failure on any machine, GPU or not. The
//! generated units are read from `OUT_DIR` exactly as `frame.rs` and
//! `transport_check` include them, so what is validated here is what ships.

use naga::{
    front::wgsl,
    valid::{Capabilities, ValidationFlags, Validator},
};

/// The shaders the crate compiles as standalone or generated units, by the name a failure should
/// report.
///
/// Validated by tests elsewhere, not listed here: `reduce_xyz_resident.wgsl` and
/// `adaptive_tile_error.wgsl` (`frame::resident` tests, through `validated`), the optics tables
/// and their check kernels (`optics::tables::tests`), the path cache's phase B and completion
/// units (`gpu::path_cache::source` tests), the beam kernels (`gpu::beam` tests, built only with
/// the `beam` feature), the sorted wavefront units (`shader_validation_sorted_tests`) and the
/// Ray-Traced kernel with its probe (`shader_validation_whitted_tests`).
pub(super) const SHADERS: &[(&str, &str)] = &[
    (
        "spectral_transport.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/spectral_transport.generated.wgsl"
        )),
    ),
    (
        "whitted.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/whitted.generated.wgsl")),
    ),
    (
        "transport_functions.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/transport_functions.generated.wgsl"
        )),
    ),
    (
        "wavefront_transport.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/wavefront_transport.generated.wgsl"
        )),
    ),
    (
        "spectral_transport_staged.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/spectral_transport_staged.generated.wgsl"
        )),
    ),
    (
        "stage_prepare.wgsl",
        include_str!("../shaders/stage_prepare.wgsl"),
    ),
    (
        "camera_ray.wgsl",
        include_str!("../shaders/camera_ray.wgsl"),
    ),
    (
        "environment.wgsl",
        include_str!("../shaders/environment.wgsl"),
    ),
    ("furnace.wgsl", include_str!("../shaders/furnace.wgsl")),
    (
        "intersect_polyhedron.wgsl",
        include_str!("../shaders/intersect_polyhedron.wgsl"),
    ),
    (
        "layout_echo.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/layout_echo.generated.wgsl")),
    ),
    (
        "phase1_layout_echo.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/phase1_layout_echo.generated.wgsl"
        )),
    ),
    (
        "phase2_layout_echo.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/phase2_layout_echo.generated.wgsl"
        )),
    ),
    (
        "zone_table_echo.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/zone_table_echo.generated.wgsl")),
    ),
    (
        "zone_kernel_echo.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/zone_kernel_echo.generated.wgsl")),
    ),
    (
        "reduce_xyz.wgsl",
        include_str!("../shaders/reduce_xyz.wgsl"),
    ),
    (
        "reduce_xyz_live.wgsl",
        include_str!("../shaders/reduce_xyz_live.wgsl"),
    ),
    (
        "rng_equivalence.wgsl",
        include_str!("../shaders/rng_equivalence.wgsl"),
    ),
    (
        "self_determinism.wgsl",
        include_str!("../shaders/self_determinism.wgsl"),
    ),
    (
        "shading_normal.wgsl",
        include_str!("../shaders/shading_normal.wgsl"),
    ),
    (
        "ew_generate.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_generate.generated.wgsl")),
    ),
    (
        "ew_extend.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_extend.generated.wgsl")),
    ),
    (
        "ew_scatter.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_scatter.generated.wgsl")),
    ),
    (
        "ew_scatter_oriented.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/ew_scatter_oriented.generated.wgsl"
        )),
    ),
    (
        "ew_nee_hg.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_nee_hg.generated.wgsl")),
    ),
    (
        "ew_surface.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_surface.generated.wgsl")),
    ),
    (
        "ew_zoned_absorb.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_zoned_absorb.generated.wgsl")),
    ),
    (
        "ew_arm_frosted.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_arm_frosted.generated.wgsl")),
    ),
    (
        "ew_arm_tir.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_arm_tir.generated.wgsl")),
    ),
    (
        "ew_arm_uni_entry.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_arm_uni_entry.generated.wgsl")),
    ),
    (
        "ew_arm_uni_entry_transmit.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/ew_arm_uni_entry_transmit.generated.wgsl"
        )),
    ),
    (
        "ew_arm_uni_entry_finish.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/ew_arm_uni_entry_finish.generated.wgsl"
        )),
    ),
    (
        "ew_arm_uni_internal.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/ew_arm_uni_internal.generated.wgsl"
        )),
    ),
    (
        "ew_arm_uni_internal_transmit.generated.wgsl",
        include_str!(concat!(
            env!("OUT_DIR"),
            "/ew_arm_uni_internal_transmit.generated.wgsl"
        )),
    ),
    (
        "ew_arm_generic.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_arm_generic.generated.wgsl")),
    ),
    (
        "ew_split_resolve.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_split_resolve.generated.wgsl")),
    ),
    (
        "ew_tail.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_tail.generated.wgsl")),
    ),
    (
        "ew_finalize.generated.wgsl",
        include_str!(concat!(env!("OUT_DIR"), "/ew_finalize.generated.wgsl")),
    ),
];

fn validate(name: &str, source: &str) -> Result<(), String> {
    let module =
        wgsl::parse_str(source).map_err(|e| format!("{name}: {}", e.emit_to_string(source)))?;
    Validator::new(ValidationFlags::all(), Capabilities::all())
        .validate(&module)
        .map(|_| ())
        .map_err(|e| format!("{name}: {}", e.emit_to_string(source)))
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
            include_str!("../shaders/transport_functions/tray_shadow_check.wgsl")
        );
        if let Err(error) = validate("tray_shadow_check.wgsl", &check) {
            failures.push(error);
        }
        // The same prefix holds `tm_floor`, the Tray Reflection's floor twin kernel.
        let mirror_check = format!(
            "{lookup}\n{}",
            include_str!("../shaders/transport_functions/tray_mirror_check.wgsl")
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
    let probe = include_str!("../shaders/tool_probe.wgsl");
    let source = [megakernel, probe].join("\n");
    if let Err(message) = validate("spectral_transport + tool_probe.wgsl", &source) {
        panic!("shader validation failed:\n{message}");
    }
}

/// The WGSL twin of the tool packing (`transport_physics/10_concave_tools.wgsl`) and its
/// Rust producer (`geometry::tool::pack_planes_and_tools`) agree on the record layout. The
/// carve's `CT_T_FLOOR` and the interval epsilons are pinned to the literals the CPU writes in
/// `intersect_stone`. `T_FLOOR` is private there, so this compares the WGSL text against a
/// literal: a change to the WGSL value fails here, a change to the Rust constant does not.
#[test]
fn the_wgsl_tool_record_layout_and_constants_match_the_rust_producer() {
    let source = include_str!("../shaders/transport_physics/10_concave_tools.wgsl");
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
    assert_eq!(constant("CT_T_FLOOR"), "1e-4");
    assert_eq!(constant("CT_TANGENT_EPS"), "1e-7");
    assert_eq!(constant("CT_PARALLEL_EPS"), "1e-7");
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

/// An echo unit declares each production struct once, taken from the production file, and
/// copies the field the production struct names (`num_tools`, not a stale hand-copied name).
#[test]
fn the_echo_units_are_built_from_the_production_declarations() {
    let production_scene = include_str!("../shaders/transport_bounce/02_scene_bindings.wgsl");
    assert!(production_scene.contains("    num_tools: u32,"));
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
        // The blocks appended after the zone table (offsets 2720 and 2800) are declared in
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

// The cross-copy pins, the constant pins and the event wavefront checks (kernel binding tables,
// struct layouts, text invariants) live in their own files to keep this one under the 800-line
// rule.
#[path = "shader_validation_constants_tests.rs"]
mod constants;
#[path = "shader_validation_copies_tests.rs"]
mod copies;
#[path = "shader_validation_ew_tests.rs"]
mod ew;
