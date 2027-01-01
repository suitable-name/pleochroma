//! The stone target of the Color Pattern editor and its Stone tab card's rules.
//!
//! The rules are the pattern a stone opens with, the species' typical patterns as a menu state,
//! the capture rules that say when a stone's card is off, and the sentences the Stone tab and
//! the editor's save guards show.
//!
//! [`seed_stone_pattern`] builds a pattern from a material's displayed color without losing a
//! band; [`StonePatternOpening`] is what a stone's Color Pattern button captures for the window
//! glue; [`capture_refusal`] is the desktop's capture order as a rule (why a stone cannot be
//! captured, or `None`); [`state_of`] is what the Stone tab lists of the species' typical
//! zoning; [`lay_axis_in_table_plane`] is the Stone tab card's "Lay Axis in Table Plane" edit.
//! The window glue itself (opening the editor, applying an edit through the guarded stone port)
//! stays with each front end; both use these shared rules and sentences.

use super::{colors::lch_of_rows, model::f32_of};
use crate::{
    crystal_axis::{AxisEditError, has_crystal_axis, with_geometry_preset},
    lch_color::face_up_path_mm,
};
use pleochroma::{
    optics::{
        absorption::AbsorptionTensor,
        materials::{AbsorptionUnit, CrystalSystem, GemMaterial},
        zoning::{ZoneAbsorption, ZonedAbsorption},
    },
    render_setup::absorption_path_scale_for,
};
use pleochroma_cut_core::{
    AxisPreset, StoneRenderEffects,
    material::pattern::{
        ColorPattern, OwnColor, layers_across_axis, pattern_holds_tensor, typical_index,
        typical_patterns,
    },
};
use std::rc::Rc;

pub use super::stone_edit::{
    StoneSource, design_traced_material, stone_pattern_apply_edit, stone_pattern_edit,
    stone_source, stone_source_refusal, typical_pattern_edit,
};

/// A guarded, undoable stone edit supplied by the editor or library-preview controller.
///
/// It answers `false` when the stone already had the pattern: nothing was edited.
pub type StonePatternApply = dyn Fn(&ColorPattern) -> Result<bool, String>;

/// Whether the captured stone can still take the pattern, or the sentence for why not. `None`:
/// it cannot be told right now (the design is being edited), so nothing changes.
pub type StoneCheck = dyn Fn() -> Option<Result<(), String>>;

/// The stone and pattern captured when its Color Pattern button was pressed.
pub struct StonePatternOpening {
    /// Human-readable target name for the window title.
    pub label: String,
    /// The stored override, or a lossless seed made with [`seed_stone_pattern`].
    pub pattern: ColorPattern,
    /// The stone's effective width, millimetres.
    pub stone_width_mm: f64,
    /// Optics of the currently displayed stone, before the new pattern is applied.
    pub base_material: GemMaterial,
    /// Whether the stone's material supports two colors per zone.
    pub two_colors_allowed: bool,
    /// The color the stone has without a pattern, per direction, which a typical pattern is built
    /// on (`None`: worked out from the base material and the pattern's own base zone).
    pub own: Option<OwnColor>,
    /// True for a saved/undoable design edit, false for a view-only preview.
    pub targets_design: bool,
    /// Must refuse an application when the captured stone or material is no longer current.
    pub apply: Rc<StonePatternApply>,
    /// What the window asks when the stone on view changes.
    pub still_there: Rc<StoneCheck>,
}

/// Checks that a pattern can hold the tensor without losing color: as a picked color when the
/// band-row format carries every band, else as a color variant of exact rows (`pattern_color`).
/// Only a tensor with an unusable number (a negative peak, a zero centre) is refused.
fn representable(tensor: &AbsorptionTensor) -> Result<(), String> {
    if pattern_holds_tensor(tensor) {
        Ok(())
    } else {
        Err("This material's absorption bands cannot be edited as a color pattern without changing their shape.".to_owned())
    }
}

/// Builds a pattern from the displayed material, preserving its optical density.
///
/// `model_width` is needed only to convert a model-unit body color to per-millimetre bands.
/// Existing zones already use millimetres and keep their original frame and geometry.
///
/// # Errors
/// Returns a reason when the color cannot be represented without loss or its scale is unknown.
pub fn seed_stone_pattern(
    material: &GemMaterial,
    stone_width_mm: f64,
    model_width: Option<f64>,
) -> Result<ColorPattern, String> {
    let zoning = if let Some(zoning) = &material.zoning {
        zoning.clone()
    } else {
        let mut tensor = material.absorption.clone();
        if material.absorption_unit == AbsorptionUnit::ModelUnit {
            let width = f32_of(stone_width_mm);
            let scale = absorption_path_scale_for(AbsorptionUnit::ModelUnit, width, model_width)
                .zip(absorption_path_scale_for(
                    AbsorptionUnit::PerMm,
                    width,
                    model_width,
                ))
                .map(|(old, new)| old / new)
                .filter(|scale| scale.is_finite() && *scale > 0.0)
                .ok_or_else(|| {
                    "Wait for the stone geometry before editing its color pattern.".to_owned()
                })?;
            for band in tensor
                .o_ray
                .iter_mut()
                .chain(&mut tensor.e_ray)
                .chain(tensor.beta_ray.iter_mut().flatten())
            {
                band.peak *= scale;
            }
        }
        ZonedAbsorption::new(ZoneAbsorption::per_mm(tensor))
    };
    // A third (beta) color axis becomes a three-color zone; every band set must survive the row
    // encoding without changing its shape.
    for absorption in
        std::iter::once(&zoning.base).chain(zoning.zones.iter().map(|zone| &zone.absorption))
    {
        representable(&absorption.tensor)?;
    }
    zoning.validate().map_err(|error| error.to_string())?;
    let path = face_up_path_mm(Some(stone_width_mm));
    let pattern = ColorPattern::from_zoned(&zoning, false, |rows| lch_of_rows(rows, path));
    pattern.to_zoned().map_err(|error| error.to_string())?;
    Ok(pattern)
}

/// What the Stone tab shows of the typical zoning of the stone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypicalState {
    /// The species the patterns are typical for ("Sapphire"); empty when it has none.
    pub species: String,
    /// The labels of the patterns, in menu order.
    pub labels: Vec<&'static str>,
    /// The entry the stone's pattern came from, `-1` for none.
    pub index: i32,
}

impl Default for TypicalState {
    fn default() -> Self {
        Self {
            species: String::new(),
            labels: Vec::new(),
            index: -1,
        }
    }
}

/// The typical patterns of the species `material_name`, and the one `pattern` came from.
///
/// A pattern whose template is not a typical pattern of this species marks no entry; a species
/// without typical patterns lists nothing.
#[must_use]
pub fn state_of(material_name: &str, pattern: Option<&ColorPattern>) -> TypicalState {
    let entries = typical_patterns(material_name);
    let template = pattern.and_then(|pattern| pattern.template);
    TypicalState {
        species: if entries.is_empty() {
            String::new()
        } else {
            material_name.trim().to_owned()
        },
        labels: entries.iter().map(|entry| entry.label).collect(),
        index: typical_index(material_name, template)
            .and_then(|index| i32::try_from(index).ok())
            .unwrap_or(-1),
    }
}

/// Whether a stone of `material` can show two colors: it is doubly refractive and not cubic.
#[must_use]
pub fn takes_two_colors(material: &GemMaterial) -> bool {
    material.crystal_system != CrystalSystem::Cubic
        && material.birefringence_delta.abs() > f32::EPSILON
}

/// Why a stone cannot open its pattern editor: the stone's material is not resolved yet.
pub const MATERIAL_UNRESOLVED_HINT: &str =
    "Resolve the stone's missing material before editing its pattern.";
/// Why a stone cannot open its pattern editor: a physics recipe sets its color.
pub const PHYSICS_RECIPE_HINT: &str = "This material's physics recipe determines its color.";
/// Why a stone cannot open its pattern editor: no stone is on view.
pub const NO_STONE_HINT: &str = "Select or open a stone first.";
/// Why a stone cannot open its pattern editor: its material did not resolve.
pub const MATERIAL_UNKNOWN_HINT: &str = "The stone's material could not be resolved.";
/// Why a preview stone cannot be edited as a design: no design is open.
pub const NO_DESIGN_HINT: &str = "Open a design first.";
/// Why a stone's pattern could not be captured: the design is busy.
pub const DESIGN_BUSY_HINT: &str = "The design is busy. Try again in a moment.";
/// Why a pattern edit was not applied: the stone or its material changed meanwhile.
pub const STONE_CHANGED_HINT: &str =
    "The stone or its material changed. Reopen Color Pattern for the current stone.";
/// Why a pattern edit was not applied: the stone's material changed meanwhile.
pub const MATERIAL_CHANGED_HINT: &str =
    "The material changed. Reopen Color Pattern for the current stone.";
/// The Stone tab's hint under the Color Pattern button for a design's own stone.
pub const STONE_PATTERN_HINT: &str =
    "Color zones for this stone. Saved with the design; Undo restores the previous pattern.";
/// The Stone tab's hint under the Color Pattern button for a view-only preview.
pub const PREVIEW_PATTERN_HINT: &str =
    "Preview only. Open the design for editing before editing zones to save them with the design.";
/// Why a species' typical zoning could not be applied: the material has no such entry.
pub const NO_TYPICAL_ZONING_HINT: &str = "This material has no such typical zoning.";
/// Why a species' typical zoning could not be applied: its colors could not be matched.
pub const TYPICAL_COLORS_UNMATCHED_HINT: &str = "The colors of this zoning could not be matched.";
/// Why a species' typical zoning was not applied: the stone changed while it was matched.
pub const TYPICAL_STONE_CHANGED_HINT: &str =
    "The stone changed while its colors were matched. Choose the zoning again.";

/// Why a stone cannot be captured for its Color Pattern editor.
///
/// The variants follow the desktop's capture order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureRefusal {
    /// The stone's material is not resolved yet.
    MaterialUnresolved,
    /// A physics recipe sets the stone's color.
    PhysicsRecipe,
    /// No stone is on view.
    NoStone,
    /// The stone's material could not be resolved.
    MaterialUnknown,
    /// No design is open.
    NoDesign,
}

impl CaptureRefusal {
    /// The sentence the Stone tab's Color Pattern card shows for this refusal.
    #[must_use]
    pub const fn hint(self) -> &'static str {
        match self {
            Self::MaterialUnresolved => MATERIAL_UNRESOLVED_HINT,
            Self::PhysicsRecipe => PHYSICS_RECIPE_HINT,
            Self::NoStone => NO_STONE_HINT,
            Self::MaterialUnknown => MATERIAL_UNKNOWN_HINT,
            Self::NoDesign => NO_DESIGN_HINT,
        }
    }
}

/// What the capture rules read of the stone's material.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CaptureMaterial<'a> {
    /// The stone's material is not resolved yet.
    Unresolved,
    /// A physics recipe sets the traced material's color.
    PhysicsRecipe,
    /// The name of the material the stone resolves.
    Resolved(&'a str),
    /// The stone's material could not be resolved.
    Unknown,
}

/// What the capture rules read of the stone on view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CaptureFacts<'a> {
    /// The stone's material, as far as the capture rules know it.
    pub material: CaptureMaterial<'a>,
    /// The stone's planes are known: it is on view.
    pub has_planes: bool,
    /// A design is open on the stone.
    pub has_design: bool,
}

/// Why the stone cannot be captured for its Color Pattern editor, or `None` when it can.
///
/// The first failing rule in the desktop's capture order names the reason: the unresolved
/// material, a physics recipe, no stone on view, the unknown material, then no design. The
/// sentence the card shows for the refusal is [`CaptureRefusal::hint`].
#[must_use]
pub fn capture_refusal(facts: &CaptureFacts<'_>) -> Option<CaptureRefusal> {
    match facts.material {
        CaptureMaterial::Unresolved => return Some(CaptureRefusal::MaterialUnresolved),
        CaptureMaterial::PhysicsRecipe => return Some(CaptureRefusal::PhysicsRecipe),
        _ => {}
    }
    if !facts.has_planes {
        return Some(CaptureRefusal::NoStone);
    }
    match facts.material {
        CaptureMaterial::Resolved(name) if !name.trim().is_empty() => {}
        _ => return Some(CaptureRefusal::MaterialUnknown),
    }
    if !facts.has_design {
        return Some(CaptureRefusal::NoDesign);
    }
    None
}

/// Whether the Stone tab offers "Lay Axis in Table Plane" for a stone of `material` zoned by
/// `pattern`, once the axis stands near the table normal.
///
/// The color layers lie across the Crystal Axis, and there is one to lay: a pattern outlives a
/// change to an isotropic material, which has none.
#[must_use]
pub fn axis_can_lay_layers_upright(pattern: Option<&ColorPattern>, material: &GemMaterial) -> bool {
    has_crystal_axis(material) && pattern.is_some_and(layers_across_axis)
}

/// The Stone tab's "Lay Axis in Table Plane" edit for a stone of `material`.
///
/// It sets the Crystal Axis of `effects` to In the Table Plane, the same edit as the Crystal
/// Axis card's geometry preset ([`with_geometry_preset`]).
///
/// # Errors
///
/// [`AxisEditError::NoAxis`] when `material` is isotropic.
pub fn lay_axis_in_table_plane(
    effects: &StoneRenderEffects,
    material: &GemMaterial,
) -> Result<StoneRenderEffects, AxisEditError> {
    with_geometry_preset(effects, material, AxisPreset::InTheTablePlane, None)
}

#[cfg(test)]
mod tests {
    use super::*;
    use pleochroma_cut_core::material::pattern::{
        ColorRef, PatternAxis, TemplateId, apply_color_pattern, template,
    };

    #[test]
    fn an_ametrine_seed_keeps_its_original_colors_and_boundaries() {
        let original = GemMaterial::ametrine();
        let pattern = seed_stone_pattern(&original, 7.0, None).expect("per-mm zones");
        assert!(!pattern.relative_to_stone);
        // Ametrine's boundary follows the Crystal Axis, so its pattern does too; the stored
        // frame is the table normal, which the stone's axis turns at render time.
        assert_eq!(pattern.axis, PatternAxis::FollowsCrystalAxis);
        assert_eq!(
            pattern.axis.frame(),
            original.zoning.as_ref().unwrap().frame
        );
        assert_eq!(pattern.to_zoned().expect("zones"), original.zoning);
        assert_eq!(
            GemMaterial::ametrine(),
            original,
            "the preset remains untouched"
        );
    }

    #[test]
    fn a_model_unit_seed_preserves_density_at_the_same_stone_size() {
        let original = GemMaterial::sapphire();
        let model_width = Some(2.4);
        let width = 12.0;
        let pattern = seed_stone_pattern(&original, width, model_width).expect("known scale");
        let changed = apply_color_pattern(original.clone(), &pattern, width).expect("applies");
        let before_scale =
            absorption_path_scale_for(original.absorption_unit, 12.0, model_width).unwrap();
        let after_scale =
            absorption_path_scale_for(changed.absorption_unit, 12.0, model_width).unwrap();
        for (before, after) in original
            .absorption
            .o_ray
            .iter()
            .zip(&changed.absorption.o_ray)
        {
            let before = before.peak * before_scale;
            let after = after.peak * after_scale;
            assert!((before - after).abs() <= 1e-5 * before.abs().max(1.0));
        }
        assert_eq!(
            original.absorption.o_ray.len(),
            changed.absorption.o_ray.len()
        );
        assert!(seed_stone_pattern(&original, width, None).is_err());
    }

    #[test]
    fn every_built_in_material_opens_as_a_pattern_without_losing_a_band() {
        use pleochroma_cut_core::material::pattern::{PatternColor, rows_carry_tensor};
        let mut exact = 0;
        for material in GemMaterial::built_in() {
            let pattern = seed_stone_pattern(material, 7.0, Some(2.0))
                .unwrap_or_else(|error| panic!("{}: {error}", material.name));
            apply_color_pattern(material.clone(), &pattern, 7.0)
                .unwrap_or_else(|error| panic!("{}: {error}", material.name));
            if material.zoning.is_some() {
                continue;
            }
            // The pattern is the stone's own color: every band is in it, picked or exact.
            if rows_carry_tensor(&material.absorption) {
                assert!(pattern.base.color.is_custom(), "{}", material.name);
            } else {
                exact += 1;
                assert!(
                    matches!(pattern.base.color, PatternColor::Variant { .. }),
                    "{}",
                    material.name
                );
            }
        }
        assert!(exact > 0, "some built-in material has a narrow energy band");
    }

    #[test]
    fn a_colorless_stone_is_a_solved_uniform_pattern() {
        let pattern = seed_stone_pattern(&GemMaterial::diamond(), 7.0, Some(2.0)).unwrap();
        assert_eq!(pattern.unsolved_colors(), [] as [ColorRef; 0]);
        assert!(pattern.to_zoned().unwrap().is_none());
    }

    #[test]
    fn a_third_color_axis_becomes_a_three_color_zone_instead_of_being_refused() {
        use pleochroma_cut_core::material::pattern::PatternColor;
        let mut material = GemMaterial::sapphire();
        material.absorption.beta_ray = Some(material.absorption.o_ray.clone());
        material.absorption.is_pleochroic = true;
        let pattern =
            seed_stone_pattern(&material, 7.0, Some(2.0)).expect("three colors are representable");
        let PatternColor::Trichroic { alpha, beta, gamma } = &pattern.base.color else {
            panic!("a trichroic tensor seeds three colors");
        };
        // The model-unit conversion scales the third set like the other two.
        assert_eq!(alpha.bands, beta.bands);
        assert!(gamma.is_solved());
        let changed = apply_color_pattern(material.clone(), &pattern, 7.0).expect("applies");
        assert!(changed.absorption.beta_ray.is_some());
        assert_eq!(
            changed.absorption.is_pleochroic,
            material.absorption.is_pleochroic
        );
    }

    #[test]
    fn an_imported_offset_frame_is_preserved_instead_of_reinterpreted_as_a_preset() {
        let mut material = GemMaterial::ametrine();
        let zoning = material.zoning.as_mut().unwrap();
        // Imported zones (the Rough Color wizard's) carry their own frame and never follow the
        // Crystal Axis; a following zoning's frame is replaced by the axis frame when it renders.
        zoning.follows_axis = false;
        zoning.frame.translation.x = 1.25;
        let pattern = seed_stone_pattern(&material, 7.0, None).expect("imported zones");
        assert!(matches!(pattern.axis, PatternAxis::Frame { .. }));
        assert_eq!(pattern.to_zoned().unwrap(), material.zoning);
    }

    fn solved_from(name: &str, index: usize) -> ColorPattern {
        let mut pattern = typical_patterns(name)[index].for_stone([40.0, 45.0, 265.0], &[]);
        for at in pattern.unsolved_colors() {
            assert!(pattern.set_color_bands(at, vec![[500.0, 40.0, 0.2]]));
        }
        pattern
    }

    #[test]
    fn a_species_with_typical_zoning_lists_it_and_marks_the_entry_the_pattern_came_from() {
        let plain = state_of("Sapphire", None);
        assert_eq!(plain.species, "Sapphire");
        assert_eq!(
            plain.labels,
            ["Hexagonal Banding", "Parti Color", "Color Band"]
        );
        assert_eq!(plain.index, -1);

        for (index, expected) in [(0, 0), (1, 1), (2, 2)] {
            let pattern = solved_from("Sapphire", index);
            let state = state_of("Sapphire", Some(&pattern));
            assert_eq!(state.index, expected);
        }
    }

    #[test]
    fn a_hand_made_pattern_or_another_species_marks_nothing() {
        use pleochroma_cut_core::material::pattern::TemplateId;
        // A watermelon is not a sapphire entry; no template at all is a hand-made pattern.
        let mut other = solved_from("Tourmaline", 0);
        assert_eq!(other.template, Some(TemplateId::Watermelon));
        assert_eq!(state_of("Sapphire", Some(&other)).index, -1);
        other.template = None;
        assert_eq!(state_of("Tourmaline", Some(&other)).index, -1);
        // The built-in zoned Ametrine has zones of its own but no override, so no entry is marked.
        let ametrine = state_of("Ametrine", None);
        assert_eq!(ametrine.labels, ["Split", "Sectors"]);
        assert_eq!(ametrine.index, -1);
    }

    #[test]
    fn a_species_without_typical_zoning_offers_nothing() {
        let pattern = solved_from("Sapphire", 0);
        let state = state_of("Diamond", Some(&pattern));
        assert_eq!(state, TypicalState::default());
        assert_eq!(state.index, -1);
    }

    #[test]
    fn the_stone_target_hints_are_the_shared_sentences() {
        assert_eq!(
            MATERIAL_UNRESOLVED_HINT,
            "Resolve the stone's missing material before editing its pattern."
        );
        assert_eq!(
            PHYSICS_RECIPE_HINT,
            "This material's physics recipe determines its color."
        );
        assert_eq!(NO_STONE_HINT, "Select or open a stone first.");
        assert_eq!(
            MATERIAL_UNKNOWN_HINT,
            "The stone's material could not be resolved."
        );
        assert_eq!(NO_DESIGN_HINT, "Open a design first.");
        assert_eq!(
            DESIGN_BUSY_HINT,
            "The design is busy. Try again in a moment."
        );
        assert_eq!(
            STONE_CHANGED_HINT,
            "The stone or its material changed. Reopen Color Pattern for the current stone."
        );
        assert_eq!(
            MATERIAL_CHANGED_HINT,
            "The material changed. Reopen Color Pattern for the current stone."
        );
        assert_eq!(
            STONE_PATTERN_HINT,
            "Color zones for this stone. Saved with the design; Undo restores the previous pattern."
        );
        assert_eq!(
            PREVIEW_PATTERN_HINT,
            "Preview only. Open the design for editing before editing zones to save them with the design."
        );
        assert_eq!(
            NO_TYPICAL_ZONING_HINT,
            "This material has no such typical zoning."
        );
        assert_eq!(
            TYPICAL_COLORS_UNMATCHED_HINT,
            "The colors of this zoning could not be matched."
        );
        assert_eq!(
            TYPICAL_STONE_CHANGED_HINT,
            "The stone changed while its colors were matched. Choose the zoning again."
        );
    }

    #[test]
    fn a_material_takes_two_colors_when_it_is_doubly_refractive_and_not_cubic() {
        let tourmaline = GemMaterial::by_name("Tourmaline").expect("a built-in material");
        let flat = GemMaterial::new_custom("Flat", 1.6, 0.0, 0.0, [0.0; 3]);
        let mut cubic = GemMaterial::sapphire();
        cubic.crystal_system = CrystalSystem::Cubic;
        let mut negative = GemMaterial::sapphire();
        negative.birefringence_delta = -0.008;
        for (material, expected) in [
            (GemMaterial::sapphire(), true),
            (tourmaline, true),
            (GemMaterial::diamond(), false),
            (flat, false),
            (cubic, false),
            (negative, true),
        ] {
            assert_eq!(takes_two_colors(&material), expected, "{}", material.name);
        }
    }

    /// Each capture fact that turns the Stone tab's Color Pattern card off gives its own
    /// sentence, and the first failing fact in the desktop's capture order names the reason.
    #[test]
    fn the_capture_sentences_name_why_the_card_is_off() {
        let sapphire = GemMaterial::sapphire();
        let open = CaptureFacts {
            material: CaptureMaterial::Resolved(sapphire.name.as_str()),
            has_planes: true,
            has_design: true,
        };
        assert_eq!(capture_refusal(&open), None);
        for (facts, sentence) in [
            (
                CaptureFacts {
                    material: CaptureMaterial::Unresolved,
                    ..open
                },
                MATERIAL_UNRESOLVED_HINT,
            ),
            (
                CaptureFacts {
                    material: CaptureMaterial::PhysicsRecipe,
                    ..open
                },
                PHYSICS_RECIPE_HINT,
            ),
            (
                CaptureFacts {
                    has_planes: false,
                    ..open
                },
                NO_STONE_HINT,
            ),
            (
                CaptureFacts {
                    material: CaptureMaterial::Unknown,
                    ..open
                },
                MATERIAL_UNKNOWN_HINT,
            ),
            (
                CaptureFacts {
                    material: CaptureMaterial::Resolved("   "),
                    ..open
                },
                MATERIAL_UNKNOWN_HINT,
            ),
            (
                CaptureFacts {
                    has_design: false,
                    ..open
                },
                NO_DESIGN_HINT,
            ),
        ] {
            let refusal = capture_refusal(&facts).expect("the fact refuses the capture");
            assert_eq!(refusal.hint(), sentence);
        }
        let all_wrong = CaptureFacts {
            material: CaptureMaterial::Unresolved,
            has_planes: false,
            has_design: false,
        };
        assert_eq!(
            capture_refusal(&all_wrong),
            Some(CaptureRefusal::MaterialUnresolved)
        );
        let physics_first = CaptureFacts {
            material: CaptureMaterial::PhysicsRecipe,
            ..all_wrong
        };
        assert_eq!(
            capture_refusal(&physics_first),
            Some(CaptureRefusal::PhysicsRecipe)
        );
        let no_stone = CaptureFacts {
            material: CaptureMaterial::Unknown,
            ..physics_first
        };
        assert_eq!(
            capture_refusal(&no_stone),
            Some(CaptureRefusal::NoStone),
            "no planes comes before an unknown material"
        );
        let no_material = CaptureFacts {
            has_planes: true,
            ..no_stone
        };
        assert_eq!(
            capture_refusal(&no_material),
            Some(CaptureRefusal::MaterialUnknown)
        );
        let no_design = CaptureFacts {
            material: CaptureMaterial::Resolved("Sapphire"),
            ..no_material
        };
        assert_eq!(capture_refusal(&no_design), Some(CaptureRefusal::NoDesign));
    }

    /// "Lay Axis in Table Plane" is the Crystal Axis card's In the Table Plane geometry preset:
    /// the axis turns upright in the table plane and the Second Axis is left alone; an
    /// isotropic material has no axis to lay.
    #[test]
    fn laying_the_axis_in_the_table_plane_is_the_geometry_preset() {
        let tourmaline = GemMaterial::by_name("Tourmaline").expect("a built-in material");
        let effects = StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_tilt_deg: 12.0,
            c_axis_azimuth_deg: 34.0,
            c_axis_second_azimuth_deg: Some(40.0),
            ..StoneRenderEffects::default()
        };
        let next = lay_axis_in_table_plane(&effects, &tourmaline).expect("tourmaline has an axis");
        assert!(next.c_axis_override_enabled);
        assert_eq!(next.c_axis_tilt_deg, 90.0);
        assert_eq!(next.c_axis_azimuth_deg, 0.0);
        assert_eq!(next.c_axis_second_azimuth_deg, Some(40.0));
        assert_eq!(
            next,
            with_geometry_preset(&effects, &tourmaline, AxisPreset::InTheTablePlane, None)
                .expect("the preset needs no width")
        );
        let diamond = GemMaterial::diamond();
        assert_eq!(
            lay_axis_in_table_plane(&effects, &diamond),
            Err(AxisEditError::NoAxis)
        );
    }

    /// The button is offered exactly where its edit works: a two-color pattern across the axis
    /// stays with a stone that was changed to Diamond, but there is no axis left to lay.
    #[test]
    fn the_axis_is_offered_to_lay_only_where_the_material_has_one() {
        let across = template(TemplateId::Bicolor, PatternAxis::FollowsCrystalAxis);
        let rings = template(TemplateId::Watermelon, PatternAxis::FollowsCrystalAxis);
        let tourmaline = GemMaterial::by_name("Tourmaline").expect("a built-in material");
        let diamond = GemMaterial::diamond();
        assert!(axis_can_lay_layers_upright(Some(&across), &tourmaline));
        assert!(!axis_can_lay_layers_upright(Some(&rings), &tourmaline));
        assert!(!axis_can_lay_layers_upright(None, &tourmaline));
        assert!(!axis_can_lay_layers_upright(Some(&across), &diamond));
    }
}
