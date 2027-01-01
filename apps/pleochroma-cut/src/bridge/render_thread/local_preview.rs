//! Disposable previews before independent final-quality accumulation.
//!
//! Each stationary scene starts with a quarter-resolution, one-sample bootstrap.
//! Camera movement uses the configured drag scale. Only a completed preview handed
//! to display allows the same scene to begin final accumulation; sample-target edits
//! keep that scene identity and continue its final samples. Remote epochs always
//! retain their configured dimensions and sample ranges.

use crate::settings::model::{LiveComputeTarget, LocalPreviewScale};

/// Preview radiance is disposable and never belongs to the final sample epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RenderPhase {
    Bootstrap,
    Moving,
    Final,
}

impl RenderPhase {
    pub(super) const fn is_preview(self) -> bool {
        !matches!(self, Self::Final)
    }
}

/// What a new scene does when the previous phase was `Final`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AfterFinal {
    /// Begin with the quarter-resolution bootstrap as usual.
    Restart,
    /// Go straight to the final phase (the final picture is computed from at once).
    Keep,
}

impl AfterFinal {
    /// `Keep` when `keep` is set.
    pub(super) const fn from_keep(keep: bool) -> Self {
        if keep { Self::Keep } else { Self::Restart }
    }
}

/// One cheap image per scene, followed by an independent final accumulation.
/// A target-only edit has the same generation and cannot restart this bootstrap.
#[derive(Default)]
pub(super) struct PreviewState {
    generation: Option<u64>,
    published: bool,
    previous_phase: Option<RenderPhase>,
}

impl PreviewState {
    /// The phase of this frame, and whether the scene or the phase is another one than
    /// before. A new scene begins with the quarter-resolution bootstrap, unless `after_final`
    /// is `Keep` and the phase before it was final: then the final picture is computed at once
    /// (an instant re-light of a stored pose, `reshade_view`).
    pub(super) fn select_keeping(
        &mut self,
        generation: u64,
        moving: bool,
        remote_active: bool,
        target: LiveComputeTarget,
        display_ready: bool,
        after_final: AfterFinal,
    ) -> (RenderPhase, bool) {
        let generation_changed = self.generation != Some(generation);
        if generation_changed {
            self.generation = Some(generation);
            self.published =
                after_final == AfterFinal::Keep && self.previous_phase == Some(RenderPhase::Final);
        }
        // A live epoch keeps its configured dimensions and sample ranges, so it forces the
        // final phase. A drag releases the epoch and is previewed under every target: forcing
        // Remote Only to the final phase while moving would restart a full-quality frame on
        // every pose change, and none would finish before the button is released. A settled
        // Remote Only view goes straight to the final phase, which the remote epoch takes over.
        let phase = if remote_active {
            RenderPhase::Final
        } else if moving {
            RenderPhase::Moving
        } else if matches!(target, LiveComputeTarget::RemoteOnly)
            || (self.published
                && (display_ready || self.previous_phase == Some(RenderPhase::Final)))
        {
            RenderPhase::Final
        } else {
            RenderPhase::Bootstrap
        };
        // A new scene or a phase change is reported as `changed`.
        let changed = generation_changed
            || self
                .previous_phase
                .is_some_and(|previous| previous != phase);
        self.previous_phase = Some(phase);
        (phase, changed)
    }

    /// Called only after a complete, uncancelled preview was handed to display.
    pub(super) const fn published(&mut self) {
        self.published = true;
    }
}

/// Whether a display cycle may run the denoiser. The first-hit guides (depth, normal,
/// facet id, path signature) are written only by local passes, so a cycle before any
/// local pass of the current accumulation -- a live epoch whose remote lane claimed
/// every sample index -- would filter against the reset (all-miss) guides. It shows the
/// plain tone-mapped average until a local pass has produced guides.
pub(super) const fn denoise_this_cycle(
    enabled: bool,
    phase: RenderPhase,
    local_samples: u32,
) -> bool {
    enabled && !phase.is_preview() && local_samples > 0
}

/// Decides whether a held mouse button counts as camera movement.
///
/// A plain press enters no motion: it would switch to [`RenderPhase::Moving`] and
/// back on release, and each switch resets the accumulation, so a click on the
/// viewport would throw away a converged image. A held drag therefore counts as
/// moving once the scene (pose or light) has changed since the press.
#[derive(Default)]
pub(super) struct DragGesture {
    press_generation: Option<u64>,
    moved: bool,
}

impl DragGesture {
    /// `handoff_moving` is the orchestrator's settled-motion flag
    /// (`RenderContext::holds.camera_moving`); `drag_held` the raw button state.
    pub(super) fn moving(
        &mut self,
        handoff_moving: bool,
        drag_held: bool,
        generation: u64,
    ) -> bool {
        if !drag_held {
            *self = Self::default();
            return handoff_moving;
        }
        let press = *self.press_generation.get_or_insert(generation);
        self.moved |= generation != press;
        handoff_moving || self.moved
    }
}

pub(super) fn phase_dimensions(
    width: u32,
    height: u32,
    scale: LocalPreviewScale,
    phase: RenderPhase,
) -> (u32, u32) {
    match phase {
        // `Off` opts out of drag scaling; a new stationary scene still gets a
        // bounded bootstrap before paying for the requested final resolution.
        RenderPhase::Bootstrap => {
            effective_dimensions(width, height, LocalPreviewScale::Quarter, true)
        }
        RenderPhase::Moving => effective_dimensions(width, height, scale, true),
        RenderPhase::Final => (width, height),
    }
}

/// Resolves the `width x height` the render loop should trace THIS frame, from the
/// configured `width x height`, the [`LocalPreviewScale`] choice, and whether the
/// camera is currently `moving`.
///
/// Returns `(width, height)` unchanged whenever `scale` is [`LocalPreviewScale::Off`]
/// or `moving` is `false`. Only `moving && scale != Off` reduces the dimensions,
/// floored at `1x1` so a tiny configured resolution never resolves to a zero-area
/// frame -- same floor `PreviewScale::resolve` applies for the remote `PREVIEW` case.
#[must_use]
pub fn effective_dimensions(
    width: u32,
    height: u32,
    scale: LocalPreviewScale,
    moving: bool,
) -> (u32, u32) {
    if !moving {
        return (width, height);
    }
    let divisor = scale.divisor();
    if divisor <= 1 {
        return (width, height);
    }
    ((width / divisor).max(1), (height / divisor).max(1))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The selection of a scene that asks for nothing special after a final picture.
    fn select(
        state: &mut PreviewState,
        generation: u64,
        (moving, remote_active): (bool, bool),
        target: LiveComputeTarget,
        display_ready: bool,
    ) -> (RenderPhase, bool) {
        state.select_keeping(
            generation,
            moving,
            remote_active,
            target,
            display_ready,
            AfterFinal::Restart,
        )
    }

    fn local_phase(
        state: &mut PreviewState,
        generation: u64,
        display_ready: bool,
    ) -> (RenderPhase, bool) {
        select(
            state,
            generation,
            (false, false),
            LiveComputeTarget::LocalOnly,
            display_ready,
        )
    }

    #[test]
    fn bootstrap_finishes_display_before_final_and_never_restarts_for_a_target_edit() {
        let mut state = PreviewState::default();
        assert_eq!(
            local_phase(&mut state, 7, true),
            (RenderPhase::Bootstrap, true)
        );
        state.published();
        assert_eq!(
            local_phase(&mut state, 7, false),
            (RenderPhase::Bootstrap, false)
        );
        assert_eq!(local_phase(&mut state, 7, true), (RenderPhase::Final, true));
        assert_eq!(
            local_phase(&mut state, 7, false),
            (RenderPhase::Final, false)
        );
        // Raising/lowering the sample target keeps the same scene generation.
        assert_eq!(
            local_phase(&mut state, 7, true),
            (RenderPhase::Final, false)
        );
        assert_eq!(
            local_phase(&mut state, 8, true),
            (RenderPhase::Bootstrap, true)
        );
    }

    #[test]
    fn cancellation_retries_bootstrap_and_remote_ownership_never_claims_preview_samples() {
        let mut state = PreviewState::default();
        local_phase(&mut state, 1, true);
        // An interrupted pass never calls published(), including pause/resume.
        assert_eq!(
            local_phase(&mut state, 1, true),
            (RenderPhase::Bootstrap, false)
        );
        assert_eq!(
            select(&mut state, 1, (false, true), LiveComputeTarget::Both, true),
            (RenderPhase::Final, true),
        );
        let target = LiveComputeTarget::RemoteOnly;
        assert_eq!(
            select(&mut state, 2, (false, false), target, true),
            (RenderPhase::Final, true),
        );
    }

    /// Remote Only previews a drag like every other target. Only a live epoch forces the final
    /// phase while moving; a settled Remote Only view goes straight to the final phase.
    #[test]
    fn remote_only_previews_a_drag_and_only_a_live_epoch_forces_final() {
        let mut state = PreviewState::default();
        let target = LiveComputeTarget::RemoteOnly;
        assert_eq!(
            select(&mut state, 4, (true, false), target, true).0,
            RenderPhase::Moving
        );
        assert_eq!(
            select(&mut state, 4, (true, true), target, true).0,
            RenderPhase::Final
        );
        assert_eq!(
            select(&mut state, 4, (false, false), target, true).0,
            RenderPhase::Final
        );
    }

    #[test]
    fn moving_preview_settles_once() {
        let mut state = PreviewState::default();
        let target = LiveComputeTarget::LocalOnly;
        assert_eq!(
            select(&mut state, 3, (true, false), target, true).0,
            RenderPhase::Moving,
        );
        state.published();
        assert_eq!(local_phase(&mut state, 3, true), (RenderPhase::Final, true));
        assert_eq!(
            phase_dimensions(1280, 720, LocalPreviewScale::Off, RenderPhase::Bootstrap),
            (320, 180)
        );
    }

    #[test]
    fn denoising_waits_for_guides_from_a_local_pass() {
        assert!(denoise_this_cycle(true, RenderPhase::Final, 1));
        assert!(
            !denoise_this_cycle(true, RenderPhase::Final, 0),
            "remote-only samples have no local guides"
        );
        assert!(!denoise_this_cycle(true, RenderPhase::Moving, 8));
        assert!(!denoise_this_cycle(true, RenderPhase::Bootstrap, 8));
        assert!(!denoise_this_cycle(false, RenderPhase::Final, 8));
    }

    /// A click (press and release without moving) must keep the converged Final image:
    /// no phase change, so no accumulation reset.
    #[test]
    fn a_plain_press_does_not_leave_final_or_reset_the_accumulation() {
        let mut state = PreviewState::default();
        let mut drag = DragGesture::default();
        local_phase(&mut state, 5, true);
        state.published();
        assert_eq!(local_phase(&mut state, 5, true), (RenderPhase::Final, true));
        for held in [false, true, true, false] {
            let moving = drag.moving(false, held, 5);
            assert!(!moving, "held={held}");
            let target = LiveComputeTarget::LocalOnly;
            let (phase, changed) = select(&mut state, 5, (moving, false), target, true);
            assert_eq!((phase, changed), (RenderPhase::Final, false), "held={held}");
        }
    }

    /// Once the pose changes under the held button the drag is real motion, and it
    /// stays so for the rest of the press even while the pointer rests.
    #[test]
    fn a_held_drag_counts_as_moving_once_the_scene_changed_since_the_press() {
        let mut drag = DragGesture::default();
        assert!(!drag.moving(false, true, 9));
        assert!(drag.moving(false, true, 10));
        assert!(drag.moving(false, true, 10), "latched until release");
        assert!(!drag.moving(false, false, 10));
        // The next press starts from its own generation.
        assert!(!drag.moving(false, true, 10));
        // The orchestrator's own motion flag always wins.
        assert!(drag.moving(true, false, 10));
    }

    #[test]
    fn off_never_reduces_regardless_of_movement() {
        assert_eq!(
            effective_dimensions(1920, 1080, LocalPreviewScale::Off, true),
            (1920, 1080)
        );
        assert_eq!(
            effective_dimensions(1920, 1080, LocalPreviewScale::Off, false),
            (1920, 1080)
        );
    }

    #[test]
    fn settled_always_returns_the_full_configured_resolution() {
        for scale in [
            LocalPreviewScale::Off,
            LocalPreviewScale::Half,
            LocalPreviewScale::Quarter,
        ] {
            assert_eq!(
                effective_dimensions(1280, 720, scale, false),
                (1280, 720),
                "scale={scale:?}"
            );
        }
    }

    #[test]
    fn half_scale_halves_only_while_moving() {
        assert_eq!(
            effective_dimensions(1280, 720, LocalPreviewScale::Half, true),
            (640, 360)
        );
        assert_eq!(
            effective_dimensions(1280, 720, LocalPreviewScale::Half, false),
            (1280, 720)
        );
    }

    #[test]
    fn quarter_scale_quarters_only_while_moving() {
        assert_eq!(
            effective_dimensions(1280, 720, LocalPreviewScale::Quarter, true),
            (320, 180)
        );
        assert_eq!(
            effective_dimensions(1280, 720, LocalPreviewScale::Quarter, false),
            (1280, 720)
        );
    }

    /// A tiny configured resolution must never resolve to a zero-area preview frame.
    #[test]
    fn tiny_configured_dimensions_floor_at_one_by_one_while_moving() {
        assert_eq!(
            effective_dimensions(2, 2, LocalPreviewScale::Quarter, true),
            (1, 1)
        );
        assert_eq!(
            effective_dimensions(1, 1, LocalPreviewScale::Half, true),
            (1, 1)
        );
    }

    /// Non-power-of-two configured dimensions must floor-divide, not panic or round up.
    #[test]
    fn odd_configured_dimensions_floor_divide() {
        assert_eq!(
            effective_dimensions(801, 601, LocalPreviewScale::Half, true),
            (400, 300)
        );
    }

    #[test]
    fn a_light_change_after_a_final_picture_skips_the_bootstrap_only_when_asked() {
        let select_after = |state: &mut PreviewState, generation, keep| {
            state.select_keeping(
                generation,
                false,
                false,
                LiveComputeTarget::LocalOnly,
                true,
                AfterFinal::from_keep(keep),
            )
        };
        let mut state = PreviewState::default();
        assert_eq!(select_after(&mut state, 1, false).0, RenderPhase::Bootstrap);
        state.published();
        assert_eq!(select_after(&mut state, 1, false).0, RenderPhase::Final);

        // Without the request, a new scene starts over with the bootstrap.
        assert_eq!(select_after(&mut state, 2, false).0, RenderPhase::Bootstrap);
        state.published();
        assert_eq!(select_after(&mut state, 2, false).0, RenderPhase::Final);

        // With it, the new scene is final at once, and the phase boundary is reported.
        let (phase, changed) = select_after(&mut state, 3, true);
        assert_eq!(phase, RenderPhase::Final);
        assert!(changed, "a new scene is a reset either way");

        // Never from a view that was not final.
        let mut fresh = PreviewState::default();
        assert_eq!(select_after(&mut fresh, 1, true).0, RenderPhase::Bootstrap);
    }
}
