//! The thumbnail cache kind selected by a frozen batch.

use super::{BatchContext, PREVIEW_MAX_BOUNCES};
use crate::{bridge::preview_render::CacheKind, gui::batch::stored_materials::StoredMaterials};
use pleochroma::renderer::engine::EngineSpec;

/// Whether the Ray-Traced renderer cannot draw a design in the library material `name`: it draws no
/// Physics color data.
pub(in crate::gui::batch::preview) fn refuses(
    engine: EngineSpec,
    materials: &StoredMaterials,
    name: &str,
) -> bool {
    engine.is_ray() && materials.physics_color(name).is_some()
}

pub(super) const fn cache_kind(ctx: &BatchContext<'_>) -> CacheKind {
    if ctx.solid {
        CacheKind::SolidDraft {
            size: ctx.preview_size,
        }
    } else if ctx.engine.is_ray() {
        let ray = ctx.engine.ray.sanitized();
        if ctx.ray_draft {
            CacheKind::RayDraft {
                size: ctx.preview_size,
                taps: ray.aa_taps,
                fire: ray.fire,
                max_bounces: PREVIEW_MAX_BOUNCES,
            }
        } else {
            CacheKind::RayPreview {
                size: ctx.preview_size,
                taps: ray.aa_taps,
                fire: ray.fire,
                max_bounces: PREVIEW_MAX_BOUNCES,
            }
        }
    } else {
        CacheKind::Preview {
            size: ctx.preview_size,
            spp: ctx.preview_spp,
            max_bounces: PREVIEW_MAX_BOUNCES,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::batch::test_records::library_with_recolored_glowing_design;
    use pleochroma::renderer::engine::RenderEngine;

    #[test]
    fn the_ray_traced_rule_asks_the_engine_and_the_material() {
        let (db, _) = library_with_recolored_glowing_design();
        let materials = StoredMaterials::read(&db).expect("the library reads");
        let ray = EngineSpec {
            engine: RenderEngine::RayTraced,
            ..EngineSpec::default()
        };
        assert!(refuses(ray, &materials, "Glow Ruby"));
        assert!(refuses(ray, &materials, "GLOW RUBY"));
        assert!(!refuses(ray, &materials, "Quartz"));
        assert!(!refuses(EngineSpec::default(), &materials, "Glow Ruby"));
        assert_eq!(
            materials.names_with_physics_color().collect::<Vec<_>>(),
            ["Glow Ruby"]
        );
    }
}
