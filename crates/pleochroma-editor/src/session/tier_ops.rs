//! The tier table's structural edits, as [`EditorSession`] methods: Duplicate, Remove,
//! Move, Detach/Reattach, the multi-select batch delete, Adopt (all/selected), the
//! "Generate steps" ladder, "Mirror to the other block" and the inline angle cell's text
//! commit.
//!
//! Every one goes through [`EditorSession::try_apply`] (so `History` stays the only thing
//! that mutates `Design`) and returns what the UI needs to announce the change and to
//! decide how much to refresh. The desktop's tier-list callbacks and the web app's tier
//! table both call these, so the two edit identically.

use super::{EditChange, EditorSession, RelationNotice, SessionEditError};
use crate::{
    adoption::{adopt_all_targets, kept_pinned, refusal, unadopted_meet},
    depth_rule::{copy_tier, replace_rule},
    loading::{
        naming::expression_design, next_free_block_name, parse_angle_only_with_names,
        unique_duplicate_name,
    },
    manipulate::{
        dependents::{MeetPlanError, check_generated_insertion, remove_tiers_edit},
        tiers_naming,
    },
    tier_label::shown_tier_name,
    tier_save::names_for_flat_insertion,
};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, EditError, MeetPickBlock, PickCorner, design::ExprError,
    is_legacy_123_abc,
};
use std::{cell::LazyCell, collections::BTreeSet, fmt};

mod concave;
mod mirror;
mod series;

pub use mirror::{MirrorOutcome, MirrorTierError};
pub use series::{GeneratedSeries, LadderForm};

#[cfg(test)]
mod tests;

/// Keep the copy operations' existing error type and the planner's full reason.
fn check_copy(design: &Design, at: usize, tier: &ConstraintTier) -> Result<(), EditError> {
    check_generated_insertion(design, at, std::slice::from_ref(tier)).map_err(|error| match error {
        MeetPlanError::Edit(cause) => cause,
        other => EditError::whole_design(design.tiers.len()).with_detail(other.to_string()),
    })
}

/// `tier N (shown name)` from the tier table's Name column rule; `tier N` when missing.
fn numbered_label(design: &Design, index: usize) -> String {
    crate::tier_label::numbered_tier_label(design, index)
}

/// What [`EditorSession::duplicate_tier`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DuplicateOutcome {
    /// See [`EditChange`].
    pub change: EditChange,
    /// Where the copy sits (right after its source).
    pub new_index: usize,
    /// The source's Name column: its own name, or its code when a concave tier's name is
    /// blank or the flat tier is unnamed or old-style (the tier table's Name column rule).
    pub source_label: String,
    /// The copy's generated name. An unnamed concave copy stays blank.
    pub duplicate_label: String,
}

/// What [`EditorSession::remove_tier`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedTier {
    /// See [`EditChange`].
    pub change: EditChange,
    /// The removed tier's Name column: its own name, or its code when it is unnamed or
    /// old-style, or when a concave tier's name is blank (the tier table's Name column rule).
    pub name: String,
    /// How many index-wheel positions (facets) it had.
    pub facet_count: usize,
}

impl RemovedTier {
    /// The note the tier table shows after this removal: the removed row's name, how many
    /// facets it had and the Undo offer, such as `Removed Table (1 facet), Undo`.
    #[must_use]
    pub fn toast_text(&self) -> String {
        removal_toast_text(&self.name, self.facet_count)
    }
}

/// The note the tier table shows after a tier is removed: `Removed {name} ({n} facet{s}),
/// Undo`, with `facet` singular for one facet.
#[must_use]
pub fn removal_toast_text(name: &str, facet_count: usize) -> String {
    let plural = if facet_count == 1 { "" } else { "s" };
    format!("Removed {name} ({facet_count} facet{plural}), Undo")
}

/// What [`EditorSession::remove_multi_selected`] removed in one undo step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemovedTiers {
    /// See [`EditChange`].
    pub change: EditChange,
    /// Number of selected tiers removed.
    pub count: usize,
    /// Surviving tiers freed from their relations, in final row order.
    pub notice: Option<RelationNotice>,
}

impl RemovedTiers {
    /// The confirmation for the tier table, including any freed relations.
    #[must_use]
    pub fn sentence(&self) -> String {
        let noun = if self.count == 1 { "tier" } else { "tiers" };
        let summary = format!("Removed {} {noun}.", self.count);
        match &self.notice {
            Some(notice) => format!("{summary} {notice}"),
            None => summary,
        }
    }
}

/// What [`EditorSession::move_tier`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MovedTier {
    /// See [`EditChange`].
    pub change: EditChange,
    /// Where the tier is now.
    pub target: usize,
}

/// Why [`EditorSession::remove_tier`] (or another removal) did not remove anything.
#[derive(Debug, Clone, PartialEq)]
pub enum RemoveTierError {
    /// Other tiers still name what was to be removed as a meet target, and the caller
    /// did not ask for those references to be cleared. Nothing changed.
    HasDependants {
        /// What was to be removed: the tier's name, or `"the selected tiers"`.
        subject: String,
        /// Rows naming it in a live or stored meet, ascending.
        dependants: Vec<usize>,
        /// Their `tier 5 (shown name)`-style labels, in the same order.
        labels: Vec<String>,
    },
    /// A surviving meet cannot be rewritten safely.
    Plan(MeetPlanError),
    /// A position is invalid or the checked session edit failed.
    Edit(SessionEditError),
}

impl fmt::Display for RemoveTierError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::HasDependants {
                subject, labels, ..
            } => write!(
                f,
                "Cannot remove {subject}: still named as a meet target by {}. Change those \
                 tiers first, or confirm the removal to clear the references.",
                labels.join(", ")
            ),
            Self::Plan(error) => fmt::Display::fmt(error, f),
            Self::Edit(error) => fmt::Display::fmt(error, f),
        }
    }
}

impl std::error::Error for RemoveTierError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::HasDependants { .. } => None,
            Self::Plan(error) => Some(error),
            Self::Edit(error) => Some(error),
        }
    }
}

impl From<EditError> for RemoveTierError {
    fn from(error: EditError) -> Self {
        Self::Edit(SessionEditError::Edit(error))
    }
}

/// Why [`EditorSession::pick_meet_corner`] cut nothing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MeetPickError {
    /// The tier is not a flat tier of the design.
    NoSuchTier,
    /// The tier cannot take a pick at all ([`pleochroma_cut_core::Design::meet_pick_blocked`]).
    Blocked(MeetPickBlock),
    /// A tier at the corner has no name, so the Meets names cannot say the corner. Holds the
    /// tier's position.
    UnnamedTier(usize),
    /// The corner is out of date: a tier of it is no longer in the design.
    StaleCorner,
    /// The edit itself failed.
    Edit(EditError),
}

impl fmt::Display for MeetPickError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchTier => f.write_str("The tier does not exist."),
            Self::Blocked(MeetPickBlock::NothingCutBefore) => {
                f.write_str("Nothing is cut before this tier, so there is no corner to pick.")
            }
            Self::Blocked(MeetPickBlock::SoleBlockAnchor) => f.write_str(
                "This tier is the only one that sets the size of its block, so it cannot meet a \
                 corner.",
            ),
            Self::Blocked(MeetPickBlock::SizingTier) => {
                f.write_str("This tier sets the stone's size and cannot meet a corner.")
            }
            Self::UnnamedTier(tier) => {
                write!(
                    f,
                    "Tier {} has no name. Name it to pick this corner.",
                    tier + 1
                )
            }
            Self::StaleCorner => f.write_str("The corner is out of date. Pick it again."),
            Self::Edit(error) => f.write_str(
                &crate::edit_error_text::edit_error_text_without_design(error),
            ),
        }
    }
}

impl std::error::Error for MeetPickError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Edit(error) => Some(error),
            _ => None,
        }
    }
}

impl From<EditError> for MeetPickError {
    fn from(error: EditError) -> Self {
        Self::Edit(error)
    }
}

/// What [`EditorSession::toggle_detach`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DetachOutcome {
    /// See [`EditChange`].
    pub change: EditChange,
    /// Whether the tier is detached now (`false`: it was reattached).
    pub detached: bool,
    /// `tier 5 (shown name)`-style label from the tier table's Name column rule.
    pub label: String,
}

/// What [`EditorSession::set_tier_angle_from_text`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum InlineAngle {
    /// The tier does not exist (a stale row): nothing happened.
    Missing,
    /// The text parsed to exactly the tier's current angle (bit for bit): no edit was
    /// spent, and any nudge coalescing run was ended.
    NoChange,
    /// The angle was changed.
    Applied(EditChange),
}

/// Resolve names only if the expression reads one. A numeric edit can skip the
/// scan for padded aliases entirely.
fn inline_angle_deg(design: &Design, text: &str, current: f64) -> Result<f64, String> {
    let names = LazyCell::new(|| expression_design(design));
    let magnitude_of = |name: &str| {
        let position = names.tier_position_by_name(name)?;
        design
            .tiers
            .get(position)
            .map(|tier| tier.angle_deg.abs())
            .ok_or_else(|| ExprError::UnknownName("a tier is missing".to_owned()))
    };
    let parsed = parse_angle_only_with_names(text, Some(&magnitude_of))?;
    let typed = text.trim();
    let signed_literal =
        parsed <= 0.0 && typed.starts_with(['+', '-']) && typed.parse::<f64>().is_ok();
    if parsed < 0.0 && !(current.is_sign_negative() && signed_literal) {
        return Err(
            "Angle must be more than 0: the cell takes the angle without its sign. \
             Type -0 or +0 to move the tier to the other block."
                .to_owned(),
        );
    }
    // A signed zero changes blocks only when typed literally. An expression or
    // a tiny nonzero number that underflows to zero keeps the current side.
    if parsed == 0.0 && signed_literal {
        let significand = typed
            .split_once(['e', 'E'])
            .map_or(typed, |(digits, _)| digits);
        if !significand.contains(|c| matches!(c, '1'..='9')) {
            return Ok(parsed);
        }
    }
    Ok(parsed.copysign(current))
}

/// The selection after tier `removed` was removed (every later tier shifted down by
/// one): the removed tier's own selection clears, a later one follows its tier down, an
/// earlier one (or none) stays.
#[must_use]
pub const fn selection_after_remove(selected: Option<usize>, removed: usize) -> Option<usize> {
    match selected {
        Some(index) if index == removed => None,
        Some(index) if index > removed => Some(index - 1),
        other => other,
    }
}

impl EditorSession {
    /// The tier list's Duplicate (Ctrl+D): inserts a copy of tier `index` right after it,
    /// with the same indices, angle, constraint and detached set. Each name token
    /// gets a free suffix from [`unique_duplicate_name`]. A blank or legacy name
    /// uses the next free block name. The copy has no `imported_meet`,
    /// picked corner or angle relation. Its target, if present,
    /// is assigned to the copy's fresh ID in the same undo step.
    ///
    /// `Ok(None)` when the tier does not exist.
    ///
    /// # Errors
    ///
    /// A refusal if the insertion would change a live or stored meet,
    /// or [`Self::apply`]'s error.
    pub fn duplicate_tier(&mut self, index: usize) -> Result<Option<DuplicateOutcome>, EditError> {
        let Some(source) = self.design.tiers.get(index) else {
            return Ok(None);
        };
        let mut duplicate = source.clone();
        let source_label = shown_tier_name(&self.design, index);
        let new_index = index + 1;
        let existing_names =
            names_for_flat_insertion(&self.design, new_index, std::slice::from_ref(&duplicate));
        let name = if is_legacy_123_abc(source.name.trim()) {
            None
        } else {
            unique_duplicate_name(&source.name, &existing_names)
        };
        duplicate.name =
            name.unwrap_or_else(|| next_free_block_name(source.angle_deg, &existing_names));
        let duplicate_label = duplicate.name.clone();
        duplicate.imported_meet = None;
        check_copy(&self.design, new_index, &duplicate)?;
        let change = self.apply(copy_tier(&self.design, index, new_index, duplicate))?;
        Ok(Some(DuplicateOutcome {
            change,
            new_index,
            source_label,
            duplicate_label,
        }))
    }

    /// Cuts tier `tier` to `corner`, one of the corners [`pleochroma_cut_core::Design::pick_corners`]
    /// offered for it: the tier's Meets become the names of the corner's tiers, any depth target
    /// is cleared, and the corner is stored as the tier's pick.
    ///
    /// One undo step ([`pleochroma_cut_core::Design::meet_pick_edit`]), never coalesced.
    /// Returns `Ok(None)` without changing history if the same pick and its named meets
    /// are already set and no target overrides them.
    ///
    /// # Errors
    ///
    /// [`MeetPickError`]: the tier does not exist or cannot take a pick, the corner has an
    /// unnamed tier or a tier the design no longer has, or the edit is refused. Nothing changes
    /// on `Err`.
    pub fn pick_meet_corner(
        &mut self,
        tier: usize,
        corner: &PickCorner,
    ) -> Result<Option<EditChange>, MeetPickError> {
        if tier >= self.design.tiers.len() {
            return Err(MeetPickError::NoSuchTier);
        }
        if let Some(block) = self.design.meet_pick_blocked(tier) {
            return Err(MeetPickError::Blocked(block));
        }
        if let Some(unnamed) = corner.unnamed_tier {
            return Err(MeetPickError::UnnamedTier(unnamed));
        }
        if self.design.meet_pick_is_current(tier, corner) {
            return Ok(None);
        }
        let edit = self
            .design
            .meet_pick_edit(tier, corner)
            .ok_or(MeetPickError::StaleCorner)?;
        self.apply(edit).map(Some).map_err(MeetPickError::Edit)
    }

    /// Forgets the corner tier `tier` is cut to. The tier keeps its Meets names and meets their
    /// shallowest point. One undo step.
    ///
    /// `Ok(None)` when the tier has no pick (nothing is applied).
    ///
    /// # Errors
    ///
    /// [`Self::apply`]'s error.
    pub fn clear_meet_pick(&mut self, tier: usize) -> Result<Option<EditChange>, EditError> {
        if self.design.tier_meet_pick(tier).is_none() {
            return Ok(None);
        }
        self.apply(Edit::SetTierMeetPick {
            index: tier,
            pick: None,
        })
        .map(Some)
    }

    /// Removes a tier only if no other tier names it in a live or stored meet.
    ///
    /// # Errors
    ///
    /// [`Self::remove_tier_with`]'s error.
    pub fn remove_tier(&mut self, index: usize) -> Result<RemovedTier, RemoveTierError> {
        self.remove_tier_with(index, false)
    }

    /// Removes a tier and returns its name and facet count. Use
    /// [`Self::take_relation_notice`] for any followers freed by this removal.
    ///
    /// A pinned tier can still name this tier in its imported meet. Adopting that
    /// meet later could target a missing or different tier. With `cascade` enabled,
    /// clear references from both live and imported meets in the same undo step.
    /// A list that loses its last name becomes `MeetExisting`.
    ///
    /// # Errors
    ///
    /// Refuses unconfirmed references, unsafe changes to other meet bindings,
    /// invalid positions and any failure of [`Self::try_apply`]. Nothing changes.
    pub fn remove_tier_with(
        &mut self,
        index: usize,
        cascade: bool,
    ) -> Result<RemovedTier, RemoveTierError> {
        let tier = self
            .design
            .tiers
            .get(index)
            .ok_or_else(|| EditError::at(index, self.design.tiers.len()))?;
        let name = shown_tier_name(&self.design, index);
        // A table or a single-facet culet can have no indices.
        let facet_count = tier.indices.len().max(1);
        let edit = self.removal_edit(&BTreeSet::from([index]), &name, cascade)?;
        let change = self.try_apply(edit).map_err(RemoveTierError::Edit)?;
        Ok(RemovedTier {
            change,
            name,
            facet_count,
        })
    }

    /// Check all positions before asking for confirmation, then plan the entire
    /// selection against the original names, including compound meet entries.
    fn removal_edit(
        &self,
        targets: &BTreeSet<usize>,
        subject: &str,
        cascade: bool,
    ) -> Result<Edit, RemoveTierError> {
        let len = self.design.tiers.len();
        if let Some(&index) = targets.range(len..).next() {
            return Err(EditError::at(index, len).into());
        }
        if !cascade {
            let outside: BTreeSet<_> = targets
                .iter()
                .flat_map(|&index| tiers_naming(&self.design, index))
                .filter(|dependant| !targets.contains(dependant))
                .collect();
            if !outside.is_empty() {
                return Err(self.has_dependants(subject.to_owned(), outside.into_iter().collect()));
            }
        }
        let indices: Vec<_> = targets.iter().copied().collect();
        remove_tiers_edit(&self.design, &indices).map_err(|error| match error {
            MeetPlanError::Edit(error) => error.into(),
            other => RemoveTierError::Plan(other),
        })
    }

    /// [`RemoveTierError::HasDependants`] for `subject`, with the dependants' labels.
    fn has_dependants(&self, subject: String, dependants: Vec<usize>) -> RemoveTierError {
        let labels = dependants
            .iter()
            .map(|&index| numbered_label(&self.design, index))
            .collect();
        RemoveTierError::HasDependants {
            subject,
            dependants,
            labels,
        }
    }

    /// Row reorder: moves tier `index` one place up (`direction < 0`) or down as one
    /// `Edit::MoveTier` -- a single undo step.
    ///
    /// `Ok(None)` at either end of the list.
    ///
    /// # Errors
    ///
    /// [`Self::apply`]'s error.
    pub fn move_tier(
        &mut self,
        index: usize,
        direction: i32,
    ) -> Result<Option<MovedTier>, EditError> {
        let tier_count = self.design.tiers.len();
        let target = if direction < 0 {
            index.checked_sub(1)
        } else {
            index.checked_add(1).filter(|&t| t < tier_count)
        };
        let Some(target) = target else {
            return Ok(None);
        };
        let change = self.apply(Edit::MoveTier {
            from: index,
            to: target,
        })?;
        Ok(Some(MovedTier { change, target }))
    }

    /// The row's Detach/Reattach toggle: `Design::detach_all_in_tier` when nothing is
    /// detached yet, `Design::reattach_all_in_tier` otherwise, as one edit.
    ///
    /// `Ok(None)` when the tier does not exist.
    ///
    /// # Errors
    ///
    /// The design method's error, or [`Self::apply`]'s.
    pub fn toggle_detach(&mut self, index: usize) -> Result<Option<DetachOutcome>, EditError> {
        let Some(tier) = self.design.tiers.get(index) else {
            return Ok(None);
        };
        let edit = if tier.detached.is_empty() {
            self.design.detach_all_in_tier(index)
        } else {
            self.design.reattach_all_in_tier(index)
        };
        let change = edit.and_then(|edit| self.apply(edit))?;
        let tier = self.design.tiers.get(index);
        Ok(Some(DetachOutcome {
            change,
            detached: tier.is_some_and(|tier| !tier.detached.is_empty()),
            label: numbered_label(&self.design, index),
        }))
    }

    /// The multi-select "Delete": [`Self::remove_multi_selected_with`] without clearing
    /// references.
    ///
    /// # Errors
    ///
    /// [`Self::remove_multi_selected_with`]'s error.
    pub fn remove_multi_selected(&mut self) -> Result<Option<RemovedTiers>, RemoveTierError> {
        self.remove_multi_selected_with(false)
    }

    /// Removes the entire selection in one undo step. Returns `Ok(None)` for an
    /// empty selection. On success the result carries any relation notice.
    ///
    /// Only references from surviving tiers require confirmation. With `cascade`
    /// enabled, clear them as in [`Self::remove_tier_with`] before deleting rows
    /// in descending order.
    ///
    /// # Errors
    ///
    /// As for [`Self::remove_tier_with`]. A refusal or an empty selection leaves
    /// the entire session unchanged, including any pending relation notice.
    pub fn remove_multi_selected_with(
        &mut self,
        cascade: bool,
    ) -> Result<Option<RemovedTiers>, RemoveTierError> {
        let count = self.multi_selected.len();
        if count == 0 {
            return Ok(None);
        }
        let edit = self.removal_edit(&self.multi_selected, "the selected tiers", cascade)?;
        let batch = match edit {
            Edit::Batch(_) => edit,
            single => Edit::Batch(vec![single]),
        };
        let change = self.try_apply(batch).map_err(RemoveTierError::Edit)?;
        let notice = self.take_relation_notice();
        Ok(Some(RemovedTiers {
            change,
            count,
            notice,
        }))
    }

    /// "Adopt all": switches every tier that still carries an unadopted `imported_meet`
    /// over to it, clearing targets and picks in the same undo step. Returns the
    /// number of tiers switched, or `Ok(0)`
    /// (nothing applied) when no tier has one.
    ///
    /// Every block keeps one tier pinned to a depth: where the Adopt would switch all of a
    /// block's pinned tiers, the first of them stays pinned and is not counted
    /// ([`crate::adoption::adopt_all_targets`], built on [`crate::adoption::kept_pinned`]).
    ///
    /// # Errors
    ///
    /// [`Self::apply`]'s error. Also the refusal of [`crate::adoption::refusal`]
    /// (`EditRefusal::LastFixedDepth`) when the only tiers left to adopt are the fixed depths
    /// their blocks keep: nothing is applied then.
    pub fn adopt_all_imported_meets(&mut self) -> Result<usize, EditError> {
        self.adopt_imported_meets(None)
    }

    /// "Adopt sel.": [`Self::adopt_all_imported_meets`] restricted to
    /// [`Self::multi_selected`], including the same target and pick cleanup.
    ///
    /// # Errors
    ///
    /// As [`Self::adopt_all_imported_meets`].
    pub fn adopt_selected_imported_meets(&mut self) -> Result<usize, EditError> {
        let selected = self.multi_selected.clone();
        self.adopt_imported_meets(Some(&selected))
    }

    /// The row's "Adopt": switches tier `index` over to the meet instruction the source
    /// file actually stated for it (`ConstraintTier::imported_meet`) with one
    /// undo step that also clears any target and pick. `Ok(false)` when the tier does not exist
    /// or has nothing to adopt.
    ///
    /// # Errors
    ///
    /// [`Self::apply`]'s error. Also the refusal of [`crate::adoption::refusal`]
    /// (`EditRefusal::LastFixedDepth`) when the tier is the last one of its block that is
    /// pinned to a depth: the block would be left without a fixed depth and the design without
    /// a solve, so nothing is applied. The tier table does not offer Adopt on such a row
    /// ([`crate::adoption::adoptable`]).
    pub fn adopt_imported_meet(&mut self, index: usize) -> Result<bool, EditError> {
        let Some(constraint) = unadopted_meet(&self.design, index) else {
            return Ok(false);
        };
        let kept = kept_pinned(&self.design, Some(&BTreeSet::from([index])));
        if let Some(refused) = refusal(&self.design, &kept) {
            return Err(refused);
        }
        self.apply(replace_rule(&self.design, index, constraint.clone()))?;
        Ok(true)
    }

    fn adopt_imported_meets(&mut self, only: Option<&BTreeSet<usize>>) -> Result<usize, EditError> {
        // The fixed depth each block keeps: these tiers are not switched.
        let kept = kept_pinned(&self.design, only);
        let edits: Vec<Edit> = adopt_all_targets(&self.design, only)
            .into_iter()
            .filter_map(|index| {
                let constraint = unadopted_meet(&self.design, index)?;
                Some(replace_rule(&self.design, index, constraint.clone()))
            })
            .collect();
        if edits.is_empty() {
            // Nothing to adopt at all, or only the depths the blocks keep: the second is said.
            return refusal(&self.design, &kept).map_or(Ok(0), Err);
        }
        let count = edits.len();
        self.apply(Edit::Batch(edits))?;
        Ok(count)
    }

    /// The inline angle cell's commit: parses `text` like the tier form's Angle field
    /// ([`parse_angle_only_with_names`]) and applies it as one `Edit::ModifyTier` (angle
    /// only, everything else on the tier untouched). Text that parses to the tier's
    /// current angle bit for bit spends no undo step; it ends any nudge coalescing run
    /// instead (opening the cell, looking and closing it is a real interaction
    /// boundary).
    ///
    /// The inline cell takes a magnitude. The Tier form's angle field is signed
    /// (see `slider_ranges::angle_side`). A result below zero is refused, except a
    /// plain negative number on a pavilion tier, which is its stored angle.
    /// On that tier `41` stores `-41` and `0` stores minus zero. Only a signed zero
    /// literal (`-0` on a crown tier, `+0` on a pavilion tier) crosses to the other block.
    ///
    /// The text may be arithmetic (`41 + 0.5`) that may name other tiers (`P1 - 2`, the
    /// angle magnitude of the tier called `P1`), worked out once. Text starting with
    /// `=` (`=P1-2`) is a RELATION instead: the tier then keeps following it, as
    /// [`Self::set_tier_relation`] sets up.
    ///
    /// # Errors
    ///
    /// A message ready to show the cutter: the parse failure, the apply error's text, or
    /// -- for a tier whose angle follows a relation -- "This angle follows a relation
    /// (P2 = P1 - 2). Edit the relation or remove it.".
    pub fn set_tier_angle_from_text(
        &mut self,
        index: usize,
        text: &str,
    ) -> Result<InlineAngle, String> {
        let Some(current) = self.design.tiers.get(index) else {
            return Ok(InlineAngle::Missing);
        };
        if text.trim_start().starts_with('=') {
            let applied = self.set_tier_relation(index, text).map_err(|error| {
                crate::edit_error_text::session_edit_error_text(&self.design, &error)
            })?;
            let Some(change) = applied else {
                self.history.end_coalesce_run();
                return Ok(InlineAngle::NoChange);
            };
            return Ok(InlineAngle::Applied(change));
        }
        let angle_deg = inline_angle_deg(&self.design, text, current.angle_deg)?;
        // Bit-exact, not `==` (clippy::float_cmp): committing an unchanged value must
        // not spend an undo slot, and comparing bit patterns sidesteps an arbitrary
        // epsilon.
        if angle_deg.to_bits() == current.angle_deg.to_bits() {
            self.history.end_coalesce_run();
            return Ok(InlineAngle::NoChange);
        }
        let mut tier = current.clone();
        tier.angle_deg = angle_deg;
        self.try_apply(Edit::ModifyTier { index, tier })
            .map(InlineAngle::Applied)
            .map_err(|error| crate::edit_error_text::session_edit_error_text(&self.design, &error))
    }
}
