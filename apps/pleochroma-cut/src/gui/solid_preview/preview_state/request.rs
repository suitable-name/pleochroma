//! The payloads passed between the UI thread and the plan and render workers.
//!
//! `RedrawRequest`, `PlanJob` and `PlannedFrame` come from `pleochroma_solid::preview`;
//! [`ReplanRequest`] is the UI-thread entry point for a replan.

use super::{picture::{PictureSubject, PictureToken}, types::CameraPose};
use crate::gui::editor::PanelLook;
use pleochroma_solid::preview::view::ReplanBasis;
use std::sync::Arc;

pub use pleochroma_solid::preview::{PlanJob, PlannedFrame, RedrawRequest};

/// A planned job keeps the picture token from the time the editor requested it.
pub struct StampedPlan {
    pub(super) token: PictureToken,
    pub(super) job: PlanJob,
    /// The materials the panel is worked out with; `None` for a plan that builds no panel.
    pub(super) look: Option<PanelLook>,
}

/// A queued drawing request and a displaced plan that still owes its results to the design.
pub(super) struct StampedRequest {
    pub(super) token: PictureToken,
    pub(super) request: RedrawRequest,
    pub(super) filed: Option<QueuedPlan>,
    /// Every request represented here came from the viewport's layout pulse.
    pub(super) resize_only: bool,
    pub(super) sequence: u64,
}

/// The render worker converts this plan's tracer planes after it takes the request.
pub(super) struct QueuedPlan {
    pub(super) token: PictureToken,
    pub(super) frame: Box<PlannedFrame>,
}

impl QueuedPlan {
    /// A provisional Slice tag orders drawing but cannot displace a plan that can be filed.
    fn filing_priority(&self) -> (u64, bool, u64) {
        let generation = self.frame.generation;
        (
            self.token.document,
            crate::gui::editor::frame_updates_mast_cache(generation),
            generation,
        )
    }

    fn newest(earlier: Option<Self>, later: Option<Self>) -> Option<Self> {
        match (earlier, later) {
            (Some(earlier), Some(later))
                if earlier.filing_priority() > later.filing_priority() => Some(earlier),
            (earlier, later) => later.or(earlier),
        }
    }
}

impl StampedRequest {
    pub(super) fn coalesce(queued: Self, newer: Self) -> Self {
        let filed = QueuedPlan::newest(queued.filed, newer.filed);
        let sequence = queued.sequence.max(newer.sequence);
        if queued.token == newer.token {
            return Self {
                token: newer.token,
                request: RedrawRequest::coalesce(queued.request, newer.request),
                filed,
                resize_only: queued.resize_only && newer.resize_only,
                sequence,
            };
        }
        let queued = (queued.token, queued.request, queued.resize_only);
        let newer = (newer.token, newer.request, newer.resize_only);
        let ((token, request, resize_only), (displaced_token, displaced, _)) =
            if queued.0.picture > newer.0.picture { (queued, newer) } else { (newer, queued) };
        let displaced = match displaced {
            RedrawRequest::Planned(frame) if displaced_token.subject == PictureSubject::Design => {
                Some(QueuedPlan { token: displaced_token, frame })
            }
            _ => None,
        };
        Self { token, request, filed: QueuedPlan::newest(filed, displaced), resize_only, sequence }
    }
}

/// [`super::SolidPreviewState::request_replan`]'s payload: bundles everything
/// `live_update::plan_preview_limited` needs.
///
/// `design` is an `Arc` clone: cheap (refcount bump, not a deep clone) and lets
/// the worker thread own its handle without holding the UI thread's
/// `Rc<RefCell<EditorState>>` borrow open across the async round trip.
pub struct ReplanRequest {
    /// Whether this plan draws the design or only files its result.
    pub takes_picture: bool,
    pub design: Arc<pleochroma_cut_core::Design>,
    /// What the plan starts from: the masts of this very design (`Current`, drawn with no
    /// solve), the masts of the design before the edit with the tiers it touched (`Chain`,
    /// which always solves), or nothing (`FullSolve`: `Undo`/`Redo`, a gear remap, a
    /// symmetry/mirror change). A full solve is always safe (just slower), so prefer it over
    /// an under-approximated dirty set.
    pub basis: ReplanBasis,
    pub camera: CameraPose,
    /// The raster size in physical pixels: the viewport's logical size times the window's
    /// scale factor, letterboxed to the render size in a traced view
    /// (`contained_request_size`).
    pub size: (u32, u32),
    /// The tier currently selected in the tier list (`facet_map::OverlayFlags::
    /// selected`), `None` when nothing is selected.
    pub selected_tier: Option<usize>,
    /// The Cut To slider: `Some(k)` draws the stone after the first `k` cutting steps
    /// (`Design::preview_steps`; `0` is the rough), `None` the finished stone.
    pub cut_steps: Option<usize>,
    /// The design's effective refractive index the critical-angle overlay is
    /// computed against.
    pub n_d: f64,
    /// The code of `ViewMode` (0 to 5). An unknown code makes the request do nothing. The two
    /// combined views, 2 and 5, also get the edges layer (see
    /// `super::sink::PreviewFrame::edges_image`).
    pub view_mode: u8,
    /// `gui::editor::state::EditorState::generation`'s value at the moment this
    /// request was submitted (`gui::editor::view::submit_preview_replan`) --
    /// Echoed onto the finished `super::sink::PreviewFrame` unchanged so the sink
    /// can tell a still-current result from one a later edit has superseded.
    pub generation: u64,
    /// `SolidPreviewModel.tint_preform_planes`'s value at request time: the "Tint preform
    /// faces" switch. The faces of the rough that are still on the stone are always drawn;
    /// the switch only colors them.
    pub tint_preform: bool,
    /// `SolidPreviewModel.diagram_enlarged_panel` at request time: `0`/`1`/`2` for
    /// Crown/Pavilion/Profile, anything else (such as the default `-1`) for no enlarged
    /// panel. Kept as a plain `i32`; the worker converts it with
    /// `pleochroma_solid::preview::panel_kind_from_index`.
    pub enlarged_panel: i32,
    /// The materials the panel is worked out with; `None` for a stone that fills no panel.
    pub look: Option<PanelLook>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::gui::solid_preview::preview_state::tests::{CAMERA, box_planes, replan::planned_request};
    use pleochroma_solid::preview::{FacetOverlay, StoneGeometryBuf, ViewMode, ViewSerial, provisional_generation, test_pins::pin_design};

    const DESIGN: PictureToken = PictureToken {
        document: 0,
        picture: 1,
        subject: PictureSubject::Design,
    };
    const LIBRARY: PictureToken = PictureToken {
        document: 0,
        picture: 2,
        subject: PictureSubject::Library { entry_id: 1 },
    };

    fn plan(token: PictureToken, generation: u64) -> StampedRequest {
        StampedRequest {
            token,
            request: planned_request(pin_design(), 0, (16, 16), generation),
            filed: None,
            resize_only: false,
            sequence: 0,
        }
    }

    fn redraw(token: PictureToken, generation: u64, y_half: f32, echo: bool) -> StampedRequest {
        StampedRequest {
            token,
            request: RedrawRequest::Reproject {
                geometry: Arc::new(StoneGeometryBuf::from_halfspaces(&box_planes(y_half))),
                stone_generation: generation,
                camera: CameraPose { yaw: y_half, ..CAMERA },
                size: (16, 16),
                view_mode: ViewMode::Solid,
                gear: None,
                view_serial: ViewSerial::next(),
                overlay: None,
                echo,
            },
            filed: None,
            resize_only: false,
            sequence: 0,
        }
    }

    fn filed_generation(request: &StampedRequest) -> Option<u64> {
        request.filed.as_ref().map(|plan| plan.frame.generation)
    }

    #[test]
    fn two_requests_in_the_slot_keep_the_right_picture() {
        let queued = plan(DESIGN, 7);
        let RedrawRequest::Planned(old) = &queued.request else {
            panic!("the queued plan");
        };
        let echo = redraw(DESIGN, 7, 0.4, true);
        let RedrawRequest::Reproject { camera, .. } = &echo.request else {
            panic!("the camera redraw");
        };
        let camera = *camera;
        let planes = old.planes.clone();
        let same_picture = StampedRequest::coalesce(queued, echo);
        assert!(same_picture.filed.is_none());
        let RedrawRequest::Planned(same_picture) = same_picture.request else {
            panic!("an echo retains the plan");
        };
        assert_eq!(same_picture.planes, planes);
        assert_eq!(same_picture.camera, camera);

        for (earlier, later) in [
            (plan(DESIGN, 7), redraw(LIBRARY, 0, 0.5, false)),
            (redraw(LIBRARY, 0, 0.5, false), plan(DESIGN, 7)),
        ] {
            let kept = StampedRequest::coalesce(earlier, later);
            assert_eq!(kept.token, LIBRARY);
            assert!(matches!(kept.request, RedrawRequest::Reproject { .. }));
            assert_eq!(filed_generation(&kept), Some(7));
        }

        let overlay = StampedRequest {
            token: DESIGN,
            request: RedrawRequest::UpdateFacetOverlay(FacetOverlay {
                hovered: Some(0),
                ..FacetOverlay::default()
            }),
            filed: None,
            resize_only: false,
            sequence: 0,
        };
        for earlier in [redraw(DESIGN, 0, 0.6, false), overlay] {
            let kept = StampedRequest::coalesce(earlier, redraw(LIBRARY, 0, 0.5, false));
            assert_eq!(kept.token, LIBRARY);
            assert!(matches!(kept.request, RedrawRequest::Reproject { overlay: None, .. }));
            assert!(kept.filed.is_none());
        }

        for (first, later, expected) in [(7, 8, 8), (8, 7, 8)] {
            let kept = StampedRequest::coalesce(redraw(LIBRARY, 0, 0.5, false), plan(DESIGN, first));
            let kept = StampedRequest::coalesce(kept, plan(DESIGN, later));
            assert_eq!(kept.token, LIBRARY);
            assert_eq!(filed_generation(&kept), Some(expected));
        }
    }

    #[test]
    fn a_displaced_slice_or_preview_cannot_take_a_committed_plans_filing_slot() {
        let provisional = provisional_generation(1);
        for (first, later) in [(7, provisional), (provisional, 7)] {
            let kept = StampedRequest::coalesce(redraw(LIBRARY, 0, 0.5, false), plan(DESIGN, first));
            let kept = StampedRequest::coalesce(kept, plan(DESIGN, later));
            assert_eq!(filed_generation(&kept), Some(7));
        }
        let preview = PictureToken { subject: PictureSubject::Preview { ticket: 1 }, ..DESIGN };
        let kept = StampedRequest::coalesce(plan(preview, 0), redraw(LIBRARY, 0, 0.5, false));
        assert_eq!(kept.token, LIBRARY);
        assert!(kept.filed.is_none());
    }

    #[test]
    fn a_camera_echo_keeps_a_queued_redraw_of_the_same_generation() {
        let kept = StampedRequest::coalesce(
            redraw(DESIGN, 3, 0.6, false),
            redraw(DESIGN, 3, 0.4, true),
        );
        let RedrawRequest::Reproject { geometry, camera, .. } = kept.request else {
            panic!("the merged redraw");
        };
        assert_eq!(geometry.halfspaces(), box_planes(0.6));
        assert_eq!(camera, CameraPose { yaw: 0.4, ..CAMERA });
    }
}

