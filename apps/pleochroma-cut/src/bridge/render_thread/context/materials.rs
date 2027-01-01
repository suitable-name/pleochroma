//! Material resolution for the render loop: by-name lookup and the render-time
//! overrides layered on top of it.
//!
//! Name resolution and render overrides are shared with the browser.
//! [`apply_material_overrides`] adds the live loop's stone width cache.

use super::RenderContext;
use crate::bridge::frame_cache::stone_width::StoneWidthCache;
pub use pleochroma::render_setup::MaterialOverrides;
use pleochroma::{geometry::plane::GpuFacetPlane, optics::materials::GemMaterial, render_setup};

use pleochroma::render_setup::find_material;
use pleochroma_cut_core::Design;
use pleochroma_editor::material_lookup::{MaterialProblem, StoneMaterial, design_stone_material};
use std::sync::{Arc, Mutex, PoisonError};

impl RenderContext {
    /// Borrows the material before applying a view color or preview pattern.
    #[must_use]
    pub fn base_material(&self) -> Option<&GemMaterial> {
        self.material_override
            .as_ref()
            .or_else(|| find_material(&self.custom_materials, &self.material_name))
    }

    /// Shares the custom catalog using a plain lock. The edit guard may cancel work
    /// when it is dropped and is unnecessary for a read.
    #[must_use]
    pub fn custom_catalog(ctx: &Mutex<Self>) -> Arc<Vec<GemMaterial>> {
        Arc::clone(&ctx.lock().unwrap_or_else(PoisonError::into_inner).custom_materials)
    }

    /// Resolves the design against the window's catalog after releasing the context lock.
    ///
    /// # Errors
    ///
    /// Returns the reason the design's material could not be resolved.
    pub fn design_material(ctx: &Mutex<Self>, design: &Design) -> Result<StoneMaterial, MaterialProblem> {
        design_stone_material(design, &Self::custom_catalog(ctx))
    }
}

/// Why a material name that resolves to nothing has no picture.
pub(super) fn unknown_material_sentence(name: &str) -> String {
    if name.trim().is_empty() {
        MaterialProblem::MissingTarget.sentence()
    } else {
        MaterialProblem::NotInCatalog(name.to_owned()).sentence()
    }
}

/// Applies every [`MaterialOverrides`] field on top of a resolved base material. See
/// `pleochroma::render_setup::apply_material_overrides` for what each field does.
///
/// `active_planes`/`width_cache` supply the design's model width when the material's
/// absorption unit needs it (`render_setup::needs_model_width`). They are passed in so
/// the live loop can reuse one `StoneWidthCache` across frames.
#[must_use]
pub fn apply_material_overrides(
    material: GemMaterial,
    overrides: &MaterialOverrides,
    active_planes: &[GpuFacetPlane],
    width_cache: &mut StoneWidthCache,
) -> GemMaterial {
    let model_width = if render_setup::needs_model_width(&material) {
        width_cache.ensure(active_planes)
    } else {
        None
    };
    let overrides = reconciled_second_axis(&material, overrides);
    render_setup::apply_material_overrides(material, &overrides, model_width)
}

/// `material` with the overrides that change the path of the light. For a pass that reads no
/// absorption: the girdle width only scales absorption, so none is measured and the material
/// keeps a scale that does not follow the design.
#[must_use]
pub fn apply_optics_overrides(material: GemMaterial, overrides: &MaterialOverrides) -> GemMaterial {
    let mut overrides = reconciled_second_axis(&material, overrides);
    overrides.stone_width_mm = 0.0;
    render_setup::apply_material_overrides(material, &overrides, None)
}

/// `overrides` with the Second Axis made consistent with the Crystal Axis it travels with.
///
/// A design that sets a Crystal Axis but no Second Axis, on a biaxial material that holds a
/// Second Axis of its own (a custom material's stored default, baked into `alpha_axis`), would
/// keep an alpha direction that belongs to a different Crystal Axis. Such a stone takes the
/// material's own completion about its new axis instead (a turn of zero). Every other case,
/// and so every design that never set an axis, is returned unchanged.
fn reconciled_second_axis(
    material: &GemMaterial,
    overrides: &MaterialOverrides,
) -> MaterialOverrides {
    match overrides.c_axis_override {
        Some(gamma)
            if overrides.alpha_axis_override.is_none()
                && material.alpha_axis.is_some()
                && material.biaxial_delta_beta_alpha.is_some() =>
        {
            MaterialOverrides {
                alpha_axis_override: Some(pleochroma::optics::birefringence::alpha_axis_from_turn(
                    gamma, 0.0,
                )),
                ..*overrides
            }
        }
        _ => *overrides,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma::geometry::cuts::StandardGemCuts;
    use pleochroma_cut_core::PreformSpec;
    use std::{sync::atomic::Ordering, thread};

    #[test]
    fn reading_the_catalog_shares_the_list_and_cancels_nothing() {
        let context = RenderContext {
            custom_materials: Arc::new(vec![GemMaterial::new_custom(
                "My Garnet", 1.74, 0.02, 0.0, [0.0; 3],
            )]),
            ..RenderContext::default()
        };
        let cancel = Arc::clone(&context.frame_cancel);
        let catalog = Arc::clone(&context.custom_materials);
        let ctx = Arc::new(Mutex::new(context));
        assert!(Arc::ptr_eq(&RenderContext::custom_catalog(&ctx), &catalog));
        assert!(Arc::ptr_eq(&RenderContext::custom_catalog(&ctx), &catalog));
        assert!(!cancel.load(Ordering::Relaxed));
        assert!(Arc::ptr_eq(&ctx.lock().expect("context").frame_cancel, &cancel));

        let poison = Arc::clone(&ctx);
        assert!(thread::spawn(move || {
            let _guard = poison.lock().expect("context before poisoning");
            panic!("poison the context for the read");
        })
        .join()
        .is_err());
        assert!(Arc::ptr_eq(&RenderContext::custom_catalog(&ctx), &catalog));
        assert!(!cancel.load(Ordering::Relaxed));

        let preform = PreformSpec::cylinder(96, 1.5, 1.0, 1.5);
        let mut design = Design::fresh(preform, 96, 8, 1.54);
        for name in ["my garnet", "Sapphire"] {
            design.material.name = Some(name.to_owned());
            assert!(RenderContext::design_material(&ctx, &design).is_ok());
        }
        design.material.name = Some("Nowhere".to_owned());
        assert!(matches!(
            RenderContext::design_material(&ctx, &design),
            Err(MaterialProblem::NotInCatalog(name)) if name == "Nowhere"
        ));
        design.material.name = Some("Tourmaline".to_owned());
        design.material.refractive_index_override = Some(1.01);
        assert!(matches!(
            RenderContext::design_material(&ctx, &design),
            Err(MaterialProblem::IndexDoesNotFit { .. })
        ));
    }

    /// The material the live loop traces is the one the metrics score for the same stone
    /// size (`render_setup::material_for_stone`), for a built-in (`ModelUnit`) and a band
    /// color (`PerMm`, which reads the plane arrangement).
    #[test]
    fn the_live_material_equals_the_scoring_material_for_a_sized_stone() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let banded = GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0);
        for (name, override_material) in [("Emerald", None), ("Sapphire", Some(&banded))] {
            for stone_width_mm in [0.0_f32, 10.87] {
                let overrides = MaterialOverrides {
                    inclusion_sigma_s: 0.0,
                    c_axis_override: None,
                    alpha_axis_override: None,
                    edge_rounding_radius: 0.0,
                    stone_width_mm,
                };
                let bare = override_material
                    .or_else(|| find_material(&[], name))
                    .cloned()
                    .expect("resolves");
                let live = apply_material_overrides(
                    bare.clone(),
                    &overrides,
                    &planes,
                    &mut StoneWidthCache::new(),
                );
                assert_eq!(
                    live,
                    render_setup::material_for_stone(bare, stone_width_mm, &planes),
                    "{name} at {stone_width_mm} mm"
                );
            }
        }
    }

    fn overrides_with(c_axis: Option<glam::Vec3>, alpha: Option<glam::Vec3>) -> MaterialOverrides {
        MaterialOverrides {
            inclusion_sigma_s: 0.0,
            c_axis_override: c_axis,
            alpha_axis_override: alpha,
            edge_rounding_radius: 0.0,
            stone_width_mm: 0.0,
        }
    }

    #[test]
    fn a_design_without_a_width_is_scaled_as_the_reference_stone() {
        let planes = StandardGemCuts::standard_round_brilliant();
        let open = &planes[..3];
        assert!(StoneWidthCache::new().ensure(open).is_none(), "test premise");

        let sized = MaterialOverrides {
            stone_width_mm: 9.0,
            ..overrides_with(None, None)
        };
        let live = |material: GemMaterial| {
            apply_material_overrides(material, &sized, open, &mut StoneWidthCache::new())
                .absorption_path_scale
        };

        let emerald = GemMaterial::by_name("Emerald").expect("built-in");
        let reference = render_setup::apply_material_overrides(
            emerald.clone(),
            &sized,
            Some(render_setup::REFERENCE_MODEL_WIDTH),
        );
        let scale = live(emerald.clone());
        assert_eq!(scale, reference.absorption_path_scale);
        assert_ne!(scale, emerald.absorption_path_scale);

        let sapphire = GemMaterial::sapphire()
            .with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0)
            .with_absorption_path_scale(0.7);
        assert_eq!(live(sapphire), 0.7);
    }

    #[test]
    fn the_optics_material_does_not_follow_the_stone_width() {
        let banded = GemMaterial::sapphire().with_body_color_bands(&[[550.0, 60.0, 0.3]], 1.0);
        let at = |mm: f32| {
            apply_optics_overrides(
                banded.clone(),
                &MaterialOverrides {
                    stone_width_mm: mm,
                    ..overrides_with(None, None)
                },
            )
        };
        let plain = render_setup::apply_material_overrides(
            banded.clone(),
            &overrides_with(None, None),
            None,
        );
        let live = apply_material_overrides(
            banded.clone(),
            &MaterialOverrides {
                stone_width_mm: 10.87,
                ..overrides_with(None, None)
            },
            &StandardGemCuts::standard_round_brilliant(),
            &mut StoneWidthCache::new(),
        );
        assert_eq!(at(0.0), at(10.87));
        assert_eq!(at(0.0), plain);
        assert_ne!(live, plain, "the live material does follow the width");

        let mut baked = GemMaterial::by_name("Tanzanite").expect("built-in");
        baked.alpha_axis = Some(pleochroma::optics::birefringence::alpha_axis_from_turn(
            glam::Vec3::Y,
            60.0,
        ));
        let completed =
            apply_optics_overrides(baked, &overrides_with(Some(glam::Vec3::X), None));
        assert_eq!(
            completed.alpha_axis,
            Some(pleochroma::optics::birefringence::alpha_axis_from_turn(
                glam::Vec3::X,
                0.0
            ))
        );
    }

    /// A Crystal Axis without a Second Axis drops the biaxial material's own Second Axis and
    /// uses its completion about the new axis. A design that sets nothing, a material without
    /// a Second Axis, and a design with its own Second Axis are untouched.
    #[test]
    fn a_design_axis_without_a_second_axis_drops_a_baked_second_axis() {
        use pleochroma::optics::birefringence::alpha_axis_from_turn;
        let planes = StandardGemCuts::standard_round_brilliant();
        let apply = |material: GemMaterial, overrides: MaterialOverrides| {
            apply_material_overrides(material, &overrides, &planes, &mut StoneWidthCache::new())
        };
        let mut baked = GemMaterial::by_name("Tanzanite").expect("built-in");
        baked.alpha_axis = Some(alpha_axis_from_turn(glam::Vec3::Y, 60.0));

        let untouched = apply(baked.clone(), overrides_with(None, None));
        assert_eq!(
            untouched.alpha_axis, baked.alpha_axis,
            "no axis set: nothing moves"
        );

        let axis = glam::Vec3::X;
        let dropped = apply(baked.clone(), overrides_with(Some(axis), None));
        assert_eq!(dropped.alpha_axis, Some(alpha_axis_from_turn(axis, 0.0)));

        let own = alpha_axis_from_turn(axis, 25.0);
        let kept = apply(baked, overrides_with(Some(axis), Some(own)));
        assert_eq!(
            kept.alpha_axis,
            Some(own),
            "the design's own Second Axis wins"
        );

        let plain = apply(
            GemMaterial::by_name("Tanzanite").expect("built-in"),
            overrides_with(Some(axis), None),
        );
        assert_eq!(
            plain.alpha_axis, None,
            "a material with no Second Axis keeps none"
        );
    }
}
