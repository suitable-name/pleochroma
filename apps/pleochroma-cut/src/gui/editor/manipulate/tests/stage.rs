//! The manipulation tools on a window of their own, over a real frame and without a window
//! system, for the unit tests of this folder and of its sibling modules.

use super::super::{Shared, setup_manipulate_callbacks};
use crate::{
    EditorModel, MainWindow, ManipulateModel, SolidPreviewModel, ViewportModel,
    bridge::render_thread::RenderContext,
    gui::{
        editor::{state::EditorState, view::submit_preview_replan},
        solid_preview::{
            facet_selection,
            preview_state::{
                LastSolved, PreviewFrame, PreviewSink, SolidPickState, SolidPreviewState,
            },
        },
    },
};
use pleochroma::geometry::{meet_solver::MeetConstraint, plane::GpuFacetPlane};
use pleochroma_cut_core::{ConstraintTier, Design, History, PreformSpec, ScheduleMeta};
use pleochroma_editor::EditorSession;
use slint::ComponentHandle as _;
use std::{
    cell::{Cell, RefCell},
    collections::BTreeSet,
    rc::Rc,
    sync::{Arc, Mutex, PoisonError, mpsc},
    time::Duration,
};

/// A sink that hands every frame to the test.
struct FrameSink(Mutex<mpsc::Sender<PreviewFrame>>);

impl PreviewSink for FrameSink {
    fn apply(&self, frame: PreviewFrame) {
        // A closed receiver means the test is over.
        let _closed = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .send(frame);
    }
}

/// The manipulation tools on a window of their own, over a real frame of the standard round
/// brilliant. Build it inside `pleochroma_cut_ui_units::on_ui_thread`.
pub(in crate::gui::editor::manipulate) struct Stage {
    pub ui: MainWindow,
    pub ctx: Shared,
    frames: mpsc::Receiver<PreviewFrame>,
    planes_of: Cell<Option<u64>>,
}

impl Stage {
    /// [`brilliant`] in `material`, its first frame landed, nothing selected.
    pub fn new(material: &str) -> Self {
        Self::of(brilliant(), material)
    }

    /// The same for another design.
    pub fn of(mut design: Design, material: &str) -> Self {
        design.material.name = Some(material.to_owned());
        let session = EditorSession::with_history(design, History::new());
        let ui = MainWindow::new().expect("the window is built");
        ui.global::<SolidPreviewModel>().set_viewport_width(640.0);
        ui.global::<SolidPreviewModel>().set_viewport_height(480.0);
        // The picture is the editor's own design.
        ui.global::<ViewportModel>().set_view_owner(1);
        let (sender, frames) = mpsc::channel();
        let picking = SolidPickState {
            pick: Arc::default(),
            hover_text: Arc::default(),
            facet_owners: Arc::default(),
            geometry: Arc::default(),
        };
        let ctx = Shared {
            state: Rc::new(RefCell::new(EditorState::fresh_from_session(session))),
            render_ctx: Arc::new(Mutex::new(RenderContext {
                width: 640,
                height: 480,
                yaw: 0.5,
                pitch: 0.4,
                distance: 2.4,
                material_name: material.to_owned(),
                ..RenderContext::default()
            })),
            preview_state: SolidPreviewState::new(Arc::new(FrameSink(Mutex::new(sender)))),
            solid_last_solved: Arc::default(),
            geometry: Arc::clone(&picking.geometry),
            pick: Arc::clone(&picking.pick),
            facet_owners: Arc::clone(&picking.facet_owners),
        };
        setup_manipulate_callbacks(
            &ui,
            &ctx.state,
            &ctx.render_ctx,
            &ctx.preview_state,
            &ctx.solid_last_solved,
            &picking,
        );
        let stage = Self {
            ui,
            ctx,
            frames,
            planes_of: Cell::new(None),
        };
        stage.replan();
        stage.land();
        stage
    }

    /// Asks for a planned frame of the design as it is now.
    pub fn replan(&self) {
        let state = self.ctx.state.borrow();
        submit_preview_replan(
            &self.ui,
            &self.ctx.render_ctx,
            &self.ctx.preview_state,
            &self.ctx.solid_last_solved,
            &state,
            BTreeSet::new(),
            true,
        );
    }

    /// Waits for the next planned frame of the design's current generation, puts it on screen
    /// as the sink does and calls `on_frame_landed`.
    pub fn land(&self) {
        let generation = self.ctx.state.borrow().current_generation();
        let frame = loop {
            // Only a broken test waits this long.
            let frame = self
                .frames
                .recv_timeout(Duration::from_secs(20))
                .expect("a planned frame arrives");
            if frame.planned && frame.generation == generation {
                break frame;
            }
        };
        // The sink keeps the planes' allocation while the planes are equal.
        if self.planes_of.get() != Some(generation) {
            let planes: Vec<GpuFacetPlane> = frame
                .planes
                .iter()
                .map(|&(normal, offset)| {
                    GpuFacetPlane::try_new(normal, -offset).expect("a valid plane")
                })
                .collect();
            self.ctx
                .render_ctx
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .active_planes = Arc::new(planes);
            self.planes_of.set(Some(generation));
        }
        *self
            .ctx
            .geometry
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = frame.geometry;
        *self
            .ctx
            .pick
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = Some(frame.pick);
        *self
            .ctx
            .facet_owners
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = frame.facet_owners;
        if let Some(masts) = frame.solved {
            let design = Arc::new(self.ctx.state.borrow().design.clone());
            *self
                .ctx
                .solid_last_solved
                .lock()
                .unwrap_or_else(PoisonError::into_inner) =
                Some(LastSolved::for_design(generation, masts, design));
        }
        facet_selection::note_drawn_numbering(frame.numbering);
        facet_selection::note_drawn_held_over(frame.freshness.held_over);
        super::super::on_frame_landed(&self.ui, generation, frame.planned);
    }

    /// Selects row `tier` and asks for a frame of it.
    pub fn select(&self, tier: i32) {
        self.ui
            .global::<EditorModel>()
            .set_selected_tier_index(tier);
        self.replan();
    }

    /// Opens `design` in place of the open one, as New, Open and Load do, and lands its first
    /// frame.
    pub fn open_another(&self, design: Design) {
        let next =
            EditorState::fresh_from_session(EditorSession::with_history(design, History::new()));
        self.ctx.state.borrow_mut().replace_wholesale(next);
        self.replan();
        self.land();
    }

    /// Where the handles are anchored.
    pub fn anchor(&self) -> (f32, f32) {
        let model = self.ui.global::<ManipulateModel>();
        (model.get_anchor_x(), model.get_anchor_y())
    }

    /// The angle handle's tip and the point `travel` logical pixels further along the handle.
    pub fn angle_pull(&self, travel: f32) -> ((f32, f32), (f32, f32)) {
        let model = self.ui.global::<ManipulateModel>();
        let tip = (model.get_angle_tip_x(), model.get_angle_tip_y());
        let anchor = self.anchor();
        let (dx, dy) = (tip.0 - anchor.0, tip.1 - anchor.1);
        let step = travel / dx.hypot(dy).max(1.0);
        (tip, (dx.mul_add(step, tip.0), dy.mul_add(step, tip.1)))
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // The handles captured by `setup_manipulate_callbacks` are held per window.
        crate::gui::window_local::release_all();
    }
}

/// The standard round brilliant, every tier pinned to its depth.
pub(in crate::gui::editor::manipulate) fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

/// [`brilliant`] with tier 6 (Lower Girdle) cut to a meet, so it can take a pick.
pub(in crate::gui::editor::manipulate) fn brilliant_to_pick() -> Design {
    let mut design = brilliant();
    design.tiers[6].constraint =
        MeetConstraint::MeetNamed(vec!["Pavilion Main".into(), "Girdle".into()]);
    design
}

#[test]
fn the_design_to_pick_has_its_lower_girdle_cut_to_a_meet() {
    let design = brilliant_to_pick();
    assert_eq!(design.tiers[6].name, "Lower Girdle");
    assert!(matches!(
        design.tiers[6].constraint,
        MeetConstraint::MeetNamed(_)
    ));
}
