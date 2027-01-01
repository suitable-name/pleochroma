//! The typed texts of the planner's crystal-axis and rule fields and of the stones' Reasons.
//!
//! It says which of them change what, in which order, and when a draft goes. The desktop window
//! and the browser screen share it.

use crate::rough_planner::{
    axis::{
        notes::StoneKey,
        panel::{FIELD_AZIMUTH, FIELD_SECOND, FIELD_TILT, edited_orientation},
        rules::{FIELD_TOLERANCE, apply_field},
    },
    history::ModelHistory,
    problem::FieldProblem,
    typed::ShownText,
};
use pleochroma::optics::materials::GemMaterial;
use pleochroma_cut_core::{
    crystal_axis::{ColorPreset, default_rule},
    material::is_biaxial,
};
use std::collections::BTreeMap;

/// The ids of the three axis fields, in the order of their numbers.
const AXIS_IDS: [&str; 3] = ["axis-tilt", "axis-turn", "axis-second"];

/// The ids of the plan's rule fields (Tolerance, Weight, Tilt, Turn, Reason). A Reason is never
/// refused and has none.
const PLAN_IDS: [&str; 5] = [
    "plan-tolerance",
    "plan-weight",
    "plan-tilt",
    "plan-turn",
    "",
];

/// The same ids of the design's rule.
const DESIGN_IDS: [&str; 5] = [
    "design-tolerance",
    "design-weight",
    "design-tilt",
    "design-turn",
    "",
];

/// The texts in the fields of the axis and of the two rule editors.
///
/// Axis: tilt, turn, second axis. Rule: tolerance, weight, tilt, turn, Reason (the fields 3
/// to 7).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FieldsNow {
    /// Tilt, Turn and Second Axis.
    pub axis: [String; 3],
    /// The fields of the plan's rule.
    pub plan_rule: [String; 5],
    /// The fields of the design's rule.
    pub design_rule: [String; 5],
}

/// What the window last wrote into these fields.
#[derive(Debug, Clone, Default)]
pub struct FieldTexts {
    /// Tilt, Turn and Second Axis.
    pub axis: [ShownText; 3],
    /// The fields of the plan's rule.
    pub plan_rule: [ShownText; 5],
    /// The fields of the design's rule.
    pub design_rule: [ShownText; 5],
    /// The design the design's fields belong to.
    pub design: Option<i64>,
}

/// What was applied.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settled {
    /// The crystal axis changed.
    pub axis: bool,
    /// A rule or its Reason changed.
    pub rules: bool,
}

/// The first text that could not be applied; what came before it is applied.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FieldRefusal {
    /// The field and the sentence.
    pub problem: FieldProblem,
    /// What was applied before it.
    pub settled: Settled,
}

/// Applies every typed text, each as one undo step: the axis, then the plan's rule, then the
/// design's. A text that is not typed is skipped, and without a material nothing is applied.
///
/// # Errors
///
/// The first text that cannot be applied, with what was applied before it.
pub fn settle_fields(
    history: &mut ModelHistory,
    texts: &mut FieldTexts,
    now: &FieldsNow,
    material: Option<(&GemMaterial, &[ColorPreset])>,
) -> Result<Settled, FieldRefusal> {
    let mut settled = Settled::default();
    let Some((material, presets)) = material else {
        return Ok(settled);
    };
    let outcome = (|| {
        let biaxial = is_biaxial(material.optical_character);
        settle_axis(history, &mut texts.axis, &now.axis, biaxial, &mut settled)?;
        let editor = RuleEditor { material, presets };
        editor.settle(
            history,
            None,
            &mut texts.plan_rule,
            &now.plan_rule,
            &mut settled,
        )?;
        let Some(design) = texts.design else {
            return Ok(());
        };
        editor.settle(
            history,
            Some(design),
            &mut texts.design_rule,
            &now.design_rule,
            &mut settled,
        )
    })();
    match outcome {
        Ok(()) => Ok(settled),
        Err(problem) => Err(FieldRefusal { problem, settled }),
    }
}

/// The three fields of the axis. They count only while the axis is set; the second one only for
/// a biaxial material, which shows it.
fn settle_axis(
    history: &mut ModelHistory,
    texts: &mut [ShownText; 3],
    now: &[String; 3],
    biaxial: bool,
    settled: &mut Settled,
) -> Result<(), FieldProblem> {
    for (slot, field) in [FIELD_TILT, FIELD_AZIMUTH, FIELD_SECOND]
        .into_iter()
        .enumerate()
    {
        if field == FIELD_SECOND && !biaxial {
            continue;
        }
        let Some(current) = history.model.orientation else {
            break;
        };
        let Some(text) = texts[slot].typed(&now[slot]) else {
            continue;
        };
        let next = edited_orientation(&current, field, text)
            .map_err(FieldProblem::in_field(AXIS_IDS[slot]))?;
        texts[slot].accept(text);
        if next != current {
            history.model.orientation = Some(next);
            settled.axis |= history.commit();
        }
    }
    Ok(())
}

/// What a rule field is read with.
struct RuleEditor<'a> {
    material: &'a GemMaterial,
    presets: &'a [ColorPreset],
}

impl RuleEditor<'_> {
    /// The five fields of the plan's rule (`design` is `None`) or of a design's.
    fn settle(
        &self,
        history: &mut ModelHistory,
        design: Option<i64>,
        texts: &mut [ShownText; 5],
        now: &[String; 5],
        settled: &mut Settled,
    ) -> Result<(), FieldProblem> {
        let ids = if design.is_some() {
            DESIGN_IDS
        } else {
            PLAN_IDS
        };
        for (field, slot) in (FIELD_TOLERANCE..).zip(0..ids.len()) {
            let Some(text) = texts[slot].typed(&now[slot]) else {
                continue;
            };
            let rules = &history.overrides;
            let (setting, base) = design.map_or_else(
                || (rules.plan.clone(), default_rule(self.material)),
                |entry| {
                    (
                        rules.designs.get(&entry).cloned().unwrap_or_default(),
                        rules.plan_rule(history.model.orientation.as_ref(), self.material),
                    )
                },
            );
            let next = apply_field(&setting, field, text, self.presets, base)
                .map_err(FieldProblem::in_field(ids[slot]))?;
            texts[slot].accept(text);
            if next != setting {
                settled.rules |= history.edit_overrides(|overrides| match design {
                    Some(entry) => overrides.set_design(entry, next),
                    None => overrides.set_plan(next),
                });
            }
        }
        Ok(())
    }
}

/// The Reasons being typed, by stone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReasonDrafts(BTreeMap<StoneKey, String>);

impl ReasonDrafts {
    /// Keeps `text` as what is typed for the stone `key`.
    pub fn type_into(&mut self, key: StoneKey, text: &str) {
        self.0.insert(key, text.to_owned());
    }

    /// The text a row shows: the draft, else the stored Reason.
    #[must_use]
    pub fn shown<'a>(&'a self, key: StoneKey, stored: &'a str) -> &'a str {
        self.0.get(&key).map_or(stored, String::as_str)
    }

    /// Drops the draft of one stone, whose Reason was given.
    pub fn remove(&mut self, key: StoneKey) {
        self.0.remove(&key);
    }

    /// Takes the drafts out, in the order of the stones.
    pub fn take(&mut self) -> Vec<(StoneKey, String)> {
        std::mem::take(&mut self.0).into_iter().collect()
    }

    /// The stones they were typed for are gone.
    pub fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(test)]
mod tests;
