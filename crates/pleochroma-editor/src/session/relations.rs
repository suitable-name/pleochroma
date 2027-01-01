//! Parametric tier relations in the editor session: a tier's angle driven by an
//! expression over other tiers' angles (`P2 = P1 - 2`), kept true through every edit,
//! undo and redo.
//!
//! The engine lives in `pleochroma_cut_core::design` (`TierRelation`,
//! `Design::evaluate_relations`) and the file format carries relations; this module is
//! the part that makes them behave in an editor:
//!
//! - Every edit that goes through [`EditorSession::try_apply`] (and so
//!   [`EditorSession::apply`], [`EditorSession::apply_coalescing`] and every convenience
//!   action built on them) is checked against the design's relations first. The edit is
//!   tried on a copy; the angles the relations then give are folded into the SAME
//!   [`Edit::Batch`], so one undo step reverts the edit and every tier that followed it,
//!   exactly. A design without relations skips all of this.
//! - An edit that directly changes a tier whose angle follows a relation is refused with
//!   [`SessionEditError::Driven`] ("This angle follows a relation (P2 = P1 - 2). Edit
//!   the relation or remove it."). An edit after which the relations cannot be satisfied
//!   (a loop, a girdle or a result outside `(0, 90)` degrees) is refused with
//!   [`SessionEditError::Relation`]. Nothing changes in either case.
//! - An edit that replaces the relations wholesale ([`Edit::ReplaceSchedule`], alone or
//!   inside a batch) is the exception to that refusal: the tiers it moves are moved to the
//!   angles it carries, and the relations it carries are the ones that hold afterwards (the
//!   fold below still makes them true). Only a later part of the same batch that moves a
//!   driven tier of the NEW schedule is refused.
//! - Removing a tier that other relations read also clears those relations in the same
//!   undo step: the tiers keep their current angles, and
//!   [`EditorSession::take_relation_notice`] says which ones. A pending notice survives
//!   refusals and no-ops. The next edit or history move replaces or clears it.
//!
//! # Errors of the `apply` family
//!
//! [`EditorSession::apply`] and the actions built on it return an [`EditError`], whose raw
//! `Display` counts positions from zero. Word it for the cutter with
//! [`crate::edit_error_text::edit_error_text`] (or `edit_error_text_without_design` when no
//! design is at hand), which counts tiers from one and names them as the tier table does.
//! [`EditorSession::try_apply`] and the relation methods return [`SessionEditError`], which
//! already words its edit, driven and relation refusals for the cutter. Every error keeps its
//! typed reason ([`EditRefusal::FollowsRelation`] or [`EditRefusal::RelationUnsatisfied`])
//! and its relation expression for structured callers.

use super::{EditChange, EditorSession, TierRows};
use crate::loading::naming::expression_design;

use pleochroma_cut_core::{
    Design, Edit, EditError, EditRefusal, TierId, TierLabelInfo,
    design::{RelationError, TierRelation},
    is_girdle_angle, is_horizontal_angle,
};
use std::{fmt, time::Duration};

#[cfg(test)]
mod tests;

pub fn valid_relation_magnitude(value: f64) -> bool {
    value.is_finite() && value > 0.0 && value < 90.0 && !is_girdle_angle(value)
}

/// Let `EditorSession` perform its own relation updates while retaining every mast edit.
///
/// The complete relation-settled state was already solved and validated before this
/// conversion. A tier whose angle follows a relation keeps the design's current angle
/// here, so the edit does not read as a direct change of a driven tier; its mast still
/// applies.
#[must_use]
pub fn edits_for_relation_session(design: &Design, edit: Edit) -> Edit {
    match edit {
        Edit::ModifyTier { index, mut tier } => {
            if design.is_tier_driven(index) {
                tier.angle_deg = design.tiers[index].angle_deg;
            }
            Edit::ModifyTier { index, tier }
        }
        Edit::Batch(edits) => Edit::Batch(
            edits
                .into_iter()
                .map(|edit| edits_for_relation_session(design, edit))
                .collect(),
        ),
        other => other,
    }
}

/// Checks that flat tier `index` may follow a relation at all, naming the tier in the
/// editor's message wording when it may not.
pub(super) fn checked_relation_target(
    design: &Design,
    labels: &[TierLabelInfo],
    index: usize,
) -> Result<(), RelationError> {
    let Some(tier) = design.tiers.get(index) else {
        return Err(RelationError::NoSuchTier { index });
    };
    let label = || crate::tier_label::message_label_in(design, labels, index);
    if is_horizontal_angle(tier.angle_deg) {
        Err(RelationError::HorizontalTier { tier: label() })
    } else if is_girdle_angle(tier.angle_deg) {
        Err(RelationError::GirdleTier { tier: label() })
    } else {
        Ok(())
    }
}

/// Rewrites the bare tier names a core relation error carries into the editor's message
/// labels, where exactly one tier of `design` bears the core's name.
fn labelled_relation_error(
    design: &Design,
    labels: &[TierLabelInfo],
    error: RelationError,
) -> RelationError {
    let relabel = |name: String| {
        let matches: Vec<usize> = (0..design.tiers.len())
            .filter(|&index| design.relation_label(index) == name)
            .collect();
        match matches.as_slice() {
            [index] => crate::tier_label::message_label_in(design, labels, *index),
            _ => name,
        }
    };
    match error {
        RelationError::MissingTier { tier } => RelationError::MissingTier {
            tier: relabel(tier),
        },
        RelationError::OutOfRange { tier, value } => RelationError::OutOfRange {
            tier: relabel(tier),
            value,
        },
        RelationError::HorizontalTier { tier } => RelationError::HorizontalTier {
            tier: relabel(tier),
        },
        RelationError::GirdleTier { tier } => RelationError::GirdleTier {
            tier: relabel(tier),
        },
        RelationError::DivisionByZero { tier } => RelationError::DivisionByZero {
            tier: relabel(tier),
        },
        RelationError::NotFinite { tier } => RelationError::NotFinite {
            tier: relabel(tier),
        },
        RelationError::Cycle(names) => {
            RelationError::Cycle(names.into_iter().map(relabel).collect())
        }
        other => other,
    }
}

/// Check every result before letting the caller write any of them. The core
/// evaluates magnitudes, then restores each follower's original side.
pub fn checked_relations(design: &Design) -> Result<Vec<(usize, f64)>, RelationError> {
    let labels = crate::tier_label::flat_labels(&design.tiers);
    let updates = design
        .evaluate_relations()
        .map_err(|error| labelled_relation_error(design, &labels, error))?;
    for &(index, angle) in &updates {
        if !valid_relation_magnitude(angle.abs()) {
            return Err(RelationError::OutOfRange {
                tier: crate::tier_label::message_label_in(design, &labels, index),
                value: angle.abs(),
            });
        }
        checked_relation_target(design, &labels, index)?;
    }
    Ok(updates)
}

/// Preserve the engine's typed cause while reporting the editor's stricter range.
pub fn relation_message(error: &RelationError) -> String {
    if let RelationError::OutOfRange { tier, value } = error {
        format!(
            "{tier} would come out at {value:.2}°. A relation must give an angle greater than 0° \
             and less than 90°, outside the girdle tolerance."
        )
    } else {
        error.to_string()
    }
}

/// The note to show after Remove relation: `{tier} no longer follows a relation. It
/// keeps its angle.`
///
/// `tier` is the tier's shown name (the tier table's Name column, from
/// [`crate::tier_label::shown_tier_name`]), taken before the relation is cleared.
#[must_use]
pub fn relation_removed_text(tier: &str) -> String {
    format!("{tier} no longer follows a relation. It keeps its angle.")
}

/// What an attempt to edit the angle of a tier that follows a relation says (the angle cell,
/// the keyboard and the scroll wheel; nothing is edited).
pub const DRIVEN_ANGLE_HINT: &str = "This angle follows a relation. Edit it in the Tier form.";

/// The sentence for relations an edit freed, to follow the edit's own toast: `None` when it
/// freed none. Names only the tiers; the notice's own text says more than a toast has room
/// for.
#[must_use]
pub fn relation_cleared_text(notice: &RelationNotice) -> Option<String> {
    let names = notice
        .cleared
        .iter()
        .map(|cleared| cleared.tier.as_str())
        .collect::<Vec<_>>()
        .join(", ");
    match notice.cleared.len() {
        0 => None,
        1 => Some(format!(
            "Removed the relation of {names}; its angle stays as it is."
        )),
        _ => Some(format!(
            "Removed the relations of {names}; their angles stay as they are."
        )),
    }
}

/// How far a driven tier's angle may differ from its old value in an edit and still
/// count as untouched (a form round trip through text adds noise this small).
const DRIVEN_ANGLE_TOLERANCE_DEG: f64 = 1e-6;

/// A tier whose angle follows a relation, refused a direct edit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationRefusal {
    /// The driven tier's position.
    pub tier: usize,
    /// Its name for messages: its own name, or `tier 3 (C3)` when it has none or an
    /// old-style label (the tier table's Name column rule).
    pub label: String,
    /// Its relation as a cutter reads it (`P1 - 2`).
    pub relation: String,
}

impl fmt::Display for RelationRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "This angle follows a relation ({} = {}). Edit the relation or remove it.",
            self.label, self.relation
        )
    }
}

/// Why [`EditorSession::try_apply`] (or a relation method) changed nothing.
#[derive(Debug, Clone, PartialEq)]
pub enum SessionEditError {
    /// The edit itself is invalid (a tier that does not exist).
    Edit(EditError),
    /// The edit changes the angle of a tier that follows a relation.
    Driven(RelationRefusal),
    /// The relations cannot be satisfied after the edit, or the relation asked for is
    /// not usable.
    Relation(RelationError),
}

impl fmt::Display for SessionEditError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Edit(error) => f.write_str(
                &crate::edit_error_text::edit_error_text_without_design(error),
            ),
            Self::Driven(refusal) => fmt::Display::fmt(refusal, f),
            Self::Relation(error) => f.write_str(&relation_message(error)),
        }
    }
}

impl std::error::Error for SessionEditError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Edit(error) => Some(error),
            Self::Driven(_) => None,
            Self::Relation(error) => Some(error),
        }
    }
}

impl From<EditError> for SessionEditError {
    fn from(error: EditError) -> Self {
        Self::Edit(error)
    }
}

impl From<RelationError> for SessionEditError {
    fn from(error: RelationError) -> Self {
        Self::Relation(error)
    }
}

/// One relation an edit freed because a tier it read was removed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClearedRelation {
    /// The tier that followed it (`P2`).
    pub tier: String,
    /// What it read, in the names before the removal (`P1 - 2`).
    pub relation: String,
}

/// The relations an edit cleared because a tier they read was removed: the tiers keep
/// their current angles but follow nothing now. See
/// [`EditorSession::take_relation_notice`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelationNotice {
    /// The freed relations, in tier order.
    pub cleared: Vec<ClearedRelation>,
}

impl fmt::Display for RelationNotice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let list = self
            .cleared
            .iter()
            .map(|cleared| {
                format!(
                    "{} (was {} = {})",
                    cleared.tier, cleared.tier, cleared.relation
                )
            })
            .collect::<Vec<_>>()
            .join(", ");
        if self.cleared.len() == 1 {
            write!(
                f,
                "{list} no longer follows a relation because a tier it read was removed. \
                 It keeps its current angle."
            )
        } else {
            write!(
                f,
                "{list} no longer follow a relation because a tier they read was removed. \
                 They keep their current angles."
            )
        }
    }
}

/// Whether `edit` (or a part of a batch) sets a relation: one relation, or a whole-schedule
/// replacement that brings relations with it.
///
/// The second kind must be evaluated like the first, or a replacement whose driven angles do
/// not match its relations (a variant or an import made elsewhere) would stand as given
/// until some later edit happened to fix them.
fn sets_a_relation(edit: &Edit) -> bool {
    match edit {
        Edit::SetTierRelation {
            relation: Some(_), ..
        } => true,
        Edit::ReplaceSchedule(state) => !state.tier_relations.is_empty(),
        Edit::Batch(edits) => edits.iter().any(sets_a_relation),
        _ => false,
    }
}

/// Whether `edit` (or a part of a batch) replaces the whole schedule, relations included.
fn replaces_the_schedule(edit: &Edit) -> bool {
    match edit {
        Edit::ReplaceSchedule(_) => true,
        Edit::Batch(edits) => edits.iter().any(replaces_the_schedule),
        _ => false,
    }
}

/// Refuses an edit (already tried, giving `trial`) that changed the angle of a tier that
/// follows a relation in `before`. A tier whose relation the same edit clears is free.
fn refuse_direct_change_of_driven(before: &Design, trial: &Design) -> Result<(), SessionEditError> {
    for id in before.tier_relations.keys() {
        if !trial.tier_relations.contains_key(id) {
            continue;
        }
        let (Some(was), Some(now)) = (before.index_of_tier_id(*id), trial.index_of_tier_id(*id))
        else {
            continue;
        };
        let moved = (trial.tiers[now].angle_deg - before.tiers[was].angle_deg).abs();
        if moved > DRIVEN_ANGLE_TOLERANCE_DEG {
            let labels = crate::tier_label::flat_labels(&before.tiers);
            return Err(SessionEditError::Driven(RelationRefusal {
                tier: was,
                label: crate::tier_label::message_label_in(before, &labels, was),
                relation: before.relation_text(was).unwrap_or_default(),
            }));
        }
    }
    Ok(())
}

/// `design` as it stands right after the last whole-schedule replacement inside `edit`
/// (the edit itself or a part of a batch), or `None` when `edit` replaces no schedule.
///
/// That state is what the driven tiers of the edit's result are compared with: a
/// replacement defines which tiers follow a relation and where they stand, and only what
/// the edit does AFTER it can count as a direct change of a driven tier.
fn state_after_schedule_replacement(design: &Design, edit: &Edit) -> Option<Design> {
    if !replaces_the_schedule(edit) {
        return None;
    }
    match edit {
        Edit::Batch(edits) => {
            let mut running = design.clone();
            let mut baseline = None;
            for part in edits {
                if let Some(found) = state_after_schedule_replacement(&running, part) {
                    baseline = Some(found);
                }
                running.apply_edit(part.clone()).ok()?;
            }
            baseline
        }
        replacement => {
            let mut after = design.clone();
            after.apply_edit(replacement.clone()).ok()?;
            Some(after)
        }
    }
}

impl EditorSession {
    /// Applies `edit` through [`pleochroma_cut_core::History::apply`], keeping tier relations
    /// true. Like [`Self::apply`], but a refusal comes back typed.
    ///
    /// # Errors
    ///
    /// [`SessionEditError::Edit`] carries the underlying edit error.
    /// [`SessionEditError::Driven`] means the edit changes a tier that follows a relation.
    /// [`SessionEditError::Relation`] means the relations cannot be satisfied afterwards.
    /// On `Err` the session, including any pending relation notice, is unchanged.
    pub fn try_apply(&mut self, edit: Edit) -> Result<EditChange, SessionEditError> {
        self.try_apply_mapped(edit, None).map(|(change, _)| change)
    }

    /// [`Self::try_apply`], also returning how the edit (with the relation updates folded
    /// into it) renumbered the tier rows, for a caller that keeps a row selection of its
    /// own (the desktop's single selected row) and must make it follow its tier the way
    /// [`Self::multi_selected`] does. See [`super::TierIndexMap::map_table_row`].
    ///
    /// `label`, when it holds any text, words the history step instead of
    /// [`Edit::describe`] ([`pleochroma_cut_core::History::apply_labeled`]). For instance,
    /// opening a saved variant can use its name.
    ///
    /// # Errors
    ///
    /// As [`Self::try_apply`].
    pub fn try_apply_mapped(
        &mut self,
        edit: Edit,
        label: Option<&str>,
    ) -> Result<(EditChange, super::TierIndexMap), SessionEditError> {
        let (edit, notice) = self.with_relations_folded(edit)?;
        let before = TierRows::capture(&self.design, Some(&edit));
        // The step's words are read from the design before the edit, as `History` words
        // its steps: the caller's own words when they hold any text, else the edit's own
        // sentence.
        let own_words = label.map(str::trim).filter(|words| !words.is_empty());
        let description = own_words.map_or_else(|| edit.describe(&self.design), str::to_owned);
        let applied = match label {
            Some(label) => self.history.apply_labeled(&mut self.design, edit, label),
            None => self.history.apply(&mut self.design, edit),
        };
        applied.map_err(SessionEditError::Edit)?;
        self.record_pushed_step(description);
        self.relation_notice = notice;
        Ok(self.record_change(&before))
    }

    /// [`Self::try_apply`] through [`pleochroma_cut_core::History::apply_coalescing`].
    /// The same `key` within the window merges into the previous undo step, folded
    /// relation updates and all.
    ///
    /// # Errors
    ///
    /// As [`Self::try_apply`].
    pub fn try_apply_coalescing(
        &mut self,
        edit: Edit,
        key: u64,
        now: Duration,
    ) -> Result<EditChange, SessionEditError> {
        let (edit, notice) = self.with_relations_folded(edit)?;
        let before = TierRows::capture(&self.design, Some(&edit));
        let probe = self.coalescing_probe();
        let description = edit.describe(&self.design);
        self.history
            .apply_coalescing(&mut self.design, edit, key, now)
            .map_err(SessionEditError::Edit)?;
        self.record_coalesced_step(description, probe);
        self.relation_notice = notice;
        Ok(self.record_change(&before).0)
    }

    /// Preserves the reason and full message on this call's [`EditError`]. A direct
    /// change of a driven tier names its position. An unsatisfied relation can span tiers.
    pub(super) fn legacy_edit_error(&self, error: SessionEditError) -> EditError {
        let tier_count = self.design.tiers.len();
        match error {
            SessionEditError::Edit(error) => error,
            SessionEditError::Driven(driven) => EditError::at(driven.tier, tier_count)
                .because(EditRefusal::FollowsRelation)
                .with_detail(driven.to_string()),
            SessionEditError::Relation(relation) => EditError::whole_design(tier_count)
                .because(EditRefusal::RelationUnsatisfied)
                .with_detail(relation_message(&relation)),
        }
    }

    /// Takes the last edit's notice of surviving followers freed by a removal.
    /// Multi-select Delete takes this notice itself and returns it in
    /// [`super::RemovedTiers`].
    ///
    /// The next successful edit replaces or clears this notice. Undo, redo and jumps
    /// clear it only if they move, even if a later step in the jump fails. Refused
    /// edits and actions that leave history in place preserve the notice.
    pub const fn take_relation_notice(&mut self) -> Option<RelationNotice> {
        self.relation_notice.take()
    }

    /// Drops an earlier notice after a history move.
    pub(super) fn expire_relation_notice(&mut self) {
        self.relation_notice = None;
    }

    /// Makes `edit` safe for a design with relations and folds in what the relations
    /// then require, with the notice for the relations it clears. Returns `edit`
    /// unchanged when nothing needs folding (and always for a design without relations
    /// that sets none).
    fn with_relations_folded(
        &self,
        edit: Edit,
    ) -> Result<(Edit, Option<RelationNotice>), SessionEditError> {
        super::check_tier_capacity(&self.design, &edit)?;
        if self.design.tier_relations.is_empty() && !sets_a_relation(&edit) {
            return Ok((edit, None));
        }
        let mut trial = self.design.clone();
        trial.apply_edit(edit.clone())?;
        // A whole-schedule replacement says which tiers follow a relation: compare with
        // what it says, not with the design it replaces.
        let replaced = state_after_schedule_replacement(&self.design, &edit);
        refuse_direct_change_of_driven(replaced.as_ref().unwrap_or(&self.design), &trial)?;
        let (clears, notice) = self.dangling_relation_clears(&mut trial);
        let updates = checked_relations(&trial)?;
        let changes: Vec<(usize, f64, f64)> = updates
            .into_iter()
            .filter_map(|(position, new_deg)| {
                let old_deg = trial.tiers.get(position)?.angle_deg;
                (old_deg.to_bits() != new_deg.to_bits()).then_some((position, old_deg, new_deg))
            })
            .collect();
        if clears.is_empty() && changes.is_empty() {
            return Ok((edit, None));
        }
        let mut edits = Vec::with_capacity(2 + clears.len());
        edits.push(edit);
        edits.extend(clears);
        if !changes.is_empty() {
            edits.push(Edit::RetargetAngles { changes });
        }
        Ok((Edit::Batch(edits), notice))
    }

    /// The `SetTierRelation` clears for every relation in `trial` that reads a tier
    /// the edit removed (also dropped from `trial`, so the evaluation that follows sees
    /// them gone), with the notice that names them.
    fn dangling_relation_clears(&self, trial: &mut Design) -> (Vec<Edit>, Option<RelationNotice>) {
        let mut dangling: Vec<(TierId, usize)> = trial
            .tier_relations
            .iter()
            .filter(|(_, relation)| {
                relation
                    .references()
                    .iter()
                    .any(|reference| trial.index_of_tier_id(*reference).is_none())
            })
            .filter_map(|(id, _)| trial.index_of_tier_id(*id).map(|position| (*id, position)))
            .collect();
        dangling.sort_by_key(|&(_, position)| position);
        if dangling.is_empty() {
            return (Vec::new(), None);
        }
        let self_labels = crate::tier_label::flat_labels(&self.design.tiers);
        let trial_labels = crate::tier_label::flat_labels(&trial.tiers);
        let mut clears = Vec::with_capacity(dangling.len());
        let mut cleared = Vec::with_capacity(dangling.len());
        for (id, position) in dangling {
            // Names as they were before the removal, so the notice can still say what
            // the relation read.
            let before = self.design.index_of_tier_id(id);
            let describe = |design: &Design, labels: &[TierLabelInfo], index: usize| {
                (
                    crate::tier_label::message_label_in(design, labels, index),
                    design.relation_text(index),
                )
            };
            let (tier, relation) = before.map_or_else(
                || describe(trial, &trial_labels, position),
                |index| describe(&self.design, &self_labels, index),
            );
            cleared.push(ClearedRelation {
                tier,
                relation: relation.unwrap_or_default(),
            });
            trial.tier_relations.remove(&id);
            clears.push(Edit::SetTierRelation {
                index: position,
                relation: None,
            });
        }
        let notice = (!cleared.is_empty()).then_some(RelationNotice { cleared });
        (clears, notice)
    }

    /// Makes the angle of tier `tier` follow the relation written in `text` (`P1 - 2`,
    /// `(P1 + P3) / 2`; a leading `=` is ignored), as one undo step that also moves the
    /// tier to the angle the relation gives. Trimmed aliases resolve exactly first,
    /// then ignoring ASCII case. `[Crown Main]` names a tier with spaces.
    ///
    /// `Ok(None)` when the tier already follows exactly this relation.
    ///
    /// # Errors
    ///
    /// [`SessionEditError::Relation`] when the tier is a table, culet or girdle tier
    /// (they cannot follow a relation), `text` cannot be read, it names a tier that does
    /// not exist, tiers would read each other in a loop, or the result is not a facet
    /// angle (strictly between 0 and 90 degrees and outside the girdle tolerance).
    /// Nothing changes on `Err`.
    pub fn set_tier_relation(
        &mut self,
        tier: usize,
        text: &str,
    ) -> Result<Option<EditChange>, SessionEditError> {
        let labels = crate::tier_label::flat_labels(&self.design.tiers);
        checked_relation_target(&self.design, &labels, tier)?;
        let relation = expression_design(&self.design).parse_relation(text)?;
        if self.design.tier_relation(tier) == Some(&relation) {
            checked_relations(&self.design)?;
            return Ok(None);
        }
        self.try_apply(Edit::SetTierRelation {
            index: tier,
            relation: Some(relation),
        })
        .map(Some)
    }

    /// Frees tier `tier` from its relation; it keeps its current angle. One undo step.
    ///
    /// `Ok(None)` when the tier follows no relation (or does not exist).
    ///
    /// # Errors
    ///
    /// [`Self::try_apply`]'s error.
    pub fn clear_tier_relation(
        &mut self,
        tier: usize,
    ) -> Result<Option<EditChange>, SessionEditError> {
        if self.design.tier_relation(tier).is_none() {
            return Ok(None);
        }
        self.try_apply(Edit::SetTierRelation {
            index: tier,
            relation: None,
        })
        .map(Some)
    }

    /// The relation of tier `tier` as a cutter reads it (`P1 - 2`), if it has one.
    #[must_use]
    pub fn tier_relation_display(&self, tier: usize) -> Option<String> {
        self.design.relation_text(tier)
    }

    /// Whether the angle of tier `tier` follows a relation.
    #[must_use]
    pub fn is_driven(&self, tier: usize) -> bool {
        self.design.is_tier_driven(tier)
    }

    /// The tiers (positions, ascending) tier `tier`'s relation reads; empty when it
    /// follows none.
    #[must_use]
    pub fn drivers_of(&self, tier: usize) -> Vec<usize> {
        self.design.relation_drivers(tier)
    }

    /// The tiers (positions, ascending) whose relation reads tier `tier` directly.
    #[must_use]
    pub fn dependants_of(&self, tier: usize) -> Vec<usize> {
        self.design.relation_dependants(tier)
    }
}

/// The relation a linked step series gives rung `rung` (the first rung is 0): the first
/// rung's angle magnitude plus `rung` steps, so moving the first rung moves the whole
/// ladder. `side` is `-1.0` for a pavilion ladder (a step of -5 degrees away from the
/// girdle is +5 in magnitude) and `1.0` for a crown ladder.
#[must_use]
pub(super) fn linked_rung_relation(
    first: TierId,
    rung: usize,
    step_deg: f64,
    side: f64,
) -> TierRelation {
    let delta = pleochroma_cut_core::design::snap_noise(rung as f64 * step_deg * side);
    TierRelation::new(pleochroma_cut_core::design::RelationExpr::offset_from(
        first, delta,
    ))
}
