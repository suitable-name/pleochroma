//! What the tick reaches outside its own state: the window and the start of a connection.
//!
//! [`TickUi`] is implemented by `MainWindow`; unit tests give the tick a recorder.

use super::{
    display_frame::{DisplayJob, submit_decode},
    redraw::{RedrawJob, submit_redraw},
    settle::SceneQuestion,
    state::{Orchestrator, lock},
};
use crate::{
    MainWindow, RemoteWorkerModel, ViewportModel,
    bridge::{
        pixel_buffer::Pixels,
        remote::remote_render::{self, Down, RemoteConnectionHandle},
        render_thread::{
            RenderContext,
            progress::{self, Stage},
        },
    },
    gui::{latest_worker::Refused, messages::MessageKind, show_toast},
    settings::{LiveComputeTarget, RemoteEndpoint, WorkerSettings},
};
use slint::{ComponentHandle, Weak};
use std::sync::{Arc, Mutex};

/// A decoded picture of the remote on its way to the viewport.
pub(super) struct RemotePicture {
    /// The scene generation the frame was produced for.
    pub(super) generation: u64,
    /// The finished pixels, shared with whoever keeps the picture.
    pub(super) pixels: Pixels,
}

/// What serves the live view now, read under the context lock.
#[derive(Clone, Copy)]
pub(super) struct LiveState {
    /// The scene generation.
    pub(super) generation: u64,
    /// Why the live view rests, if it does.
    pub(super) suspension: Option<&'static str>,
    /// Whether the viewport's tab is visible.
    pub(super) visible: bool,
    /// Whether there is a stone to draw.
    pub(super) has_geometry: bool,
    /// The compute target the cutter chose.
    pub(super) configured: LiveComputeTarget,
    /// The compute target that serves the live view.
    pub(super) effective: LiveComputeTarget,
    /// Why the coordinator is of no use now, if it is.
    pub(super) down: Option<Down>,
}

/// What the tick reaches outside its own state. Tests give it a recorder.
pub(super) trait TickUi {
    /// For work that comes back to the window thread later.
    fn handle(&self) -> Weak<MainWindow>;
    /// Shows a message to the cutter.
    fn message(&self, text: &str, kind: MessageKind);
    /// The configured remote changed.
    fn endpoint_changed(&self, endpoint: Option<&RemoteEndpoint>);
    /// Says which backend served the current image, `None` for this computer.
    fn served_by(&self, label: Option<&str>);
    /// Publishes what serves the live view.
    fn live_state(&self, state: &LiveState);
    /// Publishes the progress of the live picture.
    fn progress(&self, stage: &Stage, generation: u64, completed: u32, target: u32);
    /// Shows a remote picture, unless a newer frame is on screen.
    fn picture(&self, ctx: &Mutex<RenderContext>, picture: RemotePicture);
    /// Has `job` draw the epoch's picture off the window thread.
    fn draw(&self, tick: Tick<'_>, job: RedrawJob) -> Result<(), Refused<RedrawJob>>;
    /// Has `job` decode a finished picture off the window thread.
    fn decode(&self, tick: Tick<'_>, job: DisplayJob) -> Result<(), Refused<DisplayJob>>;
    /// Starts the persistent connection to `worker`, wanted while `is_current` says so.
    fn connect(
        &self,
        worker: WorkerSettings,
        is_current: Box<dyn Fn() -> bool + Send + Sync>,
    ) -> std::io::Result<RemoteConnectionHandle>;
    /// Has the scene of `question` read off the window thread; its answer comes back through
    /// `settle::land_scene`.
    fn read_scene(
        &self,
        tick: Tick<'_>,
        question: SceneQuestion,
    ) -> Result<(), Refused<SceneQuestion>>;
}

/// The window, the render context and the orchestrator one step of the tick works on.
#[derive(Clone, Copy)]
pub(super) struct Tick<'a> {
    /// The window, or a test's recorder.
    pub(super) ui: &'a dyn TickUi,
    /// The shared render context.
    pub(super) render_ctx: &'a Arc<Mutex<RenderContext>>,
    /// The orchestrator's own state.
    pub(super) state: &'a Arc<Mutex<Orchestrator>>,
}

impl TickUi for MainWindow {
    fn handle(&self) -> Weak<MainWindow> {
        self.as_weak()
    }

    fn message(&self, text: &str, kind: MessageKind) {
        show_toast(self, text, kind);
    }

    fn endpoint_changed(&self, endpoint: Option<&RemoteEndpoint>) {
        crate::gui::remote::refresh_remote_ui(self, endpoint);
    }

    fn served_by(&self, label: Option<&str>) {
        let model = self.global::<RemoteWorkerModel>();
        if model.get_served_by_remote() != label.is_some() {
            model.set_served_by_remote(label.is_some());
        }
        if let Some(label) = label
            && model.get_served_by_worker_name().as_str() != label
        {
            model.set_served_by_worker_name(label.into());
        }
    }

    fn live_state(&self, state: &LiveState) {
        // What serves the live view now, beside what is configured (Render tab, Compute card).
        let settings = self.global::<crate::SettingsModel>();
        settings.set_live_compute_effective_index(crate::gui::remote::live_compute_target_index(
            state.effective,
        ));
        settings.set_live_compute_effective_note(
            crate::gui::remote::live_compute_effective_note(
                state.configured,
                state.effective,
                state.down,
            )
            .into(),
        );
        progress::sync_availability(
            self,
            state.generation,
            state.suspension,
            state.visible,
            state.has_geometry,
        );
    }

    fn progress(&self, stage: &Stage, generation: u64, completed: u32, target: u32) {
        progress::update_progress(self, stage, generation, completed, target);
    }

    /// A picture is shown even when the scene has moved on: during a drag the newest picture is
    /// usually of an earlier scene, and dropping it would freeze the view. Only a picture of an
    /// older scene than the one on screen is dropped.
    fn picture(&self, ctx: &Mutex<RenderContext>, picture: RemotePicture) {
        let RemotePicture { generation, pixels } = picture;
        if !crate::gui::solid_sink::note_traced_frame(self, ctx, generation) {
            return;
        }
        let (width, height) = (pixels.width(), pixels.height());
        crate::bridge::optical_overlay::displayed(self, ctx, generation, width, height);
        crate::gui::render::backdrop_color::push_backdrop(
            self,
            bytemuck::cast_slice(pixels.as_slice()),
            width,
            height,
        );
        self.global::<ViewportModel>()
            .set_render_image(crate::bridge::pixel_buffer::rgba_image(pixels));
        self.global::<ViewportModel>().set_has_render(true);
    }

    fn draw(&self, tick: Tick<'_>, job: RedrawJob) -> Result<(), Refused<RedrawJob>> {
        submit_redraw(tick.state, job)
    }

    fn decode(&self, tick: Tick<'_>, job: DisplayJob) -> Result<(), Refused<DisplayJob>> {
        submit_decode(tick.state, job)
    }

    fn connect(
        &self,
        worker: WorkerSettings,
        is_current: Box<dyn Fn() -> bool + Send + Sync>,
    ) -> std::io::Result<RemoteConnectionHandle> {
        remote_render::spawn_remote_connection(worker, is_current)
    }

    fn read_scene(
        &self,
        tick: Tick<'_>,
        question: SceneQuestion,
    ) -> Result<(), Refused<SceneQuestion>> {
        let replaced = lock(tick.state).scene_worker.submit(question)?;
        // Dropped after the lock: an old question holds the state.
        drop(replaced);
        Ok(())
    }
}
