//! Library material decisions and the recorded refractive index shared by imports,
//! accepted suggestions and initial material picks.

use crate::material_lookup::{
    explicit_name, inferred_material, material_guess_label, usable_refractive_index,
};
use pleochroma_cut_core::{Design, MaterialSelection, material::MaterialLookup};

/// How far a material's own `n_D` can differ from a recorded RI before we pin the latter.
pub const RI_PRESERVE_TOLERANCE: f64 = 0.01;

/// Preserve a recorded schedule RI when adopting a built-in material.
///
/// For example, picking Diamond (`n_D` near 2.417) for a design that reads `I 1.62` would change
/// its exported index unless we pin 1.62. Unknown names yield no override.
///
/// [`Design::LEGACY_DEFAULT_REFRACTIVE_INDEX`] (1.54) is the new-design placeholder
/// and `GemCad`'s unspecified `I` value. Suggestions, library opens and initial picks
/// all ignore this placeholder and unusable schedule data. An explicit typed RI,
/// including 1.54, is a separate input and takes precedence on load.
#[must_use]
pub fn ri_override_to_preserve(name: &str, original_ri: f64) -> Option<f64> {
    let material_ri = pleochroma_cut_core::built_in_refractive_index(name)?;
    recorded_override(material_ri, original_ri)
}

fn recorded_override(material_ri: f64, schedule_ri: f64) -> Option<f64> {
    (usable_refractive_index(schedule_ri)
        && (schedule_ri - Design::LEGACY_DEFAULT_REFRACTIVE_INDEX).abs() >= 1e-9
        && (material_ri - schedule_ri).abs() > RI_PRESERVE_TOLERANCE)
        .then_some(schedule_ri)
}

/// Pin the legacy schedule's `I` line on the initial pick.
///
/// The pin follows [`ri_override_to_preserve`]. Once the design has a named material, changing
/// the pick must never carry the outgoing material's index onto the next one.
#[must_use]
pub fn ri_override_for_material_pick(
    picked_name: Option<&str>,
    previous_material_name: Option<&str>,
    legacy_ri: f64,
) -> Option<f64> {
    if previous_material_name.is_some() {
        return None;
    }
    ri_override_to_preserve(picked_name?, legacy_ri)
}

/// Apply an accepted built-in suggestion, retaining all unrelated overrides.
/// For a catalog that includes custom entries, use [`material_suggestion`] to check
/// that the preset can still be selected by name.
#[must_use]
pub fn material_selection_for_accepted_suggestion(
    name: &str,
    schedule_ri: f64,
    current: &MaterialSelection,
) -> MaterialSelection {
    MaterialSelection {
        name: Some(name.to_owned()),
        refractive_index_override: ri_override_to_preserve(name, schedule_ri),
        ..current.clone()
    }
}

/// The result of resolving the material while opening a library entry.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LibraryMaterial {
    /// The selection now carries this name from the preview or schedule.
    Applied(String),
    /// The design already supplied its own name or typed index.
    KeptOwn,
    /// The library named a material missing from this catalog.
    Unresolved {
        /// The trimmed preview name.
        name: String,
    },
    /// No preset matched the schedule or its name would select a different material.
    NoMatch,
}

impl LibraryMaterial {
    /// The name for [`crate::material_lookup::applied_material_guess`].
    #[must_use]
    pub fn applied_name(&self) -> Option<&str> {
        match self {
            Self::Applied(name) => Some(name),
            _ => None,
        }
    }

    /// The warning to show alongside any schedule reader warnings.
    #[must_use]
    pub fn notice(&self) -> Option<String> {
        let Self::Unresolved { name } = self else {
            return None;
        };
        Some(format!(
            "This design's material '{name}' is not in the library. Pick a material in the Stone tab."
        ))
    }
}

/// A preset guess is safe to store only when its name will still select that preset.
/// Even the same index can hide a custom material with a different absorption curve.
fn assignable_preset(design: &Design, lookup: &dyn MaterialLookup) -> Option<String> {
    let (name, preset) = inferred_material(design, design.meta.refractive_index)?;
    (lookup.lookup(&name)? == preset).then_some(name)
}

/// Apply a library material before creating the loaded session.
///
/// The session starts clean with no undo step. Keep an authored name or typed RI, including invalid input
/// that the optical resolver needs to diagnose. A nonblank preview must resolve
/// through this catalog. If it is missing, keep the full selection unchanged and
/// show [`LibraryMaterial::notice`] instead of offering a replacement.
///
/// Only a blank or absent preview permits inference. A custom entry shadowing the
/// inferred preset leaves the design unnamed so its inferred optics stay intact.
/// For a named preview the actual catalog entry determines the RI drift.
pub fn apply_library_material(
    design: &mut Design,
    preview_material: Option<&str>,
    lookup: &dyn MaterialLookup,
) -> LibraryMaterial {
    if design.material.refractive_index_override.is_some()
        || explicit_name(&design.material).is_some()
    {
        return LibraryMaterial::KeptOwn;
    }
    let schedule_ri = design.meta.refractive_index;
    if let Some(name) = preview_material.map(str::trim).filter(|s| !s.is_empty()) {
        let Some(gem) = lookup.lookup(name) else {
            return LibraryMaterial::Unresolved {
                name: name.to_owned(),
            };
        };
        let material_ri = f64::from(gem.dispersion.n_d());
        design.material.name = Some(name.to_owned());
        design.material.refractive_index_override = recorded_override(material_ri, schedule_ri);
        return LibraryMaterial::Applied(name.to_owned());
    }
    let Some(name) = assignable_preset(design, lookup) else {
        return LibraryMaterial::NoMatch;
    };
    design.material =
        material_selection_for_accepted_suggestion(&name, schedule_ri, &design.material);
    LibraryMaterial::Applied(name)
}

/// A material banner and the selection to apply if the suggestion is accepted.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialSuggestion {
    /// The inferred species and original index.
    pub label: String,
    /// The suggested built-in name.
    pub name: String,
    /// Other nearby matches, if any.
    pub tooltip: String,
    /// The selection with unrelated overrides preserved.
    pub selection: MaterialSelection,
}

/// Offer an inferred preset for an unspecified design.
///
/// Pass `None` for a plain import and the actual library outcome on a library open. Check again with the
/// current catalog on acceptance if the design or catalog could have changed.
#[must_use]
pub fn material_suggestion(
    design: &Design,
    library: Option<&LibraryMaterial>,
    offer: bool,
    lookup: &dyn MaterialLookup,
) -> Option<MaterialSuggestion> {
    if !offer || matches!(library, Some(LibraryMaterial::Unresolved { .. })) {
        return None;
    }
    let name = assignable_preset(design, lookup)?;
    let schedule_ri = design.meta.refractive_index;
    let (label, name, tooltip) = material_guess_label(name, schedule_ri);
    let selection =
        material_selection_for_accepted_suggestion(&name, schedule_ri, &design.material);
    Some(MaterialSuggestion {
        label,
        name,
        tooltip,
        selection,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::material_lookup::{
        EditorMaterialLookup, applied_material_guess, design_stone_material, material_guess,
    };
    use pleochroma::optics::materials::{GemMaterial, variants::built_in_variants};
    use pleochroma_cut_core::{
        ConstraintTier, PreformSpec, ScheduleMeta, built_in_refractive_index,
        material::{
            BuiltinMaterials, VariantChoice,
            pattern::{PatternAxis, TemplateId, template},
        },
    };

    /// A nameless design (as an `.asc` import is) whose schedule reads `ri`.
    fn nameless_design(ri: f64) -> Design {
        let mut design = Design::new(
            PreformSpec::block(2.0, 1.0, 2.0),
            ScheduleMeta::standard_round_brilliant(),
            ConstraintTier::standard_round_brilliant(),
        );
        design.meta.refractive_index = ri;
        design.material = MaterialSelection::none();
        design
    }

    // --- apply_library_material ---

    #[test]
    fn a_library_entry_material_becomes_the_designs_material() {
        let mut design = nameless_design(1.76);
        let applied = apply_library_material(&mut design, Some("Ruby"), &BuiltinMaterials);
        assert_eq!(applied, LibraryMaterial::Applied("Ruby".into()));
        assert_eq!(applied.applied_name(), Some("Ruby"));
        assert_eq!(applied.notice(), None);
        assert_eq!(design.material.name.as_deref(), Some("Ruby"));
    }

    #[test]
    fn the_refractive_index_names_the_material_when_the_entry_names_none() {
        let sapphire = built_in_refractive_index("Sapphire").unwrap();
        let mut design = nameless_design(sapphire);
        let applied = apply_library_material(&mut design, None, &BuiltinMaterials);
        assert_eq!(applied, LibraryMaterial::Applied("Sapphire".into()));
        assert_eq!(applied.applied_name(), Some("Sapphire"));
        assert_eq!(design.material.name.as_deref(), Some("Sapphire"));
        assert_eq!(design.material.refractive_index_override, None);
    }

    #[test]
    fn an_unresolvable_entry_material_leaves_the_design_nameless() {
        let quartz = built_in_refractive_index("Quartz").unwrap();
        let mut design = nameless_design(quartz);
        design.material = colored_selection();
        let before = design.material.clone();
        let outcome = apply_library_material(&mut design, Some("No Such Stone"), &BuiltinMaterials);
        assert_eq!(
            outcome,
            LibraryMaterial::Unresolved {
                name: "No Such Stone".into()
            }
        );
        assert_eq!(outcome.applied_name(), None);
        assert_eq!(
            outcome.notice().as_deref(),
            Some(
                "This design's material 'No Such Stone' is not in the library. \
                 Pick a material in the Stone tab."
            )
        );
        assert_eq!(design.material.name, None);
        assert_eq!(design.material, before);
    }

    #[test]
    fn the_design_files_own_material_wins_over_the_library_entry() {
        let mut design = nameless_design(1.76);
        design.material.name = Some("Spinel".to_owned());
        let before = design.material.clone();
        assert_eq!(material_guess(&design, 1.76), None);
        let outcome = apply_library_material(&mut design, Some("Ruby"), &BuiltinMaterials);
        assert_eq!(outcome, LibraryMaterial::KeptOwn);
        assert_eq!(outcome.applied_name(), None);
        assert_eq!(outcome.notice(), None);
        assert_eq!(design.material, before, "the file's selection is kept");
    }

    /// The material is part of the design the session starts from: no undo step, and the
    /// freshly loaded session reads clean (the load convention).
    #[test]
    fn the_applied_material_is_no_undo_step_and_not_an_unsaved_change() {
        use pleochroma_cut_core::History;
        let mut design = nameless_design(1.76);
        apply_library_material(&mut design, Some("Ruby"), &BuiltinMaterials);
        let session = crate::EditorSession::with_history(design, History::new());
        assert!(!session.is_dirty());
        assert!(!session.history.can_undo());
        assert_eq!(session.design.material.name.as_deref(), Some("Ruby"));
    }

    #[test]
    fn a_design_with_no_resolvable_material_is_left_alone() {
        let mut design = nameless_design(1.05);
        let outcome = apply_library_material(&mut design, None, &BuiltinMaterials);
        assert_eq!(outcome, LibraryMaterial::NoMatch);
        assert_eq!(outcome.applied_name(), None);
        assert_eq!(outcome.notice(), None);
        assert_eq!(design.material.name, None);
    }

    #[test]
    fn the_schedule_ri_is_pinned_when_the_entry_material_drifts_from_it() {
        let mut design = nameless_design(1.62);
        apply_library_material(&mut design, Some("Diamond"), &BuiltinMaterials);
        assert_eq!(design.material.refractive_index_override, Some(1.62));
        let schedule = design
            .to_asc_schedule()
            .expect("the round brilliant solves");
        let exported = Design::from_asc_schedule(PreformSpec::block(2.0, 1.0, 2.0), &schedule);
        assert!((exported.meta.refractive_index - 1.62).abs() < 1e-9);
    }

    // --- material_selection_for_accepted_suggestion ---

    #[test]
    fn accepted_suggestion_sets_no_override_when_the_built_in_ri_is_within_tolerance() {
        let quartz_ri = built_in_refractive_index("Quartz").unwrap();
        let current = MaterialSelection::none();
        let selection = material_selection_for_accepted_suggestion("Quartz", quartz_ri, &current);
        assert_eq!(selection.name.as_deref(), Some("Quartz"));
        assert_eq!(selection.refractive_index_override, None);
    }

    #[test]
    fn accepted_suggestion_pins_the_schedule_ri_when_the_built_in_ri_differs_by_more_than_the_tolerance()
     {
        let quartz_ri = built_in_refractive_index("Quartz").unwrap();
        // A schedule RI 0.02 from Quartz's n_D, outside RI_PRESERVE_TOLERANCE: accepting
        // the material would otherwise move the exported RI.
        let schedule_ri = quartz_ri + 0.02;
        let current = MaterialSelection::none();
        let selection = material_selection_for_accepted_suggestion("Quartz", schedule_ri, &current);
        assert_eq!(selection.refractive_index_override, Some(schedule_ri));
    }

    #[test]
    fn accepted_suggestion_keeps_the_current_specific_gravity_override() {
        let mut current = MaterialSelection::none();
        current.specific_gravity_override = Some(3.9);
        let selection = material_selection_for_accepted_suggestion("Diamond", 2.417, &current);
        assert_eq!(selection.specific_gravity_override, Some(3.9));
    }

    // --- ri_override_for_material_pick ---

    #[test]
    fn ri_override_for_material_pick_does_nothing_for_a_non_built_in_name() {
        assert_eq!(
            ri_override_for_material_pick(Some("Not A Real Material"), None, 1.54),
            None
        );
    }

    #[test]
    fn a_pick_on_a_design_with_the_placeholder_ri_pins_nothing() {
        // A new design's legacy RI is the 1.54 placeholder: Diamond must show 2.417.
        assert_eq!(
            ri_override_for_material_pick(Some("Diamond"), None, 1.54),
            None
        );
    }

    #[test]
    fn a_pick_on_a_design_with_a_recorded_ri_still_pins_it() {
        // An imported schedule that really reads `I 1.62` keeps exporting 1.62.
        assert_eq!(
            ri_override_for_material_pick(Some("Diamond"), None, 1.62),
            Some(1.62)
        );
    }

    #[test]
    fn a_new_designs_diamond_pick_resolves_to_diamonds_own_ri() {
        let mut design = Design::fresh_from_spec(pleochroma_cut_core::FreshDesignSpec {
            gear_teeth: 96,
            symmetry_order: 8,
            mirror: true,
            material: MaterialSelection::none(),
            preform: PreformSpec::block(2.0, 1.0, 2.0),
        });
        design.material.name = Some("Diamond".to_owned());
        design.material.refractive_index_override =
            ri_override_for_material_pick(Some("Diamond"), None, design.meta.refractive_index);
        assert_eq!(design.material.refractive_index_override, None);
        let diamond = built_in_refractive_index("Diamond").unwrap();
        assert!((design.effective_refractive_index() - diamond).abs() < 1e-9);
    }

    // --- ri_override_to_preserve ---

    #[test]
    fn ri_override_to_preserve_pins_the_original_ri_when_the_built_in_drifts() {
        let diamond_ri = built_in_refractive_index("Diamond").unwrap();
        // Diamond's own n_D is near 2.417, well outside tolerance for a recorded 1.62.
        assert!((diamond_ri - 2.417).abs() < 1e-3);
        assert!((diamond_ri - 1.62).abs() > RI_PRESERVE_TOLERANCE);
        assert_eq!(ri_override_to_preserve("Diamond", 1.62), Some(1.62));
    }

    #[test]
    fn ri_override_to_preserve_does_nothing_when_already_close_enough() {
        let diamond_ri = built_in_refractive_index("Diamond").unwrap();
        assert_eq!(ri_override_to_preserve("Diamond", diamond_ri), None);
    }

    #[test]
    fn ri_override_to_preserve_does_nothing_for_a_non_built_in_name() {
        assert_eq!(ri_override_to_preserve("Not A Real Material", 1.54), None);
        assert_eq!(ri_override_to_preserve("Not A Real Material", 1.62), None);
    }

    fn colored_selection() -> MaterialSelection {
        MaterialSelection {
            specific_gravity_override: Some(3.9),
            body_color_override: Some([0.1, 0.3, 0.5]),
            body_color_bands_override: Some(vec![[560.0, 80.0, 0.4]]),
            absorption_path_scale_override: Some(1.5),
            color_pattern_override: Some(template(TemplateId::Uniform, PatternAxis::TABLE_NORMAL)),
            ..MaterialSelection::none()
        }
    }

    #[test]
    fn accepted_suggestions_keep_bands_patterns_and_variant_snapshots() {
        let variant = built_in_variants("Sapphire")
            .iter()
            .find(|entry| entry.key == "sapphire.yellow")
            .map(VariantChoice::from_variant)
            .expect("yellow Sapphire");
        for current in [
            colored_selection(),
            colored_selection().with_color_variant(Some(variant)),
        ] {
            let accepted = material_selection_for_accepted_suggestion("Sapphire", 1.62, &current);
            let mut expected = current;
            expected.name = Some("Sapphire".into());
            expected.refractive_index_override = Some(1.62);
            assert_eq!(accepted, expected);
        }
    }

    #[test]
    fn the_placeholder_ri_is_not_pinned_on_a_library_open() {
        let mut design = nameless_design(1.54);
        apply_library_material(&mut design, Some("Diamond"), &BuiltinMaterials);
        assert_eq!(design.material.refractive_index_override, None);
        let diamond = built_in_refractive_index("Diamond").unwrap();
        assert!((design.effective_refractive_index() - diamond).abs() < 1e-9);
    }

    #[test]
    fn ri_override_to_preserve_leaves_the_placeholder_alone() {
        assert_eq!(ri_override_to_preserve("Diamond", 1.54), None);
    }

    #[test]
    fn picks_suggestions_and_library_opens_share_the_recorded_index_rule() {
        let diamond = built_in_refractive_index("Diamond").unwrap();
        for (ri, expected) in [
            (1.54, None),
            (1.54 - 5e-10, None),
            (1.54 + 5e-10, None),
            (1.54 + 2e-9, Some(1.54 + 2e-9)),
            (1.62, Some(1.62)),
            (diamond - 0.009, None),
            (diamond + 0.011, Some(diamond + 0.011)),
            (1.0, None),
            (1.0 + f64::EPSILON, None),
            (f64::MAX, None),
            (f64::INFINITY, None),
            (f64::NAN, None),
        ] {
            let mut design = nameless_design(ri);
            let accepted =
                material_selection_for_accepted_suggestion("Diamond", ri, &design.material);
            assert_eq!(accepted.refractive_index_override, expected);
            assert_eq!(
                ri_override_for_material_pick(Some("Diamond"), None, ri),
                expected
            );
            apply_library_material(&mut design, Some("Diamond"), &BuiltinMaterials);
            assert_eq!(design.material, accepted);
        }
        assert_eq!(
            ri_override_for_material_pick(Some("Diamond"), Some("Quartz"), 1.62),
            None
        );
    }

    #[test]
    fn a_typed_index_preempts_preview_and_schedule_even_when_invalid() {
        for ri in [1.54, 1.76, 1.9, 1.0, f64::INFINITY, f64::MAX, f64::NAN] {
            for preview in [Some("Diamond"), Some("Missing"), None] {
                let mut design = nameless_design(1.5442);
                design.material = colored_selection();
                design.material.refractive_index_override = Some(ri);
                let loaded = apply_library_material(&mut design, preview, &BuiltinMaterials);
                assert_eq!(loaded, LibraryMaterial::KeptOwn);
                assert_eq!(material_guess(&design, 1.5442), None);
                assert_eq!(
                    applied_material_guess(&design, ri, loaded.applied_name()),
                    None
                );
                let typed = design.material.refractive_index_override.take().unwrap();
                assert_eq!(typed.to_bits(), ri.to_bits());
                assert_eq!(design.material, colored_selection());
            }
        }
    }

    #[test]
    fn a_blank_entry_applies_a_matching_schedule_and_reports_the_guess() {
        let mut design = nameless_design(1.76);
        let loaded = apply_library_material(&mut design, Some("   "), &BuiltinMaterials);
        assert_eq!(loaded, LibraryMaterial::Applied("Sapphire".into()));
        let (label, name, _) =
            applied_material_guess(&design, 1.76, loaded.applied_name()).expect("applied badge");
        assert_eq!(name, "Sapphire");
        assert_eq!(label, "Sapphire? (from library, RI 1.76)");
    }

    #[test]
    fn library_drift_uses_the_custom_entry_even_when_it_shadows_diamond() {
        let diamond = built_in_refractive_index("Diamond").unwrap();
        for name in ["My Garnet", "Diamond"] {
            let custom = [GemMaterial::new_custom(name, 1.75, 0.0, 0.0, [0.0; 3])];
            let lookup = EditorMaterialLookup::new(&custom);
            for (legacy, expected) in [
                (diamond, Some(diamond)),
                (1.75, None),
                (1.54, None),
                (0.9, None),
                (f64::INFINITY, None),
                (f64::NAN, None),
            ] {
                let mut design = nameless_design(legacy);
                design.material = colored_selection();
                let preview = format!("  {name}  ");
                let outcome = apply_library_material(&mut design, Some(&preview), &lookup);
                assert_eq!(outcome, LibraryMaterial::Applied(name.into()));
                let mut selection = colored_selection();
                selection.name = Some(name.into());
                selection.refractive_index_override = expected;
                assert_eq!(design.material, selection);
                let exported = design.effective_refractive_index_with(&custom);
                let resolved = design_stone_material(&design, &custom).expect("custom material");
                assert!((exported - expected.unwrap_or(1.75)).abs() < 1e-6);
                assert!((resolved.n_d() - exported).abs() < 1e-6);
                let rendered = f64::from(resolved.rendered(7.0).dispersion.n_d());
                assert!((rendered - exported).abs() < 1e-6);
            }
            let mut typed = nameless_design(diamond);
            typed.material.refractive_index_override = Some(1.54);
            assert_eq!(
                apply_library_material(&mut typed, Some(name), &lookup),
                LibraryMaterial::KeptOwn
            );
            assert_eq!(typed.material.name, None);
            assert!((typed.effective_refractive_index_with(&custom) - 1.54).abs() < 1e-9);
        }
    }

    #[test]
    fn inference_never_stores_a_name_that_would_select_a_custom_stone() {
        let mut design = nameless_design(1.5442);
        let shadow = BuiltinMaterials
            .lookup("Quartz")
            .unwrap()
            .with_body_color([0.1, 0.3, 0.5]);
        let custom = [shadow];
        let lookup = EditorMaterialLookup::new(&custom);
        assert!(material_suggestion(&design, None, true, &BuiltinMaterials).is_some());
        assert_eq!(material_suggestion(&design, None, true, &lookup), None);
        let outcome = apply_library_material(&mut design, None, &lookup);
        assert_eq!(outcome, LibraryMaterial::NoMatch);
        assert_eq!(design.material, MaterialSelection::none());
        let resolved = design_stone_material(&design, &custom).expect("inferred Quartz");
        assert_eq!(
            resolved.rendered(7.0),
            BuiltinMaterials.lookup("Quartz").unwrap()
        );
    }

    #[test]
    fn the_suggestion_banner_is_offered_only_for_a_nameless_design() {
        let mut design = nameless_design(1.5442);
        design.material = colored_selection();
        let offer = |design: &Design| material_suggestion(design, None, true, &BuiltinMaterials);
        assert_eq!(
            material_suggestion(&design, None, false, &BuiltinMaterials),
            None
        );
        let suggestion = offer(&design).expect("Quartz matches");
        assert_eq!(suggestion.name, "Quartz");
        assert_eq!(suggestion.label, "Quartz? (from RI 1.54)");
        assert_eq!(suggestion.tooltip, "");
        let mut expected = colored_selection();
        expected.name = Some("Quartz".into());
        assert_eq!(suggestion.selection, expected);
        assert_eq!(design.material, colored_selection());

        let unresolved = apply_library_material(&mut design, Some(" Missing "), &BuiltinMaterials);
        assert_eq!(
            material_suggestion(&design, Some(&unresolved), true, &BuiltinMaterials),
            None
        );
        design.material.refractive_index_override = Some(1.76);
        assert_eq!(offer(&design), None);
        design.material = suggestion.selection;
        assert_eq!(offer(&design), None);
        assert_eq!(offer(&nameless_design(1.90)), None);
        let sapphire = offer(&nameless_design(1.76)).expect("Sapphire matches");
        let ruby = built_in_refractive_index("Ruby").expect("Ruby preset");
        assert!(sapphire.tooltip.contains(&format!("Ruby ({ruby:.3})")));
    }
}
