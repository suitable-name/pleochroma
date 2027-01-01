//! Keeps the render context in step with a stored pattern.
//!
//! Storing or removing a pattern rewrites the material's zoning row in the vault. The render
//! context holds the material list as built at startup (or at the last material save), so the
//! material is rebuilt from its row with the stored zones installed, and put in place of the old
//! one. The live render restarts from the new material.

use super::follow;
use crate::{
    bridge::render_thread::RenderContext,
    gui::{
        optics::crystal_optics::gem_material_from_row,
        render::material::follow_changed_material,
        rough_colour::{material_zones::size_relative_materials, store::load_material_zoning},
    },
};
use pleochroma::optics::{materials::GemMaterial, zoning::ZonedAbsorption};
use pleochroma_editor::color_pattern::records::install_decoded_zoning;
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex};

/// A saved material as it is rebuilt from the library.
pub(super) struct RebuiltMaterial {
    /// The material, its zones installed at the default stone width.
    pub material: GemMaterial,
    /// The zones as stored, when they scale with the stone.
    pub relative_zones: Option<ZonedAbsorption>,
}

/// The saved material `name` from its row, with its stored zones; `None` when it is not saved.
/// It reads the library, so it runs in the job that wrote, which sees the write. Zones that
/// cannot be used are logged and leave the material plain.
pub(super) fn stored_material(db: &Database, name: &str) -> Option<RebuiltMaterial> {
    let row = db.get_custom_material(name).ok().flatten()?;
    let mut material = gem_material_from_row(&row);
    let mut relative_zones = None;
    match load_material_zoning(db, &material.name) {
        Ok(Some(stored)) => {
            if let Err(sentence) = install_decoded_zoning(
                &mut material,
                &stored.zoning,
                stored.relative_to_stone,
                0.0,
            ) {
                tracing::warn!("Zones of '{}' not used: {sentence}", material.name);
            }
            relative_zones = stored.relative_to_stone.then_some(stored.zoning);
        }
        Ok(None) => {}
        Err(error) => tracing::warn!("Zones of '{}' not used: {error:#}", material.name),
    }
    Some(RebuiltMaterial {
        material,
        relative_zones,
    })
}

/// Puts `rebuilt` in place of the material of its name in the render context's list, sizes the
/// list and lets the stone on the picture follow ([`follow_changed_material`]). A material the
/// list does not hold changes nothing.
pub(super) fn publish_material(
    render_ctx: &Arc<Mutex<RenderContext>>,
    rebuilt: RebuiltMaterial,
) {
    let RebuiltMaterial {
        material,
        relative_zones,
    } = rebuilt;
    let name = material.name.clone();
    let named = |candidate: &GemMaterial| candidate.name.eq_ignore_ascii_case(&name);
    let mut ctx = RenderContext::lock(render_ctx);
    let materials = Arc::make_mut(&mut ctx.custom_materials);
    let Some(at) = materials.iter().position(named) else {
        return;
    };
    materials[at] = material;
    ctx.relative_zones.set(&name, relative_zones);
    size_relative_materials(&mut ctx);
    follow_changed_material(&mut ctx, &name);
    drop(ctx);
    // The stored zones were installed on the material's own axis; a pattern that follows the
    // Crystal Axis takes the design's axis.
    follow::axis_applied(render_ctx);
}

#[cfg(test)]
mod tests {
    use super::{
        super::{
            store::save_pattern,
            store_tests::{add_material, db, solved},
        },
        RebuiltMaterial, publish_material, stored_material,
    };
    use crate::{
        bridge::render_thread::{DesignFileMaterial, PlanesOwner, RenderContext, RowMaterial},
        gui::rough_colour::test_store::{store_relative_zones, store_zones, watermelon},
    };
    use pleochroma::optics::{materials::GemMaterial, zoning::ZoneShape};
    use pleochroma_cut_core::material::pattern::TemplateId;
    use std::sync::{Arc, Mutex};

    fn radius(material: &GemMaterial) -> f64 {
        let zoning = material.zoning.as_ref().expect("zones");
        let ZoneShape::CoaxialCylinder { r_out, .. } = zoning.zones[0].shape else {
            panic!("the rod is a cylinder");
        };
        r_out
    }

    /// A library row that shows the material `name` at `girdle_mm`.
    fn row_of(name: &str, girdle_mm: Option<f64>) -> RowMaterial {
        RowMaterial {
            preview_material: Some(name.to_owned()),
            file: DesignFileMaterial {
                girdle_mm,
                ..DesignFileMaterial::default()
            },
            ..RowMaterial::default()
        }
    }

    fn named(name: &str) -> GemMaterial {
        let mut material = GemMaterial::sapphire();
        material.name = name.into();
        material
    }

    /// Pins: a stored material is rebuilt with its zones, a missing one is none; publishing
    /// replaces the listed material and the override of that name (letter case ignored) and
    /// leaves a context that does not list it alone.
    #[test]
    fn a_stored_material_is_rebuilt_and_published() {
        let db = db();
        add_material(&db, "Host");
        save_pattern(&db, "Host", &solved(TemplateId::Watermelon), 7.0).expect("the pattern");
        let rebuilt = || stored_material(&db, "Host").expect("the saved material");
        let material = rebuilt().material;
        assert!(material.zoning.is_some());
        assert!(stored_material(&db, "Nobody").is_none());

        let ctx = Arc::new(Mutex::new(RenderContext::default()));
        {
            let mut held = RenderContext::lock(&ctx);
            held.custom_materials = Arc::new(vec![named("HOST")]);
            held.material_override = None;
            held.material_name = "host".to_owned();
            held.dirty = false;
        }
        publish_material(&ctx, rebuilt());
        {
            let mut held = RenderContext::lock(&ctx);
            assert_eq!(held.custom_materials[0].name, material.name);
            assert!(held.custom_materials[0].zoning.is_some());
            assert!(held.material_override.is_none());
            assert!(held.dirty);
            held.custom_materials = Arc::new(vec![named("Other")]);
            held.dirty = false;
        }
        publish_material(&ctx, rebuilt());
        {
            let mut held = RenderContext::lock(&ctx);
            assert_eq!(held.custom_materials[0].name, named("Other").name);
            assert!(!held.dirty);
            held.custom_materials = Arc::new(vec![named("host")]);
            held.material_override = Some(named("host"));
            held.planes_owner = PlanesOwner::Catalogue { entry_id: 1 };
            held.catalogue_row = Some(Arc::new(row_of("host", None)));
        }
        publish_material(&ctx, rebuilt());
        let current = RenderContext::lock(&ctx)
            .material_override
            .clone()
            .expect("the override stays");
        assert_eq!(current.name, material.name);
        assert!(current.zoning.is_some());
    }

    #[test]
    fn a_stored_pattern_takes_the_width_of_the_stone_that_is_shown_now() {
        let db = db();
        add_material(&db, "Melon");
        add_material(&db, "Mm");
        store_relative_zones(&db, "Melon", &watermelon(), 6.0);
        store_zones(&db, "Mm", &watermelon());
        let ctx = Arc::new(Mutex::new(RenderContext {
            custom_materials: Arc::new(vec![named("Melon"), named("Mm")]),
            material_override: Some(named("Melon")),
            stone_width_mm: 14.0,
            planes_owner: PlanesOwner::Catalogue { entry_id: 1 },
            catalogue_row: Some(Arc::new(row_of("Melon", Some(14.0)))),
            ..RenderContext::default()
        }));
        let publish = |name: &str| {
            publish_material(&ctx, stored_material(&db, name).expect("saved"));
        };
        let unit_names = || -> Vec<String> {
            let held = RenderContext::lock(&ctx);
            held.relative_zones
                .iter()
                .map(|(name, _)| name.to_owned())
                .collect()
        };
        let radii = || {
            let held = RenderContext::lock(&ctx);
            let shown = held.material_override.as_ref().expect("the override");
            (
                radius(&held.custom_materials[0]),
                radius(shown),
            )
        };

        publish("melon");
        publish("Mm");
        assert_eq!(radii(), (7.0, 7.0));
        assert!((radius(&RenderContext::lock(&ctx).custom_materials[1]) - 3.0).abs() < 1e-9);
        assert_eq!(unit_names(), ["melon"]);

        store_zones(&db, "Melon", &watermelon());
        publish("Melon");
        assert_eq!(radii(), (3.0, 3.0));
        assert_eq!(unit_names(), [] as [String; 0]);

        assert!(stored_material(&db, "Nothing").is_none());
        let (list, shown) = {
            let mut held = RenderContext::lock(&ctx);
            held.dirty = false;
            (
                Vec::clone(&held.custom_materials),
                held.material_override.clone(),
            )
        };
        publish_material(
            &ctx,
            RebuiltMaterial {
                material: named("Other"),
                relative_zones: None,
            },
        );
        let (materials, override_now, dirty) = {
            let held = RenderContext::lock(&ctx);
            (
                Arc::clone(&held.custom_materials),
                held.material_override.clone(),
                held.dirty,
            )
        };
        assert_eq!(*materials, list);
        assert_eq!(override_now, shown);
        assert!(!dirty);
    }
}
