//! When a view color restarts the render, and how it is saved and restored.

use super::*;

#[test]
fn picking_a_view_colour_marks_the_render_dirty_only_when_it_applies() {
    let mut ctx = RenderContext {
        follows: unlinked(),
        dirty: false,
        ..Default::default()
    };
    let yellow = ViewColor::triple_only(YELLOW);
    update_context(&mut ctx, |c| c.view_body_color = Some(yellow.clone()));
    assert!(ctx.dirty, "a new color on a free view restarts the render");
    assert_eq!(ctx.view_body_color, Some(yellow.clone()));

    // The same color again changes nothing.
    ctx.dirty = false;
    update_context(&mut ctx, |c| c.view_body_color = Some(yellow.clone()));
    assert!(!ctx.dirty);

    // The same triple with band rows is a different color: the render restarts.
    let banded = ViewColor {
        triple: YELLOW,
        bands: Some(vec![[460.0, 45.0, 0.25]]),
        variant: None,
    };
    update_context(&mut ctx, |c| c.view_body_color = Some(banded));
    assert!(ctx.dirty, "the rows changed what the render shows");
    ctx.dirty = false;
    update_context(&mut ctx, |c| c.view_body_color = Some(yellow));

    // A variant is another color again, and the same variant twice is not a change.
    ctx.dirty = false;
    let variant = ViewColor::from_variant("Sapphire", named_choice());
    update_context(&mut ctx, |c| c.view_body_color = Some(variant.clone()));
    assert!(ctx.dirty, "a variant replaced the triple");
    ctx.dirty = false;
    update_context(&mut ctx, |c| c.view_body_color = Some(variant.clone()));
    assert!(!ctx.dirty);
    let mut other = named_choice();
    other.absorption.o_ray[0].peak = 0.09;
    update_context(&mut ctx, |c| {
        c.view_body_color = Some(ViewColor::from_variant("Sapphire", other));
    });
    assert!(ctx.dirty, "another tensor is another color");

    // While the linked open design drives the color the setting is dormant: changing
    // it, or the link, only restarts the render when what is shown really changes.
    ctx.dirty = false;
    ctx.planes_owner = PlanesOwner::Editor { generation: 1 };
    update_context(&mut ctx, |c| c.follows.material_linked = true);
    assert!(ctx.dirty, "the view color stopped applying");
    ctx.dirty = false;
    update_context(&mut ctx, |c| c.view_body_color = None);
    assert!(!ctx.dirty, "a dormant color is not a scene change");
}

#[test]
fn a_view_colour_is_saved_and_restored_as_triple_and_band_rows() {
    let rows = vec![[460.0f32, 45.0, 0.25], [580.0, 60.0, 0.1]];
    let banded = ViewColor {
        triple: YELLOW,
        bands: Some(rows.clone()),
        variant: None,
    };
    let (triple, bands, variant) = persisted_parts(Some(&banded));
    assert_eq!(
        (triple, bands.clone(), variant.clone()),
        (Some(YELLOW), Some(rows), None)
    );
    assert_eq!(restored_view_color(triple, bands, variant), Some(banded));

    let plain = ViewColor::triple_only(YELLOW);
    let (triple, bands, variant) = persisted_parts(Some(&plain));
    assert_eq!(
        (triple, bands.clone(), variant.clone()),
        (Some(YELLOW), None, None)
    );
    assert_eq!(restored_view_color(triple, bands, variant), Some(plain));

    assert_eq!(persisted_parts(None), (None, None, None));
    // Rows with no triple beside them, or an empty list, are not a color.
    assert_eq!(
        restored_view_color(None, Some(vec![[500.0, 40.0, 0.5]]), None),
        None
    );
    assert_eq!(
        restored_view_color(Some(YELLOW), Some(Vec::new()), None),
        Some(ViewColor::triple_only(YELLOW))
    );
}

#[test]
fn a_view_variant_is_saved_as_the_variant_alone_and_wins_over_old_entries() {
    let color = ViewColor::from_variant("Sapphire", named_choice());
    let (triple, bands, variant) = persisted_parts(Some(&color));
    assert_eq!(triple, None, "the legacy entries are cleared with it");
    assert_eq!(bands, None);
    assert_eq!(variant, Some(("Sapphire".to_owned(), named_choice())));
    assert_eq!(
        restored_view_color(triple, bands, variant.clone()),
        Some(color.clone())
    );
    // A file that holds both restores the variant.
    assert_eq!(
        restored_view_color(Some(YELLOW), Some(vec![[460.0, 45.0, 0.25]]), variant),
        Some(color)
    );
}

#[test]
fn a_view_variant_survives_a_settings_file_round_trip() {
    use crate::settings::model::AppSettings;

    let color = ViewColor::from_variant("Sapphire", named_choice());
    let (triple, bands, variant) = persisted_parts(Some(&color));
    let mut settings = AppSettings {
        render_body_color_override: triple,
        render_body_color_bands: bands,
        ..AppSettings::default()
    };
    settings.set_render_view_variant(
        variant
            .as_ref()
            .map(|(material, choice)| (material.as_str(), choice)),
    );
    let text = toml::to_string(&settings).expect("settings must serialize");
    let restored: AppSettings = toml::from_str(&text).expect("settings must parse");
    assert_eq!(
        restored_view_color(
            restored.render_body_color_override,
            restored.render_body_color_bands.clone(),
            restored.render_view_variant()
        ),
        Some(color)
    );
}

#[test]
fn a_settings_file_with_only_the_old_fields_restores_the_legacy_color_as_saved() {
    use crate::settings::model::AppSettings;

    let rows = vec![[460.0f32, 45.0, 0.25]];
    let old = AppSettings {
        render_body_color_override: Some(YELLOW),
        render_body_color_bands: Some(rows.clone()),
        ..AppSettings::default()
    };
    let text = toml::to_string(&old).expect("settings must serialize");
    let restored: AppSettings = toml::from_str(&text).expect("an old file must parse");
    let color = restored_view_color(
        restored.render_body_color_override,
        restored.render_body_color_bands.clone(),
        restored.render_view_variant(),
    )
    .expect("the legacy color restores");
    assert_eq!(color.triple, YELLOW);
    assert_eq!(color.bands, Some(rows));
    assert_eq!(color.variant, None);

    // Applied to a pleochroic host, the legacy color flattens it, as saved.
    let ctx = RenderContext {
        material_name: "Sapphire".to_string(),
        follows: unlinked(),
        view_body_color: Some(color),
        ..Default::default()
    };
    let tinted = ctx.tinted_material_override().expect("Sapphire resolves");
    assert_eq!(tinted.absorption_unit, AbsorptionUnit::PerMm);
    assert!(!tinted.absorption.is_pleochroic, "as saved: no pleochroism");
}
