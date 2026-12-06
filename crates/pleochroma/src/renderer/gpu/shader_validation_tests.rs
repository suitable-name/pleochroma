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
/// carve's `CT_T_FLOOR` and the interval epsilons are pinned to the Rust constants (`T_FLOOR`,
/// `TANGENT_EPS`, `PARALLEL_EPS`) bit for bit: a change to either side fails here.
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
    let bits = |name: &str| constant(name).parse::<f32>().unwrap().to_bits();
    assert_eq!(
        bits("CT_T_FLOOR"),
        crate::optics::raytracer::intersect_stone::T_FLOOR.to_bits()
    );
    assert_eq!(
        bits("CT_TANGENT_EPS"),
        crate::geometry::tool::TANGENT_EPS.to_bits()
    );
    assert_eq!(
        bits("CT_PARALLEL_EPS"),
        crate::geometry::tool::PARALLEL_EPS.to_bits()
    );
}

/// Every WGSL slab loop's `abs(denom) > <literal>` parallel guard equals the CPU's
/// `SLAB_PARALLEL_EPS` bit for bit.
#[test]
fn the_wgsl_slab_parallel_guards_match_the_cpu_constant() {
    let sources = [
        (
            "intersect_polyhedron.wgsl",
            include_str!("../shaders/intersect_polyhedron.wgsl"),
        ),
        (
            "05_intersect_and_edge_rounding.wgsl",
            include_str!("../shaders/transport_bounce/05_intersect_and_edge_rounding.wgsl"),
        ),
        (
            "08_nee_and_intersect.wgsl",
            include_str!("../shaders/transport_functions/08_nee_and_intersect.wgsl"),
        ),
    ];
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
        include_str!(concat!(env!("OUT_DIR"), "/sorted_wavefront.generated.wgsl")),
    ));
    let mut checked = 0usize;
    let mut failures = Vec::new();
    for (name, source) in units {
        let module = wgsl::parse_str(source)
            .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(source)));
        let info = Validator::new(ValidationFlags::all(), Capabilities::all())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(source)));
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

const SOLVE4_BEGIN: &str = "// BEGIN GENERATED solve4 (tools/unroll_solve4.py)";
const SOLVE4_END: &str = "// END GENERATED solve4";

/// Port of `pivot_and_swap` of `tools/unroll_solve4.py`: pivot search plus one conditional swap.
/// The last column has no row below it, so it gets only a comment (no search, no swap).
fn solve4_pivot_and_swap(col: usize, rhs: &[&str]) -> Vec<String> {
    if col == 3 {
        return vec![format!(
            "    // column {col}: the last column has no row below left to search"
        )];
    }
    let mut out = vec![
        format!("    // column {col}: pivot search"),
        format!("    var piv{col}: u32 = {col}u;"),
        format!("    var piv_mag{col}: f32 = cplx_norm_sqr(a[{col}][{col}]);"),
    ];
    for row in col + 1..4 {
        out.push(format!(
            "    let mag{col}_{row} = cplx_norm_sqr(a[{row}][{col}]);"
        ));
        out.push(format!("    if (mag{col}_{row} > piv_mag{col}) {{"));
        out.push(format!("        piv{col} = {row}u;"));
        out.push(format!("        piv_mag{col} = mag{col}_{row};"));
        out.push("    }".to_string());
    }
    for row in col + 1..4 {
        out.push(format!("    if (piv{col} == {row}u) {{"));
        for j in 0..4 {
            out.push(format!("        let t{col}_{row}_{j} = a[{col}][{j}];"));
            out.push(format!("        a[{col}][{j}] = a[{row}][{j}];"));
            out.push(format!("        a[{row}][{j}] = t{col}_{row}_{j};"));
        }
        for name in rhs {
            out.push(format!("        let tb{col}_{row}_{name} = {name}[{col}];"));
            out.push(format!("        {name}[{col}] = {name}[{row}];"));
            out.push(format!("        {name}[{row}] = tb{col}_{row}_{name};"));
        }
        out.push("    }".to_string());
    }
    out
}

/// Port of `normalise_and_eliminate`: divide row `col` by the pivot, eliminate the column.
fn solve4_normalise_and_eliminate(col: usize, rhs: &[&str]) -> Vec<String> {
    let mut out = vec![
        format!("    let pivot{col} = a[{col}][{col}];"),
        format!("    let inv{col} = cplx_div(cplx_re(1.0), pivot{col});"),
    ];
    for j in col..4 {
        out.push(format!(
            "    a[{col}][{j}] = cplx_mul(a[{col}][{j}], inv{col});"
        ));
    }
    for name in rhs {
        out.push(format!(
            "    {name}[{col}] = cplx_mul({name}[{col}], inv{col});"
        ));
    }
    for row in (0..4).filter(|&row| row != col) {
        out.push(format!("    let factor{col}_{row} = a[{row}][{col}];"));
        out.push(format!(
            "    if (cplx_norm_sqr(factor{col}_{row}) != 0.0) {{"
        ));
        for j in col..4 {
            out.push(format!(
                "        a[{row}][{j}] = cplx_sub(a[{row}][{j}], cplx_mul(factor{col}_{row}, a[{col}][{j}]));"
            ));
        }
        for name in rhs {
            out.push(format!(
                "        {name}[{row}] = cplx_sub({name}[{row}], cplx_mul(factor{col}_{row}, {name}[{col}]));"
            ));
        }
        out.push("    }".to_string());
    }
    out
}

/// Port of `body`: the four columns, each pivoting then eliminating.
fn solve4_body(rhs: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for col in 0..4 {
        out.extend(solve4_pivot_and_swap(col, rhs));
        out.extend(solve4_normalise_and_eliminate(col, rhs));
    }
    out
}

/// Port of `generate`: the text between the markers, markers included, with a final newline.
fn solve4_generated() -> String {
    let mut lines: Vec<String> = [
        SOLVE4_BEGIN,
        "// Constant-index unrolled Gauss-Jordan: same arithmetic, same order, same pivoting as",
        "// the rolled form (strict `>`, ascending rows, whole-row conditional swap, `!= 0.0`",
        "// factor skip). DO NOT EDIT BY HAND: regenerate with",
        "//     python crates/pleochroma/tools/unroll_solve4.py",
        "// (`--check` verifies this region is current.)",
        "",
        "// optics::raytracer::uniaxial_fresnel::solve4 -- Gauss-Jordan, single RHS.",
        "fn solve4_single(a_in: array<array<Cplx, 4>, 4>, b_in: array<Cplx, 4>) -> array<Cplx, 4> {",
        "    var a = a_in;",
        "    var b = b_in;",
    ]
    .iter()
    .copied()
    .map(String::from)
    .collect();
    lines.extend(solve4_body(&["b"]));
    lines.extend(
        [
            "    return b;",
            "}",
            "",
            "// optics::raytracer::uniaxial_fresnel::solve4_two_rhs",
            "struct Solve4TwoRhsResult {",
            "    b1: array<Cplx, 4>,",
            "    b2: array<Cplx, 4>,",
            "}",
            "",
            "fn solve4_two_rhs(a_in: array<array<Cplx, 4>, 4>, b1_in: array<Cplx, 4>, b2_in: array<Cplx, 4>) -> Solve4TwoRhsResult {",
            "    var a = a_in;",
            "    var b1 = b1_in;",
            "    var b2 = b2_in;",
        ]
        .iter()
        .copied()
        .map(String::from),
    );
    lines.extend(solve4_body(&["b1", "b2"]));
    lines.extend(
        [
            "    var result = Solve4TwoRhsResult();",
            "    result.b1 = b1;",
            "    result.b2 = b2;",
            "    return result;",
            "}",
            SOLVE4_END,
        ]
        .iter()
        .copied()
        .map(String::from),
    );
    lines.join("\n") + "\n"
}

/// The generated `solve4` region of `06_uniaxial_fullwave_complex.wgsl` equals what
/// `tools/unroll_solve4.py` generates (the script's `--check`, without needing Python).
#[test]
fn the_generated_solve4_region_matches_the_unroll_script() {
    let source = include_str!("../shaders/transport_physics/06_uniaxial_fullwave_complex.wgsl")
        .replace("\r\n", "\n");
    let begin = source
        .find(SOLVE4_BEGIN)
        .expect("the WGSL file has the BEGIN GENERATED solve4 marker");
    let end_marker = source
        .find(SOLVE4_END)
        .expect("the WGSL file has the END GENERATED solve4 marker")
        + SOLVE4_END.len();
    let end = if source[end_marker..].starts_with('\n') {
        end_marker + 1
    } else {
        end_marker
    };
    let shipped = &source[begin..end];
    let expected = solve4_generated();
    let first_difference = shipped
        .lines()
        .zip(expected.lines())
        .position(|(a, b)| a != b)
        .map_or_else(
            || "the line counts differ".to_string(),
            |line| format!("the first difference is at region line {}", line + 1),
        );
    assert!(
        shipped == expected,
        "the generated solve4 region is stale ({first_difference}): run \
         `python crates/pleochroma/tools/unroll_solve4.py` and commit the rewritten WGSL file"
    );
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
