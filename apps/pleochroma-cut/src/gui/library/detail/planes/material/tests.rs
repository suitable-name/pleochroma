use super::*;
use crate::gui::{render::material::follow_changed_material, rough_colour::test_store::watermelon};
use pleochroma::optics::zoning::ZoneShape;
use pleochroma_cut_core::{
    material::{
        MaterialSelection,
        pattern::{PatternAxis, TemplateId, apply_color_pattern, template},
    },
    native::{CustomMaterialSnapshot, try_gem_material_from_custom_snapshot},
    rough_plan::zoned_plan::{make_relative, resolve_relative},
};

/// A design file naming `name`.
fn file_naming(name: &str, girdle_mm: Option<f64>) -> DesignFileMaterial {
    DesignFileMaterial {
        selection: Some(MaterialSelection {
            name: Some(name.to_string()),
            ..MaterialSelection::none()
        }),
        custom_snapshot: None,
        girdle_mm,
    }
}

/// The design file's material, with its overrides, comes before the persisted preview
/// material and the refractive index, and the stone is drawn at the file's girdle width.
#[test]
fn the_design_files_material_and_size_come_before_the_persisted_material() {
    let mut ctx = RenderContext::default();
    let selection = MaterialSelection {
        name: Some("Sapphire".to_string()),
        ..MaterialSelection::none()
    }
    .with_body_color(Some([0.2, 0.4, 2.8]));
    let design = DesignFileMaterial {
        selection: Some(selection.clone()),
        custom_snapshot: None,
        girdle_mm: Some(9.0),
    };

    let name = apply_catalogue_material(&mut ctx, Some("1.54"), Some("Quartz"), &design);

    assert_eq!(name.as_deref(), Some("Sapphire"));
    assert_eq!(ctx.material_name, "Sapphire");
    assert!(ctx.material_unresolved.is_none());
    assert_eq!(
        ctx.material_override,
        Some(selection.apply_overrides(GemMaterial::by_name("Sapphire").expect("a built-in")))
    );
    assert_eq!(ctx.stone_width_mm, 9.0);
}

/// With no design file (the remote route) or a file that names no material, the persisted
/// preview material answers first, then the refractive index; the width stays the default.
#[test]
fn without_a_file_material_the_persisted_material_then_the_refractive_index_apply() {
    for design in [DesignFileMaterial::default(), file_naming("  ", None)] {
        let mut ctx = RenderContext::default();
        let name = apply_catalogue_material(&mut ctx, Some("1.54"), Some("Quartz"), &design);
        assert_eq!(name.as_deref(), Some("Quartz"));
        assert_eq!(ctx.stone_width_mm, 0.0);

        let by_index = apply_catalogue_material(&mut ctx, Some("1.76"), None, &design);
        assert_eq!(
            by_index,
            material_for_refractive_index(1.76).map(|(name, _)| name)
        );
        assert!(by_index.is_some());
        assert!(ctx.material_unresolved.is_none());
        assert_eq!(ctx.stone_width_mm, 0.0);
    }
}

/// A file naming a material that resolves nowhere (no such custom material, no snapshot) is
/// not refused here: the persisted material answers, and the size still follows the file.
#[test]
fn a_file_material_that_resolves_nowhere_falls_through_to_the_persisted_one() {
    let mut ctx = RenderContext::default();
    let design = file_naming("Deleted Custom Garnet", Some(8.0));

    let name = apply_catalogue_material(&mut ctx, Some("1.54"), Some("Quartz"), &design);

    assert_eq!(name.as_deref(), Some("Quartz"));
    assert_eq!(ctx.stone_width_mm, 8.0);
}

/// The row's own material is kept under the name a figures result gives it, is read only
/// while a library row owns the viewport, and goes with a row that resolves to nothing.
/// Fails when the view card could compare against a job's stone or a previous row.
#[test]
fn the_rows_own_material_is_kept_for_the_view_card() {
    let mut ctx = RenderContext::default();
    let design = DesignFileMaterial::default();
    apply_catalogue_material(&mut ctx, Some("1.54"), Some("quartz"), &design);
    // The built-in's spelling, not the stored one.
    assert_eq!(ctx.catalogue_own_material.as_deref(), Some("Quartz"));
    assert_eq!(
        ctx.shown_own_material(),
        None,
        "no library row on the viewport"
    );
    ctx.planes_owner = PlanesOwner::Catalogue { entry_id: 3 };
    assert_eq!(ctx.shown_own_material().as_deref(), Some("Quartz"));
    // A pick of another material on the Stone tab does not change the row's own.
    ctx.material_override = GemMaterial::by_name("Ruby");
    assert_eq!(ctx.shown_own_material().as_deref(), Some("Quartz"));
    ctx.planes_owner = PlanesOwner::Job { job_id: 3 };
    assert_eq!(ctx.shown_own_material(), None);

    apply_catalogue_material(&mut ctx, None, Some("Deleted Custom Garnet"), &design);
    ctx.planes_owner = PlanesOwner::Catalogue { entry_id: 3 };
    assert_eq!(ctx.shown_own_material(), None, "the refused row has none");
}

/// A custom material of the render context answers to the file's name (case-insensitively,
/// over the built-ins); one it lacks is rebuilt from the file's own snapshot.
#[test]
fn a_file_naming_a_custom_material_uses_the_contexts_one_or_its_own_snapshot() {
    let garnet = GemMaterial::new_custom("My Garnet", 1.74, 0.02, 0.0, [0.0; 3]);
    let mut ctx = RenderContext {
        custom_materials: std::sync::Arc::new(vec![garnet.clone()]),
        ..RenderContext::default()
    };
    let name = apply_catalogue_material(&mut ctx, None, None, &file_naming("my garnet", None));
    assert_eq!(name.as_deref(), Some("my garnet"));
    assert_eq!(ctx.material_override, Some(garnet));

    let snapshot = CustomMaterialSnapshot::new(1.74, 0.02, 0.0, None, "Cubic", "Isotropic");
    let mut ctx = RenderContext::default();
    let design = DesignFileMaterial {
        custom_snapshot: Some(snapshot.clone()),
        ..file_naming("Lost Garnet", None)
    };
    let name = apply_catalogue_material(&mut ctx, None, None, &design);
    assert_eq!(name.as_deref(), Some("Lost Garnet"));
    assert_eq!(
        ctx.material_override,
        try_gem_material_from_custom_snapshot("Lost Garnet", &snapshot).ok()
    );
}

/// The list as the window holds it for a 7 mm stone: "Layered" has a rod of half the width.
fn layered_context() -> RenderContext {
    let unit = make_relative(&watermelon(), 6.0).expect("a unit rod");
    let mut layered =
        GemMaterial::diamond().with_zoning(resolve_relative(&unit, 7.0).expect("a 7 mm rod"));
    layered.name = "Layered".to_owned();
    let mut ctx = RenderContext {
        custom_materials: std::sync::Arc::new(vec![layered]),
        stone_width_mm: 7.0,
        ..RenderContext::default()
    };
    ctx.relative_zones.set("Layered", Some(unit));
    ctx
}

fn radius(material: &GemMaterial) -> f64 {
    let zoning = material.zoning.as_ref().expect("zones");
    let ZoneShape::CoaxialCylinder { r_out, .. } = zoning.zones[0].shape else {
        panic!("the rod is a cylinder");
    };
    r_out
}

fn overridden(design: &mut DesignFileMaterial, change: impl FnOnce(&mut MaterialSelection)) {
    change(design.selection.as_mut().expect("a selection"));
}

#[test]
fn a_library_design_keeps_its_own_index_on_a_material_that_scales() {
    let mut ctx = layered_context();
    let own_index = ctx.custom_materials[0].dispersion.n_d();
    let mut design = file_naming("Layered", Some(13.0));
    overridden(&mut design, |selection| {
        selection.refractive_index_override = Some(1.60);
    });

    let name = apply_catalogue_material(&mut ctx, None, None, &design);
    assert_eq!(name.as_deref(), Some("Layered"));
    let shown = ctx.material_override.clone().expect("the override");
    assert!(!size_relative_materials(&mut ctx), "the list has that size");
    assert_eq!(ctx.material_override.as_ref(), Some(&shown));
    assert!((shown.dispersion.n_d() - 1.60).abs() < 1e-4);
    assert!((radius(&shown) - 6.5).abs() < 1e-9);
    let listed = &ctx.custom_materials[0];
    assert_eq!(listed.dispersion.n_d().to_bits(), own_index.to_bits());
    assert!((radius(listed) - 6.5).abs() < 1e-9);
}

#[test]
fn a_library_design_keeps_its_own_pattern_on_a_material_that_scales() {
    let mut ctx = layered_context();
    let mut pattern = template(TemplateId::Bicolor, PatternAxis::ACROSS);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]));
    }
    let mut design = file_naming("Layered", Some(13.0));
    overridden(&mut design, |selection| {
        selection.color_pattern_override = Some(pattern.clone());
    });

    apply_catalogue_material(&mut ctx, None, None, &design);

    let expected =
        apply_color_pattern(GemMaterial::diamond(), &pattern, 13.0).expect("applies");
    let shown = ctx.material_override.as_ref().expect("the override");
    assert_eq!(shown.zoning, expected.zoning);
    assert_ne!(shown.zoning, ctx.custom_materials[0].zoning, "not the rod");
}

#[test]
fn a_row_without_a_material_of_its_own_still_sizes_the_list() {
    let unnamed = DesignFileMaterial {
        girdle_mm: Some(13.0),
        ..DesignFileMaterial::default()
    };

    let mut ctx = layered_context();
    apply_catalogue_material(&mut ctx, None, Some("layered"), &unnamed);
    let shown = ctx.material_override.as_ref().expect("the override");
    assert!((radius(shown) - 6.5).abs() < 1e-9);

    let mut ctx = layered_context();
    apply_catalogue_material(&mut ctx, Some("1.54"), None, &unnamed);
    let shown = ctx.material_override.as_ref().expect("the override");
    assert_eq!(shown.name, "Quartz");
    assert!((radius(&ctx.custom_materials[0]) - 6.5).abs() < 1e-9);

    let mut ctx = layered_context();
    apply_catalogue_material(&mut ctx, None, None, &DesignFileMaterial::default());
    assert_eq!(ctx.stone_width_mm.to_bits(), 0.0f32.to_bits());
    assert!((radius(&ctx.custom_materials[0]) - 3.5).abs() < 1e-9);
}

/// A plain custom material "Layered" of this dispersion.
fn plain_layered(dispersion: f32) -> GemMaterial {
    GemMaterial::new_custom("Layered", 1.70, dispersion, 0.0, [0.0; 3])
}

/// A library row 3 on the picture whose list holds `materials`.
fn row_context(materials: Vec<GemMaterial>) -> RenderContext {
    RenderContext {
        custom_materials: std::sync::Arc::new(materials),
        planes_owner: PlanesOwner::Catalogue { entry_id: 3 },
        ..RenderContext::default()
    }
}

#[test]
fn a_saved_material_leaves_the_rows_own_index_and_pattern() {
    let mut design = file_naming("Layered", Some(13.0));
    overridden(&mut design, |selection| {
        selection.refractive_index_override = Some(1.60);
    });
    let mut ctx = row_context(vec![plain_layered(0.02)]);
    apply_catalogue_material(&mut ctx, None, None, &design);
    ctx.dirty = false;
    ctx.custom_materials = std::sync::Arc::new(vec![plain_layered(0.05)]);

    assert!(follow_changed_material(&mut ctx, "layered"));
    assert!(ctx.dirty);
    let shown = ctx.material_override.as_ref().expect("the override");
    assert!((shown.dispersion.n_d() - 1.60).abs() < 1e-4);
    let fresh = design
        .selection
        .as_ref()
        .expect("a selection")
        .apply_overrides(plain_layered(0.05));
    assert_eq!(
        shown.dispersion.delta_f_c().to_bits(),
        fresh.dispersion.delta_f_c().to_bits()
    );
    ctx.dirty = false;
    assert!(!follow_changed_material(&mut ctx, "layered"));
    assert!(!ctx.dirty);

    let mut pattern = template(TemplateId::Bicolor, PatternAxis::ACROSS);
    for at in pattern.unsolved_colors() {
        assert!(pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]));
    }
    overridden(&mut design, |selection| {
        selection.color_pattern_override = Some(pattern.clone());
    });
    let mut ctx = row_context(vec![plain_layered(0.02)]);
    apply_catalogue_material(&mut ctx, None, None, &design);
    ctx.custom_materials = std::sync::Arc::new(vec![plain_layered(0.05)]);
    assert!(follow_changed_material(&mut ctx, "layered"));
    let expected = apply_color_pattern(plain_layered(0.05), &pattern, 13.0).expect("applies");
    let shown = ctx.material_override.as_ref().expect("the override");
    assert_eq!(shown.zoning, expected.zoning);
}

#[test]
fn a_material_picked_for_the_row_stays() {
    let mut ctx = row_context(vec![plain_layered(0.02)]);
    apply_catalogue_material(&mut ctx, None, Some("Quartz"), &DesignFileMaterial::default());
    ctx.material_name = "Layered".to_owned();
    ctx.material_override = None;
    ctx.material_unresolved = None;
    ctx.dirty = false;

    assert!(!follow_changed_material(&mut ctx, "Layered"));
    assert_eq!(ctx.material_name, "Layered");
    assert!(ctx.material_override.is_none());
    assert!(ctx.dirty);

    ctx.dirty = false;
    assert!(!follow_changed_material(&mut ctx, "Other"));
    assert!(!ctx.dirty);
}

#[test]
fn a_refused_row_is_drawn_once_its_material_exists() {
    let mut ctx = row_context(Vec::new());
    let design = file_naming("Layered", None);
    apply_catalogue_material(&mut ctx, None, None, &design);
    assert!(ctx.material_unresolved.is_some());
    ctx.custom_materials = std::sync::Arc::new(vec![plain_layered(0.02)]);
    assert!(refresh_row_material(&mut ctx));
    assert_eq!(ctx.material_unresolved, None);
    let shown = ctx.material_override.as_ref().expect("the override");
    assert_eq!(shown.name, "Layered");

    let mut ctx = row_context(Vec::new());
    apply_catalogue_material(&mut ctx, None, None, &DesignFileMaterial::default());
    let refused = ctx.material_unresolved.clone();
    assert!(refused.is_some());
    ctx.custom_materials = std::sync::Arc::new(vec![plain_layered(0.02)]);
    assert!(!refresh_row_material(&mut ctx));
    assert_eq!(ctx.material_unresolved, refused);
}

#[test]
fn without_a_row_nothing_is_shown_again() {
    let row = std::sync::Arc::new(RowMaterial {
        preview_material: Some("Quartz".to_owned()),
        ..RowMaterial::default()
    });
    for (owner, held) in [
        (PlanesOwner::Editor { generation: 1 }, Some(row.clone())),
        (PlanesOwner::Catalogue { entry_id: 3 }, None),
        (PlanesOwner::Job { job_id: 3 }, Some(row)),
    ] {
        let mut ctx = RenderContext {
            planes_owner: owner,
            catalogue_row: held,
            material_name: "Ruby".to_owned(),
            material_override: Some(GemMaterial::ruby()),
            dirty: false,
            ..RenderContext::default()
        };
        assert!(!show_row_in_its_material(&mut ctx), "{owner:?}");
        assert_eq!(ctx.material_name, "Ruby");
        assert_eq!(ctx.material_override, Some(GemMaterial::ruby()));
        assert_eq!(ctx.material_unresolved, None);
        assert!(!ctx.dirty);
    }
}

#[test]
fn the_detail_view_refuses_what_the_batches_skip() {
    let mut ctx = RenderContext::default();
    let missing = file_naming("Deleted Custom Garnet", Some(8.0));
    let missing_sentence = "Material Deleted Custom Garnet is not in the library. Pick a material in the Stone tab, or save the custom material again.";
    let also_gone = "Material Also Gone is not in the library. Pick a material in the Stone tab, or save the custom material again.";
    let unusable = DesignFileMaterial {
        custom_snapshot: Some(CustomMaterialSnapshot::new(0.5, 0.02, 0.0, None, "Cubic", "Isotropic")),
        ..file_naming("Deleted Custom Garnet", Some(8.0))
    };
    let unnamed = DesignFileMaterial::default();
    let tourmaline = DesignFileMaterial {
        selection: Some(MaterialSelection {
            name: Some("Tourmaline".to_owned()),
            refractive_index_override: Some(1.01),
            ..MaterialSelection::none()
        }),
        custom_snapshot: None,
        girdle_mm: None,
    };
    let bad_index = MaterialProblem::IndexDoesNotFit { material: "Tourmaline".to_owned(), index: 1.01 }.sentence();

    for (design, index, persisted, message) in [
        (&missing, None, None, missing_sentence),
        (&missing, None, Some("Also Gone"), missing_sentence),
        (&unusable, Some("1.54"), Some("Quartz"), missing_sentence),
        (&unnamed, None, Some("Also Gone"), also_gone),
        (&tourmaline, None, None, bad_index.as_str()),
    ] {
        ctx.material_name = "Ruby".to_owned();
        ctx.material_override = Some(GemMaterial::ruby());
        assert_eq!(apply_catalogue_material(&mut ctx, index, persisted, design), None);
        assert!(ctx.material_name.is_empty() && ctx.material_override.is_none());
        assert_eq!(ctx.material_unresolved.as_deref(), Some(message));
        let width_mm: f32 = if design.girdle_mm.is_some() { 8.0 } else { 0.0 };
        assert_eq!(ctx.stone_width_mm.to_bits(), width_mm.to_bits());
    }

    for (design, persisted) in [(&missing, None), (&missing, Some("Quartz")), (&tourmaline, None)] {
        assert_eq!(apply_catalogue_material(&mut ctx, Some("1.54"), persisted, design).as_deref(), Some("Quartz"));
        assert!(ctx.material_unresolved.is_none());
    }
    for (index, message) in [
        (None, "This design records no usable refractive index,"),
        (Some("9.0"), "This design's refractive index (9.0000) matches no built-in preset"),
    ] {
        assert_eq!(apply_catalogue_material(&mut ctx, index, None, &unnamed), None);
        assert!(ctx.material_unresolved.as_deref().is_some_and(|text| text.starts_with(message)));
    }
}
