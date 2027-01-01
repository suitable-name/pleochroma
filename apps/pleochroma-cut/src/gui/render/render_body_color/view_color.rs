//! The view-only color: which one applies, how it is remembered and how it is stored.
//!
//! A view-only color is `RenderContext::view_body_color` (a [`ViewColor`]: a color variant
//! snapshot, or for the colors saved before variants the legacy triple plus its seven-band rows),
//! remembered in `AppSettings::render_body_color_variant` (or, for a legacy color,
//! `render_body_color_override` and `render_body_color_bands`) and never written to a design.

use std::sync::{Arc, Mutex};

use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::material::VariantChoice;

use super::ColorOverride;
use crate::{
    bridge::render_thread::{RenderContext, ViewColor},
    settings::SettingsPersister,
};

/// The view color that applies to `host`: a variant that does not fit it
/// (`ViewVariant::fits`) is dormant, so nothing is shown for it (the render keeps the host's own
/// color). A legacy color always applies.
pub(super) fn applicable_view_color(
    color: Option<ViewColor>,
    host: Option<&GemMaterial>,
) -> Option<ViewColor> {
    color.filter(|color| {
        color
            .variant
            .as_ref()
            .is_none_or(|variant| host.is_none_or(|host| variant.fits(host)))
    })
}

/// Applies `change` to the render context and marks the render dirty only when the color
/// the render pipeline applies actually moved (a dormant view color is not a scene change).
pub(super) fn update_context(ctx: &mut RenderContext, change: impl FnOnce(&mut RenderContext)) {
    let before = ctx.effective_view_body_color().cloned();
    change(ctx);
    if ctx.effective_view_body_color() != before.as_ref() {
        ctx.dirty = true;
    }
}

/// The three settings entries a view color is saved in: the legacy triple, the legacy band rows
/// (`None` for no rows, and for an empty list) and the variant (the material it was picked for and
/// its snapshot). A variant color writes only the variant: the legacy entries are cleared with it,
/// like the builders of a design's selection do.
type PersistedParts = (
    ColorOverride,
    Option<Vec<[f32; 3]>>,
    Option<(String, VariantChoice)>,
);

/// The settings entries of `color` ([`PersistedParts`]).
pub(super) fn persisted_parts(color: Option<&ViewColor>) -> PersistedParts {
    let Some(color) = color else {
        return (None, None, None);
    };
    if let Some(variant) = &color.variant {
        return (
            None,
            None,
            Some((variant.material.clone(), variant.choice.clone())),
        );
    }
    (
        Some(color.triple),
        color.band_rows().map(<[_]>::to_vec),
        None,
    )
}

/// The view color the settings entries restore: a variant wins over the legacy entries, and the
/// band rows only count beside a triple.
pub(super) fn restored_view_color(
    triple: ColorOverride,
    bands: Option<Vec<[f32; 3]>>,
    variant: Option<(String, VariantChoice)>,
) -> Option<ViewColor> {
    if let Some((material, choice)) = variant {
        return Some(ViewColor::from_variant(material, choice));
    }
    let triple = triple?;
    Some(ViewColor {
        triple,
        bands: bands.filter(|rows| !rows.is_empty()),
        variant: None,
    })
}

/// Saves `color` (every key) in the settings file.
fn persist_view_color(color: Option<&ViewColor>) {
    if let Some(persister) = SettingsPersister::installed_for_this_thread() {
        let (triple, bands, variant) = persisted_parts(color);
        persister.update(|file| {
            file.settings.render_body_color_override = triple;
            file.settings.render_body_color_bands = bands;
            file.settings.set_render_view_variant(
                variant
                    .as_ref()
                    .map(|(material, choice)| (material.as_str(), choice)),
            );
        });
    }
}

/// Forgets the remembered view-only color (context and settings file). Called when a material
/// preview starts or ends, so a tint from an earlier preview never colors the next one.
pub fn clear_view_color(render_ctx: &Arc<Mutex<RenderContext>>) {
    update_context(&mut RenderContext::lock(render_ctx), |ctx| {
        ctx.view_body_color = None;
    });
    persist_view_color(None);
}

/// Makes `color` the view-only color (context, dirty flag, settings file); a pattern scoped to
/// the preview gives way to it.
pub(super) fn store_view_color(render_ctx: &Arc<Mutex<RenderContext>>, color: Option<ViewColor>) {
    persist_view_color(color.as_ref());
    update_context(&mut RenderContext::lock(render_ctx), |ctx| {
        let _ = ctx.set_view_color_pattern(None);
        ctx.view_body_color = color;
    });
}
