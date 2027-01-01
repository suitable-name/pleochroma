//! The "Generate steps" ladder: [`EditorSession::generate_step_series`], its linked
//! form, and [`EditorSession::generate_ladder`], which picks between them from a
//! [`LadderForm`].

use crate::{
    loading::{
        StepSeriesError, naming::series_names, parse_index_list, parse_step_series_form,
        parse_tier_count,
    },
    manipulate::dependents::check_generated_insertion,
    session::{EditChange, EditorSession, relations::linked_rung_relation},
    tier_save::names_for_flat_insertion,
};
use pleochroma_cut_core::{ConstraintTier, Edit};

/// What [`EditorSession::generate_step_series`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GeneratedSeries {
    /// See [`EditChange`].
    pub change: EditChange,
    /// Index of the first generated tier.
    pub start_index: usize,
    /// How many tiers were appended.
    pub added: usize,
    /// Whether the rungs after the first follow the first tier: `true` for a linked
    /// ladder of two or more tiers, `false` for a plain ladder or a ladder of one tier.
    pub linked: bool,
}

impl GeneratedSeries {
    /// The note to show after Generating steps: `"Generated 1 tier."`, `"Generated 3
    /// tiers."`, or `"Generated 3 tiers, linked to the first."` when the rungs after the
    /// first follow the first tier.
    #[must_use]
    pub fn message(&self) -> String {
        let count = self.added;
        let plural = if count == 1 { "" } else { "s" };
        let suffix = if self.linked {
            ", linked to the first"
        } else {
            ""
        };
        format!("Generated {count} tier{plural}{suffix}.")
    }
}

/// The Generate steps form as typed, for [`EditorSession::generate_ladder`].
///
/// Each text field is read as [`EditorSession::generate_step_series`] documents:
/// `name_prefix` names the tiers ([`series_names`]); `start_angle`, `angle_step` and
/// `anchor` are parsed by [`parse_step_series_form`]; `indices` is parsed like the tier
/// form's Indices field; `count`, the number of tiers to append, by [`parse_tier_count`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LadderForm<'a> {
    /// The Name prefix of the generated tiers.
    pub name_prefix: &'a str,
    /// The Angle field's start angle, as typed.
    pub start_angle: &'a str,
    /// The angle step between rungs, as typed.
    pub angle_step: &'a str,
    /// How many tiers to generate, as typed.
    pub count: &'a str,
    /// The Indices field text shared by every generated tier.
    pub indices: &'a str,
    /// The optional anchor text.
    pub anchor: &'a str,
    /// Whether the rungs after the first follow the first tier ("Keep linked"):
    /// [`EditorSession::generate_step_series_linked`] when `true`,
    /// [`EditorSession::generate_step_series`] when `false`.
    pub linked: bool,
}

/// One `Edit::AddTier` per tier, appended in order from `start_index`.
fn add_tier_edits(tiers: Vec<ConstraintTier>, start_index: usize) -> Vec<Edit> {
    tiers
        .into_iter()
        .enumerate()
        .map(|(offset, tier)| Edit::AddTier {
            index: start_index + offset,
            tier,
        })
        .collect()
}

impl EditorSession {
    /// "Generate steps": builds `count` tiers with `ConstraintTier::step_series` from
    /// the form's texts (see [`parse_step_series_form`] for what a blank anchor means
    /// and which counts and angles are refused; `indices_text` is parsed like the tier
    /// form's Indices field) and appends them after the last tier as one `Edit::Batch`
    /// of `Edit::AddTier`s.
    ///
    /// The tiers are named by [`series_names`]: `"<name_prefix><n>"` counting on past
    /// any number a tier already bears (so a second ladder with the same prefix
    /// continues the first instead of repeating its names), or block names when the
    /// prefix is blank. The complete ladder must preserve all existing
    /// live and stored meets, including unresolved name components.
    ///
    /// # Errors
    ///
    /// A message ready to show the cutter: a parse failure naming the field, or the
    /// apply error's text.
    pub fn generate_step_series(
        &mut self,
        name_prefix: &str,
        start_angle_text: &str,
        angle_step_text: &str,
        count: i32,
        indices_text: &str,
        anchor_text: &str,
    ) -> Result<GeneratedSeries, String> {
        let (tiers, _, _) = self.step_series_tiers(
            name_prefix,
            start_angle_text,
            angle_step_text,
            count,
            indices_text,
            anchor_text,
        )?;
        let start_index = self.design.tiers.len();
        let edits = add_tier_edits(tiers, start_index);
        let added = edits.len();
        let change = self
            .apply(Edit::Batch(edits))
            .map_err(|error| crate::edit_error_text::edit_error_text(&self.design, &error))?;
        Ok(GeneratedSeries {
            change,
            start_index,
            added,
            linked: false,
        })
    }

    /// [`Self::generate_step_series`] with the ladder LINKED: every tier after the
    /// first gets the relation "first tier's angle plus its own number of steps" (a
    /// step of 2 degrees on `P1` makes `P2 = P1 + 2`, `P3 = P1 + 4`, ...), added in the
    /// same undo step, so moving the first tier moves the whole ladder. The parameters,
    /// naming and errors are those of [`Self::generate_step_series`]. The result's
    /// [`GeneratedSeries::linked`] is `true` when at least two tiers were added.
    ///
    /// # Errors
    ///
    /// As [`Self::generate_step_series`]; also the relation error's text when a rung
    /// would be horizontal or within the girdle tolerance. Every driven angle must
    /// be strictly between 0 and 90 degrees in magnitude. The first rung remains
    /// independent. Adjacent angles must still advance after relation rounding.
    pub fn generate_step_series_linked(
        &mut self,
        name_prefix: &str,
        start_angle_text: &str,
        angle_step_text: &str,
        count: i32,
        indices_text: &str,
        anchor_text: &str,
    ) -> Result<GeneratedSeries, String> {
        let (tiers, start_angle, angle_step) = self.step_series_tiers(
            name_prefix,
            start_angle_text,
            angle_step_text,
            count,
            indices_text,
            anchor_text,
        )?;
        let start_index = self.design.tiers.len();
        let mut edits = add_tier_edits(tiers, start_index);
        let added = edits.len();
        // Allocate on a private copy only after checking the whole addition,
        // including identities the existing schedule may still need.
        let additions = Edit::Batch(edits.clone());
        crate::session::check_tier_capacity(&self.design, &additions)
            .map_err(|error| crate::edit_error_text::edit_error_text(&self.design, &error))?;
        let mut trial = self.design.clone();
        trial
            .apply_edit(additions)
            .map_err(|error| crate::edit_error_text::edit_error_text(&trial, &error))?;
        let first_id = *trial
            .tier_ids
            .get(start_index)
            .ok_or("The first tier has no identity.")?;
        let labels = crate::tier_label::flat_labels(&trial.tiers);
        for rung in 1..added {
            let index = start_index + rung;
            crate::session::relations::checked_relation_target(&trial, &labels, index)
                .map_err(|error| crate::session::relation_message(&error))?;
            let edit = Edit::SetTierRelation {
                index,
                relation: Some(linked_rung_relation(
                    first_id,
                    rung,
                    angle_step,
                    start_angle.signum(),
                )),
            };
            trial
                .apply_edit(edit.clone())
                .map_err(|error| crate::edit_error_text::edit_error_text(&trial, &error))?;
            edits.push(edit);
        }
        let updates = crate::session::checked_relations(&trial)
            .map_err(|error| crate::session::relation_message(&error))?;
        for (index, angle) in updates {
            trial.tiers[index].angle_deg = angle;
        }
        for (offset, pair) in trial.tiers[start_index..].windows(2).enumerate() {
            let advance = (pair[1].angle_deg - pair[0].angle_deg) * angle_step.signum();
            let first = offset + 1;
            let second = offset + 2;
            if advance == 0.0 {
                return Err(StepSeriesError::CoincidentAngles { first, second }.into());
            }
            if advance < 0.0 {
                return Err(format!(
                    "Tiers {first} and {second} reverse the requested angle step."
                ));
            }
        }
        let change = self.try_apply(Edit::Batch(edits)).map_err(|error| {
            crate::edit_error_text::session_edit_error_text(&self.design, &error)
        })?;
        Ok(GeneratedSeries {
            change,
            start_index,
            added,
            linked: added > 1,
        })
    }

    /// Generates the ladder `form` describes: [`Self::generate_step_series_linked`]
    /// when `form.linked`, else [`Self::generate_step_series`]. One source for the
    /// form's fields and for which ladder runs, shared by every front end.
    ///
    /// # Errors
    ///
    /// As [`Self::generate_step_series`], and as [`Self::generate_step_series_linked`]
    /// when `form.linked`: a message ready to show the cutter.
    pub fn generate_ladder(&mut self, form: &LadderForm<'_>) -> Result<GeneratedSeries, String> {
        let LadderForm {
            name_prefix,
            start_angle,
            angle_step,
            count,
            indices,
            anchor,
            linked,
        } = *form;
        let count = parse_tier_count(count)?;
        if linked {
            self.generate_step_series_linked(
                name_prefix,
                start_angle,
                angle_step,
                count,
                indices,
                anchor,
            )
        } else {
            self.generate_step_series(name_prefix, start_angle, angle_step, count, indices, anchor)
        }
    }

    /// The Generate steps form turned into the ladder's tiers, named and ready to add,
    /// with the start angle and angle step they came from.
    fn step_series_tiers(
        &self,
        name_prefix: &str,
        start_angle_text: &str,
        angle_step_text: &str,
        count: i32,
        indices_text: &str,
        anchor_text: &str,
    ) -> Result<(Vec<ConstraintTier>, f64, f64), String> {
        let (start_angle, angle_step, count, first_constraint) =
            parse_step_series_form(start_angle_text, angle_step_text, count, anchor_text)?;
        let indices = parse_index_list(indices_text, self.design.meta.gear_teeth_abs())?;
        let mut tiers = ConstraintTier::step_series(
            name_prefix,
            start_angle,
            angle_step,
            count,
            &indices,
            &first_constraint,
        );
        let existing_names =
            names_for_flat_insertion(&self.design, self.design.tiers.len(), &tiers);
        let angles: Vec<f64> = tiers.iter().map(|tier| tier.angle_deg).collect();
        for (tier, name) in
            tiers
                .iter_mut()
                .zip(series_names(name_prefix, &angles, &existing_names))
        {
            tier.name = name;
        }
        check_generated_insertion(&self.design, self.design.tiers.len(), &tiers)
            .map_err(|error| crate::edit_error_text::meet_plan_error_text(&self.design, &error))?;
        Ok((tiers, start_angle, angle_step))
    }
}
