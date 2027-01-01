//! Adapter-free checks of the generated Whitted kernel and its Rust layout.
use super::shader_validation_tests::module_cache::validated;
use crate::{renderer::buffers::whitted::GpuWhittedParams, shader_fixtures::shader_test_source};
use core::mem::offset_of;

fn whitted_source() -> &'static str {
    shader_test_source!("whitted.generated.wgsl")
}

#[test]
fn whitted_layout_and_storage_budget_match_the_host() {
    let source = whitted_source();
    let (module, info) = &*validated("whitted", source);
    let entry = module
        .entry_points
        .iter()
        .position(|entry| entry.name == "whitted_main")
        .expect("entry");
    let function = info.get_entry_point(entry);
    let mut storage: Vec<&str> = module
        .global_variables
        .iter()
        .filter_map(|(handle, global)| {
            if matches!(global.space, naga::AddressSpace::Storage { .. })
                && !function[handle].is_empty()
            {
                global.name.as_deref()
            } else {
                None
            }
        })
        .collect();
    storage.sort_unstable();
    assert_eq!(storage, ["out_xyz", "wt_env", "wt_frost", "wt_planes"]);
    let mut layout = naga::proc::Layouter::default();
    layout.update(module.to_ctx()).expect("layout");
    let (handle, ty) = module
        .types
        .iter()
        .find(|(_, ty)| ty.name.as_deref() == Some("GpuWhittedParams"))
        .expect("uniform type");
    let naga::TypeInner::Struct { members, .. } = &ty.inner else {
        panic!("uniform must be struct")
    };
    assert_eq!(layout[handle].size as usize, size_of::<GpuWhittedParams>());
    let fields = [
        ("counts", offset_of!(GpuWhittedParams, counts)),
        ("range", offset_of!(GpuWhittedParams, range)),
        ("modes", offset_of!(GpuWhittedParams, modes)),
        ("values", offset_of!(GpuWhittedParams, values)),
        ("indices", offset_of!(GpuWhittedParams, indices)),
        ("axis", offset_of!(GpuWhittedParams, axis)),
        ("masks", offset_of!(GpuWhittedParams, masks)),
        ("rgb_to_xyz", offset_of!(GpuWhittedParams, rgb_to_xyz)),
        ("white_balance", offset_of!(GpuWhittedParams, white_balance)),
        ("env_rgb", offset_of!(GpuWhittedParams, env_rgb)),
        ("key_dir", offset_of!(GpuWhittedParams, key_dir)),
        ("fill_dir", offset_of!(GpuWhittedParams, fill_dir)),
        ("studio", offset_of!(GpuWhittedParams, studio)),
        ("shadow", offset_of!(GpuWhittedParams, shadow)),
        ("tent", offset_of!(GpuWhittedParams, tent)),
        ("extra", offset_of!(GpuWhittedParams, extra)),
        ("aa", offset_of!(GpuWhittedParams, aa)),
        ("ring_dirs", offset_of!(GpuWhittedParams, ring_dirs)),
        ("depth_p", offset_of!(GpuWhittedParams, depth_p)),
        ("depth_q", offset_of!(GpuWhittedParams, depth_q)),
        ("bin_weights", offset_of!(GpuWhittedParams, bin_weights)),
        ("tray_shadow", offset_of!(GpuWhittedParams, tray_shadow)),
        (
            "tray_shadow_layout",
            offset_of!(GpuWhittedParams, tray_shadow_layout),
        ),
        ("tray_mirror", offset_of!(GpuWhittedParams, tray_mirror)),
        ("sky_axis", offset_of!(GpuWhittedParams, sky_axis)),
    ];
    for (name, offset) in fields {
        assert_eq!(
            members
                .iter()
                .find(|member| member.name.as_deref() == Some(name))
                .expect("field")
                .offset as usize,
            offset,
            "{name}"
        );
    }
}

#[test]
fn the_probe_uses_the_production_physics_and_validates() {
    let source = format!(
        "{}\n{}",
        whitted_source(),
        include_str!("shaders/whitted/probe.wgsl")
    );
    validated("whitted + probe.wgsl", &source);
}

/// The text of the function `name` in the generated Whitted source, through the next function.
fn function_body(name: &str) -> &'static str {
    let start = whitted_source()
        .find(&format!("fn {name}("))
        .unwrap_or_else(|| panic!("the kernel has `fn {name}`"));
    let rest = &whitted_source()[start + 3..];
    let end = rest.find("\nfn ").unwrap_or(rest.len());
    &rest[..end]
}

/// An escaping leaf under the weight cutoff resolves against the
/// environment with or without tools, in the shader too.
#[test]
fn the_shader_resolves_a_leaf_under_the_cutoff() {
    assert!(function_body("wt_emit").contains("wt_max_weight(leaf.weight) < wt.values.y"));
    assert!(
        function_body("wt_floor_escape").contains("wt_max_weight(child.weight) >= wt.values.y")
    );
}

/// The Ray-Traced shader bounds the chain by its own `WT_MAX_DEPTH`, the twin of
/// `whitted::MAX_DEPTH`.
#[test]
fn the_shader_depth_limit_is_the_cpu_depth_limit() {
    let line = whitted_source()
        .lines()
        .find(|line| line.trim_start().starts_with("const WT_MAX_DEPTH: u32 = "))
        .expect("the kernel declares WT_MAX_DEPTH");
    let literal = line
        .split('=')
        .nth(1)
        .map(|rest| rest.trim().trim_end_matches(';').trim())
        .expect("a literal");
    assert_eq!(literal, format!("{}u", crate::renderer::whitted::MAX_DEPTH));
    assert!(function_body("wt_depth_cap").contains("min(wt.modes.z, WT_MAX_DEPTH)"));
    for reader in ["wt_keeps", "wt_floor_escape", "wt_emit"] {
        assert!(
            function_body(reader).contains("wt_depth_cap()"),
            "{reader} reads the capped depth"
        );
    }
    assert_eq!(
        whitted_source().matches("modes.z").count(),
        1,
        "only the cap reads the uniform's depth"
    );
}
