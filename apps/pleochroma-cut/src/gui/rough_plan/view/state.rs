//! The view's UI-thread state, and the transitions of it that need no window.
//!
//! The window glue in the parent module and in `interaction` reads what a transition
//! returns and does the rest (Slint properties, requests to the worker threads). That keeps
//! the lifecycle of a result's scene and of a click waiting out its double-click testable
//! on plain data.

use super::{
    axis_gizmo::StoneAxes,
    interaction::Picked,
    mesh_library::PlanStamp,
    pictures::{Picture, Thumbnails},
    render::FrameRequest,
    scan::ScanState,
    scene::{RoughMesh, Scene},
    thumbnails::ThumbnailWorker,
    tip::Tip,
    workers::{BuildRequest, ModelBuild, ScanBuild},
};
use crate::gui::{
    background::Question, latest_worker::LatestWorker, rough_colour::preview::PoseJobs,
};
use pleochroma_cut_core::rough_plan::{DesignPlacement, RoughBase, RoughLayout, RoughModel};
use pleochroma_editor::rough_planner::{
    axis::rows::KnownPlacement,
    view::{
        camera::{ClickAdds, ToolClick},
        renderer::{FrameMeta, Hover, reset_pose},
    },
};
use pleochroma_solid::preview::CameraPose;
use slint::Timer;
use std::{
    collections::BTreeMap,
    sync::Arc,
    time::{Duration, Instant},
};

/// How long after a click that asks for a cut a second click still counts as its double-click.
///
/// This is Slint's own default interval, which its API does not expose. The cut is added when
/// this has passed without one, or at once by the double-click.
pub(super) const DOUBLE_CLICK_INTERVAL: Duration = Duration::from_millis(500);

/// How many built result scenes are kept for selecting a result again.
const KEPT_SCENES: usize = 4;

/// The threads of the view and what the UI thread shares with them.
pub(super) struct Runtime {
    /// Draws frames.
    pub(super) renderer: LatestWorker<FrameRequest>,
    /// Builds the scene of a result.
    pub(super) builder: LatestWorker<BuildRequest>,
    /// Builds the scene of the rough being modelled.
    pub(super) models: LatestWorker<ModelBuild>,
    /// Builds the saved-plan scan report (hull mesh and cavity count) of a hull rough.
    pub(super) scans: LatestWorker<ScanBuild>,
    /// Draws the result thumbnails.
    pub(super) thumbnails: ThumbnailWorker,
}

/// What selecting a result asks the window to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SelectStep {
    /// Nothing: its scene is being built already.
    Idle,
    /// Its scene is on screen: only redraw it.
    Redraw,
    /// A scene built earlier was put on screen: redraw it.
    ShowKept,
    /// The scene has to be built.
    Build,
}

/// What a scene that is being built is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) enum BuildKind {
    /// A layout that was selected or changed.
    #[default]
    Layout,
    /// The layout whose stone is turned by hand: one build for each move.
    Turn,
}

/// The scene of a layout kept for selecting it again.
pub(super) struct KeptScene {
    /// The layout's place in the list.
    pub(super) result: usize,
    /// What the scene was drawn from.
    pub(super) picture: Picture,
    /// The scene.
    pub(super) scene: Arc<Scene>,
    /// The axis lines through its stones.
    pub(super) axes: Option<Arc<StoneAxes>>,
}

/// The scene of the rough, kept with the model it was drawn for.
pub(super) struct ModelPicture {
    /// The model the scene shows.
    pub(super) model: RoughModel,
    /// The scene.
    pub(super) scene: Arc<Scene>,
}

/// What the view does after the shape worker stored the mesh of a model.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum ModelStep {
    /// Its scene is there: put it on screen.
    ShowKept,
    /// Its scene is there, but a layout is selected.
    Stay,
    /// Its scene has to be built.
    Build,
}

/// What moves the view right now; frames are drawn at half size while any of it is on.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Motion {
    /// The pointer button is held on the image (an orbit drag).
    pub(super) dragging: bool,
    /// Wheel ticks arrived and the quiet time has not passed yet.
    pub(super) wheeling: bool,
    /// The image area was resized and the quiet time has not passed yet.
    pub(super) resizing: bool,
}

/// The view's UI-thread state.
pub(in crate::gui::rough_plan) struct ViewState {
    /// The camera.
    pub(super) pose: CameraPose,
    /// When the state was made, the origin of the click timer's clock.
    pub(super) started: Instant,
    /// The image area in logical pixels, `(0, 0)` until it is laid out.
    pub(super) view_size: (f32, f32),
    /// Physical pixels per logical pixel.
    pub(super) scale_factor: f32,
    /// A drag, wheel ticks or a resize under way.
    pub(super) motion: Motion,
    /// Where the pointer last was over the image, `None` when it is outside.
    pub(super) pointer: Option<(f32, f32)>,
    /// What the pointer is over is looked up again when the next frame is on screen (the
    /// picture under it changed).
    pub(super) rehover: bool,
    /// The press under way, or the last one, landed on a handle: the click that follows
    /// belongs to it.
    pub(super) press_on_handle: bool,
    /// The last click a tool used: the second click and the double-click of its gesture
    /// belong to the tool too.
    pub(super) tool_click: ToolClick,
    /// What the pointer is over.
    pub(super) hover: Hover,
    /// The scene of the rough as last built, with the model it shows.
    pub(super) model_scene: Option<ModelPicture>,
    /// The model of the last refresh, only to tell whether the cutter edited the rough since.
    pub(super) last_model: Option<RoughModel>,
    /// Ticket of the newest model scene build request.
    pub(super) model_ticket: u64,
    /// The ticket and model of the model scene being built, if any; `model_scene` is still the
    /// previous one until it arrives.
    pub(super) model_pending: Option<(u64, RoughModel)>,
    /// The scene shown (the model scene or a fit scene), if any.
    pub(super) scene: Option<Arc<Scene>>,
    /// The axis lines of the stones of the shown scene, `None` for the rough.
    pub(super) scene_axes: Option<Arc<StoneAxes>>,
    /// Generation of the newest render request.
    pub(super) generation: u64,
    /// Generation of the frame on screen.
    pub(super) applied: u64,
    /// What the frame on screen was drawn for: its camera, its image area and its pick buffer.
    /// Set together with the pixels, so picking and the overlays follow the picture and not
    /// the newest camera.
    pub(super) shown: Option<FrameMeta>,
    /// Ticket of the newest scene build request.
    pub(super) build_ticket: u64,
    /// The result the shown or building fit scene is for.
    pub(super) fit_result: Option<usize>,
    /// What the shown or building fit scene is drawn from.
    pub(super) fit_picture: Option<Picture>,
    /// A fit scene is being built; the scene on screen is still the previous one.
    pub(super) building: bool,
    /// Scenes with an older ticket are no longer wanted.
    pub(super) wanted_from: u64,
    /// Ticket of the newest scene that was taken.
    pub(super) taken_ticket: u64,
    /// What the scene being built is for.
    pub(super) build_kind: BuildKind,
    /// The thumbnails of the shown list.
    pub(super) thumbnails: Thumbnails,
    /// The plan whose results are shown; its epoch changes with every new result list.
    pub(super) plan: PlanStamp,
    /// The rough of the shown plan, whose world mesh the scenes and thumbnails share.
    pub(super) rough_mesh: Option<Arc<RoughMesh>>,
    /// The last built result scenes, oldest first.
    pub(super) kept_scenes: Vec<KeptScene>,
    /// Where the designs of the shown list sit, by the entry id the layouts use, as far as the
    /// scene thread has read them. `None`: the design is gone, unreadable or has no usable width.
    pub(super) placements: BTreeMap<i64, Option<DesignPlacement>>,
    /// The stone orientation of the rough color is being scored on its thread.
    pub(in crate::gui::rough_plan) pose_jobs: PoseJobs,
    /// Number of the newest hand-off of a stone to the editor (its worker's answer must match).
    pub(in crate::gui::rough_plan) handoff_seq: u64,
    /// The reads of the rough color of the shown plan; only the newest one is used.
    pub(in crate::gui::rough_plan) color_question: Question,
    /// The tip the window's tooltip shows, as last written.
    pub(super) shown_tip: Option<Tip>,
    /// The clicks waiting out the double-click interval.
    pub(super) adds: ClickAdds<Picked>,
    /// Fires when the double-click interval after a click has passed.
    pub(super) add_timer: Timer,
    /// Fires when the wheel has been quiet.
    pub(super) wheel_timer: Timer,
    /// Fires when the image area has stopped changing size.
    pub(super) resize_timer: Timer,
    /// The threads, once the window exists.
    pub(super) runtime: Option<Runtime>,
    /// The scan the rough was imported from: its report and what the view draws for it.
    pub(super) scan: ScanState,
}

impl Default for ViewState {
    fn default() -> Self {
        Self {
            pose: reset_pose(1.5),
            started: Instant::now(),
            view_size: (0.0, 0.0),
            scale_factor: 1.0,
            motion: Motion::default(),
            pointer: None,
            rehover: false,
            press_on_handle: false,
            tool_click: ToolClick::default(),
            hover: Hover::None,
            model_scene: None,
            last_model: None,
            model_ticket: 0,
            model_pending: None,
            scene: None,
            scene_axes: None,
            generation: 0,
            applied: 0,
            shown: None,
            build_ticket: 0,
            fit_result: None,
            fit_picture: None,
            building: false,
            wanted_from: 0,
            taken_ticket: 0,
            build_kind: BuildKind::default(),
            thumbnails: Thumbnails::default(),
            plan: PlanStamp::default(),
            rough_mesh: None,
            kept_scenes: Vec::new(),
            placements: BTreeMap::new(),
            pose_jobs: PoseJobs::default(),
            handoff_seq: 0,
            color_question: Question::default(),
            shown_tip: None,
            adds: ClickAdds::default(),
            add_timer: Timer::default(),
            wheel_timer: Timer::default(),
            resize_timer: Timer::default(),
            runtime: None,
            scan: ScanState::default(),
        }
    }
}

impl ViewState {
    /// The view's clock now, in milliseconds since the state was made, as the click rules
    /// take it.
    #[must_use]
    pub(super) fn now_ms(&self) -> f64 {
        self.started.elapsed().as_secs_f64() * 1000.0
    }

    /// The scan file that would be read again for the rough `base`, if one is remembered.
    #[must_use]
    pub(in crate::gui::rough_plan) fn scan_path(
        &self,
        base: &RoughBase,
    ) -> Option<std::path::PathBuf> {
        self.scan.file(base)
    }

    /// Whether the view is being moved, so frames are drawn at half size: a drag, wheel
    /// ticks that keep coming, or a window resize.
    #[must_use]
    pub(super) const fn interactive(&self) -> bool {
        self.motion.dragging || self.motion.wheeling || self.motion.resizing
    }

    /// The camera of the picture on screen, which is what the pointer points at and what the
    /// overlays are drawn for; the newest camera until the first frame arrives.
    #[must_use]
    pub(super) fn display_pose(&self) -> CameraPose {
        self.shown.as_ref().map_or(self.pose, |shown| shown.pose)
    }

    /// A finished frame of `generation` arrives with what it was drawn for. Returns whether it is
    /// newer than the one on screen and was taken; an older frame is dropped whole, so the
    /// pick buffer and camera of the picture on screen never change without it.
    pub(super) fn accept_frame(&mut self, generation: u64, meta: FrameMeta) -> bool {
        if generation <= self.applied {
            return false;
        }
        self.applied = generation;
        self.shown = Some(meta);
        true
    }

    /// Whether `generation` is the newest frame asked for.
    #[must_use]
    pub(super) const fn is_newest_frame(&self, generation: u64) -> bool {
        self.generation == generation
    }

    /// Whether the stones of the shown result scene can be picked.
    ///
    /// While a new result is being built the scene on screen is the previous one, and its
    /// stones belong to another result.
    #[must_use]
    pub(super) const fn fit_pickable(&self) -> bool {
        !self.building
    }

    /// Makes `scene` the one shown, with the axis lines of its stones. The only writer of both.
    pub(super) fn put_on_screen(
        &mut self,
        scene: Option<Arc<Scene>>,
        axes: Option<Arc<StoneAxes>>,
    ) {
        self.scene = scene;
        self.scene_axes = axes;
    }

    /// Keeps a built scene, dropping the one of the same result and the oldest beyond
    /// [`KEPT_SCENES`].
    fn keep_scene(&mut self, kept: KeptScene) {
        self.kept_scenes.retain(|held| held.result != kept.result);
        self.kept_scenes.push(kept);
        if self.kept_scenes.len() > KEPT_SCENES {
            self.kept_scenes.remove(0);
        }
    }

    /// Result `result` was selected, to be drawn from `picture`. A scene of that picture that
    /// is on screen or kept from before is used; otherwise the caller has to build it (see
    /// [`Self::begin_build`]).
    pub(super) fn select(&mut self, result: usize, picture: &Picture) -> SelectStep {
        if self.fit_result == Some(result) && self.fit_picture.as_ref() == Some(picture) {
            return if self.building {
                SelectStep::Idle
            } else {
                SelectStep::Redraw
            };
        }
        let kept = self
            .kept_scenes
            .iter()
            .find(|held| held.result == result && held.picture == *picture)
            .map(|held| (Arc::clone(&held.scene), held.axes.clone()));
        let Some((scene, axes)) = kept else {
            return SelectStep::Build;
        };
        self.fit_result = Some(result);
        self.fit_picture = Some(picture.clone());
        // A build of another result that is still running must not land on this one.
        self.retire_builds();
        self.put_on_screen(Some(scene), axes);
        SelectStep::ShowKept
    }

    /// Nothing under way is wanted any more.
    const fn retire_builds(&mut self) {
        self.wanted_from = self.build_ticket + 1;
        self.building = false;
        self.build_kind = BuildKind::Layout;
    }

    /// Starts the build of the scene of `result` from `picture`: returns the ticket its answer
    /// must carry.
    pub(super) fn begin_build(&mut self, result: usize, picture: Picture) -> u64 {
        self.retire_builds();
        self.build_ticket += 1;
        self.fit_result = Some(result);
        self.fit_picture = Some(picture);
        self.building = true;
        self.build_ticket
    }

    /// Starts the build of the scene of `result` after a move that turned its stone by hand:
    /// returns the ticket. The builds of the same turn stay wanted, so the picture follows
    /// however long one takes.
    pub(super) fn begin_turn_build(&mut self, result: usize, picture: Picture) -> u64 {
        let other_build = self.building && matches!(self.build_kind, BuildKind::Layout);
        if self.fit_result != Some(result) || other_build {
            self.retire_builds();
        }
        self.build_ticket += 1;
        self.fit_result = Some(result);
        self.fit_picture = Some(picture);
        self.building = true;
        self.build_kind = BuildKind::Turn;
        self.build_ticket
    }

    /// The scene answering build `ticket` arrived. Returns whether it is wanted, newer than the
    /// one taken before and was taken; only the newest one ends the wait and is kept.
    pub(super) fn finish_build(
        &mut self,
        ticket: u64,
        scene: Arc<Scene>,
        axes: Option<Arc<StoneAxes>>,
    ) -> bool {
        if ticket < self.wanted_from || ticket <= self.taken_ticket {
            return false;
        }
        self.taken_ticket = ticket;
        if ticket == self.build_ticket {
            if let (Some(result), Some(picture)) = (self.fit_result, self.fit_picture.clone()) {
                self.keep_scene(KeptScene {
                    result,
                    picture,
                    scene: Arc::clone(&scene),
                    axes: axes.clone(),
                });
            }
            self.building = false;
            self.build_kind = BuildKind::Layout;
        }
        self.put_on_screen(Some(scene), axes);
        true
    }

    /// The picture of a layout is being drawn anew, which the window tells. The rebuilds of a
    /// turn are not told: the picture follows the hand.
    #[must_use]
    pub(super) const fn busy(&self) -> bool {
        self.building && matches!(self.build_kind, BuildKind::Layout)
    }

    /// What to do after the mesh of `model` was stored: a scene of an equal model counts only
    /// with a mesh.
    #[must_use]
    pub(super) fn model_step(
        &self,
        model: &RoughModel,
        has_mesh: bool,
        layout_selected: bool,
    ) -> ModelStep {
        if !has_mesh || self.model_scene_of(model).is_none() {
            ModelStep::Build
        } else if layout_selected {
            ModelStep::Stay
        } else {
            ModelStep::ShowKept
        }
    }

    /// The kept model scene, only for a model equal to `model`.
    #[must_use]
    pub(super) fn model_scene_of(&self, model: &RoughModel) -> Option<Arc<Scene>> {
        self.model_scene
            .as_ref()
            .filter(|kept| kept.model == *model)
            .map(|kept| Arc::clone(&kept.scene))
    }

    /// Starts the build of the model scene of `model`: returns the ticket its answer must
    /// carry, `None` when the build of an equal model is under way.
    pub(super) fn begin_model_build(&mut self, model: &RoughModel) -> Option<u64> {
        if self
            .model_pending
            .as_ref()
            .is_some_and(|(_, pending)| pending == model)
        {
            return None;
        }
        self.model_ticket += 1;
        self.model_pending = Some((self.model_ticket, model.clone()));
        Some(self.model_ticket)
    }

    /// The rough is `model` again and needs no build: a build of another model that is under
    /// way is retired, so that its answer does not replace the scene.
    pub(super) fn retire_other_model_build(&mut self, model: &RoughModel) {
        if self
            .model_pending
            .as_ref()
            .is_some_and(|(_, pending)| pending != model)
        {
            self.model_ticket += 1;
            self.model_pending = None;
        }
    }

    /// The model scene of build `ticket` arrived. Returns whether it is the newest build and
    /// was taken; an older answer is dropped.
    pub(super) fn finish_model_build(&mut self, ticket: u64, scene: Arc<Scene>) -> bool {
        if self.model_ticket != ticket {
            return false;
        }
        let Some((_, model)) = self.model_pending.take() else {
            return false;
        };
        self.model_scene = Some(ModelPicture { model, scene });
        true
    }

    /// Whether a model scene is being built.
    #[cfg(any(test, feature = "ui-harness"))]
    #[must_use]
    pub(super) const fn model_building(&self) -> bool {
        self.model_pending.is_some()
    }

    /// The model scene build of `ticket` failed: there is no picture of the rough being edited,
    /// so the kept one is dropped and nothing is waited for. Returns whether `ticket` was the
    /// newest build.
    pub(super) fn fail_model_build(&mut self, ticket: u64) -> bool {
        if self.model_ticket != ticket {
            return false;
        }
        self.model_pending = None;
        self.model_scene = None;
        true
    }

    /// The model has no mesh: there is no model scene, and a build under way is retired.
    pub(super) fn drop_model_scene(&mut self) {
        self.model_scene = None;
        self.model_ticket += 1;
        self.model_pending = None;
    }

    /// The model view is wanted: a build under way is retired. Returns the model scene.
    pub(super) fn show_model(&mut self) -> Option<Arc<Scene>> {
        self.fit_result = None;
        self.fit_picture = None;
        self.retire_builds();
        self.model_scene
            .as_ref()
            .map(|kept| Arc::clone(&kept.scene))
    }

    /// The build or the drawing of a result failed: nothing is being built any more and
    /// a late answer is dropped, so selecting the result again tries again.
    pub(super) fn fail_build(&mut self) {
        self.retire_builds();
        self.fit_result = None;
        self.fit_picture = None;
    }

    /// The scene build of `ticket` failed: [`Self::fail_build`] when it is still the newest
    /// build, and `true`; a failure of an older build changes nothing.
    pub(super) fn fail_build_of(&mut self, ticket: u64) -> bool {
        if self.build_ticket != ticket || ticket < self.wanted_from {
            return false;
        }
        self.fail_build();
        true
    }

    /// A new list of results, whose layouts use `designs` different designs, replaces the shown
    /// one: what was built for the old list is forgotten.
    pub(super) fn results_replaced(&mut self, designs: usize) {
        self.retire_builds();
        self.kept_scenes.clear();
        self.fit_result = None;
        self.fit_picture = None;
        self.thumbnails.clear();
        self.plan = PlanStamp {
            epoch: self.plan.epoch + 1,
            designs,
        };
        self.placements.clear();
    }

    /// Takes in where designs sit, as the scene thread found it for the list `epoch`. Whether a
    /// row can change by it: an entry is new or differs from what was kept. An answer for another
    /// list changes nothing.
    pub(super) fn take_placements(
        &mut self,
        epoch: u64,
        found: BTreeMap<i64, Option<DesignPlacement>>,
    ) -> bool {
        if epoch != self.plan.epoch {
            return false;
        }
        let mut changed = false;
        for (entry_id, placement) in found {
            changed |= self.placements.insert(entry_id, placement) != Some(placement);
        }
        changed
    }

    /// The scene of `layout` could not be built: each of its designs that is not known yet counts
    /// as unreadable. Whether there was one.
    pub(super) fn give_up_placements(&mut self, layout: &RoughLayout) -> bool {
        let mut changed = false;
        for stone in &layout.stones {
            self.placements.entry(stone.entry_id).or_insert_with(|| {
                changed = true;
                None
            });
        }
        changed
    }

    /// What a stone row says of design `entry_id` (the id the layout uses).
    #[must_use]
    pub(in crate::gui::rough_plan) fn known_placement(&self, entry_id: i64) -> KnownPlacement {
        match self.placements.get(&entry_id) {
            Some(Some(placement)) => KnownPlacement::At(*placement),
            Some(None) => KnownPlacement::Unreadable,
            None => KnownPlacement::Reading,
        }
    }
}

#[cfg(test)]
mod picture_tests;
#[cfg(test)]
mod stamp_tests;
#[cfg(test)]
mod turn_tests;

#[cfg(test)]
mod tests;
