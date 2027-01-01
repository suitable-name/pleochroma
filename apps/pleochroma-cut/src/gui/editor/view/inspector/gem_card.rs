//! The Stone tab's identity card: the material's family line, dispersion chip and the gem facts
//! (specific gravity, Mohs, toughness, cleavage) of [`push_gem_card`].

use crate::{EditorModel, MainWindow, bridge::render_thread::RenderContext};
use pleochroma::{optics::materials::GemMaterial, render_setup::find_material};
use pleochroma_cut_core::{Design, critical_angle_deg, material::built_in_specific_gravity};
use pleochroma_editor::material_reference::{
    CustomGemData, GemFacts, Origin, dispersion_chip_text,
    facts::{cleavage_warns, toughness_chip_text},
    text::{dispersion_chip_tooltip, family_line_with_data},
};
use slint::ComponentHandle;

/// The material called `name` and where it comes from: a custom material first, then a built-in.
pub(super) fn material_with_origin<'a>(
    name: &str,
    custom: &'a [GemMaterial],
) -> Option<(&'a GemMaterial, Origin)> {
    let material = find_material(custom, name)?;
    let origin = if custom.iter().any(|entry| entry.name.eq_ignore_ascii_case(name)) {
        Origin::Custom
    } else {
        Origin::Natural
    };
    Some((material, origin))
}

/// The Stone tab's identity card lines: the crystal family of the design's material
/// (`Trigonal · uniaxial (-) · built-in`, the shared `family_line`), its dispersion in the
/// B-G convention (`0.044`) and that chip's tooltip. All three are empty while the design names
/// no known material.
pub(super) fn material_identity(design: &Design, ctx: &RenderContext) -> (String, String, String) {
    let Some((material, origin)) = design
        .material
        .name
        .as_deref()
        .and_then(|name| material_with_origin(name, &ctx.custom_materials))
    else {
        return (String::new(), String::new(), String::new());
    };
    (
        family_line_with_data(material, origin, ctx.custom_gem_data(&material.name)),
        dispersion_chip_text(material),
        dispersion_chip_tooltip(material),
    )
}

/// The material facts of the Stone tab's identity card (and the library card) as display text.
/// Every field is empty while no source gives the value, and the card leaves it out.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct GemChips {
    /// The material the facts describe.
    pub(super) name: String,
    /// The refractive index (`1.6200`), for the library card, which has no design to read it from.
    pub(super) ri: String,
    /// The critical angle (`38.10°`), for the library card.
    pub(super) critical: String,
    /// The dispersion in the B-G convention (`0.014`), for the library card.
    pub(super) dispersion: String,
    /// The specific gravity (`3.53`).
    pub(super) sg: String,
    /// The Mohs figure (`8`, `7.5–8`).
    pub(super) mohs: String,
    /// The whole toughness chip (`Toughness Poor`), from `toughness_chip_text`.
    pub(super) toughness: String,
    /// The cleavage (`perfect basal {001}`).
    pub(super) cleavage: String,
    /// Whether the cleavage is a cutting risk (`cleavage_warns`).
    pub(super) cleavage_warns: bool,
    /// Whether this is a custom material with no gem data at all.
    pub(super) empty: bool,
}

/// The cleavage line's text: a built-in material's cleavage starts in lower case (`perfect basal
/// {001}`, `none`); a custom material's own words stay as the user typed them.
fn cleavage_text(facts: &GemFacts) -> String {
    let Some(cleavage) = facts.cleavage.as_deref().map(str::trim) else {
        return String::new();
    };
    if facts.user_entered {
        return cleavage.to_owned();
    }
    let mut chars = cleavage.chars();
    chars
        .next()
        .map_or_default(|c| c.to_lowercase().chain(chars).collect())
}

/// The specific gravity chip's figure (`3.53`): the representative value of a built-in material
/// or the figure the user entered for a custom one (`custom_sg`). `None` when none is recorded.
fn sg_figure(name: &str, is_custom: bool, custom_sg: Option<f64>) -> Option<String> {
    if is_custom {
        return custom_sg.map(|sg| format!("{sg:.2}"));
    }
    built_in_specific_gravity(name).map(|sg| format!("{:.2}", sg.representative))
}

/// The identity-card facts of `material` (`name` as the design or the library view names it).
/// `custom_sg` is the specific gravity the user entered for a custom material.
pub(super) fn gem_chips(
    name: &str,
    material: &GemMaterial,
    origin: Origin,
    facts: &GemFacts,
    custom_sg: Option<f64>,
) -> GemChips {
    let is_custom = origin == Origin::Custom;
    let sg = sg_figure(&material.name, is_custom, custom_sg);
    let n_d = f64::from(material.dispersion.n_d());
    GemChips {
        name: name.to_owned(),
        ri: format!("{n_d:.4}"),
        critical: format!("{:.2}\u{b0}", critical_angle_deg(n_d)),
        dispersion: dispersion_chip_text(material),
        empty: is_custom && facts.is_empty() && sg.is_none(),
        sg: sg.unwrap_or_default(),
        mohs: facts.hardness.clone().unwrap_or_default(),
        toughness: toughness_chip_text(facts).unwrap_or_default(),
        cleavage: cleavage_text(facts),
        cleavage_warns: cleavage_warns(facts),
    }
}

/// Pushes the identity card's material facts for the material called `name`: the card is hidden
/// while `name` is `None` or names no known material. Called for the design's material by
/// `refresh_design_settings` and for the material a library design is shown in by the
/// library view. `custom_gem` is `RenderContext::custom_material_gem_data` and `custom_sg` is
/// `RenderContext::custom_material_specific_gravity`: the figures the user entered for a custom
/// material.
pub(in crate::gui) fn push_gem_card(
    ui: &MainWindow,
    name: Option<&str>,
    custom: &[GemMaterial],
    custom_gem: &[(String, CustomGemData)],
    custom_sg: &[(String, f64)],
) {
    let model = ui.global::<EditorModel>();
    let card = name.and_then(|name| {
        let (material, origin) = material_with_origin(name, custom)?;
        let entered = custom_gem
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&material.name))
            .map(|(_, data)| data);
        let sg = custom_sg
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(&material.name))
            .map(|(_, sg)| *sg);
        let facts = GemFacts::for_material(&material.name, origin == Origin::Custom, entered);
        Some(gem_chips(&material.name, material, origin, &facts, sg))
    });
    let shown = card.is_some();
    let card = card.unwrap_or_default();
    model.set_gem_card_shown(shown);
    model.set_gem_name(card.name.into());
    model.set_gem_ri(card.ri.into());
    model.set_gem_critical(card.critical.into());
    model.set_gem_dispersion(card.dispersion.into());
    model.set_gem_sg(card.sg.into());
    model.set_gem_mohs(card.mohs.into());
    model.set_gem_toughness(card.toughness.into());
    model.set_gem_cleavage(card.cleavage.into());
    model.set_gem_cleavage_warns(card.cleavage_warns);
    model.set_gem_empty(card.empty);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn material_origin_follows_the_catalog_entry() {
        let custom = [GemMaterial::new_custom("Ruby", 1.9, 0.02, 0.0, [0.0; 3])];
        assert!(matches!(material_with_origin("ruby", &custom), Some((_, Origin::Custom))));
        assert!(matches!(material_with_origin("ruby", &[]), Some((_, Origin::Natural))));
        assert!(material_with_origin("Nowhere", &custom).is_none());
    }
}
