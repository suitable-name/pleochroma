//! [`EditorSession`]: the design under edit, its undo/redo history and its history views.
//!
//! The session holds the tier-list multi-selection, the shared generation counter,
//! the saved history state and the stable identities of history positions.
//! Every front end edits a design through this type, so all of them apply, coalesce,
//! undo and redo identically.
//!
//! # Every edit goes through `History`
//!
//! `History::undo`/`redo` replay recorded inverses and fail if something else
//! changed the design behind their back. So every mutation here goes through
//! `History` -- [`EditorSession::apply`], [`EditorSession::apply_coalescing`],
//! [`EditorSession::undo`], [`EditorSession::redo`] and
//! [`EditorSession::apply_optimize_outcome`], plus the convenience actions built on
//! [`EditorSession::apply`]. The one exception is
//! [`EditorSession::try_from_template`], which seeds a brand-new design's STARTING
//! tiers (and their `TierId`s) before any history exists (that is not an edit and
//! must not be undoable).
//!
//! # The multi-selection follows its tiers
//!
//! [`EditorSession::multi_selected`] holds row indices, so every edit, undo and redo
//! that adds, removes, moves or replaces tiers follows their stable IDs (a
//! removed tier leaves the selection) -- see the `selection` module.
//! [`EditorSession::selected_concave`] does the same for the concave list.
//!
//! # No clock
//!
//! Nudge coalescing needs "how long since the last nudge". This crate reads no
//! clock (`std::time::Instant` panics on `wasm32-unknown-unknown`): every
//! coalescing entry point takes a caller-supplied `now`, a [`Duration`] since any
//! fixed origin. A native caller passes the time since a process-wide `Instant`; a
//! browser passes `performance.now()` converted to a [`Duration`].
//!
//! # Generation counter
//!
//! `generation` is an `Arc<AtomicU64>` so a background job (a solve in a thread or
//! a Worker round trip) can hold a clone and notice the design moved on. It is
//! bumped once per successful edit, undo, redo or jump that moves the design.
//! Refusals, saves and solves leave it alone. [`EditorSession::is_dirty`]
//! instead tracks the last saved state of this document in history.
//! [`EditorSession::continue_generation_from`] carries the SAME counter across a
//! wholesale replacement (New, Load, Open), bumped once, so a job dispatched
//! against the replaced design still sees the change. [`DesignWatch`] follows the
//! current history identity across the same document replacements.

use crate::{
    depth_rule::pin_edit,
    manipulate::{HandleKind, drag_coalesce_key},
};
use pleochroma_cut_core::{
    ConstraintTier, Design, Edit, EditError, FreshDesignError, FreshDesignSpec, History,
    PreformSpec,
};
use std::{
    collections::BTreeSet,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

mod capacity;
pub(crate) use capacity::{can_seed_flat_ids, check_tier_capacity};
mod design_watch;
mod history_view;
mod nudge;
mod optimize;
mod orbit;
mod printed;
mod relations;
mod result_basis;
mod saved;
mod selection;
mod tier_ops;

#[cfg(test)]
pub(crate) mod tests;

pub use crate::depth_rule::DepthRule;
pub use selection::TierIndexMap;
use selection::TierRows;

pub use design_watch::DesignWatch;
pub use history_view::{
    HistoryDesignId, HistoryEntryRef, HistorySnapshot, JumpFailure, JumpOutcome,
};
use nudge::NudgePlan;
pub(crate) use nudge::clamp_direct_angle;
pub use nudge::{
    AngleStop, MAX_FACET_ANGLE_DEG, NudgeOutcome, NudgeStop, angle_nudge_coalesce_key,
    clamp_nudge_to_side, displayed_nudge_delta, nudge_stop_message,
    tier_nudge_label,
};
pub(crate) use optimize::{check_delivered_relations, stale_parameter};
pub use relations::{
    ClearedRelation, DRIVEN_ANGLE_HINT, RelationNotice, RelationRefusal, SessionEditError,
    edits_for_relation_session, relation_cleared_text, relation_removed_text,
};
pub(crate) use relations::{checked_relations, relation_message, valid_relation_magnitude};
pub use result_basis::{ResultBasis, basis_is_stale};
pub use saved::SavePoint;
pub use tier_ops::{
    DetachOutcome, DuplicateOutcome, GeneratedSeries, InlineAngle, LadderForm, MeetPickError,
    MirrorOutcome, MirrorTierError, MovedTier, RemoveTierError, RemovedTier, RemovedTiers,
    removal_toast_text, selection_after_remove,
};

/// The coalescing window every session's [`History`] is built with (via
/// [`History::with_coalesce_window`]) instead of [`History::new`]'s 500 ms default.
///
/// Long enough that a deliberate, unhurried scroll-wheel angle nudge (ticks slower than
/// 500 ms apart) still merges into one undo step.
///
/// A caller ends a run early with [`EditorSession::end_coalesce_run`] when an interaction
/// clearly finished. The session ends the run itself on a bit-identical inline-cell commit,
/// on an ordinary edit, undo, redo or jump, and on `mark_saved` or `save_point`.
pub const ANGLE_NUDGE_COALESCE_WINDOW: Duration = Duration::from_millis(1500);

/// The title of the question shown before removing a tier other tiers still meet by name.
pub const REMOVE_ANYWAY_TITLE: &str = "Remove Anyway?";

/// What one successful edit, undo or redo changed -- enough for a UI to decide how
/// much to refresh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditChange {
    /// The session's generation after the change.
    pub generation: u64,
    /// `design.tiers.len()` before the change.
    pub tier_count_before: usize,
    /// `design.tiers.len()` after the change.
    pub tier_count_after: usize,
    /// `design.concave_tiers.len()` before the change.
    pub concave_count_before: usize,
    /// `design.concave_tiers.len()` after the change.
    pub concave_count_after: usize,
}

impl EditChange {
    /// Whether the change added or removed tiers (so a row list must be rebuilt
    /// rather than patched in place).
    #[must_use]
    pub const fn tier_count_changed(&self) -> bool {
        self.tier_count_before != self.tier_count_after
    }

    /// Whether the change added or removed concave tiers (they have their own list,
    /// so [`Self::tier_count_changed`] stays `false` for them).
    #[must_use]
    pub const fn concave_count_changed(&self) -> bool {
        self.concave_count_before != self.concave_count_after
    }
}

/// What an explicit pin or a single tick of a depth drag changed.
#[derive(Debug, Clone, PartialEq)]
pub struct PinOutcome {
    /// See [`EditChange`].
    pub change: EditChange,
    /// The rule this pin replaced. Only the first tick of a drag can displace
    /// a target, a pick or a meet. Later ticks update the numeric mast.
    pub replaced: Option<DepthRule>,
}

/// The editor's live design, history, selections, generation and saved state.
/// A startup placeholder or loaded design begins clean. Use
/// [`Self::created_by_user`] for a new design that needs saving.
pub struct EditorSession {
    /// The design under edit. Mutate it only through this type's methods (see the
    /// module doc comment); reading it directly is fine.
    pub design: Design,
    /// Only session operations may move history or add a revision.
    pub(crate) history: History,
    /// The shared step records the history views, the snapshots and replay read, kept in
    /// step with `history` by the same operations that change it.
    pub(crate) steps: Arc<history_view::SharedSteps>,
    /// The tier-list row indices currently Ctrl+click-toggled into a multi-select
    /// group. A transient UI selection, never part of `Design` or `History`: every
    /// successful edit/undo/redo renumbers it so it keeps naming the same tiers when
    /// tiers are added, removed, moved or replaced. A removed tier leaves the group.
    pub multi_selected: BTreeSet<usize>,
    /// The selected concave tier (a position in `design.concave_tiers`), if any. Kept
    /// apart from the flat selection because the two lists number independently; it
    /// is renumbered like [`Self::multi_selected`] and clears when its tier is removed.
    pub selected_concave: Option<usize>,
    /// Bumped by every successful edit, undo, redo or jump that moves the design (a jump
    /// once, however many steps it walks), and once by [`Self::continue_generation_from`].
    /// Refusals and saves leave it alone. Shared so a background job can compare against it
    /// -- see the module doc comment.
    pub generation: Arc<AtomicU64>,
    saved: saved::SavedState,
    watch: DesignWatch,
    before_last_change: Option<HistoryDesignId>,
    /// Waiting success notice. Only another real change expires it, including
    /// a jump that moved before a replay error. See [`Self::take_relation_notice`].
    relation_notice: Option<RelationNotice>,
    /// The printed proportions and their history, see the `printed` module.
    printed: printed::PrintedHistory,
}

impl EditorSession {
    /// The startup design: a generously sized cylindrical preform (96 sides,
    /// half-width 1.5, L/W 1.0, depth 1.5) on a 96-tooth, 8-fold, RI 1.54 schedule
    /// with no tiers -- already a real, closed solid rather than an empty viewport.
    ///
    /// # Panics
    ///
    /// Never: the constants are a usable spec (a test pins it).
    #[must_use]
    pub fn fresh() -> Self {
        let preform = PreformSpec::cylinder(96, 1.5, 1.0, 1.5);
        Self::opened(
            Design::try_fresh(preform, 96, 8, 1.54).expect("the startup constants are usable"),
        )
    }

    /// A session over a design that was opened: an empty history with the editor's own merge
    /// window ([`ANGLE_NUDGE_COALESCE_WINDOW`]).
    #[must_use]
    pub fn opened(design: Design) -> Self {
        Self::with_history(
            design,
            History::with_coalesce_window(ANGLE_NUDGE_COALESCE_WINDOW),
        )
    }

    /// A brand-new design from the New Design dialog's full [`FreshDesignSpec`]
    /// (preform, gear, symmetry, mirror, starting material), with an empty history.
    ///
    /// For tests and fixtures only (this crate's tests and the `test-fixtures` feature): a
    /// spec that [`Self::try_from_spec`] refuses panics here with the reason, it never builds
    /// a design that cannot be solved or saved. Product code calls [`Self::try_from_spec`]
    /// and shows the reason.
    ///
    /// # Panics
    ///
    /// When [`Self::try_from_spec`] refuses `spec`.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn from_spec(spec: FreshDesignSpec) -> Self {
        Self::try_from_spec(spec).expect("a usable spec")
    }

    /// A brand-new design from a spec that must be usable, with an empty history.
    ///
    /// # Errors
    /// [`FreshDesignError`] when the spec has no gear teeth, no symmetry order, or a
    /// preform size that is not a number above zero.
    pub fn try_from_spec(spec: FreshDesignSpec) -> Result<Self, FreshDesignError> {
        Ok(Self::opened(Design::try_fresh_from_spec(spec)?))
    }

    /// [`Self::try_from_spec`], then seeded with template `template_index`'s tiers: `0`
    /// is "Empty"; `1..=N` index `pleochroma_cut_core::templates::TEMPLATES` at
    /// `template_index - 1`. Any index the table has no entry for (0, negative, past
    /// the end) is treated as empty rather than panicking.
    ///
    /// The tiers are the design's STARTING state, written directly rather than
    /// through `History`, so they are not undoable back to an empty schedule the
    /// cutter never saw. Each gets its `TierId` here ([`Design::ensure_tier_ids`]),
    /// so an edit that finds a tier by id (a depth, girdle-thickness or table-width
    /// target) works on a template tier from the first click.
    ///
    /// # Errors
    /// [`FreshDesignError`], as [`Self::try_from_spec`].
    pub fn try_from_template(
        spec: FreshDesignSpec,
        template_index: i32,
    ) -> Result<Self, FreshDesignError> {
        let mut session = Self::try_from_spec(spec)?;
        if let Some(tiers) = template_tiers(template_index) {
            session.design.tiers = tiers;
            session.design.ensure_tier_ids();
        }
        Ok(session)
    }

    /// [`Self::try_from_template`] for tests and fixtures only (this crate's tests and the
    /// `test-fixtures` feature).
    ///
    /// # Panics
    ///
    /// When `spec` is not usable.
    #[cfg(any(test, feature = "test-fixtures"))]
    #[must_use]
    pub fn from_template(spec: FreshDesignSpec, template_index: i32) -> Self {
        Self::try_from_template(spec, template_index).expect("a usable spec")
    }

    /// A session over an already-built `design` (a load or an open) with `history`
    /// as its (normally empty) undo history, generation 0 and nothing selected.
    /// The loaded position starts clean, even with undo or redo steps. The incoming
    /// coalescing run is ended so a new edit cannot merge across that position. A
    /// nonempty history keeps every step's words and revision; its edits are read once
    /// into the shared step records the snapshots and [`Self::designs_along`] replay
    /// from, and the supplied history's steps, words and revisions stay as they were.
    #[must_use]
    pub fn with_history(design: Design, mut history: History) -> Self {
        history.end_coalesce_run();
        let steps = Arc::new(history_view::SharedSteps::from_history(&design, &history));
        let saved = saved::SavedState::loaded(&steps);
        let watch = DesignWatch::new(history_view::design_now(&steps, saved.document(), saved.base()));
        Self {
            saved,
            watch,
            before_last_change: None,
            design,
            history,
            steps,
            multi_selected: BTreeSet::new(),
            selected_concave: None,
            generation: Arc::new(AtomicU64::new(0)),
            relation_notice: None,
            printed: printed::PrintedHistory::default(),
        }
    }

    /// The current value of [`Self::generation`].
    #[must_use]
    pub fn current_generation(&self) -> u64 {
        self.generation.load(Ordering::Relaxed)
    }

    /// A snapshot reader that keeps following the open design after replacement.
    #[must_use]
    pub fn design_watch(&self) -> DesignWatch {
        self.watch.clone()
    }

    /// The design just before the most recent successful change in this document.
    #[must_use]
    pub const fn design_before_last_change(&self) -> Option<&HistoryDesignId> {
        self.before_last_change.as_ref()
    }

    /// Continues the previous session's design watch and advances its counter once.
    /// The incoming session retains its own saved state.
    pub fn continue_generation_from(&mut self, previous: &Self) {
        let mine = self.current_design_id();
        self.watch = previous.watch.clone();
        self.watch.replace(mine);
        self.before_last_change = None;
        self.generation = Arc::clone(&previous.generation);
        self.generation.fetch_add(1, Ordering::Relaxed);
    }

    /// Replaces this session wholesale with `replacement`, continuing this
    /// session's generation counter -- see [`Self::continue_generation_from`].
    pub fn replace_with(&mut self, mut replacement: Self) {
        replacement.continue_generation_from(self);
        *self = replacement;
    }

    /// Read-only access to the undo and redo stacks.
    #[must_use]
    pub const fn history(&self) -> &History {
        &self.history
    }

    /// Ends a nudge or drag run without an edit or generation change.
    pub const fn end_coalesce_run(&mut self) {
        self.history.end_coalesce_run();
    }

    /// Applies `edit` through [`History::apply`], keeping tier relations true (see the
    /// `relations` module: [`Self::try_apply`] is the same call with a typed error).
    ///
    /// # Errors
    ///
    /// [`History::apply`]'s error, or a relation refusal with its cause and
    /// diagnostic. Call [`Self::try_apply`] for the typed refusal. An error
    /// preserves the session, including any pending success notice.
    pub fn apply(&mut self, edit: Edit) -> Result<EditChange, EditError> {
        self.try_apply(edit)
            .map_err(|error| self.legacy_edit_error(error))
    }

    /// Like [`Self::apply`], but through [`History::apply_coalescing`]: an edit with
    /// the same `key` as the previous one, within the history's coalescing window of
    /// it (measured with the caller's `now`, see the module doc comment), merges
    /// into the previous undo step. See [`angle_nudge_coalesce_key`] for the key an
    /// angle nudge uses.
    ///
    /// # Errors
    ///
    /// [`History::apply_coalescing`]'s error, verbatim; a refusal because of a tier
    /// relation is reported as for [`Self::apply`].
    pub fn apply_coalescing(
        &mut self,
        edit: Edit,
        key: u64,
        now: Duration,
    ) -> Result<EditChange, EditError> {
        self.try_apply_coalescing(edit, key, now)
            .map_err(|error| self.legacy_edit_error(error))
    }

    /// Undoes through [`History::undo`]. `Ok(None)` when there was nothing to undo.
    ///
    /// # Errors
    ///
    /// [`History::undo`]'s error (a failed replay of the recorded inverse).
    pub fn undo(&mut self) -> Result<Option<EditChange>, EditError> {
        Ok(self.undo_mapped()?.map(|(change, _)| change))
    }

    /// [`Self::undo`], also returning how the undone step renumbered the tier rows, for a
    /// caller that keeps a row selection of its own (the desktop's single selected row)
    /// and must make it follow its tier the way [`Self::multi_selected`] does. See
    /// [`TierIndexMap::map_table_row`].
    ///
    /// # Errors
    ///
    /// [`History::undo`]'s error (a failed replay of the recorded inverse).
    pub fn undo_mapped(&mut self) -> Result<Option<(EditChange, TierIndexMap)>, EditError> {
        let before = TierRows::capture(&self.design, self.history.peek_undo());
        let moved = self.undo_recorded()?;
        Ok(moved.then(|| self.record_replay(&before)))
    }

    /// Redoes through [`History::redo`]. `Ok(None)` when there was nothing to redo.
    ///
    /// # Errors
    ///
    /// [`History::redo`]'s error, symmetrically to [`Self::undo`].
    pub fn redo(&mut self) -> Result<Option<EditChange>, EditError> {
        Ok(self.redo_mapped()?.map(|(change, _)| change))
    }

    /// [`Self::redo`], also returning the step's renumbering of the tier rows, as
    /// [`Self::undo_mapped`] does for an undo.
    ///
    /// # Errors
    ///
    /// [`History::redo`]'s error, symmetrically to [`Self::undo`].
    pub fn redo_mapped(&mut self) -> Result<Option<(EditChange, TierIndexMap)>, EditError> {
        let before = TierRows::capture(&self.design, self.history.peek_redo());
        let moved = self.redo_recorded()?;
        Ok(moved.then(|| self.record_replay(&before)))
    }

    /// Adds the same signed delta to each stored angle. A positive delta
    /// steepens a crown tier and flattens a pavilion tier. For the tier table,
    /// use [`Self::nudge_displayed_angles`].
    ///
    /// Both operations keep each tier on its own side, from signed zero to
    /// 90 degrees in magnitude. Repeated indices count once. Missing tiers
    /// or nonfinite inputs or sums cancel the whole request with `Ok(None)`.
    /// Empty requests and unchanged angles without stops also return `Ok(None)`.
    ///
    /// A stop is reported even if every angle stayed put. Only a present
    /// [`NudgeOutcome::change`] advances generation, once per edit. A run on
    /// the same tiers coalesces into one undo step until a save or a break.
    ///
    /// # Errors
    ///
    /// [`Self::apply_coalescing`]'s error.
    pub fn nudge_angles(
        &mut self,
        targets: &[usize],
        delta_deg: f64,
        now: Duration,
    ) -> Result<Option<NudgeOutcome>, EditError> {
        self.nudge_with(targets, delta_deg, now, |_, delta| delta)
    }

    /// Nudges the angle magnitudes shown in the tier table. Use this for
    /// Up, Down and the wheel. A positive delta increases
    /// both crown and pavilion magnitudes, keeping their signs.
    ///
    /// As for [`Self::nudge_angles`], check [`NudgeOutcome::change`] for an
    /// edit and [`nudge_stop_message`] for feedback, including at a hard stop.
    ///
    /// # Errors
    ///
    /// [`Self::apply_coalescing`]'s error.
    pub fn nudge_displayed_angles(
        &mut self,
        targets: &[usize],
        delta_deg: f64,
        now: Duration,
    ) -> Result<Option<NudgeOutcome>, EditError> {
        self.nudge_with(targets, delta_deg, now, displayed_nudge_delta)
    }

    /// Moves the shown angles of `targets` by `delta_deg` as one undo step of its own: what a
    /// typed offset does. Clamping, stops and refusals are those of
    /// [`Self::nudge_displayed_angles`].
    ///
    /// # Errors
    ///
    /// [`Self::apply`]'s error; a refusal because of a tier relation is reported there.
    pub fn offset_displayed_angles(
        &mut self,
        targets: &[usize],
        delta_deg: f64,
    ) -> Result<Option<NudgeOutcome>, EditError> {
        let Some(plan) = self.nudge_plan(targets, delta_deg, displayed_nudge_delta) else {
            return Ok(None);
        };
        let moves = plan.moves();
        let NudgePlan { changes, stops } = plan;
        let change = if moves {
            Some(self.apply(Edit::RetargetAngles { changes })?)
        } else if stops.is_empty() {
            return Ok(None);
        } else {
            None
        };
        Ok(Some(NudgeOutcome { change, stops }))
    }

    fn nudge_with(
        &mut self,
        targets: &[usize],
        delta_deg: f64,
        now: Duration,
        signed_delta: impl Fn(f64, f64) -> f64,
    ) -> Result<Option<NudgeOutcome>, EditError> {
        let Some(plan) = self.nudge_plan(targets, delta_deg, signed_delta) else {
            return Ok(None);
        };
        let moves = plan.moves();
        let NudgePlan { changes, stops } = plan;
        let change = if moves {
            let key = angle_nudge_coalesce_key(targets);
            Some(self.apply_coalescing(Edit::RetargetAngles { changes }, key, now)?)
        } else if stops.is_empty() {
            return Ok(None);
        } else {
            None
        };
        Ok(Some(NudgeOutcome { change, stops }))
    }

    /// The changes and stops a move of `delta_deg` makes, or `None` when the whole request is
    /// cancelled: a delta of 0 or not finite, a missing tier, or an angle that is not finite.
    fn nudge_plan(
        &self,
        targets: &[usize],
        delta_deg: f64,
        signed_delta: impl Fn(f64, f64) -> f64,
    ) -> Option<NudgePlan> {
        if !delta_deg.is_finite() || delta_deg == 0.0 {
            return None;
        }
        let mut seen = BTreeSet::new();
        let mut changes = Vec::new();
        let mut stops = Vec::new();
        for &index in targets {
            if !seen.insert(index) {
                continue;
            }
            let tier = self.design.tiers.get(index)?;
            let old = tier.angle_deg;
            let wanted = old + signed_delta(old, delta_deg);
            let (new, stop) = clamp_direct_angle(old, wanted)?;
            if let Some(at) = stop {
                stops.push(NudgeStop {
                    label: tier_nudge_label(&self.design, index),
                    at,
                });
            }
            changes.push((index, old, new));
        }
        // Keep the entire selection in stable order across a run, even
        // when only some rows still have room to move.
        changes.sort_unstable_by_key(|&(index, _, _)| index);
        Some(NudgePlan { changes, stops })
    }

    /// Sets tier `tier`'s angle to `angle_deg` as a coalescing `Edit::RetargetAngles`
    /// (one change) keyed by `drag_coalesce_key(tier, HandleKind::Angle)`, so every
    /// call of one angle-handle drag within the coalescing window is ONE undo step whose
    /// undo restores the pre-drag angle bit for bit. The angle is held to the tier's
    /// original side between signed zero and 90 degrees in magnitude. An
    /// explicit side change uses [`Self::set_tier_angle_from_text`] with a signed zero.
    ///
    /// `Ok(None)` (nothing applied) when the tier does not exist, `angle_deg` is not
    /// finite, or the (clamped) angle equals the current one bit for bit.
    ///
    /// # Errors
    ///
    /// [`Self::apply_coalescing`]'s error.
    pub fn set_tier_angle(
        &mut self,
        tier: usize,
        angle_deg: f64,
        now: Duration,
    ) -> Result<Option<EditChange>, EditError> {
        let Some(current) = self.design.tiers.get(tier) else {
            return Ok(None);
        };
        let old = current.angle_deg;
        let Some((new, _)) = clamp_direct_angle(old, angle_deg) else {
            return Ok(None);
        };
        if new.to_bits() == old.to_bits() {
            return Ok(None);
        }
        let key = drag_coalesce_key(tier, HandleKind::Angle);
        let edit = Edit::RetargetAngles {
            changes: vec![(tier, old, new)],
        };
        self.apply_coalescing(edit, key, now).map(Some)
    }

    /// Pins the mast as an independent undo step, removing any target or
    /// picked corner. See [`crate::manipulate::text::pin_toast`] for feedback.
    ///
    /// Returns `Ok(None)` for a missing tier, a nonfinite mast or an unchanged
    /// numeric pin without metadata.
    ///
    /// # Errors
    ///
    /// [`Self::apply`]'s error.
    pub fn pin_tier(&mut self, tier: usize, mast: f64) -> Result<Option<PinOutcome>, EditError> {
        self.pin(tier, mast, None)
    }

    /// Like [`Self::pin_tier`], but coalesces the edits of a depth drag.
    /// Undo restores the original constraint, target and picked corner together.
    ///
    /// # Errors
    ///
    /// [`Self::apply_coalescing`]'s error.
    pub fn pin_tier_mast(
        &mut self,
        tier: usize,
        mast: f64,
        now: Duration,
    ) -> Result<Option<PinOutcome>, EditError> {
        self.pin(tier, mast, Some(now))
    }

    fn pin(
        &mut self,
        tier: usize,
        mast: f64,
        now: Option<Duration>,
    ) -> Result<Option<PinOutcome>, EditError> {
        let Some((edit, replaced)) = pin_edit(&self.design, tier, mast) else {
            return Ok(None);
        };
        let change = match now {
            Some(now) => {
                self.apply_coalescing(edit, drag_coalesce_key(tier, HandleKind::Depth), now)?
            }
            None => self.apply(edit)?,
        };
        Ok(Some(PinOutcome { change, replaced }))
    }

    /// Called only after History accepts an edit.
    fn record_change(&mut self, before: &TierRows) -> (EditChange, TierIndexMap) {
        self.saved.edited(&self.steps);
        self.printed.edited();
        self.finish_change(before)
    }

    /// After one or more successful replay steps.
    fn record_replay(&mut self, before: &TierRows) -> (EditChange, TierIndexMap) {
        self.expire_relation_notice();
        self.saved.replayed(&self.steps);
        self.replay_printed_proportions();
        self.finish_change(before)
    }

    fn finish_change(&mut self, before: &TierRows) -> (EditChange, TierIndexMap) {
        let map = TierIndexMap::between(before, &self.design);
        self.selected_concave = self
            .selected_concave
            .and_then(|index| map.map_concave(index));
        map.renumber(&mut self.multi_selected);
        (self.describe_change(before.counts), map)
    }

    fn describe_change(
        &mut self,
        (tier_count_before, concave_count_before): (usize, usize),
    ) -> EditChange {
        let now = self.current_design_id();
        self.before_last_change = Some(self.watch.replace(now));
        let generation = self.generation.fetch_add(1, Ordering::Relaxed) + 1;
        let (tier_count_after, concave_count_after) = self.tier_counts();
        EditChange {
            generation,
            tier_count_before,
            tier_count_after,
            concave_count_before,
            concave_count_after,
        }
    }

    /// `(flat, concave)` tier counts, for [`EditChange`].
    const fn tier_counts(&self) -> (usize, usize) {
        (self.design.tiers.len(), self.design.concave_tiers.len())
    }
}

/// Template `template_index`'s starting tiers -- see [`EditorSession::try_from_template`]
/// for the index convention. `None` for "Empty" and any index the table lacks.
#[must_use]
pub fn template_tiers(template_index: i32) -> Option<Vec<ConstraintTier>> {
    crate::templates::template_spec(template_index)
        .map(pleochroma_cut_core::templates::TemplateSpec::tiers)
}
