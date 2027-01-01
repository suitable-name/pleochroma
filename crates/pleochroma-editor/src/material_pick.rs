//! How a material pick edits the design.
//!
//! A pick in a material combo or an explicit "use this material" action changes the stone's
//! material and, when the pick changes the material to one whose look is a design effect
//! (precious opal's play-of-color, labradorite's schiller, moonstone's adularescence, white
//! opal's milky body), that effect switched on in the same undo step. The look the stone got
//! from the material it leaves is switched off in that step too, as long as it was not
//! changed since.
//!
//! [`combo_pick_edit`] is the whole transition of a material combo pick, for the desktop's
//! and the browser's Stone tab.
//!
//! The module also holds the selection of a list pick ([`picked_selection`]) and the one an
//! explicit "use this material" action makes ([`named_material`]), the color fields a material pick drops ([`clear_colour_fields`]),
//! the lookup that tells a custom material with color zones from a plain one
//! ([`names_zoned_material`]), and the rule that tells a zoned design from a plain one
//! ([`is_zoned_design`]).

use pleochroma::{optics::materials::GemMaterial, render_setup::find_material};
use pleochroma_cut_core::{Design, Edit, MaterialSelection};

use crate::{loading::ri_override_for_material_pick, material::same_material};

mod custom_index;
pub use custom_index::{CustomRiQuestion, typed_index_selection};

/// The edit a pick of `material` on `design` makes in one undo step.
///
/// The material comes first. When the pick changes the material to one whose look is a
/// design effect (precious opal's play-of-color, labradorite's schiller, moonstone's
/// adularescence, white opal's milky body), that effect is switched on in the same undo step
/// (`StoneRenderEffects::with_material_look`). The look the stone got from the material it
/// leaves is switched off in that step too, as long as it was not changed since
/// (`StoneRenderEffects::without_material_look`): a material list applies every entry the
/// arrow keys pass, and a sapphire must not keep the schiller of the labradorite above it.
/// The refresh after the edit pushes the effects to the Stone tab's controls and the render
/// context.
///
/// The edit is the plain `Edit::SetMaterial` when the render effects do not change, else a
/// batch of the material first and the render effects second.
#[must_use]
pub fn material_pick_edit(design: &Design, material: MaterialSelection) -> Edit {
    let mut steps = material_pick_edits(design, material);
    if steps.len() == 1 {
        steps.remove(0)
    } else {
        Edit::Batch(steps)
    }
}

/// The selection a pick of `name` in a material list makes of the design's; `None` is "(none)".
///
/// The material the design has already (the names match without case) keeps its index and its
/// color. Another material brings its own color and never the index of the material it replaces:
/// only the first name of a design keeps the index its schedule records
/// (`ri_override_for_material_pick`). "(none)" has no index at all. The specific gravity stays.
#[must_use]
pub fn picked_selection(design: &Design, name: Option<&str>) -> MaterialSelection {
    let current = &design.material;
    let mut material = current.clone();
    material.name = name.map(str::to_owned);
    let same = same_material(name, current.name.as_deref());
    if !same {
        clear_colour_fields(&mut material);
    }
    if !same || name.is_none() {
        material.refractive_index_override = ri_override_for_material_pick(
            name,
            current.name.as_deref(),
            design.meta.refractive_index,
        );
    }
    material
}

/// The edit a pick of `material` in a material combo makes on `design`.
///
/// The index in `material` is applied as it is: [`picked_selection`] decides it. A pick of a
/// zoned custom material of `custom` drops the color fields, and the render effects follow as
/// [`material_pick_edit`] says. Everything the cutter set and the pick does not replace stays.
#[must_use]
pub fn combo_pick_edit(
    design: &Design,
    mut material: MaterialSelection,
    custom: &[GemMaterial],
) -> Edit {
    // A zoned material's color is its zones: the color combo is greyed beside it, so its
    // stale pick must not be saved on the design.
    if names_zoned_material(custom, material.name.as_deref()) {
        clear_colour_fields(&mut material);
    }
    material_pick_edit(design, material)
}

/// Whether `edit` only writes the selection `design` already holds.
///
/// A pick that chose nothing new (the same row again, the same color tile) is such an edit: a
/// front end applies nothing for it, so it makes no undo step.
#[must_use]
pub fn repeats_selection(design: &Design, edit: &Edit) -> bool {
    matches!(edit, Edit::SetMaterial { material } if **material == design.material)
}

/// The steps of [`material_pick_edit`] as a list: the material first, then the render effects
/// when the look changes.
///
/// An explicit route (Save & Apply, the planner's "Use Color", the variant route) can splice
/// these steps into its own batch, so every route to a material shares one look cleanup.
#[must_use]
pub fn material_pick_edits(design: &Design, material: MaterialSelection) -> Vec<Edit> {
    let look = if material.name == design.material.name {
        None
    } else {
        let left = design
            .material
            .name
            .as_deref()
            .map_or(design.render_effects, |old| {
                design.render_effects.without_material_look(old)
            });
        let next = material
            .name
            .as_deref()
            .and_then(|name| left.with_material_look(name))
            .unwrap_or(left);
        (next != design.render_effects).then_some(next)
    };
    let set = Edit::SetMaterial {
        material: Box::new(material),
    };
    match look {
        Some(effects) => vec![set, Edit::SetRenderEffects { effects }],
        None => vec![set],
    }
}

/// The selection `current` becomes when the material called `name` is chosen by an explicit
/// action (Save & Apply, the planner's "Use Color").
///
/// The new name, the RI rule of a plain material pick (`ri_override_for_material_pick`), and
/// no body-color override, since the chosen material brings its own color. The
/// specific-gravity override stays. Choosing the material the design already names is not a
/// change of material, so the design's own index stays too.
#[must_use]
pub fn named_material(
    current: &MaterialSelection,
    legacy_ri: f64,
    name: &str,
) -> MaterialSelection {
    let mut material = current.clone();
    material.name = Some(name.to_string());
    if current.name.as_deref() != Some(name) {
        material.refractive_index_override =
            ri_override_for_material_pick(Some(name), current.name.as_deref(), legacy_ri);
    }
    clear_colour_fields(&mut material);
    material
}

/// Drops every body-color field of `material`: triple, bands, path scale, color variant and
/// the stone's own color pattern.
///
/// The chosen material brings its own color. Used by the explicit "use this material" path
/// and by a pick of a zoned custom material, whose color is its zones.
pub fn clear_colour_fields(material: &mut MaterialSelection) {
    material.body_color_override = None;
    material.body_color_bands_override = None;
    material.absorption_path_scale_override = None;
    material.color_variant_override = None;
    material.color_pattern_override = None;
}

/// Whether `name` is a custom material with color zones in `materials`. Its color is its
/// zones, so a body-color override picked beside it must not be stored on the design.
#[must_use]
pub fn names_zoned_material(materials: &[GemMaterial], name: Option<&str>) -> bool {
    name.is_some_and(|name| {
        materials
            .iter()
            .any(|m| m.zoning.is_some() && m.name.eq_ignore_ascii_case(name))
    })
}

/// Whether `design`'s material has color zones.
///
/// That is the design's own stone color pattern, or a material that names a zoned material
/// of `custom` or the built-ins (the built-in Ametrine, or a custom material with zones).
///
/// A zoned design's color comes from its zones, so its body-color override does not apply
/// (the cut-core `MaterialSelection::apply_overrides` ignores it) and the Stone tab greys the
/// color tiles out with a note.
#[must_use]
pub fn is_zoned_design(design: &Design, custom: &[GemMaterial]) -> bool {
    design.material.color_pattern_override.is_some()
        || design.material.name.as_deref().is_some_and(|name| {
            find_material(custom, name).is_some_and(|material| material.zoning.is_some())
        })
}

#[cfg(test)]
mod tests;
