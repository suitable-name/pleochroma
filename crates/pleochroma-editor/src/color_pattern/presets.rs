//! The presets of the Color Pattern window: the built-in presets, written in code, and the rules
//! for the ones the cutter saved.
//!
//! The built-in presets are the templates, "Ametrine" and "Watermelon Tourmaline". Each front
//! end keeps the saved ones in its own store. The gallery's My Presets section lists the
//! built-in ones that are not templates, then the saved ones, and only a saved one can be
//! deleted.
//!
//! A preset carries the band rows solved for the reference path of the material it was made on.
//! Applied to another material it keeps those rows and does not solve again.

use pleochroma_cut_core::material::pattern::{
    ColorPattern, PatternAxis, PatternColor, TemplateId, ZoneColor, template, typical_patterns,
};

/// Amethyst purple, `[L*, C*, h]`; the typical patterns' Split and Sectors take the same seed.
const AMETHYST: [f64; 3] = [46.0, 45.0, 305.0];
/// Citrine yellow, `[L*, C*, h]`; the typical patterns' Split and Sectors take the same seed.
const CITRINE: [f64; 3] = [84.0, 58.0, 85.0];

/// One preset.
#[derive(Debug, Clone, PartialEq)]
pub struct Preset {
    /// The name shown in the gallery.
    pub name: String,
    /// The pattern it applies.
    pub pattern: ColorPattern,
    /// It ships with the program, so it cannot be deleted.
    pub built_in: bool,
}

/// A one-color zone with `lch` and no band rows yet.
const fn unsolved(lch: [f64; 3]) -> PatternColor {
    PatternColor::Single(ZoneColor::unsolved(lch))
}

/// The presets that ship with the program: every template, then "Ametrine" (two halves, amethyst
/// and citrine) and "Watermelon Tourmaline" (a pink core in a green rim).
#[must_use]
pub fn built_in_presets() -> Vec<Preset> {
    let mut presets: Vec<Preset> = TemplateId::ALL
        .into_iter()
        .map(|id| Preset {
            name: id.label().to_owned(),
            pattern: template(id, PatternAxis::TABLE_NORMAL),
            built_in: true,
        })
        .collect();
    let mut ametrine = template(TemplateId::Split, PatternAxis::TABLE_NORMAL);
    "Amethyst".clone_into(&mut ametrine.base.name);
    ametrine.base.color = unsolved(AMETHYST);
    if let Some(zone) = ametrine.zones.first_mut() {
        "Citrine".clone_into(&mut zone.name);
        zone.color = unsolved(CITRINE);
    }
    presets.push(Preset {
        name: "Ametrine".to_owned(),
        pattern: ametrine,
        built_in: true,
    });
    presets.push(Preset {
        name: "Watermelon Tourmaline".to_owned(),
        pattern: template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL),
        built_in: true,
    });
    presets
}

/// The presets of the gallery's My Presets section.
///
/// The built-in ones that are no template (the templates have their own section, so a preset
/// that is one would show twice), then the saved ones. A tile index of the gallery is an index
/// into this list.
#[must_use]
pub fn gallery_presets(saved: &[(String, ColorPattern)]) -> Vec<Preset> {
    let templates: Vec<ColorPattern> = TemplateId::ALL
        .into_iter()
        .map(|id| template(id, PatternAxis::TABLE_NORMAL))
        .collect();
    let mut all: Vec<Preset> = built_in_presets()
        .into_iter()
        .filter(|preset| !templates.contains(&preset.pattern))
        .collect();
    all.extend(saved.iter().map(|(name, pattern)| Preset {
        name: name.clone(),
        pattern: pattern.clone(),
        built_in: false,
    }));
    all
}

/// The preset of gallery tile `index`.
#[must_use]
pub fn gallery_preset_at(saved: &[(String, ColorPattern)], index: i32) -> Option<Preset> {
    let at = usize::try_from(index).ok()?;
    gallery_presets(saved).into_iter().nth(at)
}

/// The templates the gallery lists for the stone named `material_name`.
///
/// Every template except the ones the stone's typical patterns already show (a typical pattern
/// of the same label is the stone's own version of it). A tile index of the Templates section is
/// an index into this list.
#[must_use]
pub fn gallery_templates(material_name: &str) -> Vec<TemplateId> {
    let typical = typical_patterns(material_name);
    TemplateId::ALL
        .into_iter()
        .filter(|id| typical.iter().all(|entry| entry.label != id.label()))
        .collect()
}

/// The section title of the typical patterns ("Typical for Tourmaline"); empty when the
/// species has none.
#[must_use]
pub fn typical_section(material_name: &str) -> String {
    if typical_patterns(material_name).is_empty() {
        String::new()
    } else {
        format!("Typical for {}", material_name.trim())
    }
}

/// What a stored preset row is to this build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PresetState {
    /// It decodes.
    Readable,
    /// A newer Pleochroma wrote it: it is kept untouched.
    Newer,
    /// Its text does not decode (damaged): nothing in it can be used.
    Damaged,
}

/// The question before a saved preset is deleted.
#[must_use]
pub fn delete_preset_sentence(name: &str) -> String {
    format!("Delete the preset '{name}'? It cannot be undone.")
}

/// The sentence that offers deleting an unreadable (damaged) preset.
#[must_use]
pub fn damaged_preset_sentence(name: &str) -> String {
    format!("The preset '{name}' is unreadable. Deleting it removes it for good.")
}

/// The sentence that refuses touching a preset a newer Pleochroma wrote.
#[must_use]
pub fn newer_preset_sentence(name: &str) -> String {
    format!(
        "The preset '{name}' was saved by a newer Pleochroma. Use the newer Pleochroma to change it."
    )
}

/// What a delete request for the preset with the stable key `key` (its stored name) leads to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeletePlan {
    /// No such preset.
    Missing,
    /// A built-in preset ships with the program.
    BuiltIn,
    /// A saved preset, readable or damaged: the sentence is shown and the cutter confirms.
    Confirm(PresetDeletePrompt),
    /// A preset a newer Pleochroma wrote: only the refusal sentence is shown.
    Refused(PresetDeletePrompt),
}

/// The sentence of a delete bar, and whether it offers the Delete button.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PresetDeletePrompt {
    /// The stored name of the preset the bar is about.
    pub name: String,
    /// What the bar says.
    pub sentence: String,
    /// The bar offers Delete (a refusal only offers Close).
    pub can_delete: bool,
}

/// The plan for deleting preset `key`: by its stored name, never by a tile index, so a list
/// that changed under the pointer cannot delete another preset. No preset is deleted without
/// the cutter's answer.
#[must_use]
pub fn delete_plan(
    saved: &[(String, ColorPattern)],
    unreadable: &[(String, PresetState)],
    key: &str,
) -> DeletePlan {
    if saved.iter().any(|(name, _)| name == key) {
        return DeletePlan::Confirm(PresetDeletePrompt {
            name: key.to_owned(),
            sentence: delete_preset_sentence(key),
            can_delete: true,
        });
    }
    if let Some((name, state)) = unreadable.iter().find(|(name, _)| name == key) {
        return match state {
            PresetState::Damaged => DeletePlan::Confirm(PresetDeletePrompt {
                name: name.clone(),
                sentence: damaged_preset_sentence(name),
                can_delete: true,
            }),
            PresetState::Newer => DeletePlan::Refused(PresetDeletePrompt {
                name: name.clone(),
                sentence: newer_preset_sentence(name),
                can_delete: false,
            }),
            PresetState::Readable => DeletePlan::Missing,
        };
    }
    if is_built_in_name(key) {
        DeletePlan::BuiltIn
    } else {
        DeletePlan::Missing
    }
}

/// Whether `name` is the name of a built-in preset (ASCII case ignored): a saved preset may not
/// take it.
#[must_use]
pub fn is_built_in_name(name: &str) -> bool {
    built_in_presets()
        .iter()
        .any(|preset| preset.name.eq_ignore_ascii_case(name.trim()))
}

/// A name for a new preset of `pattern` that no preset has yet: "Watermelon 1", "Watermelon 2".
#[must_use]
pub fn suggested_name(pattern: &ColorPattern, saved: &[(String, ColorPattern)]) -> String {
    let stem = pattern
        .template
        .map_or("My Pattern", |template| template.label());
    let taken = |name: &str| {
        is_built_in_name(name)
            || saved
                .iter()
                .any(|(existing, _)| existing.eq_ignore_ascii_case(name))
    };
    // Fewer than `taken_count + 1` candidates cannot all be taken (pigeonhole).
    let taken_count = built_in_presets().len() + saved.len();
    (1..=taken_count + 1)
        .map(|n| format!("{stem} {n}"))
        .find(|name| !taken(name))
        .unwrap_or_else(|| format!("{stem} {}", taken_count + 1))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_gallery_lists_the_built_ins_that_are_no_template_then_the_saved_presets() {
        let saved = vec![(
            "Mine".to_owned(),
            template(TemplateId::Banded, PatternAxis::TABLE_NORMAL),
        )];
        let presets = gallery_presets(&saved);
        let names: Vec<&str> = presets.iter().map(|preset| preset.name.as_str()).collect();
        // Watermelon Tourmaline is the Watermelon template, which has its own section.
        assert_eq!(names, ["Ametrine", "Mine"]);
        assert!(presets[0].built_in);
        assert!(!presets[1].built_in);
    }

    #[test]
    fn a_tile_index_picks_its_preset() {
        let saved = vec![(
            "Mine".to_owned(),
            template(TemplateId::Banded, PatternAxis::TABLE_NORMAL),
        )];
        assert_eq!(gallery_preset_at(&saved, 0).unwrap().name, "Ametrine");
        assert_eq!(gallery_preset_at(&saved, 1).unwrap().name, "Mine");
        assert!(gallery_preset_at(&saved, 2).is_none());
        assert!(gallery_preset_at(&saved, -1).is_none());
    }

    /// A delete addresses the preset by its stored name. A saved preset gets a question, a
    /// damaged one a confirm with the unreadable sentence, a newer one a refusal.
    #[test]
    fn a_delete_is_planned_by_the_stored_name() {
        let saved = vec![(
            "Mine".to_owned(),
            template(TemplateId::Banded, PatternAxis::TABLE_NORMAL),
        )];
        let unreadable = vec![
            ("Broken".to_owned(), PresetState::Damaged),
            ("Future".to_owned(), PresetState::Newer),
            ("Odd".to_owned(), PresetState::Readable),
        ];
        let plan = |key: &str| delete_plan(&saved, &unreadable, key);
        assert_eq!(
            plan("Mine"),
            DeletePlan::Confirm(PresetDeletePrompt {
                name: "Mine".to_owned(),
                sentence: "Delete the preset 'Mine'? It cannot be undone.".to_owned(),
                can_delete: true,
            })
        );
        assert_eq!(
            delete_preset_sentence("Mine"),
            "Delete the preset 'Mine'? It cannot be undone."
        );
        assert_eq!(plan("mine"), DeletePlan::Missing);
        assert_eq!(plan("Odd"), DeletePlan::Missing);
        assert_eq!(plan("Ametrine"), DeletePlan::BuiltIn);
        assert_eq!(plan("Gone"), DeletePlan::Missing);
        let DeletePlan::Confirm(damaged) = plan("Broken") else {
            panic!("a damaged preset needs a confirmation");
        };
        assert!(damaged.can_delete && damaged.sentence.contains("unreadable"));
        assert!(damaged.sentence.contains("Broken"));
        let DeletePlan::Refused(newer) = plan("Future") else {
            panic!("a newer preset is refused");
        };
        assert!(!newer.can_delete && newer.sentence.contains("newer Pleochroma"));
    }

    #[test]
    fn ametrine_is_two_halves_in_amethyst_and_citrine() {
        let presets = built_in_presets();
        let ametrine = presets.iter().find(|p| p.name == "Ametrine").unwrap();
        assert_eq!(ametrine.pattern.zones.len(), 1);
        assert_eq!(ametrine.pattern.base.name, "Amethyst");
        assert_eq!(ametrine.pattern.zones[0].name, "Citrine");
    }

    #[test]
    fn a_suggested_name_avoids_every_taken_name() {
        let pattern = template(TemplateId::Watermelon, PatternAxis::TABLE_NORMAL);
        let saved = vec![("watermelon 1".to_owned(), pattern.clone())];
        assert_eq!(suggested_name(&pattern, &saved), "Watermelon 2");
        assert!(is_built_in_name(" ametrine "));
        assert!(!is_built_in_name("Mine"));
    }

    #[test]
    fn the_gallery_lists_a_template_the_species_has_a_typical_version_of_only_once() {
        let listed = gallery_templates("Tourmaline");
        let typical = typical_patterns("Tourmaline");
        assert!(
            listed.len() < TemplateId::ALL.len(),
            "Tourmaline's typical patterns replace templates"
        );
        for entry in typical {
            assert!(
                listed.iter().all(|id| id.label() != entry.label),
                "{} is a typical pattern of Tourmaline",
                entry.label
            );
        }
        assert!(listed.contains(&TemplateId::Banded));
        // A stone without typical patterns lists every template.
        assert_eq!(gallery_templates("Diamond"), TemplateId::ALL);
        assert_eq!(typical_section("Diamond"), "");
        assert_eq!(typical_section(" Tourmaline "), "Typical for Tourmaline");
    }
}
