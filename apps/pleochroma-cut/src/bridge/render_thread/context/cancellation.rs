//! Cancels obsolete live work when a context mutation releases its lock.

use super::{Holds, LightStamp, RenderContext, ViewOptions};
use crate::settings::model::{LiveComputeTarget, LocalComputeTarget, LocalPreviewScale};
use std::{
    ops::{Deref, DerefMut},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

/// The edit lock of the context. When it is released after a write, it asks the scene key and
/// the loop's activity what the write did: it cancels obsolete work, wakes the loop and, for a
/// new scene, asks for a new accumulation. A lock through which nothing was written does
/// nothing. The render loop's own bookkeeping takes `RenderContext::lock_for_loop` instead.
///
/// The token is captured when the lock is acquired, so a token installed under this guard is
/// not cancelled when it is dropped.
pub struct RenderContextGuard<'a> {
    guard: MutexGuard<'a, RenderContext>,
    cancel: Arc<AtomicBool>,
    before: Activity,
    /// Whether the context was borrowed mutably through this guard.
    edited: bool,
    /// The scene generation when the lock was taken.
    seen: u64,
    /// The light when the lock was taken.
    light: LightStamp,
}

impl Deref for RenderContextGuard<'_> {
    type Target = RenderContext;

    fn deref(&self) -> &Self::Target {
        &self.guard
    }
}

impl DerefMut for RenderContextGuard<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.edited = true;
        &mut self.guard
    }
}

impl Drop for RenderContextGuard<'_> {
    fn drop(&mut self) {
        if !self.edited {
            return;
        }
        if self.guard.light_stamp() != self.light {
            self.guard.light_watch.tell();
        }
        self.guard.discard_stale_view_color_pattern();
        let after = Activity::capture(&self.guard);
        if self.guard.scene_moved_since(self.seen) || self.before.options != after.options {
            self.guard.dirty = true;
        }
        if self.guard.dirty || self.before != after {
            self.cancel.store(true, Ordering::Release);
            self.guard.wake.notify();
            // A pause, resume or compute-policy edit may not invalidate accumulated
            // radiance, but any discarded display request still needs a replacement.
            self.guard.redisplay_requested = true;
        }
    }
}

impl RenderContext {
    /// Stops the viewport loop and hands back any remote rendering session.
    pub(crate) fn stop(ctx: &Mutex<Self>) {
        let mut context = Self::lock(ctx);
        context.view_closed.store(true, Ordering::Release);
        context.running = false;
        context.release_remote();
    }

    /// Locks the live context and cancels obsolete work when edits are committed.
    ///
    /// A poisoned mutex is recovered consistently with the rest of the UI: the
    /// context contains plain state, and a later edit replaces any partial update.
    pub fn lock(ctx: &Mutex<Self>) -> super::RenderContextGuard<'_> {
        let guard = ctx.lock().unwrap_or_else(PoisonError::into_inner);
        let before = Activity::capture(&guard);
        let cancel = Arc::clone(&guard.frame_cancel);
        let seen = guard.last_generation();
        let light = guard.light_stamp();
        RenderContextGuard {
            guard,
            cancel,
            before,
            edited: false,
            seen,
            light,
        }
    }

    /// The lock of the render loop for its own bookkeeping: it cancels nothing, wakes nobody
    /// and asks for no new picture. Everybody else uses [`Self::lock`].
    pub(in crate::bridge::render_thread) fn lock_for_loop(
        ctx: &Mutex<Self>,
    ) -> MutexGuard<'_, Self> {
        ctx.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Reuses the current generation's token, replacing only invalidated work.
    pub(super) fn frame_cancellation(&mut self) -> Arc<AtomicBool> {
        if self.dirty || self.frame_cancel.load(Ordering::Acquire) {
            self.frame_cancel.store(true, Ordering::Release);
            self.frame_cancel = Arc::new(AtomicBool::new(false));
        }
        Arc::clone(&self.frame_cancel)
    }
}

/// What changes the loop's work without changing the scene.
#[derive(PartialEq)]
struct Activity {
    target_samples: u32,
    compute: (LiveComputeTarget, LocalComputeTarget),
    preview: LocalPreviewScale,
    switches: u16,
    holds: Holds,
    /// Why the material is refused: it starts and ends a suspension, and the refusal line
    /// shows the reason.
    unresolved: Option<String>,
    /// The identity of the live epoch; zero without one.
    epoch: usize,
    /// The still-view options. A change also starts the accumulation again.
    options: ViewOptions,
}

impl Activity {
    fn capture(ctx: &RenderContext) -> Self {
        let switches = [
            ctx.running,
            ctx.effective_paused(),
            ctx.suspend.tab_visible,
            ctx.switches.denoise_enabled,
            ctx.remote.active,
            ctx.export_active(),
            ctx.remote.display_only,
            // A writer that asks for one display cycle and changes nothing else must wake a
            // loop that rests.
            ctx.redisplay_requested,
            ctx.remote.answered,
        ]
        .into_iter()
        .enumerate()
        .fold(0, |bits, (shift, enabled)| {
            bits | (u16::from(enabled) << shift)
        });
        Self {
            target_samples: ctx.target_samples,
            compute: (ctx.live_compute_target, ctx.local_compute_target),
            preview: ctx.local_preview_scale,
            switches,
            holds: ctx.holds,
            unresolved: ctx.material_unresolved.clone(),
            epoch: ctx
                .live_epoch
                .as_ref()
                .map_or(0, |epoch| Arc::as_ptr(epoch) as usize),
            options: ctx.options,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        bridge::{
            render_thread::context::{
                PlanesOwner, ViewColor, ViewFollows, frame::snapshot_frame_inputs,
            },
            sample_cursor::LiveEpoch,
        },
        settings::model::Backdrop,
    };
    use glam::Vec3;
    use pleochroma::optics::{
        materials::GemMaterial,
        raytracer::{LightingPreset, surface::FacetingMachine},
    };
    use pleochroma_cut_core::material::pattern::{PatternAxis, TemplateId, template};
    use pleochroma_net::scene::effects::EdgeSpec;

    /// A named edit of the context.
    type Edit = (&'static str, fn(&mut RenderContext));

    fn context() -> Arc<Mutex<RenderContext>> {
        Arc::new(Mutex::new(RenderContext::default()))
    }

    /// A free view of the custom material "A".
    fn traced() -> Arc<Mutex<RenderContext>> {
        let a = GemMaterial::new_custom("A", 1.6, 0.013, 0.0, [0.0; 3]);
        Arc::new(Mutex::new(RenderContext {
            follows: ViewFollows {
                material_linked: false,
                ..ViewFollows::default()
            },
            custom_materials: Arc::new(vec![a]),
            material_name: "A".to_owned(),
            ..RenderContext::default()
        }))
    }

    fn picture_edits() -> [Edit; 18] {
        [
            ("exposure", |c| c.exposure = 1.7),
            ("lighting_preset", |c| {
                c.lighting_preset = LightingPreset::Daylight;
            }),
            ("backdrop", |c| c.backdrop = Backdrop::Black),
            ("surface_glare", |c| c.surface_glare = 0.4),
            ("head_shadow_deg", |c| c.head_shadow_deg = 0.0),
            ("tray_reflection", |c| c.tray_reflection = 0.04),
            ("stone_pose", |c| c.stone_pose.tilt_deg = 35.0),
            ("stone_width_mm", |c| c.stone_width_mm = 7.0),
            ("c_axis_override", |c| c.c_axis_override = Some(Vec3::X)),
            ("alpha_axis_override", |c| {
                c.alpha_axis_override = Some(Vec3::X);
            }),
            ("material_name", |c| c.material_name = "Spinel".to_owned()),
            ("material_override", |c| {
                c.material_override = Some(GemMaterial::sapphire());
            }),
            ("view_body_color", |c| {
                c.view_body_color = Some(ViewColor::triple_only([0.2, 0.4, 2.8]));
            }),
            ("facet_surfaces", |c| {
                c.scene_effects.facet_surfaces = vec![5];
            }),
            ("custom material", |c| {
                Arc::make_mut(&mut c.custom_materials)[0].c_axis = Vec3::X;
            }),
            ("adaptive_viewport", |c| c.options.adaptive_viewport = true),
            ("path_cache_viewport", |c| {
                c.options.path_cache_viewport = true;
            }),
            ("instant_lighting", |c| c.options.instant_lighting = true),
        ]
    }

    #[test]
    fn every_edit_of_the_picture_cancels_restarts_and_wakes_without_being_told() {
        for (name, edit) in picture_edits() {
            let ctx = traced();
            let old = snapshot_frame_inputs(&ctx).cancel;
            let wake = Arc::clone(&RenderContext::lock(&ctx).wake);
            let seen = wake.epoch();
            edit(&mut RenderContext::lock(&ctx));
            let next = snapshot_frame_inputs(&ctx);
            assert!(old.load(Ordering::Acquire), "{name}: cancelled");
            assert_ne!(wake.epoch(), seen, "{name}: woken");
            assert!(next.loop_flags.dirty, "{name}: restarted");
            assert!(!Arc::ptr_eq(&old, &next.cancel), "{name}: a new token");
            assert!(!next.cancel.load(Ordering::Acquire), "{name}: it is live");
        }
    }

    #[test]
    fn a_lock_that_only_reads_does_nothing_even_while_a_frame_is_owed() {
        let ctx = context();
        let (wake, cancel) = {
            let held = ctx.lock().unwrap();
            (Arc::clone(&held.wake), Arc::clone(&held.frame_cancel))
        };
        let seen = wake.epoch();
        let _width = RenderContext::lock(&ctx).width;
        assert_eq!(wake.epoch(), seen);
        assert!(!cancel.load(Ordering::Acquire));
        let held = ctx.lock().unwrap();
        assert!(!held.redisplay_requested);
        assert!(held.dirty);
        drop(held);
    }

    /// The coordinator's answer ends the running pass and wakes the loop without a restart.
    #[test]
    fn an_answer_wakes_the_loop_and_ends_its_pass() {
        let ctx = context();
        let first = snapshot_frame_inputs(&ctx).cancel;
        let wake = Arc::clone(&RenderContext::lock(&ctx).wake);
        let seen = wake.epoch();
        RenderContext::lock(&ctx).remote.answered = true;
        assert!(first.load(Ordering::Acquire));
        assert_ne!(wake.epoch(), seen);
        let next = snapshot_frame_inputs(&ctx);
        assert!(!next.loop_flags.dirty);
        assert!(next.activity.remote.answered);
    }

    #[test]
    fn asking_for_the_generation_in_the_same_lock_does_not_hide_the_edit() {
        let ctx = context();
        let old = snapshot_frame_inputs(&ctx).cancel;
        {
            let mut held = RenderContext::lock(&ctx);
            held.exposure = 1.7;
            held.scene_generation();
        }
        assert!(old.load(Ordering::Acquire));
        let next = snapshot_frame_inputs(&ctx);
        assert!(next.loop_flags.dirty);

        RenderContext::lock(&ctx).scene_generation();
        let after = snapshot_frame_inputs(&ctx);
        assert!(Arc::ptr_eq(&next.cancel, &after.cancel));
        assert!(!after.cancel.load(Ordering::Acquire));
        assert!(!after.loop_flags.dirty);
    }

    #[test]
    fn the_frame_snapshot_leaves_its_own_token_alone() {
        let ctx = context();
        snapshot_frame_inputs(&ctx);
        RenderContext::lock(&ctx).yaw += 0.1;
        let a = snapshot_frame_inputs(&ctx);
        let b = snapshot_frame_inputs(&ctx);
        assert!(a.loop_flags.dirty);
        assert!(!b.loop_flags.dirty);
        assert!(!b.loop_flags.redisplay_requested);
        assert!(Arc::ptr_eq(&a.cancel, &b.cancel));
        assert!(!b.cancel.load(Ordering::Acquire));
    }

    #[test]
    fn a_change_beside_the_scene_cancels_and_wakes_without_a_restart() {
        let edits: [Edit; 7] = [
            ("material_unresolved", |c| {
                c.material_unresolved = Some("Unknown.".to_owned());
            }),
            ("paused", |c| c.suspend.paused = true),
            ("target_samples", |c| c.target_samples = 1024),
            ("local_preview_scale", |c| {
                c.local_preview_scale = LocalPreviewScale::Quarter;
            }),
            ("remote.active", |c| c.remote.active = true),
            ("live_epoch", |c| {
                c.live_epoch = Some(Arc::new(LiveEpoch::new(8, 8, 16)));
            }),
            ("running", |c| c.running = false),
        ];
        for (name, edit) in edits {
            let ctx = traced();
            let old = snapshot_frame_inputs(&ctx).cancel;
            let wake = Arc::clone(&RenderContext::lock(&ctx).wake);
            let seen = wake.epoch();
            edit(&mut RenderContext::lock(&ctx));
            let next = snapshot_frame_inputs(&ctx);
            assert!(old.load(Ordering::Acquire), "{name}: cancelled");
            assert_ne!(wake.epoch(), seen, "{name}: woken");
            assert!(!next.loop_flags.dirty, "{name}: no restart");
            assert!(next.loop_flags.redisplay_requested, "{name}: shown again");
        }

        // Bookkeeping the loop does not read.
        let ctx = traced();
        let old = snapshot_frame_inputs(&ctx).cancel;
        let wake = Arc::clone(&RenderContext::lock(&ctx).wake);
        let seen = wake.epoch();
        RenderContext::lock(&ctx).active_placements = vec![(1, 0)];
        let next = snapshot_frame_inputs(&ctx);
        assert!(Arc::ptr_eq(&old, &next.cancel));
        assert!(!old.load(Ordering::Acquire));
        assert_eq!(wake.epoch(), seen);
    }

    /// What the loop reads beside the scene, one edit each.
    fn inputs_beside_the_scene() -> [Edit; 21] {
        [
            ("running", |c| c.running = false),
            ("paused", |c| c.suspend.paused = true),
            ("tab_visible", |c| c.suspend.tab_visible = false),
            ("denoise_enabled", |c| c.switches.denoise_enabled = false),
            ("export_active_count", |c| c.export_active_count = 1),
            ("camera_moving", |c| c.holds.camera_moving = true),
            ("camera_drag_held", |c| c.holds.camera_drag_held = true),
            ("pose.drag_held", |c| c.holds.pose.drag_held = true),
            ("adaptive_viewport", |c| c.options.adaptive_viewport = true),
            ("path_cache_viewport", |c| {
                c.options.path_cache_viewport = true;
            }),
            ("instant_lighting", |c| c.options.instant_lighting = true),
            ("material_unresolved", |c| {
                c.material_unresolved = Some("A".into());
            }),
            ("redisplay_requested", |c| c.redisplay_requested = true),
            ("live_compute_target", |c| {
                c.live_compute_target = LiveComputeTarget::RemoteOnly;
            }),
            ("local_compute_target", |c| {
                c.local_compute_target = LocalComputeTarget::Gpu;
            }),
            ("local_preview_scale", |c| {
                c.local_preview_scale = LocalPreviewScale::Quarter;
            }),
            ("target_samples", |c| c.target_samples = 1024),
            ("remote.active", |c| c.remote.active = true),
            ("remote.display_only", |c| c.remote.display_only = true),
            ("live_epoch", |c| {
                c.live_epoch = Some(Arc::new(LiveEpoch::new(8, 8, 16)));
            }),
            ("another reason", |c| c.material_unresolved = Some("B".into())),
        ]
    }

    /// A change that is not part of the scene moves the wake count, so no idle loop can miss
    /// it; a lock that only reads does not.
    #[test]
    fn every_input_beside_the_scene_wakes_the_loop() {
        for (name, edit) in inputs_beside_the_scene() {
            let ctx = context();
            if name == "another reason" {
                ctx.lock().unwrap().material_unresolved = Some("A".into());
            }
            snapshot_frame_inputs(&ctx);
            let wake = Arc::clone(&ctx.lock().unwrap().wake);
            let seen = wake.epoch();
            edit(&mut RenderContext::lock(&ctx));
            assert_eq!(wake.epoch(), seen + 1, "{name}");
        }

        let ctx = context();
        snapshot_frame_inputs(&ctx);
        let wake = Arc::clone(&ctx.lock().unwrap().wake);
        let seen = wake.epoch();
        let _width = RenderContext::lock(&ctx).width;
        assert_eq!(wake.epoch(), seen, "a read");
    }

    #[test]
    fn choosing_a_machine_restarts_only_a_stone_with_a_finish() {
        let edge = EdgeSpec {
            width: 0.008,
            alpha: 0.12,
            halo_rq_nm: 0.0,
        };
        let machine = FacetingMachine {
            arm_offset_deg: 7.0,
            ..FacetingMachine::DEFAULT
        };
        // (name, an abraded edge, a job's stone, a restart)
        for (name, finish, job, restarts) in [
            ("a finish", true, false, true),
            ("no finish", false, false, false),
            ("a job", true, true, false),
        ] {
            let mut state = RenderContext::default();
            if job {
                state.planes_owner = PlanesOwner::Job { job_id: 1 };
            }
            if finish {
                state.set_design_physics(None, None, None, edge);
            }
            let ctx = Arc::new(Mutex::new(state));
            let old = snapshot_frame_inputs(&ctx).cancel;
            RenderContext::lock(&ctx).set_faceting_machine(machine);
            let next = snapshot_frame_inputs(&ctx);
            assert_eq!(next.loop_flags.dirty, restarts, "{name}");
            assert_eq!(Arc::ptr_eq(&old, &next.cancel), !restarts, "{name}");
        }
    }

    #[test]
    fn a_snapshot_takes_up_what_its_own_question_found() {
        let mut pattern = template(TemplateId::Banded, PatternAxis::TABLE_NORMAL);
        for at in pattern.unsolved_colors() {
            pattern.set_color_bands(at, vec![[520.0, 40.0, 0.3]]);
        }
        let mut state = RenderContext {
            material_name: "Ametrine".to_owned(),
            planes_owner: PlanesOwner::Catalogue { entry_id: 1 },
            ..RenderContext::default()
        };
        state
            .set_view_color_pattern(Some(pattern))
            .expect("a valid pattern");
        let ctx = Arc::new(Mutex::new(state));
        snapshot_frame_inputs(&ctx);
        // The plain lock drops nothing: the snapshot's own question does.
        ctx.lock().unwrap().material_name = "Sapphire".into();
        let first = snapshot_frame_inputs(&ctx);
        assert!(first.loop_flags.dirty);
        assert!(ctx.lock().unwrap().view_color_pattern.is_none());
        let second = snapshot_frame_inputs(&ctx);
        assert!(!second.loop_flags.dirty);
        assert!(Arc::ptr_eq(&first.cancel, &second.cancel));
        assert!(!second.cancel.load(Ordering::Acquire));
    }

    #[test]
    fn unchanged_snapshots_and_reads_keep_the_same_live_token() {
        let ctx = context();
        let first = snapshot_frame_inputs(&ctx).cancel;
        assert!(!first.load(Ordering::Acquire));
        let _width = RenderContext::lock(&ctx).width;
        let next = snapshot_frame_inputs(&ctx).cancel;
        assert!(Arc::ptr_eq(&first, &next));
        assert!(!next.load(Ordering::Acquire));
    }

    #[test]
    fn a_scene_edit_cancels_the_old_token_without_cancelling_its_replacement() {
        let ctx = context();
        let old = snapshot_frame_inputs(&ctx).cancel;
        {
            let mut guard = RenderContext::lock(&ctx);
            guard.material_name = "Rutile".into();
            guard.dirty = true;
        }
        assert!(old.load(Ordering::Acquire));
        let next = snapshot_frame_inputs(&ctx);
        assert!(next.loop_flags.dirty);
        assert!(!Arc::ptr_eq(&old, &next.cancel));
        assert!(!next.cancel.load(Ordering::Acquire));
        assert!(old.load(Ordering::Acquire));
    }

    #[test]
    fn pause_and_resume_cancel_pending_work_without_resetting_accumulation() {
        let ctx = context();
        let running = snapshot_frame_inputs(&ctx).cancel;
        RenderContext::lock(&ctx).suspend.paused = true;
        assert!(running.load(Ordering::Acquire));
        let paused = snapshot_frame_inputs(&ctx);
        assert!(!paused.loop_flags.dirty);
        assert!(paused.loop_flags.redisplay_requested);
        RenderContext::lock(&ctx).suspend.paused = false;
        assert!(paused.cancel.load(Ordering::Acquire));
        let resumed = snapshot_frame_inputs(&ctx);
        assert!(!resumed.loop_flags.dirty);
        assert!(!resumed.cancel.load(Ordering::Acquire));
    }

    #[test]
    fn motion_preview_and_compute_changes_cancel_without_needing_dirty() {
        let ctx = context();
        let moving = snapshot_frame_inputs(&ctx).cancel;
        RenderContext::lock(&ctx).holds.camera_drag_held = true;
        assert!(moving.load(Ordering::Acquire));
        let preview = snapshot_frame_inputs(&ctx).cancel;
        RenderContext::lock(&ctx).local_preview_scale = LocalPreviewScale::Quarter;
        assert!(preview.load(Ordering::Acquire));
        let compute = snapshot_frame_inputs(&ctx).cancel;
        RenderContext::lock(&ctx).local_compute_target = LocalComputeTarget::Gpu;
        assert!(compute.load(Ordering::Acquire));
        let hidden = snapshot_frame_inputs(&ctx).cancel;
        RenderContext::lock(&ctx).suspend.tab_visible = false;
        assert!(hidden.load(Ordering::Acquire));
    }

    #[test]
    fn any_edit_that_cancels_a_pass_asks_for_a_display() {
        let ctx = context();
        snapshot_frame_inputs(&ctx);
        let asked = || ctx.lock().unwrap().redisplay_requested;
        let _width = RenderContext::lock(&ctx).width;
        assert!(!asked());
        RenderContext::lock(&ctx).suspend.paused = true;
        assert!(asked());
        let paused = snapshot_frame_inputs(&ctx);
        assert!(paused.loop_flags.redisplay_requested);
        assert!(!asked());
        RenderContext::lock(&ctx).switches.denoise_enabled = false;
        assert!(asked());
        let toggled = snapshot_frame_inputs(&ctx);
        assert!(toggled.loop_flags.redisplay_requested);
        assert!(!toggled.loop_flags.dirty);
    }

    #[test]
    fn changing_pose_also_marks_old_accumulation_dirty() {
        let ctx = context();
        let first = snapshot_frame_inputs(&ctx).cancel;
        RenderContext::lock(&ctx).yaw += 0.2;
        assert!(first.load(Ordering::Acquire));
        let next = snapshot_frame_inputs(&ctx);
        assert!(next.loop_flags.dirty);
        assert!(!next.cancel.load(Ordering::Acquire));
    }

    #[test]
    fn sample_target_edits_cancel_only_unfinished_work_and_keep_the_scene_identity() {
        let ctx = context();
        let first = snapshot_frame_inputs(&ctx);
        RenderContext::lock(&ctx).target_samples = 1024;
        assert!(first.cancel.load(Ordering::Acquire));
        let raised = snapshot_frame_inputs(&ctx);
        assert!(!raised.loop_flags.dirty);
        assert!(raised.loop_flags.redisplay_requested);
        assert_eq!(raised.scene_generation, first.scene_generation);
        assert_eq!(raised.target_samples, 1024);
        RenderContext::lock(&ctx).target_samples = 8;
        assert!(raised.cancel.load(Ordering::Acquire));
        let lowered = snapshot_frame_inputs(&ctx);
        assert!(!lowered.loop_flags.dirty);
        assert!(lowered.loop_flags.redisplay_requested);
        assert_eq!(lowered.scene_generation, first.scene_generation);
        assert!(!lowered.cancel.load(Ordering::Acquire));
    }

    #[test]
    fn image_roll_invalidates_the_image_without_changing_orbit_or_zoom() {
        let ctx = context();
        let original = snapshot_frame_inputs(&ctx);
        RenderContext::lock(&ctx).camera_roll = std::f32::consts::FRAC_PI_2;
        assert!(original.cancel.load(Ordering::Acquire));
        let rolled = snapshot_frame_inputs(&ctx);
        assert!(rolled.loop_flags.dirty);
        assert_ne!(rolled.scene_generation, original.scene_generation);
        assert_eq!(
            (rolled.yaw, rolled.pitch, rolled.distance),
            (original.yaw, original.pitch, original.distance)
        );
    }

    #[test]
    fn a_pan_invalidates_the_image_without_changing_orbit_zoom_or_roll() {
        let ctx = context();
        let original = snapshot_frame_inputs(&ctx);
        RenderContext::lock(&ctx).camera_pan = [0.4, -0.3];
        assert!(original.cancel.load(Ordering::Acquire));
        let panned = snapshot_frame_inputs(&ctx);
        assert!(panned.loop_flags.dirty);
        assert_ne!(panned.scene_generation, original.scene_generation);
        assert_eq!(panned.camera_pan, [0.4, -0.3]);
        assert_eq!(
            (
                panned.yaw,
                panned.pitch,
                panned.distance,
                panned.camera_roll
            ),
            (
                original.yaw,
                original.pitch,
                original.distance,
                original.camera_roll
            )
        );
    }
}
