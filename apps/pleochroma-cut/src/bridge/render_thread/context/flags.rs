//! The independent on/off switches of `RenderContext`, grouped by what they mean.
//!
//! A group is a plain `Copy` struct with public fields, so a reader or writer names the group and
//! the switch (`ctx.suspend.paused`, `ctx.remote.active`). The groups carry no logic, except the
//! two questions of [`Holds`] ([`Holds::pose_held`], [`Holds::view_held`]): every
//! invariant that ties switches together (`running` is never a pause, `redisplay_requested` is
//! read and cleared with `dirty`, the three switches of `remote` are released together)
//! stays on `RenderContext` and in `snapshot_frame_inputs`. The render loop's own snapshot
//! (`FrameInputs`) reuses the groups it copies unchanged.

/// What suspends the live render on its own or by the cutter: [`Self::paused`] and
/// [`Self::tab_visible`]. `RenderContext::running` is NOT one of them: it ends the loop for good.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Suspension {
    /// User-initiated pause/stop control, independent of `tab_visible`: both suspend
    /// rendering when off, but switching tabs must never clear an explicit pause, and
    /// pausing must never look like a tab-visibility change.
    pub paused: bool,
    /// Automatic suspend when the rendered image isn't visible anywhere: combines the
    /// UI's `active_tab`, the picture's view mode, whether a running action holds the
    /// render and the open Retarget dialog -- see `gui::render::render_visibility`, the single
    /// place that computes this flag. Not user-facing on its own.
    pub tab_visible: bool,
}

impl Default for Suspension {
    /// Not paused, and visible.
    fn default() -> Self {
        Self {
            paused: false,
            tab_visible: true,
        }
    }
}

/// The remote-rendering state of the live view: [`Self::active`], [`Self::display_only`] and
/// [`Self::answered`]. All three are released together by `RenderContext::clear_remote_state`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RemoteFlags {
    /// Set by the remote-rendering orchestrator while a settled epoch's remote work
    /// owns (part of) the displayed image. Distinct from `suspend.paused`: driven by the
    /// handoff state machine, not the user, and never observable as a user pause.
    ///
    /// What `true` does depends on `live_compute_target`: for
    /// `LiveComputeTarget::RemoteOnly` it suspends local tracing once [`Self::answered`] (see
    /// `SuspensionFlags`); for `LiveComputeTarget::Both` local keeps tracing,
    /// claiming its per-frame ranges from `RenderContext::live_epoch`, and the
    /// display folds the epoch's remote contribution into the shown image (see
    /// `should_combine_remote`).
    ///
    /// Stays `true` past a completed remote contribution: the settled image keeps
    /// combining. Cleared only through `RenderContext::release_remote` (every discard path:
    /// drag, failure in `RemoteOnly`, a compute-target change) or the render loop's own
    /// `resolve_remote_ownership` release on a non-drag scene change.
    pub active: bool,
    /// Final-picture live transfer: the current epoch's remote request asks for finished,
    /// denoised display frames (`TransferMode::DisplayOnly`) instead of float deltas.
    /// 8-bit frames cannot be merged with local samples, so while this holds a `Both`
    /// epoch behaves exactly like `RemoteOnly` (see `RenderContext::effective_live_target`).
    /// Set by the orchestrator's `start_remote_render` in the same locked mutation as
    /// `active`/`live_epoch`, cleared with them by `RenderContext::clear_remote_state`.
    pub display_only: bool,
    /// The coordinator has taken the request of this epoch. Until then a Remote Only view keeps
    /// tracing here.
    pub answered: bool,
}

/// What holds the stone: a Stone Pose slider, or the pose drag in the picture.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoseHolds {
    /// Whether a slider of the Lighting tab's Stone Pose group is held. Not a scene field:
    /// `scene_identity` ignores it.
    pub slider_held: bool,
    /// Whether the pose drag of the Design viewport is held. Not a scene field:
    /// `scene_identity` ignores it.
    pub drag_held: bool,
}

/// What the camera and the pose are doing: [`Self::pose`], [`Self::camera_moving`] and
/// [`Self::camera_drag_held`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Holds {
    /// The holds of the stone, one per gesture: the Stone Shadow starts no new build while
    /// one of them is on, and for 250 ms after it is released (see [`Self::pose_held`]).
    pub pose: PoseHolds,
    /// Whether the camera is CURRENTLY moving -- mirrors
    /// `HandoffState::Previewing`, written once per poll tick from the same
    /// `HandoffMachine` that drives the remote handoff, so there's one definition of
    /// "settled" app-wide. Meant to be mutually exclusive with `remote.active`;
    /// `resolve_remote_ownership` releases `remote.active` on the same camera-drag
    /// `ctx.dirty = true` write that will make this go `true` on the next poll tick.
    /// The render loop still ANDs this with `!remote.active` before applying
    /// `local_preview_scale` as a belt-and-suspenders guard.
    pub camera_moving: bool,
    /// Whether a mouse button is currently held for an orbit, pan or light drag (the pose drag
    /// has its own flag in [`Self::pose`]) in either
    /// viewport -- written by `ViewportModel.camera_drag_begin`/`camera_drag_end`
    /// (`gui::render::camera_lighting::setup_camera_drag_callbacks`), cleared by
    /// `gui::render::render_visibility::recompute_tab_visible` on every tab/view switch.
    /// Read through [`Self::view_held`]: the remote orchestrator's poll tick refuses to settle
    /// (leave `HandoffState::Previewing`, so `camera_moving` and the reduced preview
    /// resolution persist, and no remote handoff is dispatched) while a gesture holds the view
    /// -- see `poll::POSE_SETTLE_DEBOUNCE`. The render loop counts a held drag as camera motion
    /// only once the scene changed under it (a plain press keeps the converged image). Not a
    /// scene field: `scene_identity` ignores it.
    pub camera_drag_held: bool,
}

impl Holds {
    /// Whether the stone is being posed: the Stone Shadow waits.
    #[must_use]
    pub const fn pose_held(self) -> bool {
        self.pose.slider_held || self.pose.drag_held
    }

    /// Whether a gesture holds the view: the remote hand-off waits and the preview stays small.
    #[must_use]
    pub const fn view_held(self) -> bool {
        self.camera_drag_held || self.pose_held()
    }
}

/// The still-view options of the viewport: [`Self::adaptive_viewport`],
/// [`Self::path_cache_viewport`] and [`Self::instant_lighting`]. Each is off by default, and a
/// change starts the accumulation again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ViewOptions {
    /// "Adaptive Sampling in the Viewport": while the view is still, clean tiles stop
    /// receiving samples (see `render_thread::adaptive_view`).
    pub adaptive_viewport: bool,
    /// "Speed Up Still Views With a Path Cache": once a still view has refined for
    /// `render_thread::viewport_cache::VIEWPORT_CACHE_AFTER_SPP` samples, its stone is shaded
    /// from an in-memory path cache (see `render_thread::viewport_cache`).
    pub path_cache_viewport: bool,
    /// "Instant Lighting Changes in the Ray-Traced View": a still Ray-Traced view keeps the
    /// stone's light paths in memory (see `render_thread::reshade_view`), and a lighting or
    /// exposure change re-lights them at once instead of tracing again.
    pub instant_lighting: bool,
}

/// Independent switches of the picture: the stone shadow, the frosted girdle and the denoiser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PictureSwitches {
    /// Whether the stone casts its spectral shadow and colored light onto the backdrop paper
    /// (`AppSettings::stone_shadow`). An analytic light with a lit backdrop under a preset
    /// `LightingPreset::tray_options_apply` accepts; any other lighting, an HDR map included,
    /// declines it with a note. Scene identity includes
    /// it, so a change restarts accumulation (local and remote); the map itself is built in the
    /// background (`tray_shadow_worker`). In a frame snapshot: whether this accumulation requests
    /// the shadow, still subject to the lighting declining it.
    pub stone_shadow: bool,
    /// Bruted (frosted) girdle finish toggle: `true` renders the identified girdle
    /// band as `FacetFinish::Frosted` instead of `Polished` -- see
    /// `GirdleFinishCache`. `false` (default) is the all-polished path.
    pub girdle_frosted: bool,
    /// Whether the A-Trous denoiser is applied to the tone-mapped output -- see
    /// `AppSettings::denoise_enabled`. `true` by default. Independent of
    /// `remote.active`: this is about WHETHER to denoise, not which backend produced
    /// the samples.
    pub denoise_enabled: bool,
}

impl Default for PictureSwitches {
    /// No stone shadow, a polished girdle, the denoiser on.
    fn default() -> Self {
        Self {
            stone_shadow: false,
            girdle_frosted: false,
            denoise_enabled: true,
        }
    }
}

/// What the viewport follows: [`Self::material_linked`] and [`Self::hdr_follows_camera`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ViewFollows {
    /// Mirror of `ViewportModel.viewport_material_linked` (the view follows the design's
    /// material), kept by `gui::render::render_body_color` so the render pipeline can tell a
    /// design-driven view from a free one. `true` (following the design) is the default.
    pub material_linked: bool,
    /// Whether the HDR map turns with the camera: the map's yaw then gets the camera yaw
    /// added, so the map stays fixed relative to the view and the stone orbits under it.
    pub hdr_follows_camera: bool,
}

impl Default for ViewFollows {
    /// Following the design's material; the HDR map stays put.
    fn default() -> Self {
        Self {
            material_linked: true,
            hdr_follows_camera: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Holds, PoseHolds};

    #[test]
    fn each_gesture_answers_the_two_questions() {
        let slider = PoseHolds {
            slider_held: true,
            drag_held: false,
        };
        let drag = PoseHolds {
            slider_held: false,
            drag_held: true,
        };
        let both = PoseHolds {
            slider_held: true,
            drag_held: true,
        };
        let none = Holds::default();
        let rows = [
            ("nothing", none, (false, false)),
            ("slider", Holds { pose: slider, ..none }, (true, true)),
            ("pose drag", Holds { pose: drag, ..none }, (true, true)),
            (
                "camera drag",
                Holds {
                    camera_drag_held: true,
                    ..none
                },
                (false, true),
            ),
            (
                "camera moving",
                Holds {
                    camera_moving: true,
                    ..none
                },
                (false, false),
            ),
            (
                "all four",
                Holds {
                    pose: both,
                    camera_moving: true,
                    camera_drag_held: true,
                },
                (true, true),
            ),
        ];
        for (name, holds, expected) in rows {
            assert_eq!((holds.pose_held(), holds.view_held()), expected, "{name}");
        }
    }
}
