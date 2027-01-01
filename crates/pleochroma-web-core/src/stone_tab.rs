//! The inspector's Stone tab: the material card's texts and its cards' data, without the window.
//!
//! The card shows the design's material name, its crystal family and dispersion (the shared
//! [`material_identity`] lines), the effective refractive index and the critical angle, in the
//! formats both front ends use. The desktop draws the same card in its side panel's Stone tab
//! (`apps/pleochroma-cut/ui/components/parameters_panel/stone_tab.slint`).
//!
//! The Crystal Axis card's data ([`axis_card_with`]) is the shared section
//! (`pleochroma_editor::crystal_axis`) for the material the linked render traces
//! ([`stone_material`]): the width direction of the solved stone ([`WidthCache`]) and the
//! material's color-named presets, from the page's [`ColorPresetMemo`].
//! The Play-of-Color (Schiller) card's data ([`structure_card`]) is the shared rule
//! (`pleochroma_editor::structure_card`) over the design's own structure.
//! The Clarity card's Inclusions data ([`clarity_card`]) is the shared rule
//! (`pleochroma_editor::inclusions`) for the material the linked render traces.
//! The Color Pattern card's data ([`pattern_card`]) is the shared capture rule and typical
//! zoning of `pleochroma_editor::color_pattern::stone` for the stone's own pattern, with the
//! two edits that store or clear a pattern on the design ([`stone_pattern_edit`],
//! [`stone_pattern_apply_edit`]).

use pleochroma::{geometry::meet_solver::SolvedTier, optics::materials::GemMaterial};
use pleochroma_cut_core::{
    AxisPreset, ColorPreset, CrystalAxis, Design, critical_angle_deg,
    crystal_axis::ColorPresetMemo, material::ColorMode,
};
use pleochroma_editor::{
    color_pattern::stone::{
        self as pattern_stone, CaptureFacts, CaptureMaterial, STONE_PATTERN_HINT,
        TYPICAL_STONE_CHANGED_HINT, TypicalState, axis_can_lay_layers_upright, capture_refusal,
        design_traced_material,
    },
    crystal_axis::{AxisSection, axis_section_with, has_crystal_axis},
    inclusions::{self, InclusionControls},
    material::material_title,
    material_reference::text::material_identity_with_data,
    solve_policy::design_to_gpu_planes_from_solved,
    stone_orientation::width_azimuth_deg_of_planes,
    structure_card::{self, OWN_STRUCTURE_TEXT, PATTERN_LABELS, StructureControls},
};

use crate::custom_material_store::StoredCustomMaterial;

pub use pleochroma_editor::color_pattern::stone::{
    StoneSource, stone_pattern_apply_edit, stone_pattern_edit, stone_source, stone_source_refusal,
    typical_pattern_edit,
};

#[cfg(test)]
mod tests;
#[cfg(test)]
mod tests_lessons;

/// What a typical zoning that was not applied because its stone changed says.
///
/// `expected_epoch` is the design it was built for, `open_epoch` the one open now. `None` when
/// the design was left (another one is open, or none): its answer is dropped without a word.
#[must_use]
pub const fn stale_typical_text(
    expected_epoch: u64,
    open_epoch: Option<u64>,
) -> Option<&'static str> {
    match open_epoch {
        Some(open) if open == expected_epoch => Some(TYPICAL_STONE_CHANGED_HINT),
        _ => None,
    }
}

/// The texts of the Stone tab's material card.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MaterialCard {
    /// The design's material name, "Custom RI" for an index without a name, or "No material"
    /// when it has neither or names "(none)".
    pub name: String,
    /// The crystal family line; empty without a known material.
    pub family: String,
    /// The B-G dispersion to three decimals; empty without a known material.
    pub dispersion: String,
    /// The Dispersion chip's tooltip; empty without a known material.
    pub dispersion_tip: String,
    /// The effective refractive index to four decimals (`1.7700`).
    pub effective_ri: String,
    /// The critical angle to two decimals with the degree sign (`34.42°`).
    pub critical: String,
}

/// The material card of `design` at the effective refractive index `n_d`.
#[must_use]
pub fn material_card(design: &Design, custom: &[GemMaterial], n_d: f64) -> MaterialCard {
    material_card_with_records(design, custom, &[], n_d)
}

/// The Stone tab card for a browser session with a local material library.
#[must_use]
pub fn material_card_with_records(
    design: &Design,
    custom: &[GemMaterial],
    records: &[StoredCustomMaterial],
    n_d: f64,
) -> MaterialCard {
    let name = match material_title(&design.material) {
        "" | "(none)" => "No material".to_owned(),
        title => title.to_owned(),
    };
    let data = crate::material_reference::data_for_name(records, &name);
    let identity = material_identity_with_data(design, custom, data.as_ref());
    MaterialCard {
        name,
        family: identity.family,
        dispersion: identity.dispersion,
        dispersion_tip: identity.dispersion_tip,
        effective_ri: format!("{n_d:.4}"),
        critical: format!("{:.2}\u{b0}", critical_angle_deg(n_d)),
    }
}

/// The material the linked render traces for `design`, before orientation.
///
/// The catalog material `design_stone_material` resolves (a custom material first, then a
/// built-in, or the built-in a nameless design's recorded refractive index matches within
/// tolerance) with the design's refractive-index and color overrides applied at the design's
/// girdle width. `None` when nothing resolves: an unknown name, an unusable index, or a nameless
/// design whose index matches no material.
#[must_use]
pub fn stone_material(design: &Design, custom: &[GemMaterial]) -> Option<GemMaterial> {
    design_traced_material(design, custom)
}

/// The Crystal Axis card: the shared section state and the preset buttons' texts and colors.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisCard {
    /// The name of the material the card's axis belongs to; empty when nothing resolves.
    pub material_name: String,
    /// The shared section state (`pleochroma_editor::crystal_axis::axis_section_with`).
    pub section: AxisSection,
    /// The geometry preset buttons' labels, in button order: Through the Table, In the Table
    /// Plane and, while the stone's width direction is known, Along the Width.
    pub geometry_labels: Vec<&'static str>,
    /// The geometry preset buttons' tooltips, in the same order.
    pub geometry_hints: Vec<&'static str>,
    /// The material's color-named presets' labels, in button order.
    pub color_labels: Vec<&'static str>,
    /// The face-up color of each color-named preset, 8-bit sRGB, in the same order.
    pub color_swatches: Vec<[u8; 3]>,
    /// The angle between the shown crystal axis and the table normal ("12\u{b0}"); empty
    /// without an axis.
    pub angle_text: String,
}

/// The Crystal Axis card for `design`, with the width direction of its solved stone when known
/// (`width_azimuth`, from [`WidthCache::width_azimuth`]).
///
/// The color-named presets come from `memo`, which the Stone tab shares with the Rough
/// Planner: they are worked out once per resolved material ([`stone_material`]), so a refresh
/// per slider tick or an unrelated refresh does not integrate the spectra again.
#[must_use]
pub fn axis_card_with(
    design: &Design,
    custom: &[GemMaterial],
    width_azimuth: Option<f64>,
    memo: &ColorPresetMemo,
) -> AxisCard {
    let material = stone_material(design, custom);
    let worked_out = material
        .as_ref()
        .filter(|material| has_crystal_axis(material))
        .map(|material| memo.presets(material));
    let presets: &[ColorPreset] = worked_out.as_deref().unwrap_or_default();
    card_of(design, material, width_azimuth, presets)
}

/// The card of `design` for `material` with its `presets` already worked out.
fn card_of(
    design: &Design,
    material: Option<GemMaterial>,
    width_azimuth: Option<f64>,
    presets: &[ColorPreset],
) -> AxisCard {
    let section = axis_section_with(
        &design.render_effects,
        material.as_ref(),
        width_azimuth,
        presets,
    );
    let geometry: Vec<AxisPreset> = AxisPreset::ALL
        .into_iter()
        .filter(|preset| preset.angles(width_azimuth).is_some())
        .collect();
    AxisCard {
        material_name: material.map_or_else(String::new, |gem| gem.name),
        geometry_labels: geometry.iter().map(|preset| preset.label()).collect(),
        geometry_hints: geometry.iter().map(|preset| preset.hint()).collect(),
        color_labels: section
            .color_presets
            .iter()
            .map(|preset| preset.id.label())
            .collect(),
        color_swatches: section
            .color_presets
            .iter()
            .map(|preset| preset.swatch_srgb)
            .collect(),
        angle_text: section
            .axis_angle_deg
            .map_or_else(String::new, |deg| format!("{deg:.0}\u{b0}")),
        section,
    }
}

/// The width direction of a solved stone, remembered per design generation.
///
/// The rotating-caliper measurement ([`width_azimuth_deg_of_planes`]) runs once for a design
/// generation; a refresh asks again without measuring. `None` while the stone is unsolved.
#[derive(Debug, Clone, Copy, Default)]
pub struct WidthCache {
    cached: Option<(u64, Option<f64>)>,
}

impl WidthCache {
    /// The azimuth, in degrees `[0, 180)`, of the width direction of `design` as `solved` solves
    /// it, measured once per `generation`; `None` while `solved` is `None`.
    #[must_use]
    pub fn width_azimuth(
        &mut self,
        generation: u64,
        design: &Design,
        solved: Option<&[SolvedTier]>,
    ) -> Option<f64> {
        let solved = solved?;
        if let Some((cached_generation, azimuth)) = self.cached
            && cached_generation == generation
        {
            return azimuth;
        }
        let planes = design_to_gpu_planes_from_solved(design, solved);
        let azimuth = width_azimuth_deg_of_planes(&planes);
        self.cached = Some((generation, azimuth));
        azimuth
    }
}

/// The Stone tab's Play-of-Color / Schiller card: what the card shows for a design and the
/// material it traces (`pleochroma_editor::structure_card`).
#[derive(Debug, Clone, PartialEq)]
pub struct StructureCard {
    /// Whether the card is drawn at all: the design's own structure is offered or the
    /// material carries its own.
    pub shown: bool,
    /// The card's title: "Schiller" for labradorite, "Play-of-Color" otherwise.
    pub title: &'static str,
    /// Whether the design's own structure is offered for the material: the switch and the
    /// controls. False for a material that only carries its own structure.
    pub controls_available: bool,
    /// Whether the material is a custom material with its own structure.
    pub own_structure: bool,
    /// The read-only line the card shows for a material's own structure.
    pub own_text: &'static str,
    /// The name of the material the card's structure belongs to; empty when none resolves.
    pub material_name: String,
    /// The controls that show the design's structure choice.
    pub controls: StructureControls,
    /// The pattern pills' labels, in control order.
    pub pattern_labels: [&'static str; 3],
}

/// The Play-of-Color / Schiller card for `design` on the materials `custom`.
#[must_use]
pub fn structure_card(design: &Design, custom: &[GemMaterial]) -> StructureCard {
    let material = stone_material(design, custom);
    let name = material.as_ref().map_or("", |gem| gem.name.as_str());
    let effects = &design.render_effects;
    let controls_available = structure_card::card_shown(name, effects);
    let own_structure = material
        .as_ref()
        .is_some_and(structure_card::has_own_structure);
    StructureCard {
        shown: controls_available || own_structure,
        title: structure_card::title_for(name),
        controls_available,
        own_structure,
        own_text: OWN_STRUCTURE_TEXT,
        material_name: name.to_owned(),
        controls: structure_card::controls_for(effects.structure.as_ref()),
        pattern_labels: PATTERN_LABELS,
    }
}

/// The card's shown, title and switch state read from a design alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StructureCardState {
    /// Whether the card is drawn.
    pub shown: bool,
    /// The card's title.
    pub title: &'static str,
    /// Whether the design's play-of-color is switched on.
    pub on: bool,
}

/// The card's shown, title and switch state from `design`'s own material (a built-in by name,
/// or the built-in its recorded refractive index matches) and its structure choice.
#[must_use]
pub fn structure_card_state(design: &Design) -> StructureCardState {
    let card = structure_card(design, &[]);
    StructureCardState {
        shown: card.shown,
        title: card.title,
        on: card.controls.on,
    }
}

/// The Stone tab's Clarity card: the Inclusions group under the Inclusion Haze row, for the
/// design and the material it traces (`pleochroma_editor::inclusions`).
#[derive(Debug, Clone, PartialEq)]
pub struct ClarityCard {
    /// The inclusion presets the material offers, in row order, each with whether it is
    /// blocked: a preset that waits for a Second Axis set for this stone with the Crystal Axis.
    pub rows: Vec<(&'static str, bool)>,
    /// The preset the design uses, "" for none.
    pub chosen: String,
    /// What the Inclusions controls hold (`pleochroma_editor::inclusions::InclusionControls`).
    pub controls: InclusionControls,
    /// The one plain sentence under the controls: why a preset waits, that the material has no
    /// preset, or that the saved preset is not one of this material's ("" for none).
    pub note: &'static str,
    /// How many inclusion families a custom material carries of its own; 0 for a built-in.
    pub own_count: usize,
    /// The read-only line naming a custom material's own families, "" for none.
    pub own_text: String,
}

/// The Clarity card for `design` on the materials `custom`: the presets of the material the
/// linked render traces, the design's inclusion controls, the note under them and a custom
/// material's own families.
#[must_use]
pub fn clarity_card(design: &Design, custom: &[GemMaterial]) -> ClarityCard {
    let material = stone_material(design, custom);
    let material_name = material.as_ref().map_or("", |gem| gem.name.as_str());
    let effects = &design.render_effects;
    let rows = inclusions::preset_rows_for(effects, material_name);
    let controls = inclusions::controls_for(effects.inclusions.as_ref());
    let note = inclusions::note_for(&rows, &controls.preset);
    let own_count = material.as_ref().map_or(0, inclusions::own_family_count);
    let own_text = inclusions::own_families_text(own_count);
    ClarityCard {
        rows,
        chosen: controls.preset.clone(),
        controls,
        note,
        own_count,
        own_text,
    }
}

/// The Stone tab's Color Pattern card: its capture state, pattern override and typical zoning.
///
/// The rules are `pleochroma_editor::color_pattern::stone`'s.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternCard {
    /// Whether the stone can be captured for the Color Pattern editor: its material resolves,
    /// no physics recipe sets its color and its stone is on view.
    pub enabled: bool,
    /// The hint under the card's caption, or the capture sentence saying why the card is off.
    pub hint: &'static str,
    /// Whether the design carries its own pattern override.
    pub overridden: bool,
    /// Whether the stone's pattern follows the Crystal Axis with layers across it, on a material
    /// that has such an axis.
    pub layers_across_axis: bool,
    /// The tilt of the shown Crystal Axis from the table normal, degrees: the design's own
    /// angles while the axis is set for this stone, else the resolved material's axis.
    pub axis_tilt_deg: f64,
    /// The species' typical patterns and the entry the stone's pattern came from.
    pub typical: TypicalState,
}

/// Whether `name` is a custom material of `records` with a physics color recipe.
///
/// Its color mode is Physics ([`ColorMode::is_physics`]), as the desktop's
/// `RenderContext::custom_material_physics` list says.
#[must_use]
pub fn physics_recipe_material(records: &[StoredCustomMaterial], name: &str) -> bool {
    records.iter().any(|stored| {
        stored.record.name.eq_ignore_ascii_case(name)
            && stored
                .record
                .color_recipe_json
                .as_deref()
                .and_then(ColorMode::from_json)
                .is_some_and(|mode| mode.is_physics())
    })
}

/// The Color Pattern card for `design` on the `custom` materials and `records` on view.
///
/// `has_planes` says the stone is solved (on view). The capture rules (`pleochroma_editor::color_pattern::stone::capture_refusal`) decide
/// whether the card can edit the stone's pattern and which sentence says why it is off; the
/// design's pattern override, the typical patterns of the species the design traces and the
/// tilt of the shown Crystal Axis fill the rest.
#[must_use]
pub fn pattern_card(
    design: &Design,
    custom: &[GemMaterial],
    records: &[StoredCustomMaterial],
    has_planes: bool,
) -> PatternCard {
    let material = stone_material(design, custom);
    let material_name = material.as_ref().map(|gem| gem.name.as_str());
    let capture_material = match material_name {
        Some(name) if physics_recipe_material(records, name) => CaptureMaterial::PhysicsRecipe,
        Some(name) => CaptureMaterial::Resolved(name),
        None => CaptureMaterial::Unknown,
    };
    let facts = CaptureFacts {
        material: capture_material,
        has_planes,
        has_design: true,
    };
    if let Some(refusal) = capture_refusal(&facts) {
        return PatternCard {
            enabled: false,
            hint: refusal.hint(),
            overridden: false,
            layers_across_axis: false,
            axis_tilt_deg: 0.0,
            typical: TypicalState::default(),
        };
    }
    let pattern = design.material.color_pattern_override.as_ref();
    let effects = &design.render_effects;
    let axis_tilt_deg = if effects.c_axis_override_enabled {
        effects.c_axis_tilt_deg
    } else {
        material.as_ref().map_or(0.0, |gem| {
            CrystalAxis::from_direction(gem.c_axis.as_dvec3()).tilt_deg()
        })
    };
    PatternCard {
        enabled: true,
        hint: STONE_PATTERN_HINT,
        overridden: pattern.is_some(),
        layers_across_axis: material
            .as_ref()
            .is_some_and(|gem| axis_can_lay_layers_upright(pattern, gem)),
        axis_tilt_deg,
        typical: pattern_stone::state_of(material_name.unwrap_or_default(), pattern),
    }
}
