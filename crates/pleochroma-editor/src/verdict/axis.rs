//! The Crystal Axis note: how far the stone is from its material's orientation rule
//! (`pleochroma_cut_core::default_rule`).
//!
//! What the rule measures depends on its kind ([`AxisMeasured`]): the Crystal Axis for the
//! table-across, table-plane and custom-angle rules, and the principal direction that gives the
//! named face-up color for a face-up rule. [`AxisFact::deviation_deg`] is the angle of the
//! measured direction from where the rule wants it; [`AxisFact::tilt_deg`] is always the angle
//! of the Crystal Axis from the table normal.
//!
//! The note is informational only. It is a reason at [`Level::Good`], so it never changes the
//! verdict's level or headline and never costs anything in a score; it is listed after every
//! reason that does. A material with no rule, or an isotropic one, gets no note.

use super::{Level, Reason, ReasonKind, reason, sentence};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    CrystalAxis, CrystalOrientation, Design, OrientationRule, OrientationRuleKind,
    crystal_axis::ColorPresetMemo, default_rule, stone_orientation,
};

/// Which direction the rule measures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AxisMeasured {
    /// The Crystal Axis: the table-across, table-plane and custom-angle rules.
    CrystalAxis,
    /// The principal direction that gives the named face-up color: a face-up rule.
    FaceUpDirection,
}

/// How a stone stands against its material's orientation rule.
#[derive(Debug, Clone, PartialEq)]
pub struct AxisFact {
    /// The material's name.
    pub material: String,
    /// The rule's name ("Table Across", "Best Blue Face-Up").
    pub rule: String,
    /// The tolerance of the rule, degrees.
    pub tolerance_deg: f64,
    /// How far the stone is from the rule, degrees: the angle between the direction the rule
    /// measures ([`Self::measured`]) and the direction the rule asks for. For a face-up rule
    /// that is the angle between the principal direction that gives the named face-up color
    /// and the table normal.
    pub deviation_deg: f64,
    /// The angle between the Crystal Axis and the table normal, degrees.
    pub tilt_deg: f64,
    /// What the rule measures: the Crystal Axis, or for a face-up rule the principal direction
    /// that gives the named face-up color.
    pub measured: AxisMeasured,
}

impl AxisFact {
    /// Whether the stone follows the rule.
    #[must_use]
    pub fn is_followed(&self) -> bool {
        self.deviation_deg <= self.tolerance_deg + 1e-9
    }
}

/// The orientation `design` renders with: its own setting, else `material_default`, else the
/// material's built-in axis.
fn orientation_of(
    design: &Design,
    material: &GemMaterial,
    material_default: Option<CrystalOrientation>,
) -> CrystalOrientation {
    stone_orientation(&design.render_effects, material_default).unwrap_or_else(|| {
        CrystalOrientation {
            axis: CrystalAxis::from_direction(material.c_axis.as_dvec3()),
            second_turn_deg: None,
        }
    })
}

/// The fact for `design` in `material`, or `None` when the material has no rule.
///
/// `None` also when the rule says nothing about this stone. `material_default` is the
/// material's own default orientation (a custom material's stored one), `None` for a built-in.
/// A face-up rule takes the color presets from `memo`, the one of whoever shows the note.
#[must_use]
pub fn axis_fact(
    design: &Design,
    material: &GemMaterial,
    material_default: Option<CrystalOrientation>,
    memo: &ColorPresetMemo,
) -> Option<AxisFact> {
    let rule: OrientationRule = default_rule(material)?;
    let orientation = orientation_of(design, material, material_default);
    let presets = match rule.kind {
        OrientationRuleKind::FaceUp(_) => Some(memo.presets(material)),
        _ => None,
    };
    let presets = presets.as_deref().unwrap_or_default();
    let deviation_deg = rule.deviation_deg_with_presets(&orientation, presets)?;
    let measured = match rule.kind {
        OrientationRuleKind::FaceUp(_) => AxisMeasured::FaceUpDirection,
        OrientationRuleKind::None
        | OrientationRuleKind::TableAcross
        | OrientationRuleKind::InTablePlane
        | OrientationRuleKind::CustomAngle { .. } => AxisMeasured::CrystalAxis,
    };
    Some(AxisFact {
        material: material.name.clone(),
        rule: rule.name(),
        tolerance_deg: rule.tolerance_deg,
        deviation_deg,
        tilt_deg: orientation.axis.tilt_deg(),
        measured,
    })
}

/// The deviation and the tolerance as the sentences print them, in degrees: whole degrees,
/// except that a deviation past the tolerance which would round to the tolerance prints both
/// with one decimal, so the sentence cannot say a stone is outside a limit it looks inside.
fn degrees(deviation: f64, tolerance: f64) -> (String, String) {
    let rounds_alike = format!("{deviation:.0}") == format!("{tolerance:.0}");
    if deviation > tolerance + 1e-9 && rounds_alike {
        (format!("{deviation:.1}"), format!("{tolerance:.1}"))
    } else {
        (format!("{deviation:.0}"), format!("{tolerance:.0}"))
    }
}

/// The reason a fact gives. Always [`Level::Good`]: informational.
pub(super) fn reason_of(fact: &AxisFact) -> Reason {
    let text = match (fact.measured, fact.is_followed()) {
        (AxisMeasured::CrystalAxis, true) => format!(
            "The crystal axis leans {:.0}\u{b0} from the table normal, which follows the usual orientation for {} ({}, within {:.0}\u{b0}).",
            fact.tilt_deg, fact.material, fact.rule, fact.tolerance_deg
        ),
        (AxisMeasured::CrystalAxis, false) => {
            let (deviation, tolerance) = degrees(fact.deviation_deg, fact.tolerance_deg);
            format!(
                "The crystal axis is {deviation}\u{b0} from the usual orientation for {} ({}, within {tolerance}\u{b0} is usual). This is a note only: it does not change the verdict.",
                fact.material, fact.rule
            )
        }
        (AxisMeasured::FaceUpDirection, true) => {
            let (deviation, tolerance) = degrees(fact.deviation_deg, fact.tolerance_deg);
            format!(
                "The direction that gives {} stands {deviation}\u{b0} from the table normal, which follows the usual orientation for {} (within {tolerance}\u{b0}).",
                fact.rule, fact.material
            )
        }
        (AxisMeasured::FaceUpDirection, false) => {
            let (deviation, tolerance) = degrees(fact.deviation_deg, fact.tolerance_deg);
            format!(
                "The direction that gives {} is {deviation}\u{b0} from the table normal for {} (within {tolerance}\u{b0} is usual). This is a note only: it does not change the verdict.",
                fact.rule, fact.material
            )
        }
    };
    reason(ReasonKind::CrystalAxis, Level::Good, sentence(&text))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::verdict::{VerdictInputs, evaluate};
    use pleochroma_cut_core::{PreformSpec, StoneRenderEffects};

    /// [`super::axis_fact`] for one note, with a memo of its own.
    fn axis_fact(
        design: &Design,
        material: &GemMaterial,
        material_default: Option<CrystalOrientation>,
    ) -> Option<AxisFact> {
        let memo = ColorPresetMemo::default();
        super::axis_fact(design, material, material_default, &memo)
    }

    fn plain_design() -> Design {
        Design::fresh(PreformSpec::block(1.0, 1.0, 2.0), 96, 4, 1.62)
    }

    fn design_with_axis(tilt_deg: f64, azimuth_deg: f64) -> Design {
        let mut design = plain_design();
        design.render_effects = StoneRenderEffects {
            c_axis_override_enabled: true,
            c_axis_tilt_deg: tilt_deg,
            c_axis_azimuth_deg: azimuth_deg,
            ..StoneRenderEffects::default()
        };
        design
    }

    fn material(name: &str) -> GemMaterial {
        GemMaterial::by_name(name).unwrap_or_else(|| panic!("{name} is a built-in material"))
    }

    /// Fails when the note works a face-up rule's presets out itself
    /// instead of asking the caller's memo, which the Stone tab has already filled.
    #[test]
    fn the_note_takes_the_presets_the_stone_tab_already_worked_out() {
        let tanzanite = material("Tanzanite");
        let memo = ColorPresetMemo::default();
        let _ = memo.presets(&tanzanite);
        let design = design_with_axis(60.0, 0.0);
        let fact = super::axis_fact(&design, &tanzanite, None, &memo).expect("a rule");
        assert_eq!(fact.measured, AxisMeasured::FaceUpDirection);
        assert_eq!(memo.computes(), 1);
        // A note with an empty memo fills it.
        let empty = ColorPresetMemo::default();
        assert_eq!(
            super::axis_fact(&design, &tanzanite, None, &empty),
            Some(fact)
        );
        assert_eq!(empty.computes(), 1);
    }

    #[test]
    fn a_material_with_no_rule_gets_no_note() {
        let design = design_with_axis(30.0, 0.0);
        for name in ["Diamond", "Andalusite", "Quartz", "Topaz"] {
            assert_eq!(axis_fact(&design, &material(name), None), None, "{name}");
        }
    }

    #[test]
    fn sapphire_on_the_table_normal_follows_its_rule() {
        let design = design_with_axis(5.0, 0.0);
        let fact = axis_fact(&design, &material("Sapphire"), None).expect("a rule");
        assert!(fact.is_followed());
        assert!((fact.deviation_deg - 5.0).abs() < 1e-9);
        assert_eq!(fact.rule, "Table Across");
    }

    #[test]
    fn a_stone_without_its_own_axis_is_read_from_the_material() {
        // Tourmaline's built-in axis lies along +X: in the table plane, as its rule wants.
        let mut design = plain_design();
        design.render_effects = StoneRenderEffects::default();
        let fact = axis_fact(&design, &material("Tourmaline"), None).expect("a rule");
        assert!(fact.is_followed(), "{fact:?}");
        // Sapphire's is +Y: through the table.
        let fact = axis_fact(&design, &material("Sapphire"), None).expect("a rule");
        assert!(fact.is_followed(), "{fact:?}");
    }

    #[test]
    fn the_note_never_changes_the_level_or_the_headline() {
        let base = VerdictInputs {
            solve: crate::verdict::SolveFacts::Closed,
            ..VerdictInputs::default()
        };
        let plain = evaluate(&base);
        let design = design_with_axis(80.0, 0.0);
        let fact = axis_fact(&design, &material("Sapphire"), None).expect("a rule");
        assert!(!fact.is_followed());
        let with_note = evaluate(&base.with_axis(Some(fact)));
        assert_eq!(with_note.level, plain.level);
        assert_eq!(with_note.headline, plain.headline);
        assert_eq!(with_note.reasons.len(), plain.reasons.len() + 1);
        let note = with_note.reasons.last().expect("the note is listed last");
        assert_eq!(note.kind, ReasonKind::CrystalAxis);
        assert_eq!(note.level, Level::Good);
        assert!(note.fix.is_none());
    }

    #[test]
    fn the_note_does_not_count_as_a_thing_to_check() {
        let base = VerdictInputs {
            solve: crate::verdict::SolveFacts::Closed,
            missing_table: true,
            ..VerdictInputs::default()
        };
        let plain = evaluate(&base);
        let design = design_with_axis(80.0, 0.0);
        let fact = axis_fact(&design, &material("Sapphire"), None).expect("a rule");
        let with_note = evaluate(&base.with_axis(Some(fact)));
        assert_eq!(with_note.headline, plain.headline);
        assert_eq!(with_note.level, Level::Check);
    }

    #[test]
    fn a_deviation_just_past_the_tolerance_prints_a_decimal() {
        let fact = AxisFact {
            material: "Tourmaline".to_string(),
            rule: "In the Table Plane".to_string(),
            tolerance_deg: 15.0,
            deviation_deg: 15.4,
            tilt_deg: 74.6,
            measured: AxisMeasured::CrystalAxis,
        };
        assert!(!fact.is_followed());
        assert_eq!(
            reason_of(&fact).text,
            "The crystal axis is 15.4\u{b0} from the usual orientation for Tourmaline (In the \
             Table Plane, within 15.0\u{b0} is usual). This is a note only: it does not change \
             the verdict."
        );
        // Further past the limit the whole degrees already tell the two apart.
        let plainly_past = AxisFact {
            deviation_deg: 16.0,
            ..fact.clone()
        };
        assert!(
            reason_of(&plainly_past).text.contains(
                "The crystal axis is 16\u{b0} from the usual orientation for Tourmaline \
                          (In the Table Plane, within 15\u{b0} is usual)."
            ),
            "{}",
            reason_of(&plainly_past).text
        );
        // Inside the limit the degrees stay whole.
        let inside = AxisFact {
            deviation_deg: 14.6,
            tilt_deg: 20.0,
            ..fact
        };
        assert_eq!(
            reason_of(&inside).text,
            "The crystal axis leans 20\u{b0} from the table normal, which follows the usual \
             orientation for Tourmaline (In the Table Plane, within 15\u{b0})."
        );
    }

    #[test]
    fn a_face_up_rule_names_the_direction_it_measures() {
        let design = design_with_axis(60.0, 0.0);
        let fact = axis_fact(&design, &material("Tanzanite"), None).expect("a rule");
        assert_eq!(fact.measured, AxisMeasured::FaceUpDirection);
        assert_eq!(fact.rule, "Best Blue Face-Up");
        let text = reason_of(&fact).text;
        assert!(
            text.starts_with("The direction that gives Best Blue Face-Up"),
            "{text}"
        );
        assert!(
            text.contains("from the table normal") && text.contains("Tanzanite"),
            "{text}"
        );
        assert!(text.contains("within 15\u{b0}"), "{text}");
        assert!(!text.contains("crystal axis"), "{text}");
        // A face-up rule that is followed names the same direction and its whole degrees.
        let followed = AxisFact {
            material: "Tanzanite".to_string(),
            rule: "Best Blue Face-Up".to_string(),
            tolerance_deg: 15.0,
            deviation_deg: 5.0,
            tilt_deg: 60.0,
            measured: AxisMeasured::FaceUpDirection,
        };
        assert!(followed.is_followed());
        assert_eq!(
            reason_of(&followed).text,
            "The direction that gives Best Blue Face-Up stands 5\u{b0} from the table normal, \
             which follows the usual orientation for Tanzanite (within 15\u{b0})."
        );
    }
}
