//! Independent eligibility and storage identity for the small deterministic kernel.

use pleochroma::geometry::tool::GPU_MAX_TOOL_PRIMITIVES;

use super::{
    AdapterFacts, REASON_FLUORESCENT, REASON_HDR_TOO_BIG, REASON_TOO_MANY_TOOLS, REASON_UNRESOLVED,
    REASON_UV_LAMP, REASON_ZONED, adapter_key,
};
use crate::scene::{SceneSpec, resolve_scene_material};

/// Ray-Traced compiles one material-independent kernel.
pub const WHITTED_CLASS: u32 = 4;
pub const WHITTED_KERNEL: &str = "whitted";

/// Eligibility for the selected renderer, shared by the page gate and pass scheduler.
#[must_use]
pub fn engine_ineligibility_reason(
    engine: pleochroma::renderer::engine::EngineSpec,
    spec: &SceneSpec,
    tool_count: usize,
    max_storage_binding: u64,
    hdr_texels: Option<u64>,
    fluorescent: bool,
) -> Option<&'static str> {
    let check = if engine.is_ray() {
        whitted_ineligibility_reason
    } else {
        super::gpu_ineligibility_reason_with_tools
    };
    check(
        spec,
        tool_count,
        max_storage_binding,
        hdr_texels,
        fluorescent,
    )
}

/// Every optical material class is admitted; a color-zoned stone and the scene-level refusals
/// below go to the CPU.
#[must_use]
pub fn whitted_ineligibility_reason(
    spec: &SceneSpec,
    tool_count: usize,
    max_storage_binding: u64,
    hdr_texels: Option<u64>,
    fluorescent: bool,
) -> Option<&'static str> {
    let planes: Vec<_> = spec.planes.iter().copied().map(Into::into).collect();
    let Ok(material) = resolve_scene_material(&spec.material, &planes) else {
        return Some(REASON_UNRESOLVED);
    };
    if fluorescent || !spec.material.physics_color.is_empty() {
        return Some(REASON_FLUORESCENT);
    }
    if spec.hdr_id.is_none() && spec.lighting.preset().is_uv_lamp() {
        return Some(REASON_UV_LAMP);
    }
    // The GPU Ray-Traced kernel has no zone tables; the CPU chain renders the zones.
    if pleochroma::renderer::whitted::renders_zones(&material) {
        return Some(REASON_ZONED);
    }
    if spec.hdr_id.is_some()
        && hdr_texels.is_some_and(|texels| {
            max_storage_binding > 0 && texels.saturating_mul(16) > max_storage_binding
        })
    {
        return Some(REASON_HDR_TOO_BIG);
    }
    (tool_count > GPU_MAX_TOOL_PRIMITIVES).then_some(REASON_TOO_MANY_TOOLS)
}

/// The Ray-Traced record's key. The hash text carries `whitted:`, so it never equals an
/// event-wavefront key.
#[must_use]
pub fn whitted_adapter_key(facts: &AdapterFacts<'_>, browser_major: &str, hash: &str) -> String {
    adapter_key(facts, browser_major, format!("whitted:{hash}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_zoned_stone_goes_to_the_cpu_and_every_other_builtin_is_eligible() {
        // The GPU Ray-Traced kernel has no zone tables.
        let mut spec = super::super::self_check_scene();
        for material in pleochroma::optics::materials::GemMaterial::built_in() {
            spec.material.name.clone_from(&material.name);
            let planes: Vec<_> = spec.planes.iter().copied().map(Into::into).collect();
            let resolved =
                resolve_scene_material(&spec.material, &planes).expect("built-in resolves");
            let expected =
                pleochroma::renderer::whitted::renders_zones(&resolved).then_some(REASON_ZONED);
            assert_eq!(
                whitted_ineligibility_reason(&spec, 0, 0, None, false),
                expected,
                "{}",
                material.name
            );
        }
        spec.material = crate::scene::MaterialSpec::catalogue("Ametrine");
        assert_eq!(
            whitted_ineligibility_reason(&spec, 0, 0, None, false),
            Some(REASON_ZONED)
        );
        spec.material = crate::scene::MaterialSpec::catalogue("Diamond");
        assert_eq!(whitted_ineligibility_reason(&spec, 0, 0, None, false), None);
        assert_eq!(
            whitted_ineligibility_reason(&spec, GPU_MAX_TOOL_PRIMITIVES + 1, 0, None, false),
            Some(REASON_TOO_MANY_TOOLS)
        );
        assert_eq!(
            whitted_ineligibility_reason(&spec, 0, 0, None, true),
            Some(REASON_FLUORESCENT)
        );
        spec.hdr_id = Some(1);
        assert_eq!(
            whitted_ineligibility_reason(&spec, 0, 16, Some(2), false),
            Some(REASON_HDR_TOO_BIG)
        );
    }

    #[test]
    fn page_gate_and_scheduler_use_the_selected_engines_material_rules() {
        use pleochroma::renderer::engine::{EngineSpec, RenderEngine};
        let mut spec = super::super::self_check_scene();
        let path = EngineSpec::default();
        let ray = EngineSpec {
            engine: RenderEngine::RayTraced,
            ..path
        };
        for name in ["Sapphire", "Peridot", "Ametrine"] {
            spec.material = crate::scene::MaterialSpec::catalogue(name);
            assert!(engine_ineligibility_reason(path, &spec, 0, 0, None, false).is_some());
            let expected = (name == "Ametrine").then_some(REASON_ZONED);
            assert_eq!(
                engine_ineligibility_reason(ray, &spec, 0, 0, None, false),
                expected,
                "{name}"
            );
        }
        spec.material = crate::scene::MaterialSpec::catalogue("Ametrine");
        assert_eq!(
            engine_ineligibility_reason(ray, &spec, 0, 0, None, false),
            Some(REASON_ZONED)
        );
        spec.material = crate::scene::MaterialSpec::catalogue("Sapphire");
        spec.hdr_id = Some(1);
        assert_eq!(
            engine_ineligibility_reason(ray, &spec, 0, 16, Some(2), false),
            Some(REASON_HDR_TOO_BIG)
        );
    }

    #[test]
    fn ray_records_have_separate_identity_without_changing_the_old_key() {
        let facts = AdapterFacts {
            vendor: "a",
            architecture: "b",
            device: "c",
            description: "d",
            backend: "WebGpu",
            max_storage_buffers_per_stage: 8,
            max_storage_binding: 1024,
            max_buffer: 2048,
        };
        let old = adapter_key(&facts, "130", "samehash");
        assert_ne!(whitted_adapter_key(&facts, "130", "samehash"), old);
        assert_eq!(adapter_key(&facts, "130", "samehash"), old);
    }
}
