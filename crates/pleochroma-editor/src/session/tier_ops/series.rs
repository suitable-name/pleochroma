//! The "Generate steps" ladder: [`EditorSession::generate_step_series`] and its linked form.

use crate::{
    loading::{naming::series_names, parse_index_list, parse_step_series_form},
    session::{EditChange, EditorSession, relations::linked_rung_relation},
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
    /// prefix is blank.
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
        let change = self.apply(Edit::Batch(edits)).map_err(|e| e.to_string())?;
        Ok(GeneratedSeries {
            change,
            start_index,
            added,
        })
    }

    /// [`Self::generate_step_series`] with the ladder LINKED: every tier after the
    /// first gets the relation "first tier's angle plus its own number of steps" (a
    /// step of 2 degrees on `P1` makes `P2 = P1 + 2`, `P3 = P1 + 4`, ...), added in the
    /// same undo step, so moving the first tier moves the whole ladder. The parameters,
    /// naming and errors are those of [`Self::generate_step_series`].
    ///
    /// # Errors
    ///
    /// As [`Self::generate_step_series`]; also the relation error's text when a rung
    /// would not be a facet angle.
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
        let first_id = self.design.peek_next_tier_id();
        // A pavilion ladder (negative angles) steps away from the girdle with a
        // negative step, which is a positive step in magnitude.
        let side = if start_angle.is_sign_negative() {
            -1.0
        } else {
            1.0
        };
        let mut edits = add_tier_edits(tiers, start_index);
        let added = edits.len();
        edits.extend((1..added).map(|rung| Edit::SetTierRelation {
            index: start_index + rung,
            relation: Some(linked_rung_relation(first_id, rung, angle_step, side)),
        }));
        let change = self
            .try_apply(Edit::Batch(edits))
            .map_err(|e| e.to_string())?;
        Ok(GeneratedSeries {
            change,
            start_index,
            added,
        })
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
        let existing_names: Vec<String> =
            self.design.tiers.iter().map(|t| t.name.clone()).collect();
        let angles: Vec<f64> = tiers.iter().map(|tier| tier.angle_deg).collect();
        for (tier, name) in
            tiers
                .iter_mut()
                .zip(series_names(name_prefix, &angles, &existing_names))
        {
            tier.name = name;
        }
        Ok((tiers, start_angle, angle_step))
    }
}
