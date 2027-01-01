//! The tier list's inline angle cell and the coalesced angle-nudge path.

use crate::gui::messages::MessageKind;
use std::{
    cell::RefCell,
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex, atomic::Ordering},
};

use pleochroma_cut_core::TierId;
use pleochroma_editor::{
    edit_intent::DRAIN_INTERVAL,
    session::{DRIVEN_ANGLE_HINT, InlineAngle, nudge_stop_message},
};
use slint::{ComponentHandle, SharedString, Timer, TimerMode};

use super::TierEditPorts;
use crate::{
    EditorModel, MainWindow,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{
            BUSY_EDIT_TEXT,
            relation_ui::{refresh_with_followers, split_driven_targets, with_followers},
            stall_guard::stall_guard,
            state::EditorState,
            view::{SolidLastSolved, refresh_editor_panel_stale, submit_preview_replan},
        },
        show_toast,
        solid_preview::preview_state::SolidPreviewState,
    },
};

/// Answered when a typed angle names a tier the design does not hold.
pub(super) const TIER_GONE_TEXT: &str = "The tier is not in the design any more.";

/// The handles an inline angle edit needs besides the window and the design.
#[derive(Clone)]
struct InlineHandles {
    render_ctx: Arc<Mutex<RenderContext>>,
    preview_state: Arc<SolidPreviewState>,
    solid_last_solved: SolidLastSolved,
}

/// Sets the angle of the tier at `index` from `text` and refreshes what follows it. It neither
/// drains nor shows a message.
///
/// The parse, the bit-exact "unchanged" check (which also ends any scroll-wheel nudge
/// coalescing run) and the one `Edit::ModifyTier` live in
/// `EditorSession::set_tier_angle_from_text`, shared with the web app.
fn set_inline_angle(
    ui: &MainWindow,
    st: &mut EditorState,
    handles: &InlineHandles,
    index: usize,
    text: &str,
) -> Result<InlineAngle, String> {
    let applied = st.set_tier_angle_from_text(index, text)?;
    // A relation typed as the angle (`=P1-2`) moves the tier and everything that follows
    // it, so the followers are refreshed too.
    if matches!(applied, InlineAngle::Applied(_)) {
        refresh_with_followers(
            ui,
            &handles.render_ctx,
            &handles.preview_state,
            &handles.solid_last_solved,
            st,
            [index],
        );
    }
    Ok(applied)
}

/// The commit of a typed angle for the tier with `identity`: `""` when it is applied or
/// unchanged, else the sentence that says why not.
fn commit_tier_angle(
    ui: &MainWindow,
    state: &RefCell<EditorState>,
    handles: &InlineHandles,
    identity: &str,
    text: &str,
) -> SharedString {
    if !crate::gui::editor::drain_queued_edits(ui) {
        return BUSY_EDIT_TEXT.into();
    }
    let Ok(mut st) = state.try_borrow_mut() else {
        return BUSY_EDIT_TEXT.into();
    };
    let Some(index) = st.row_of_tier_identity(identity) else {
        return TIER_GONE_TEXT.into();
    };
    match set_inline_angle(ui, &mut st, handles, index, text) {
        Ok(InlineAngle::Applied(_) | InlineAngle::NoChange) => SharedString::new(),
        Ok(InlineAngle::Missing) => TIER_GONE_TEXT.into(),
        Err(message) => message.into(),
    }
}

/// The tier list's inline angle cell (`TierAngleCell`) and the flip button, and the commit of
/// a typed angle by the tier's identity. Each makes one `Edit::ModifyTier` that changes only the
/// angle, through `EditorState::apply`. The action (`inline_set_angle`) says "No change." for an
/// unchanged value and toasts an error; the commit (`commit_tier_angle`) answers instead.
pub(in crate::gui::editor) fn setup_inline_set_angle_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let handles = InlineHandles {
        render_ctx: Arc::clone(render_ctx),
        preview_state: Arc::clone(preview_state),
        solid_last_solved: Arc::clone(solid_last_solved),
    };
    let (commit_state, commit_handles) = (Rc::clone(state), handles.clone());
    let commit_weak = ui.as_weak();
    ui.global::<EditorModel>().on_commit_tier_angle(
        move |identity: SharedString, text: SharedString| -> SharedString {
            commit_weak.upgrade().map_or_else(SharedString::new, |ui| {
                commit_tier_angle(&ui, &commit_state, &commit_handles, &identity, &text)
            })
        },
    );
    let state = Rc::clone(state);
    let ui_weak = ui.as_weak();
    ui.global::<EditorModel>()
        .on_inline_set_angle(move |index: i32, text: SharedString| {
            let Some(ui) = ui_weak.upgrade() else {
                return;
            };
            let Ok(index) = usize::try_from(index) else {
                return;
            };
            if !crate::gui::editor::drain_pending_edits(&ui) {
                return;
            }
            let mut st = state.borrow_mut();
            match set_inline_angle(&ui, &mut st, &handles, index, &text) {
                Ok(InlineAngle::Missing | InlineAngle::Applied(_)) => {}
                // Without this toast, a committed-but-unchanged edit would be silent and
                // indistinguishable from a dropped one.
                Ok(InlineAngle::NoChange) => show_toast(&ui, "No change.", MessageKind::Info),
                Err(e) => show_toast(&ui, &e, MessageKind::Error),
            }
        });
}

// `clamp_nudge_to_side` (a nudge stops at 0 degrees instead of crossing blocks) and
// `tier_nudge_label` live in `pleochroma_editor::session` with `EditorSession::nudge_angles`.
// The label is re-exported here for the Tier form's commit and the tier-detach paths.
pub(super) use pleochroma_editor::session::tier_nudge_label;

/// The tier list's angle nudge. The inline cell's Up/Down and wheel (`TierAngleCell`) forward
/// `(anchor_index, delta_deg)` here. The tier form's Angle field does not: it asks
/// `SliderModel.stepped_angle_text` (`pleochroma_editor::slider_ranges::stepped_angle_text`),
/// since the form stages text that is not yet in `Design`. This path nudges saved tiers only.
///
/// `delta_deg` is a change of the angle the row SHOWS. The tier table prints a pavilion
/// tier's angle without its minus sign, so Up (a positive delta) makes the shown number
/// bigger for a crown and a pavilion tier alike; the stored sign stays
/// (`EditorSession::nudge_displayed_angles`).
///
/// When `anchor_index` is part of a multi-select group of two or more
/// (`EditorState::multi_selected`), every selected tier is nudged together as ONE
/// undoable `Edit::RetargetAngles` -- reusing that existing "several tiers, one
/// undo step, exact per-tier inverse" primitive rather than a new `Edit::Batch`
/// variant, since `RetargetAngles` already is exactly that (see its own doc comment
/// in `pleochroma_cut_core::Edit`). A lone tier still goes through the same
/// `RetargetAngles` path with a single-element `changes` vec, so there is only one
/// code path here rather than a single/multi split.
///
/// Applied through [`EditorState::nudge_angles`], so a burst of nudges on the same targets
/// merges into one undo step (`pleochroma_editor::session::angle_nudge_coalesce_key`). The key
/// is the exact target set, so a lone tier and a group containing it stay apart.
///
/// Grouped by stable tier identity and the document revision at input time.
pub(in crate::gui::editor) fn setup_nudge_angle_callback(
    ui: &MainWindow,
    state: &Rc<RefCell<EditorState>>,
    render_ctx: &Arc<Mutex<RenderContext>>,
    preview_state: &Arc<SolidPreviewState>,
    solid_last_solved: &SolidLastSolved,
) {
    let queue = Rc::new(NudgeQueue {
        ui: ui.as_weak(),
        ports: TierEditPorts::new(state, render_ctx, preview_state, solid_last_solved),
        pending: RefCell::new(None),
        timer: Timer::default(),
    });
    // The queue is owned by this window's two handlers, so a second window has its own and
    // a replaced handler takes its queue (and its timer) with it.
    let flush = Rc::clone(&queue);
    ui.global::<EditorModel>()
        .on_flush_pending_nudges(move || !flush.drain());
    ui.global::<EditorModel>()
        .on_nudge_angle(move |anchor_index: i32, delta_deg: f32| {
            stall_guard("on_nudge_angle", || {
                if let Ok(index) = usize::try_from(anchor_index) {
                    queue.post(index, f64::from(delta_deg));
                }
            });
        });
}

#[derive(Clone, Debug, PartialEq)]
struct Nudge {
    targets: Vec<TierId>,
    delta_deg: f64,
}

struct PendingNudges {
    epoch: u64,
    revision: u64,
    edits: Vec<Nudge>,
}

/// Shown when queued nudges are dropped because the design moved on before they applied.
const STALE_NUDGE_MESSAGE: &str = "An earlier angle nudge belonged to an older design revision.";

impl PendingNudges {
    /// Whether the batch was queued against the document as it is now (same epoch, same
    /// revision), so applying it still means what the cutter did.
    const fn is_live(&self, epoch: u64, revision: u64) -> bool {
        self.epoch == epoch && self.revision == revision
    }

    fn push(&mut self, nudge: Nudge) {
        if let Some(last) = self.edits.last_mut()
            && last.targets == nudge.targets
        {
            last.delta_deg += nudge.delta_deg;
        } else {
            self.edits.push(nudge);
        }
    }
}

struct NudgeQueue {
    ui: slint::Weak<MainWindow>,
    ports: TierEditPorts,
    pending: RefCell<Option<PendingNudges>>,
    timer: Timer,
}

/// Applies the nudges `ui`'s tier list has queued: `false` when the design is busy and they
/// could not be applied yet. A window without the nudge handler has nothing queued.
pub(super) fn flush_pending_nudges(ui: &MainWindow) -> bool {
    !ui.global::<EditorModel>().invoke_flush_pending_nudges()
}

impl NudgeQueue {
    fn post(self: &Rc<Self>, anchor: usize, delta_deg: f64) {
        if !delta_deg.is_finite() {
            return;
        }
        let Ok(state) = self.ports.state.try_borrow() else {
            return;
        };
        let Some(&id) = state.design.tier_ids.get(anchor) else {
            return;
        };
        let targets = if state.multi_selected.len() > 1 && state.multi_selected.contains(&anchor) {
            state
                .multi_selected
                .iter()
                .filter_map(|&row| state.design.tier_ids.get(row).copied())
                .collect()
        } else {
            vec![id]
        };
        let epoch = state.design_epoch.load(Ordering::Relaxed);
        let revision = state.current_generation();
        drop(state);
        let mut pending = self.pending.borrow_mut();
        let outdated = pending
            .as_ref()
            .is_some_and(|batch| !batch.is_live(epoch, revision));
        if outdated {
            pending.take();
            if let Some(ui) = self.ui.upgrade() {
                show_toast(&ui, STALE_NUDGE_MESSAGE, MessageKind::Info);
            }
        }
        pending
            .get_or_insert_with(|| PendingNudges {
                epoch,
                revision,
                edits: Vec::new(),
            })
            .push(Nudge { targets, delta_deg });
        drop(pending);
        if !self.timer.running() {
            let weak = Rc::downgrade(self);
            self.timer
                .start(TimerMode::Repeated, DRAIN_INTERVAL, move || {
                    if let Some(queue) = weak.upgrade() {
                        queue.drain();
                    }
                });
        }
    }

    fn drain(&self) -> bool {
        if self.pending.borrow().is_none() {
            self.timer.stop();
            return true;
        }
        let Ok(state) = self.ports.state.try_borrow_mut() else {
            return false;
        };
        self.timer.stop();
        let pending = self.pending.borrow_mut().take();
        let epoch = state.design_epoch.load(Ordering::Relaxed);
        let revision = state.current_generation();
        drop(state);
        let Some(batch) = pending else {
            return true;
        };
        let Some(ui) = self.ui.upgrade() else {
            return true;
        };
        // A batch the document moved past is dropped, and the cutter is told, like a refused post.
        if !batch.is_live(epoch, revision) {
            show_toast(&ui, STALE_NUDGE_MESSAGE, MessageKind::Info);
            return true;
        }
        let now = || {
            let st = self.ports.state.borrow();
            (
                st.design_epoch.load(Ordering::Relaxed),
                st.current_generation(),
                st.design.tier_ids.clone(),
            )
        };
        let dropped = apply_batch(batch, revision, now, |rows, delta_deg| {
            // A wheel nudge that moves nothing has said why itself.
            apply_nudge_intent(&ui, &self.ports, rows, delta_deg, NudgeKind::Wheel);
        });
        if dropped {
            show_toast(&ui, STALE_NUDGE_MESSAGE, MessageKind::Info);
        }
        true
    }
}

/// The revision the design should have after one applied nudge: `landed`, but at most one more than
/// before. Anything beyond is another edit, and the next `edit_verdict` reports it.
const fn expected_after(expected: u64, landed: u64) -> u64 {
    let most = expected.saturating_add(1);
    if landed > most { most } else { landed }
}

/// Applies the edits of a live `batch` in order; answers whether one of them was dropped.
/// `now` gives the epoch, the revision and the tier ids of the design; `apply` nudges rows.
fn apply_batch(
    batch: PendingNudges,
    revision: u64,
    now: impl Fn() -> (u64, u64, Vec<TierId>),
    mut apply: impl FnMut(&[usize], f64),
) -> bool {
    let mut expected = revision;
    let mut dropped = false;
    for edit in batch.edits {
        let (epoch, landed, live) = now();
        match edit_verdict(batch.epoch, expected, epoch, landed, &live, &edit) {
            EditVerdict::Stale => {
                dropped = true;
                break;
            }
            EditVerdict::TierGone => dropped = true,
            EditVerdict::Apply(rows) => {
                apply(&rows, edit.delta_deg);
                expected = expected_after(expected, now().1);
            }
        }
    }
    dropped
}

#[cfg(test)]
mod tests;

/// What [`NudgeQueue::drain`] does with one edit of a batch that was current when it started.
#[derive(Debug, PartialEq, Eq)]
enum EditVerdict {
    /// Nudge these rows.
    Apply(Vec<usize>),
    /// A tier of the edit is gone: skip the edit, tell the cutter, go on with the next.
    TierGone,
    /// The document moved on (another epoch, or a revision other than the one the drain expects):
    /// stop here and tell the cutter.
    Stale,
}

/// The drain's decision for one edit: `batch_epoch` is the epoch the batch was queued at,
/// `expected` the revision the document should be at after the edits applied so far, `epoch` and
/// `revision` the document now, and `live` its tier ids.
fn edit_verdict(
    batch_epoch: u64,
    expected: u64,
    epoch: u64,
    revision: u64,
    live: &[TierId],
    edit: &Nudge,
) -> EditVerdict {
    if epoch != batch_epoch || revision != expected {
        return EditVerdict::Stale;
    }
    resolve_nudge_targets(live, &edit.targets).map_or(EditVerdict::TierGone, EditVerdict::Apply)
}

/// The rows `targets` hold in `live` now, or `None` when one of the tiers is gone: a nudge
/// names tiers by identity, so a reorder between the post and the drain still moves the
/// tiers the cutter chose.
fn resolve_nudge_targets(live: &[TierId], targets: &[TierId]) -> Option<Vec<usize>> {
    targets
        .iter()
        .map(|id| live.iter().position(|candidate| candidate == id))
        .collect()
}

/// How an angle move enters the history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NudgeKind {
    /// The wheel and the arrow keys: a run on the same tiers is one undo step.
    Wheel,
    /// A typed Offset: an undo step of its own.
    Typed,
}

/// Moves the shown angles of `rows` by the typed `degrees`, as one undo step of its own.
/// Says whether an angle moved; when none did, the reason is on screen.
pub(in crate::gui::editor) fn offset_tiers(
    ui: &MainWindow,
    ports: &TierEditPorts,
    rows: &[usize],
    degrees: f64,
) -> bool {
    if degrees == 0.0 {
        show_toast(ui, "Offset 0 changes nothing. Type another number.", MessageKind::Info);
        return false;
    }
    apply_nudge_intent(ui, ports, rows, degrees, NudgeKind::Typed)
}

/// The apply, clamp, refresh, replan and toast work of the nudge queue (once per drained group,
/// on the summed `delta_deg` of the burst) and of the typed Offset. Says whether an angle moved.
/// The angles are read at apply time, so the zero-crossing clamp judges the final position.
fn apply_nudge_intent(
    ui: &MainWindow,
    ports: &TierEditPorts,
    targets: &[usize],
    delta_deg: f64,
    kind: NudgeKind,
) -> bool {
    let Ok(mut st) = ports.state.try_borrow_mut() else {
        show_toast(ui, BUSY_EDIT_TEXT, MessageKind::Warning);
        return false;
    };
    // A tier whose angle follows a relation takes no direct nudge: say why, once, and
    // nudge the free tiers of the group as usual.
    let (driven, targets) = split_driven_targets(&st.design, targets);
    let targets = targets.as_slice();
    if targets.is_empty() {
        drop(st);
        if !driven.is_empty() {
            show_toast(ui, DRIVEN_ANGLE_HINT, MessageKind::Info);
        }
        return false;
    }
    let result = match kind {
        NudgeKind::Wheel => st.nudge_angles(targets, delta_deg),
        NudgeKind::Typed => st.offset_displayed_angles(targets, delta_deg),
    };
    match result {
        Ok(None) => false,
        Ok(Some(outcome)) => {
            // The tiers that follow a nudged tier moved with it.
            // A stop at a boundary with no angle moved is feedback only: nothing to refresh.
            if outcome.change.is_some() {
                let dirty: BTreeSet<usize> = with_followers(&st.design, targets.iter().copied());
                refresh_editor_panel_stale(ui, &ports.render_ctx, &st, &dirty);
                submit_preview_replan(
                    ui,
                    &ports.render_ctx,
                    &ports.preview_state,
                    &ports.solid_last_solved,
                    &st,
                    dirty,
                    false,
                );
            }
            // The angle's sign is the only thing that says which block a
            // tier belongs to (`pleochroma_editor::session::clamp_nudge_to_side`),
            // so a nudge that would cross zero is clamped there instead of
            // silently reclassifying the tier -- explain the stop instead
            // of leaving it looking like the nudge simply refused to move.
            if let Some(message) = nudge_stop_message(&outcome) {
                show_toast(ui, &message, MessageKind::Info);
            }
            // Last, so it is the toast left on screen: part of the group did not move.
            if !driven.is_empty() {
                show_toast(ui, DRIVEN_ANGLE_HINT, MessageKind::Info);
            }
            outcome.change.is_some()
        }
        // A follower that would leave 0-90 degrees refuses the nudge in words (the
        // session kept the reason).
        Err(e) => {
            show_toast(ui, &e.to_string(), MessageKind::Error);
            false
        }
    }
}
