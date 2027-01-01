//! Dragging the three handles of the selected tier: angle (A), depth (D) and index (I).
//!
//! The math (projection, hit radius, snapping, the value a pointer position stands for,
//! the wording) lives in `pleochroma_editor::manipulate`, shared with the desktop and the
//! web app. This module is the touch wiring around it, following the web app's
//! `views/manip`:
//!
//! - a press within the grab radius of a handle tip starts a drag
//!   ([`ViewportState::handle_begin`]); the gesture is its own undo step because the
//!   history's coalescing run is ended before and after it and every edit is stamped
//!   with the clock of the press;
//! - pointer moves become a [`DragValue`] that is applied at most once per
//!   [`DRAG_INTERVAL`] through `EditorSession::{set_tier_angle, pin_tier_mast,
//!   rotate_tier_indices}`; the live raster follows from the new generation, and the
//!   tiers whose solved mast moved because of the drag are outlined;
//! - the release flushes the newest value and asks for the after-edit path; a gesture
//!   that came back to its start is reverted without a toast; a cancel undoes the
//!   gesture's one step;
//! - a design that changed under the gesture (`DesignChange::Replaced` or
//!   `DesignChange::Edited`) stops it.
//!
//! On a provisional Slice tier the same drag edits the Slice tool's design clone, with
//! no history and no after-edit path. The rules of the gesture are
//! `pleochroma_editor::manipulate`'s, shared with the desktop and the web app.

use std::{collections::BTreeSet, time::Duration};

use pleochroma::geometry::meet_solver::SolvedTier;
use pleochroma_editor::manipulate::{
    ActiveDrag, DesignChange, DragValue, GestureAnchor, GestureEnd, GestureInputs, GestureUndo,
    HandleKind, SnapMode, TOUCH_DEAD_ZONE_PX, cancel_gesture_edit,
    gesture::apply_step,
    target::masts_of_generation,
    text,
};
use pleochroma_solid::preview::view::facets_of_tiers;

use super::{Env, HANDLE_GRAB_RADIUS_DP, Outcome, ViewportState};

/// The shortest time between two applications of a drag value (one per frame).
pub const DRAG_INTERVAL: Duration = Duration::from_millis(16);

impl ViewportState {
    /// The committed masts and the generation they were solved for.
    pub(super) fn committed_solve(&self) -> Option<(u64, &[SolvedTier])> {
        self.committed_masts
            .as_ref()
            .map(|(generation, masts)| (*generation, masts.as_slice()))
    }

    /// The handle under the view position `(x, y)`, if handles are on show.
    #[must_use]
    pub fn hit_handle(&self, x: f32, y: f32, selected_tier: Option<usize>) -> Option<HandleKind> {
        let target = self.active_target(selected_tier)?;
        let fit = self.image_fit()?;
        let point = self.pick_point(x, y)?;
        target.hit(
            point,
            fit.length_to_image(HANDLE_GRAB_RADIUS_DP * self.options.get().handle_scale),
        )
    }

    /// Whether a handle drag is in progress.
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// A press on a handle: captures what the drag edits and starts it.
    pub(super) fn handle_begin(&mut self, x: f32, y: f32, env: &mut Env<'_>) -> Outcome {
        let selected = *env.selected_tier;
        let (Some(kind), Some(target), Some(pointer)) = (
            self.hit_handle(x, y, selected),
            self.active_target(selected).cloned(),
            self.pick_point(x, y),
        ) else {
            return Outcome::default();
        };
        // A drag whose release was lost ends here, before the new one starts.
        if self.drag.is_some() {
            let _ended = self.handle_end(env);
        }
        if kind == HandleKind::Index && target.frame.is_indexless() {
            return Outcome::default();
        }
        // The phone is touched: the gesture starts moving after a finger's travel.
        let dead_zone_px = self.image_fit().map_or(TOUCH_DEAD_ZONE_PX, |fit| {
            fit.length_to_image(TOUCH_DEAD_ZONE_PX)
        });
        let inputs = if target.provisional {
            self.slice
                .session
                .as_ref()
                .and_then(|session| session.gesture_inputs(self.design_epoch, dead_zone_px))
        } else {
            let tier_count = env.session.design.tiers.len();
            let Some(start_angle_deg) = env
                .session
                .design
                .tiers
                .get(target.tier)
                .map(|tier| tier.angle_deg)
            else {
                return Outcome::default();
            };
            // The gesture must not be absorbed by (or leak into) a neighbouring edit.
            env.session.end_coalesce_run();
            let anchor = GestureAnchor::new(self.design_epoch, env.session.current_generation());
            let masts = masts_of_generation(self.committed_solve(), tier_count, anchor.generation)
                .map(<[_]>::to_vec);
            Some(GestureInputs {
                start_angle_deg,
                masts,
                anchor,
                restore: None,
                dead_zone_px,
            })
        };
        let Some(inputs) = inputs else {
            return Outcome::default();
        };
        let Some(drag) = ActiveDrag::begin(kind, &target, inputs, pointer, env.now) else {
            text::NEEDS_SOLVE_HINT.clone_into(&mut self.hint);
            return Outcome::redraw();
        };
        let provisional_hint = drag.provisional.then(|| self.provisional_hint());
        self.hint = drag.opening_hint(provisional_hint);
        self.drag = Some(drag);
        self.drag_applied_at = env.now;
        self.touch();
        Outcome::redraw()
    }

    /// The pointer moved while a handle is held.
    pub(super) fn handle_move(&mut self, x: f32, y: f32, env: &mut Env<'_>) -> Outcome {
        let Some(point) = self.pick_point(x, y) else {
            return Outcome::default();
        };
        let snap = if self.options.get().snap {
            SnapMode::Coarse
        } else {
            SnapMode::Off
        };
        let Some(drag) = self.drag.as_mut() else {
            return Outcome::default();
        };
        drag.request(point, snap);
        if env.now.saturating_sub(self.drag_applied_at) < DRAG_INTERVAL {
            return Outcome::default();
        }
        self.drag_applied_at = env.now;
        self.apply_drag(env)
    }

    /// Applies the newest requested value to the design (or the provisional tier) when
    /// it differs from the last one, then refreshes the live feedback. A design that
    /// changed under the gesture stops it instead.
    pub fn apply_drag(&mut self, env: &mut Env<'_>) -> Outcome {
        let Some(mut drag) = self.drag.take() else {
            return Outcome::default();
        };
        if let Some(change) = drag.change(self.design_epoch, env.session.current_generation()) {
            return self.stop_moved_drag(&drag, change, env);
        }
        let mut out = Outcome::redraw();
        if let Some(value) = drag.requested {
            if drag.provisional {
                let applied = self.slice.session.as_mut().is_some_and(|session| {
                    drag.drain(value, |step| Ok(session.apply_step(step)))
                });
                if applied {
                    self.touch();
                }
            } else {
                let (tier, now) = (drag.tier, drag.gesture_now);
                // A refusal shows in the hint line and is told once, at the release.
                out.live_edit = drag.drain(value, |step| {
                    apply_step(env.session, tier, step, now).map_err(|error| error.to_string())
                });
            }
        }
        self.drag_feedback(&mut drag);
        self.drag = Some(drag);
        out
    }

    /// Ends a gesture whose design changed underneath it: it is not put back, and the
    /// cutter is told.
    fn stop_moved_drag(
        &mut self,
        drag: &ActiveDrag,
        change: DesignChange,
        env: &mut Env<'_>,
    ) -> Outcome {
        if !drag.provisional {
            env.session.end_coalesce_run();
        }
        self.clear_drag_feedback(drag);
        let mut out = Outcome::redraw();
        out.toast = Some(change.stopped_toast().to_owned());
        out
    }

    /// Clears what a gesture that is over showed: the outline and the hint.
    fn clear_drag_feedback(&mut self, drag: &ActiveDrag) {
        if !drag.outlined.is_empty() {
            self.moved_facets.clear();
        }
        self.hint.clear();
        self.touch();
    }

    /// The hint line and the outline of the tiers that follow the drag.
    fn drag_feedback(&mut self, drag: &mut ActiveDrag) {
        if drag.provisional {
            self.hint = self.provisional_hint();
            return;
        }
        let now = self
            .committed_solve()
            .map(|(_, masts)| masts)
            .filter(|masts| masts.len() == drag.start_masts.len());
        let (hint, moved) = drag.live_feedback(now);
        self.hint = hint;
        if moved != drag.outlined {
            let tiers: BTreeSet<usize> = moved.iter().copied().collect();
            // The drag moves flat tiers; the masts are aligned with the design's tiers.
            let flat_tiers = drag.start_masts.len();
            self.moved_facets = self.frame.as_ref().map_or_else(Vec::new, |frame| {
                facets_of_tiers(&frame.tables, flat_tiers, &tiers)
            });
            drag.outlined = moved;
            self.touch();
        }
    }

    /// A frame landed: the masts it brought show which tiers follow the drag now.
    pub(super) fn refresh_drag_feedback(&mut self) {
        if let Some(mut drag) = self.drag.take() {
            self.drag_feedback(&mut drag);
            self.drag = Some(drag);
        }
    }

    /// The release: flushes the newest value, keeps the gesture as one undo step and
    /// says what it did. A gesture that came back to its start is reverted without a
    /// toast.
    pub(super) fn handle_end(&mut self, env: &mut Env<'_>) -> Outcome {
        if self.drag.is_none() {
            return Outcome::default();
        }
        let mut out = self.apply_drag(env);
        // Gone when the flush found the design changed and stopped the gesture.
        let Some(drag) = self.drag.take() else {
            return out;
        };
        self.clear_drag_feedback(&drag);
        out.live_edit = false;
        out.redraw = true;
        // One message per outcome: a release on a refused value tells the reason.
        let refusal = drag.refusal_to_tell(false).map(str::to_owned);
        match drag.finish(env.session, self.design_epoch) {
            Ok(GestureEnd::Kept { toast }) => {
                out.toast = refusal.or(Some(toast));
                out.edited = true;
            }
            // The design is back: the picture and the table follow, as after an undo.
            Ok(GestureEnd::Reverted) => {
                out.toast = refusal;
                out.edited = true;
            }
            Ok(GestureEnd::DesignMoved(change)) => {
                out.toast = Some(change.stopped_toast().to_owned());
            }
            Ok(GestureEnd::Unchanged) => out.toast = refusal,
            Err(error) => {
                out.toast = Some(text::drag_cancel_failed_toast(&error.to_string()));
                out.edited = true;
            }
        }
        out.refresh = out.edited;
        out
    }

    /// The drag was interrupted: undoes the gesture's one step, if it applied any.
    pub(super) fn handle_cancel(&mut self, env: &mut Env<'_>) -> Outcome {
        let Some(drag) = self.drag.take() else {
            return Outcome::default();
        };
        let mut out = Outcome::redraw();
        if drag.provisional {
            let restored = match (drag.restore.clone(), self.slice.session.as_mut()) {
                (Some(snapshot), Some(session)) => session.restore(snapshot),
                _ => false,
            };
            if restored {
                self.touch();
            }
        } else {
            let outcome = cancel_gesture_edit(
                env.session,
                drag.anchor,
                drag.progress.applied_generation,
                self.design_epoch,
            );
            if outcome == GestureUndo::Restored {
                out.edited = true;
                out.refresh = true;
            }
            out.toast = outcome.toast();
        }
        self.clear_drag_feedback(&drag);
        out
    }

    /// The value the held handle currently asks for, for tests and readouts.
    #[must_use]
    pub fn drag_request(&self) -> Option<DragValue> {
        self.drag.as_ref().and_then(|drag| drag.requested)
    }
}
