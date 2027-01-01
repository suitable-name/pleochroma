//! The Color Pattern section of the material dialog: what `Zoning` shows about the selected
//! material's pattern (the summary, the zone strip and which buttons are offered).

use super::{
    colors::{SwatchStone, pattern_swatches},
    store::load_pattern,
};
use crate::{
    MainWindow, Zoning,
    gui::rough_colour::{
        material_zones::{built_in_zoning, zone_colors},
        store::{StoredZoning, load_material_zoning},
    },
};
use pleochroma_cut_core::material::{
    ColorMode, absorption_bands_from_json,
    pattern::{ColorPattern, PatternColor},
};
use pleochroma_editor::{
    color_pattern::{
        model::pattern_summary,
        section::{
            BUILT_IN_SUMMARY, STATE_BUILT_IN, STATE_HAS_PATTERN, SectionButton, SectionDecision,
            StoredLooks, StoredPatternInfo, button_refusal, section_decision, stored_zones_summary,
        },
    },
    lch_color::face_up_path_mm,
};
use pleochroma_vault::{db::sqlite::Database, model::material::CustomMaterialRow};
use slint::{Color, ComponentHandle, ModelRc, VecModel};

/// Everything the Color Pattern section needs from the library, read once. The default is a
/// material the library does not have.
#[derive(Debug, Default)]
pub struct StoredSection {
    pub(super) row: Option<CustomMaterialRow>,
    /// `None`: no pattern row. `Err`: a row this build cannot read, with the sentence.
    pub(super) pattern: Option<Result<ColorPattern, String>>,
    pub(super) zoning: Option<StoredZoning>,
}

impl StoredSection {
    /// The stored color zones, `None` when there are none or they cannot be read.
    #[must_use]
    pub const fn zoning(&self) -> Option<&StoredZoning> {
        self.zoning.as_ref()
    }
}

/// Reads what the section of material `name` shows. An unreadable zoning row counts as none.
#[must_use]
pub fn read_section(db: &Database, name: &str) -> StoredSection {
    StoredSection {
        row: db.get_custom_material(name).ok().flatten(),
        pattern: load_pattern(db, name)
            .map_err(|error| format!("{error:#}"))
            .transpose(),
        zoning: load_material_zoning(db, name).ok().flatten(),
    }
}

/// What the section shows for one material: the shared decision and the desktop's strip.
struct Section {
    decision: SectionDecision,
    summary: String,
    swatches: Vec<[u8; 3]>,
    base_locked: bool,
}

impl Section {
    /// A section with no summary and no strip.
    const fn plain(decision: SectionDecision) -> Self {
        Self {
            decision,
            summary: String::new(),
            swatches: Vec::new(),
            base_locked: false,
        }
    }
}

/// What the section's rule reads of the stored material, `None` when the library has no row.
fn stored_info(stored: &StoredSection) -> Option<StoredPatternInfo> {
    stored.row.as_ref().map(|row| StoredPatternInfo {
        looks: StoredLooks {
            // A stored pattern this build cannot read is still a stored pattern: it is offered
            // for editing (which says why it cannot open) and removing, not overwritten by
            // "Add Pattern".
            pattern: stored.pattern.is_some(),
            zoning: stored.zoning.is_some(),
        },
        // Only an active physics recipe owns the color; a stored Fantasy mode is a plain
        // color.
        physics_recipe: row
            .color_recipe_json
            .as_deref()
            .and_then(ColorMode::from_json)
            .is_some_and(|mode| mode.is_physics()),
        color_is_bands: row
            .absorption_bands_json
            .as_deref()
            .and_then(absorption_bands_from_json)
            .is_some_and(|bands| !bands.is_empty()),
    })
}

/// Why the callback of `button` must neither open nor write for material `name`, or `None`
/// when its section offers the button.
pub(super) fn refusal(
    stored: &StoredSection,
    name: &str,
    button: SectionButton,
) -> Option<&'static str> {
    button_refusal(
        stored_info(stored).as_ref(),
        built_in_zoning(name).is_some(),
        button,
    )
}

/// Works out the section for material `name` at the stone width `width` (millimeters).
fn section_of(stored: &StoredSection, name: &str, width: f32) -> Section {
    let info = stored_info(stored);
    let decision = section_decision(info.as_ref(), built_in_zoning(name).is_some());
    if stored.row.is_none() {
        // A built-in: only Ametrine has zones, and they are shown read-only.
        if decision.state != STATE_BUILT_IN {
            return Section::plain(decision);
        }
        return Section {
            summary: BUILT_IN_SUMMARY.to_owned(),
            swatches: zone_colors(stored.zoning(), name, width),
            ..Section::plain(decision)
        };
    }
    if decision.state != STATE_HAS_PATTERN {
        return Section::plain(decision);
    }
    match &stored.pattern {
        Some(Ok(pattern)) => Section {
            summary: pattern_summary(pattern),
            // The library row's own material is not at hand here: a variant zone shows its
            // unpolarised color at the face-up path of this stone width.
            swatches: pattern_swatches(
                pattern,
                &SwatchStone {
                    path_mm: face_up_path_mm(Some(f64::from(width))),
                    width_mm: f64::from(width),
                    host: None,
                },
            )
            .into_iter()
            .map(|swatch| swatch.blend)
            .collect(),
            // Two or three colors, or a variant: edited in the pattern editor only.
            base_locked: !matches!(pattern.base.color, PatternColor::Single(_)),
            ..Section::plain(decision)
        },
        None => Section {
            summary: stored.zoning().map_or_else(String::new, |zoned| {
                stored_zones_summary(zoned.zoning.zones.len() + 1, zoned.relative_to_stone)
            }),
            swatches: zone_colors(stored.zoning(), name, width),
            ..Section::plain(decision)
        },
        Some(Err(error)) => Section {
            summary: error.clone(),
            swatches: zone_colors(stored.zoning(), name, width),
            ..Section::plain(decision)
        },
    }
}

/// Fills the dialog's Color Pattern section for the selected material `name` from what was
/// read of it, for a stone `width_mm` wide (`0` means the default width).
pub fn present_section(ui: &MainWindow, name: &str, stored: &StoredSection, width_mm: f32) {
    let section = section_of(stored, name, width_mm);
    let zoning = ui.global::<Zoning>();
    let decision = section.decision;
    zoning.set_pattern_state(decision.state);
    zoning.set_pattern_can_add(decision.buttons.add);
    zoning.set_pattern_can_edit(decision.buttons.edit);
    zoning.set_pattern_can_remove(decision.buttons.remove);
    zoning.set_pattern_summary(section.summary.into());
    zoning.set_pattern_swatches(ModelRc::new(VecModel::from(
        section
            .swatches
            .into_iter()
            .map(|rgb| Color::from_rgb_u8(rgb[0], rgb[1], rgb[2]))
            .collect::<Vec<_>>(),
    )));
    zoning.set_base_color_locked(section.base_locked);
    zoning.set_base_color_locked_note(if section.base_locked {
        "Edit this color in the pattern editor.".into()
    } else {
        "".into()
    });
    zoning.set_show_relative_to_stone(decision.show_relative);
}

#[cfg(test)]
mod tests;
