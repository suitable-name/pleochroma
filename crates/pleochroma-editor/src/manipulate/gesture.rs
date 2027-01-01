//! One handle drag as pure decisions.
//!
//! What a gesture captured at the press, which edit each throttled pointer value asks
//! for (and which it does not, so a still pointer costs no undo churn), the live
//! feedback, whether the design is still the one the gesture started on, how a released
//! gesture closes (kept with its toast, silently reverted when its net effect is the
//! start value, or unchanged) and what undoing a cancelled gesture comes to.
//!
//! The desktop, the web app and the Android app each own the plumbing around it (the
//! pointer, the timer that throttles values to one per frame, the toast widget); this
//! module is the part that must not differ between them.

use super::{
    dependents::moved_tiers,
    diagram2d::IndexRotation,
    drag::{DragStart, DragValue, SnapMode, drag_value},
    handles::HandleKind,
    projection::ScreenPoint,
    provisional::Snapshot,
    target::HandleTarget,
    text,
};
use crate::session::{DepthRule, EditorSession};
use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_cut_core::{ConstraintTier, EditError};
use std::time::Duration;

/// A tier whose solved mast moved by more than this counts as following the drag.
pub const MOVED_TOLERANCE: f64 = 1e-6;

/// The handle kind for an integer the UI globals use (`0` angle, `1` depth, `2` index).
#[must_use]
pub const fn kind_from_int(kind: i32) -> Option<HandleKind> {
    match kind {
        0 => Some(HandleKind::Angle),
        1 => Some(HandleKind::Depth),
        2 => Some(HandleKind::Index),
        _ => None,
    }
}

/// The inverse of [`kind_from_int`].
#[must_use]
pub const fn kind_to_int(kind: HandleKind) -> i32 {
    match kind {
        HandleKind::Angle => 0,
        HandleKind::Depth => 1,
        HandleKind::Index => 2,
    }
}

/// How finely a drag snaps: the Snap pill turns snapping off outright, otherwise Shift
/// selects the fine step.
#[must_use]
pub const fn snap_mode(shift: bool, snap_off: bool) -> SnapMode {
    if snap_off {
        SnapMode::Off
    } else if shift {
        SnapMode::Fine
    } else {
        SnapMode::Coarse
    }
}

/// A tier's name for hints and toasts: its own name, else `"tier N"` (1-based, like the
/// tier table's `#` column).
///
/// This form is for use inside a sentence; where a label opens a sentence the wording
/// capitalizes its first letter.
#[must_use]
pub fn tier_label(tier: &ConstraintTier, index: usize) -> String {
    if tier.name.is_empty() {
        format!("tier {}", index + 1)
    } else {
        tier.name.clone()
    }
}

/// One edit a throttled drag value asks for, relative to what the gesture has already
/// applied.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Step {
    /// Set the tier's angle to this many degrees.
    Angle(f64),
    /// Pin the tier's mast at this value.
    Mast(f64),
    /// Turn the tier's index-wheel positions by this many MORE whole teeth.
    Teeth(i64),
}

/// Whether a handle value belongs to a handle of `kind` (an angle value never edits a depth).
#[must_use]
pub const fn value_fits(kind: HandleKind, value: DragValue) -> bool {
    matches!(
        (kind, value),
        (HandleKind::Angle, DragValue::AngleDeg(_))
            | (HandleKind::Depth, DragValue::Mast(_))
            | (HandleKind::Index, DragValue::IndexTeeth(_))
    )
}

/// Numbers the gestures of one view and remembers which one posted the queued sample.
///
/// Both apps queue pointer values and apply them on a timer, so a sample can still be queued
/// when its gesture was released, cancelled or dropped and another one has started.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GestureSamples {
    /// How many gestures have started.
    pressed: u64,
    /// The gesture that posted the newest queued sample.
    posted: u64,
}

impl GestureSamples {
    /// No gesture yet.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pressed: 0,
            posted: 0,
        }
    }

    /// Starts a gesture and returns its number.
    pub const fn press(&mut self) -> u64 {
        self.pressed = self.pressed.wrapping_add(1);
        self.pressed
    }

    /// Records that `gesture` posted the queued sample.
    pub const fn post(&mut self, gesture: u64) {
        self.posted = gesture;
    }

    /// Whether a queued sample of `value` for tier `tier` belongs to gesture `gesture`, which
    /// drags the `kind` handle of tier `dragged`. A sample another gesture posted does not,
    /// whatever its tier and handle.
    #[must_use]
    pub const fn takes(
        self,
        gesture: u64,
        (dragged, kind): (usize, HandleKind),
        tier: usize,
        value: DragValue,
    ) -> bool {
        self.posted == gesture && dragged == tier && value_fits(kind, value)
    }
}

/// What one applied [`Step`] reported back.
#[derive(Debug, Clone, PartialEq)]
pub struct AppliedEdit {
    /// The session generation after the edit.
    pub generation: u64,
    /// The rule a depth pin replaced (only the gesture's first pin has one).
    pub replaced: Option<DepthRule>,
}

/// What a gesture has applied so far. The decision logic ([`drain_value`]) lives on
/// this plain struct so it can be tested without a window.
#[derive(Debug, Default)]
pub struct DragProgress {
    /// The newest value handed to the apply hook (applied, found unchanged or refused).
    pub last_value: Option<DragValue>,
    /// The newest value whose step reached the design.
    pub applied_value: Option<DragValue>,
    /// Whole teeth the index handle has turned the tier by since the press.
    pub teeth_applied: i64,
    /// Whether any edit actually reached the design.
    pub applied_any: bool,
    /// The session generation after the newest applied edit.
    pub applied_generation: Option<u64>,
    /// The first rule a depth pin of this gesture replaced.
    pub replaced: Option<DepthRule>,
}

impl DragProgress {
    /// A progress whose pointer has not left the dead zone yet: `value` is the start the
    /// gesture began from, recorded as the last value handed out, so `plan` asks for no
    /// step until the pointer leaves the zone.
    #[must_use]
    pub fn starting_at(value: DragValue) -> Self {
        Self {
            last_value: Some(value),
            ..Self::default()
        }
    }

    /// The edit `value` asks for, or `None` when it equals the last value handed out
    /// (no redundant undo churn) or, for the index handle, asks for no further turn.
    /// Index values are running totals from the press, so the step is the difference to
    /// what is already applied.
    pub fn plan(&mut self, value: DragValue) -> Option<Step> {
        if self.last_value == Some(value) {
            return None;
        }
        self.last_value = Some(value);
        match value {
            DragValue::AngleDeg(deg) => Some(Step::Angle(deg)),
            DragValue::Mast(mast) => Some(Step::Mast(mast)),
            DragValue::IndexTeeth(total) => {
                let more = total - self.teeth_applied;
                (more != 0).then_some(Step::Teeth(more))
            }
        }
    }

    /// Records that `step` reached the design; `applied_value` becomes the value `plan`
    /// handed out for it.
    pub fn record(&mut self, step: Step, applied: AppliedEdit) {
        self.applied_any = true;
        self.applied_value = self.last_value;
        self.applied_generation = Some(applied.generation);
        if let Step::Teeth(more) = step {
            self.teeth_applied += more;
        }
        if self.replaced.is_none() {
            self.replaced = applied.replaced;
        }
    }
}

/// The whole per-value decision of a drain tick.
///
/// Plans the edit `value` asks for, hands it to `apply` once, and records what came
/// back. Returns whether an edit reached the design. `apply` returns `None` for
/// "nothing changed" and after reporting an error.
pub fn drain_value(
    progress: &mut DragProgress,
    value: DragValue,
    apply: impl FnOnce(Step) -> Option<AppliedEdit>,
) -> bool {
    let Some(step) = progress.plan(value) else {
        return false;
    };
    let Some(applied) = apply(step) else {
        return false;
    };
    progress.record(step, applied);
    true
}

/// Performs one planned [`Step`] on `tier` of `session` as a coalescing edit stamped
/// `now`. `Ok(None)` when nothing changed.
///
/// # Errors
///
/// The session's own edit error.
pub fn apply_step(
    session: &mut EditorSession,
    tier: usize,
    step: Step,
    now: Duration,
) -> Result<Option<AppliedEdit>, EditError> {
    Ok(match step {
        Step::Angle(deg) => session
            .set_tier_angle(tier, deg, now)?
            .map(|change| AppliedEdit {
                generation: change.generation,
                replaced: None,
            }),
        Step::Mast(mast) => session
            .pin_tier_mast(tier, mast, now)?
            .map(|pin| AppliedEdit {
                generation: pin.change.generation,
                replaced: pin.replaced,
            }),
        Step::Teeth(more) => {
            session
                .rotate_tier_indices(tier, more, now)?
                .map(|change| AppliedEdit {
                    generation: change.generation,
                    replaced: None,
                })
        }
    })
}

/// What happened to the design under a gesture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DesignChange {
    /// An edit that is not the gesture's own: Undo steps back over it.
    Edited,
    /// Another design is open; its history knows nothing of the gesture.
    Replaced,
}

impl DesignChange {
    /// The toast when this stops a running gesture.
    #[must_use]
    pub const fn stopped_toast(self) -> &'static str {
        match self {
            Self::Edited => text::DRAG_DESIGN_MOVED_TOAST,
            Self::Replaced => text::DRAG_OTHER_DESIGN_TOAST,
        }
    }

    /// The toast when this keeps a cancelled gesture from being undone.
    #[must_use]
    pub const fn cancelled_toast(self) -> &'static str {
        match self {
            Self::Edited => text::DRAG_CANCEL_SKIPPED_TOAST,
            Self::Replaced => text::DRAG_OTHER_DESIGN_TOAST,
        }
    }
}

/// The design a gesture started on: which document and which edit of it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GestureAnchor {
    /// The front end's count of wholesale design replacements (New, Open, Load, close).
    pub epoch: u64,
    /// The session generation at the press.
    pub generation: u64,
}

impl GestureAnchor {
    /// The anchor of the design at `epoch` and `generation`.
    #[must_use]
    pub const fn new(epoch: u64, generation: u64) -> Self {
        Self { epoch, generation }
    }

    /// Whether the design at `epoch` and `generation` is still the one a gesture anchored
    /// here edits.
    ///
    /// `applied` is the session generation after the gesture's newest edit (`None` while
    /// it has made none), so the gesture's own edits advance what is expected.
    #[must_use]
    pub const fn holds(self, applied: Option<u64>, epoch: u64, generation: u64) -> bool {
        self.change(applied, epoch, generation).is_none()
    }

    /// What happened to the design a gesture anchored here edits, `None` while it is
    /// still that design at `epoch` and `generation`.
    ///
    /// `applied` is as for [`Self::holds`].
    #[must_use]
    pub const fn change(
        self,
        applied: Option<u64>,
        epoch: u64,
        generation: u64,
    ) -> Option<DesignChange> {
        let expected = match applied {
            Some(applied) => applied,
            None => self.generation,
        };
        if self.epoch != epoch {
            Some(DesignChange::Replaced)
        } else if expected != generation {
            Some(DesignChange::Edited)
        } else {
            None
        }
    }
}

/// The design a drag edits as its front end holds it: the editor session inside it.
pub trait DragHost {
    /// The session the gesture's edits go to.
    fn session_mut(&mut self) -> &mut EditorSession;

    /// Undoes the newest step and returns whether there was one.
    ///
    /// # Errors
    ///
    /// The session's undo error.
    fn undo_step(&mut self) -> Result<bool, EditError> {
        self.session_mut().undo().map(|change| change.is_some())
    }
}

impl DragHost for EditorSession {
    fn session_mut(&mut self) -> &mut EditorSession {
        self
    }
}

/// What undoing a cancelled gesture came to ([`cancel_gesture_edit`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GestureUndo {
    /// The gesture's step was undone: the front end redraws the design.
    Restored,
    /// The design is not the one the gesture's last edit left, so nothing was undone.
    Skipped(DesignChange),
    /// Nothing to undo: the gesture made no edit, or the history holds no step.
    Nothing,
    /// The undo failed, with the session's error.
    Failed(String),
}

impl GestureUndo {
    /// The toast to show, `None` when there is nothing to say. [`Self::Failed`] is the
    /// only one that reports an error.
    #[must_use]
    pub fn toast(&self) -> Option<String> {
        match self {
            Self::Restored => Some(text::DRAG_CANCELLED_TOAST.to_owned()),
            Self::Skipped(change) => Some(change.cancelled_toast().to_owned()),
            Self::Nothing => None,
            Self::Failed(error) => Some(text::drag_cancel_failed_toast(error)),
        }
    }
}

/// Undoes a cancelled gesture's one coalesced step.
///
/// `anchor` is the design the gesture started on, `applied_generation` the session
/// generation after its newest edit (`None` when it made none) and `epoch` the front end's
/// count of design replacements now. The step is undone only while that edit is still the
/// newest thing that happened to the same document. The coalescing run always ends.
pub fn cancel_gesture_edit<H: DragHost>(
    host: &mut H,
    anchor: GestureAnchor,
    applied_generation: Option<u64>,
    epoch: u64,
) -> GestureUndo {
    host.session_mut().end_coalesce_run();
    if applied_generation.is_none() {
        return GestureUndo::Nothing;
    }
    let generation = host.session_mut().current_generation();
    if let Some(change) = anchor.change(applied_generation, epoch, generation) {
        return GestureUndo::Skipped(change);
    }
    match host.undo_step() {
        Ok(true) => GestureUndo::Restored,
        Ok(false) => GestureUndo::Nothing,
        Err(error) => GestureUndo::Failed(error.to_string()),
    }
}

/// What a press on a handle captures from the design it will edit.
#[derive(Debug, Clone)]
pub struct GestureInputs {
    /// The tier's angle now.
    pub start_angle_deg: f64,
    /// The solved masts, when they were solved for exactly the design at the anchor's
    /// generation ([`super::target::masts_of_generation`]).
    pub masts: Option<Vec<SolvedTier>>,
    /// The design and edit the press found.
    pub anchor: GestureAnchor,
    /// The provisional tier to restore on Escape (`None` for a committed tier, whose
    /// gesture is undone through the history).
    pub restore: Option<Snapshot>,
    /// Radius in pick pixels of the dead zone around the press: inside it the pointer
    /// keeps the exact start value. The front end converts `POINTER_DEAD_ZONE_PX` (mouse
    /// and pen) or `TOUCH_DEAD_ZONE_PX` (touch) to pick pixels with the same fit it uses
    /// for the grab radius.
    pub dead_zone_px: f32,
}

/// A gesture in progress.
#[derive(Debug)]
pub struct ActiveDrag {
    /// What the press captured (handle, start values, pointer, layout).
    pub start: DragStart,
    /// The tier being dragged.
    pub tier: usize,
    /// The tier's name for hints and toasts.
    pub label: String,
    /// The solved masts at the press, to tell which tiers follow the drag.
    pub start_masts: Vec<SolvedTier>,
    /// What the gesture has applied so far.
    pub progress: DragProgress,
    /// The newest value the pointer asks for, applied or not yet (the release flushes it).
    pub requested: Option<DragValue>,
    /// The tiers currently outlined as following the drag.
    pub outlined: Vec<usize>,
    /// The clock every edit of the gesture is stamped with, so a pointer held still for
    /// longer than the coalescing window cannot split the drag into two undo steps.
    pub gesture_now: Duration,
    /// Whether the gesture edits the provisional slice tier (a clone kept by the Slice
    /// tool, no history entry, no toast) instead of the session.
    pub provisional: bool,
    /// The provisional tier as it was at the press, for Escape.
    pub restore: Option<Snapshot>,
    /// The design and edit the press found.
    pub anchor: GestureAnchor,
    /// The index handle's rotation about the centre of a Diagram panel; `None` for every
    /// other handle and for the 3D views, whose index drag reads the pointer's travel
    /// along the handle ([`Self::turning_about`]).
    pub rotation: Option<IndexRotation>,
    /// The number a front end that queues samples gave the gesture
    /// ([`GestureSamples::press`]); 0 until then.
    pub gesture: u64,
    /// Why the design refused the newest value; `None` when it holds that value.
    pub refusal: Option<String>,
}

/// How a released gesture ends, as [`ActiveDrag::finish`] decides it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GestureEnd {
    /// The gesture changed nothing (a press inside the dead zone, a value the session
    /// refused) or edited the provisional slice tier, which has no history step: no
    /// toast, nothing to undo.
    Unchanged,
    /// The design under the gesture is not the gesture's any more ([`ActiveDrag::change`]).
    ///
    /// The gesture is over and is not put back; the front end says
    /// [`DesignChange::stopped_toast`].
    DesignMoved(DesignChange),
    /// The gesture came back to its start value while its step was still the session's
    /// newest step.
    ///
    /// That step was undone silently, as a cancel does, so there is no empty undo step,
    /// the design is not dirty and no toast is shown.
    Reverted,
    /// The gesture changed the design.
    Kept {
        /// What the gesture set and that Undo restores the old value.
        toast: String,
    },
}

impl ActiveDrag {
    /// The gesture a press on `kind`'s handle of `target` starts, or `None` when a depth
    /// drag has no solved masts to start from (the caller says
    /// [`text::NEEDS_SOLVE_HINT`]).
    ///
    /// An unsolved design has no masts: the mast falls back to 0, which the angle and
    /// index drags never read. The progress starts at the press's untouched value, so a
    /// pointer that stays inside the dead zone asks for no edit.
    #[must_use]
    pub fn begin(
        kind: HandleKind,
        target: &HandleTarget,
        inputs: GestureInputs,
        pointer: ScreenPoint,
        gesture_now: Duration,
    ) -> Option<Self> {
        let GestureInputs {
            start_angle_deg,
            masts,
            anchor,
            restore,
            dead_zone_px,
        } = inputs;
        if kind == HandleKind::Depth && masts.is_none() {
            return None;
        }
        let start_masts = masts.unwrap_or_default();
        let start_mast = start_masts.get(target.tier).map_or(0.0, |s| s.mast);
        let start = DragStart {
            kind,
            start_angle_deg,
            start_mast,
            pointer,
            layout: target.layout,
            dead_zone_px,
        };
        let progress = DragProgress::starting_at(start.untouched());
        Some(Self {
            start,
            tier: target.tier,
            label: target.label.clone(),
            start_masts,
            progress,
            requested: None,
            outlined: Vec::new(),
            gesture_now,
            provisional: target.provisional,
            restore,
            anchor,
            rotation: None,
            gesture: 0,
            refusal: None,
        })
    }

    /// Gives an index drag on a Diagram panel its rotation about the panel centre, started
    /// at the press. Other handles, and a `None` rotation, are unchanged.
    #[must_use]
    pub fn turning_about(mut self, rotation: Option<IndexRotation>) -> Self {
        if self.start.kind == HandleKind::Index
            && let Some(mut turn) = rotation
        {
            turn.begin(self.start.pointer);
            self.rotation = Some(turn);
        }
        self
    }

    /// The value the pointer at `pointer` asks for, noted as [`Self::requested`].
    pub fn request(&mut self, pointer: ScreenPoint, snap: SnapMode) -> DragValue {
        let value = match self.rotation.as_mut() {
            Some(turn) => DragValue::IndexTeeth(turn.teeth_at(pointer)),
            None => drag_value(&self.start, pointer, snap),
        };
        self.requested = Some(value);
        value
    }

    /// The session generation the design must be at for the next edit: the press's,
    /// advanced by each edit this gesture applied.
    #[must_use]
    pub const fn expected_generation(&self) -> u64 {
        match self.progress.applied_generation {
            Some(applied) => applied,
            None => self.anchor.generation,
        }
    }

    /// Whether the design at `epoch` and `generation` is still the one this gesture edits.
    ///
    /// A committed gesture needs the same document at the edit it left behind. The
    /// provisional slice tier is not in the history, so only the document counts (the
    /// Slice tool itself ends when the committed design moves on).
    #[must_use]
    pub const fn holds(&self, epoch: u64, generation: u64) -> bool {
        self.change(epoch, generation).is_none()
    }

    /// What happened to the design this gesture edits, `None` while [`Self::holds`].
    #[must_use]
    pub const fn change(&self, epoch: u64, generation: u64) -> Option<DesignChange> {
        if self.anchor.epoch != epoch {
            Some(DesignChange::Replaced)
        } else if self.provisional {
            None
        } else {
            self.anchor
                .change(self.progress.applied_generation, epoch, generation)
        }
    }

    /// The hint line right after the press: the provisional tier's own hint, else the
    /// live hint at the starting value.
    #[must_use]
    pub fn opening_hint(&self, provisional_hint: Option<String>) -> String {
        if self.provisional {
            return provisional_hint.unwrap_or_default();
        }
        let value = self.start.untouched();
        text::drag_live_hint(self.start.kind, &self.label, &value, 0)
    }

    /// [`drain_value`] for this gesture. A refusal of the design is kept in [`Self::refusal`]
    /// until the pointer asks for another value.
    pub fn drain(
        &mut self,
        value: DragValue,
        apply: impl FnOnce(Step) -> Result<Option<AppliedEdit>, String>,
    ) -> bool {
        if self.progress.last_value != Some(value) {
            self.refusal = None;
        }
        let refusal = &mut self.refusal;
        drain_value(&mut self.progress, value, |step| match apply(step) {
            Ok(edit) => edit,
            Err(reason) => {
                *refusal = Some(reason);
                None
            }
        })
    }

    /// The refusal to tell at the end of the gesture: `None` when `told`, which says the end
    /// shows a message that must stand alone (the design moved, or the undo failed).
    #[must_use]
    pub fn refusal_to_tell(&self, told: bool) -> Option<&str> {
        if told { None } else { self.refusal.as_deref() }
    }

    /// The value the design holds now: the newest value whose step reached the design,
    /// else the value the press captured. A value the session refused or the pointer has
    /// not yet applied is not shown (the hint of [`Self::live_feedback`] carries the reason).
    #[must_use]
    pub fn live_value(&self) -> DragValue {
        self.progress
            .applied_value
            .unwrap_or_else(|| self.start.untouched())
    }

    /// The value the toast reports: the index handle's running turn, else the last value
    /// that reached the design.
    #[must_use]
    pub fn final_value(&self) -> DragValue {
        match self.start.kind {
            HandleKind::Index => DragValue::IndexTeeth(self.progress.teeth_applied),
            _ => self.live_value(),
        }
    }

    /// The live hint ("P1 -> 41.3 deg, 3 other tiers follow") and the tiers whose solved
    /// mast has moved since the press, given the masts `now_masts` of the newest frame
    /// (`None` when they do not describe the design). While the pointer asks for a refused
    /// value the hint also carries the reason.
    #[must_use]
    pub fn live_feedback(&self, now_masts: Option<&[SolvedTier]>) -> (String, Vec<usize>) {
        let moved = now_masts.map_or_else(Vec::new, |now| {
            moved_tiers(&self.start_masts, now, self.tier, MOVED_TOLERANCE)
        });
        let hint = text::drag_live_hint(
            self.start.kind,
            &self.label,
            &self.live_value(),
            moved.len(),
        );
        let hint = match &self.refusal {
            Some(reason) => text::drag_refused_hint(&hint, reason),
            None => hint,
        };
        (hint, moved)
    }

    /// Whether the gesture's net effect is the value it started from.
    ///
    /// That is zero teeth turned on the index handle, else the newest applied value
    /// equal to the press's untouched value (the exact start angle or mast).
    #[must_use]
    pub fn returned_to_start(&self) -> bool {
        match self.start.kind {
            HandleKind::Index => self.progress.teeth_applied == 0,
            HandleKind::Angle | HandleKind::Depth => {
                self.progress.applied_value == Some(self.start.untouched())
            }
        }
    }

    /// The toast for a gesture that changed the design: what was set and that Undo
    /// restores it. `None` for a gesture that changed nothing, and for a provisional tier
    /// (its hint line and Keep button are the feedback). [`Self::finish`] decides whether
    /// it is shown: a gesture that came back to its start value is reverted without one.
    #[must_use]
    pub fn done_toast(&self) -> Option<String> {
        (self.progress.applied_any && !self.provisional).then(|| {
            text::drag_done_toast(
                &self.label,
                &self.final_value(),
                self.progress.replaced.as_ref(),
            )
        })
    }

    /// Ends the gesture on release and decides what the front end does.
    ///
    /// The front end applies the newest pointer value first. A committed gesture's
    /// coalescing run always ends here. A design that is not the gesture's any more
    /// ([`Self::change`], `epoch` being the front end's count of design replacements) gives
    /// [`GestureEnd::DesignMoved`]. A gesture that changed nothing, or edited the
    /// provisional slice tier (which has no history step), gives
    /// [`GestureEnd::Unchanged`]. One whose net effect is its start value
    /// ([`Self::returned_to_start`]) undoes its own step silently and gives
    /// [`GestureEnd::Reverted`], as a cancel does: no empty undo step, no dirty design and
    /// no toast. Anything else is kept with its toast.
    ///
    /// # Errors
    ///
    /// The session's own undo error, when the step to revert cannot be replayed.
    pub fn finish<H: DragHost>(&self, host: &mut H, epoch: u64) -> Result<GestureEnd, EditError> {
        let session = host.session_mut();
        if !self.provisional {
            session.end_coalesce_run();
        }
        if let Some(change) = self.change(epoch, session.current_generation()) {
            return Ok(GestureEnd::DesignMoved(change));
        }
        if self.provisional || !self.progress.applied_any {
            return Ok(GestureEnd::Unchanged);
        }
        if self.returned_to_start() && host.undo_step()? {
            return Ok(GestureEnd::Reverted);
        }
        Ok(self
            .done_toast()
            .map_or(GestureEnd::Unchanged, |toast| GestureEnd::Kept { toast }))
    }
}
