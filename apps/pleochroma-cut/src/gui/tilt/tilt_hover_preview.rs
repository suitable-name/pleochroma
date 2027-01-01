//! Bounded latest-pose worker. Each beauty image and diagnostic map share one finished scene.
use crate::{
    MainWindow, TiltModel,
    bridge::{
        StopCheck,
        export_thread::{SceneSnapshot, batch::render_batch_with_threads},
        optical_overlay::export,
        preview_render::PoseRenderError,
        render_thread::RenderContext,
        solve_note::SOLVE_NOTE,
    },
    gui::{
        editor::{FinishedStoneJob, Withheld},
        latest_worker::{LatestWorker, Turn},
        thread_start::refusal_sentence,
    },
};
use glam::Vec3;
use pleochroma::{
    cast::f64_to_f32,
    color::metrics::{
        OPTICAL_MODEL_VERSION, OpticalImageRequest, PROFILE_AZIMUTHS_DEG, evaluate_optical_image,
    },
    geometry::tool::StoneGeometry,
    optics::raytracer::{Camera, CameraError, DEFAULT_FOV_DEG, FrameSolveReport},
    renderer::{
        engine::EngineSpec,
        optical_overlay::{OpticalPresentation, composite_optical, optical_rgba},
        tonemap::tonemap_to_rgba,
    },
};
use slint::ComponentHandle;
use std::{
    rc::Rc,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};
/// The camera pose `(yaw, pitch)` that shows the stone tilted by `tilt_deg` about the
/// sweep axis `axis_index`: one meridian through table-up, `pitch = 90 - tilt` on the
/// axis's own azimuth. A negative tilt carries the camera on over the pole (pitch past
/// 90 degrees), which puts the eye where the measured curve's opposite azimuth puts it,
/// and `Camera::new` keeps the image basis continuous through the pole -- so a sweep
/// across table-up is one fluid motion. Jumping to the opposite azimuth at `pitch = 90 - |tilt|`
/// would turn the picture 180 degrees at table-up instead. The image-independent metrics see the
/// same eye.
pub(in crate::gui) fn camera_pose_for_axis_tilt(axis_index: usize, tilt_deg: f64) -> (f32, f32) {
    let azimuth_deg = f64::from(PROFILE_AZIMUTHS_DEG.get(axis_index).copied().unwrap_or(0.0));
    let pitch_deg = 90.0 - tilt_deg;
    // f32 is the camera/GPU precision; angles are small radians.
    (
        f64_to_f32(azimuth_deg.to_radians()),
        f64_to_f32(pitch_deg.to_radians()),
    )
}

/// `f32` convenience wrapper around [`camera_pose_for_axis_tilt`] for this module's own
/// mouse-pixel-driven hover preview, which never needs more than `f32` precision.
fn camera_pose_for_hover(axis_index: usize, tilt_deg: f32) -> (f32, f32) {
    camera_pose_for_axis_tilt(axis_index, f64::from(tilt_deg))
}

struct Request {
    serial: u64,
    generation: u64,
    axis: usize,
    tilt: f32,
    finished: Option<FinishedStoneJob>,
    diagnostics: Option<OpticalPresentation>,
    inspect: bool,
}
/// What the worker hands to the window.
enum Delivery {
    /// The preview of request `serial`, traced for the scene of `generation`.
    Picture {
        serial: u64,
        generation: u64,
        edge: u32,
        rgba: Vec<u8>,
        status: String,
    },
    /// Request `serial` has no preview; `message` says why.
    Unavailable { serial: u64, message: String },
    /// Request `serial` was not drawn because the scene moved on.
    SceneMoved { serial: u64 },
}

/// What the window does with a delivery.
#[derive(Debug, PartialEq, Eq)]
enum Landed {
    /// Writes it into the window.
    Show,
    /// Asks for the same pose again.
    AskAgain,
    /// Forgets it.
    Drop,
}

/// What the window does with `delivery` when `latest` is the newest request and `scene` the
/// scene now.
const fn landed(delivery: &Delivery, latest: u64, scene: u64) -> Landed {
    let (Delivery::Picture { serial, .. }
    | Delivery::Unavailable { serial, .. }
    | Delivery::SceneMoved { serial }) = delivery;
    if *serial != latest {
        return Landed::Drop;
    }
    let moved = match delivery {
        Delivery::SceneMoved { .. } => true,
        Delivery::Picture { generation, .. } => *generation != scene,
        Delivery::Unavailable { .. } => false,
    };
    if moved { Landed::AskAgain } else { Landed::Show }
}

/// What the window thread and the worker share of the hover pictures.
#[derive(Clone)]
struct HoverShared {
    ctx: Arc<Mutex<RenderContext>>,
    /// The number of the newest request; a cancel raises it too.
    latest: Arc<AtomicU64>,
    /// The scene number of the picture on screen; `None` while there is none.
    shown: Arc<Mutex<Option<u64>>>,
}

impl HoverShared {
    fn new(ctx: &Arc<Mutex<RenderContext>>) -> Self {
        Self {
            ctx: Arc::clone(ctx),
            latest: Arc::default(),
            shown: Arc::default(),
        }
    }

    fn shown(&self) -> Option<u64> {
        *self.shown.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn set_shown(&self, scene: Option<u64>) {
        *self.shown.lock().unwrap_or_else(PoisonError::into_inner) = scene;
    }

    /// Takes `delivery` on the window thread: shows it, asks again or drops it.
    fn land(&self, ui: &MainWindow, delivery: Delivery) {
        let latest = self.latest.load(Ordering::Acquire);
        let scene = RenderContext::lock(&self.ctx).scene_generation();
        match landed(&delivery, latest, scene) {
            Landed::Show => {
                if let Delivery::Picture { generation, .. } = &delivery
                    && ui.global::<TiltModel>().get_dialog_open()
                {
                    self.set_shown(Some(*generation));
                }
                show(ui, delivery);
            }
            Landed::AskAgain => ask_again(ui),
            Landed::Drop => {}
        }
    }
}

/// What the dialog says about the hover picture after an event.
#[derive(Debug, Clone, PartialEq, Eq)]
struct HoverState {
    ready: bool,
    pending: bool,
    status: String,
}

impl HoverState {
    /// After a request: `refused` is why no picture will come.
    fn asked(refused: Option<String>) -> Self {
        refused.map_or_else(
            || Self {
                ready: false,
                pending: true,
                status: "Updating".to_owned(),
            },
            |why| Self {
                ready: false,
                pending: false,
                status: why,
            },
        )
    }

    /// After a delivery; `None` for `SceneMoved`, which only asks again.
    fn delivered(delivery: &Delivery) -> Option<Self> {
        match delivery {
            Delivery::Picture { status, .. } => Some(Self {
                ready: true,
                pending: false,
                status: status.clone(),
            }),
            Delivery::Unavailable { message, .. } => Some(Self {
                ready: false,
                pending: false,
                status: format!("Unavailable: {message}"),
            }),
            Delivery::SceneMoved { .. } => None,
        }
    }

    /// Nothing is asked for and nothing is shown.
    const fn ended() -> Self {
        Self {
            ready: false,
            pending: false,
            status: String::new(),
        }
    }

    /// Writes the three properties.
    fn write(self, model: &TiltModel<'_>) {
        model.set_hover_ready(self.ready);
        model.set_hover_pending(self.pending);
        model.set_hover_status(self.status.into());
    }
}

/// Asks for the picture of the pose the model holds, while the dialog is open.
fn ask_again(ui: &MainWindow) {
    let m = ui.global::<TiltModel>();
    if m.get_dialog_open() {
        m.invoke_request_tilt_hover_preview(m.get_hover_axis(), m.get_hover_tilt());
    }
}

/// Hands `delivery` to the window thread.
fn publish(weak: &slint::Weak<MainWindow>, shared: &HoverShared, delivery: Delivery) {
    let shared = shared.clone();
    let _ = weak.upgrade_in_event_loop(move |ui| shared.land(&ui, delivery));
}

/// Writes a current `delivery` into the window's model; a picture only while the dialog is open.
fn show(ui: &MainWindow, delivery: Delivery) {
    // `SceneMoved` has no state to write: `landed` answers it with a new request.
    let Some(state) = HoverState::delivered(&delivery) else {
        return;
    };
    let m = ui.global::<TiltModel>();
    if let Delivery::Picture { edge, rgba, .. } = delivery {
        if !m.get_dialog_open() {
            return;
        }
        let mut buffer = slint::SharedPixelBuffer::<slint::Rgba8Pixel>::new(edge, edge);
        buffer.make_mut_bytes().copy_from_slice(&rgba);
        m.set_hover_preview_image(crate::bridge::pixel_buffer::rgba_image(buffer));
    }
    state.write(&m);
}

/// What is shown for request `serial` when drawing it ended in a panic.
fn panicked(serial: u64) -> Delivery {
    Delivery::Unavailable {
        serial,
        message: "the picture could not be drawn because of an internal error".to_owned(),
    }
}
/// The camera of the swept `pose` (`[yaw, pitch]`) at the scene's distance, with the live view's
/// roll and pan, so the preview frames the stone as the viewport does. The beauty preview and the
/// diagnostics over it share it.
///
/// # Errors
///
/// [`CameraError`] when the pose or the scene's distance does not make a camera.
fn hover_camera(scene: &SceneSnapshot, pose: [f32; 2]) -> Result<Camera, CameraError> {
    Ok(
        Camera::new(pose[0], pose[1], scene.distance, DEFAULT_FOV_DEG)?
            .with_roll(scene.camera_roll)
            .with_pan(scene.camera_pan),
    )
}
/// Samples per pixel of a hover picture.
const SAMPLES: u32 = 2;
/// The edge of the small picture at the pointer, in pixels.
const HOVER_EDGE: u32 = 96;
/// The edge of the inspected picture, in pixels.
const INSPECT_EDGE: u32 = 360;

/// The beauty picture of `scene` at the swept `pose` (`[yaw, pitch]`), `edge` pixels square.
///
/// The shared CPU batch traces it: the traced material, the merged finishes and the surface of
/// the scene, as an export draws them, with [`SAMPLES`] samples per pixel.
///
/// Writes the pose into `scene` first: the batch takes its lighting at the scene's own yaw, and
/// an HDR map that turns with the camera must stand as the swept pose sees it.
///
/// # Errors
///
/// [`PoseRenderError::Camera`] and [`PoseRenderError::Material`] with what was refused;
/// [`PoseRenderError::Cancelled`] once `stop` said so.
fn render(
    scene: &mut SceneSnapshot,
    pose: [f32; 2],
    edge: u32,
    stop: StopCheck<'_>,
) -> Result<(Vec<u8>, FrameSolveReport), PoseRenderError> {
    scene.yaw = pose[0];
    scene.pitch = pose[1];
    let camera = hover_camera(scene, pose)?;
    let mut accum = vec![Vec3::ZERO; (edge * edge) as usize];
    let threads = std::thread::available_parallelism().map_or(8, std::num::NonZero::get);
    let report = render_batch_with_threads(
        (edge, edge),
        SAMPLES,
        0,
        &camera,
        scene,
        &mut accum,
        (threads, stop),
    )?;
    if stop() {
        return Err(PoseRenderError::Cancelled);
    }
    Ok((tonemap_to_rgba(&accum, 1.0 / SAMPLES as f32), report))
}
/// The status line of a picture that has no diagnostic map over it.
fn picture_status() -> String {
    format!("Finished stone under your lighting, {SAMPLES} samples per pixel.")
}
/// The draft diagnostics status line, naming the analytical model it was traced under.
fn diagnostics_status() -> String {
    format!(
        "Draft optical diagnostics model {OPTICAL_MODEL_VERSION}: analytical light paths; Fire is dispersion potential. Body color, scattering and edge rounding are not reproduced. Finished geometry; classes under the grading tray, head shadow 16\u{b0}; picture under your lighting."
    )
}
/// Draws the diagnostic map over `rgba`, its classes scored under the tilt standard like the
/// curve the preview hangs on, whatever lights the picture below. `Ok` is the status line to
/// show (a refusal is shown as status, not as a failure); `Err` is the message of a failed
/// pass.
fn overlay_diagnostics(
    scene: &SceneSnapshot,
    style: OpticalPresentation,
    pose: [f32; 2],
    edge: u32,
    rgba: &mut [u8],
    cancelled: impl Fn() -> bool,
) -> Result<String, String> {
    if let Some(reason) = export::refusal(scene) {
        return Ok(format!("Diagnostics unavailable: {reason}"));
    }
    let camera = hover_camera(scene, pose)
        .map_err(|error| format!("Diagnostic pass: the camera is not valid: {error}"))?;
    let request = OpticalImageRequest {
        camera: &camera,
        width: edge,
        height: edge,
        samples: 1,
        projection_size: None,
        tile_origin: None,
        geometry: StoneGeometry {
            planes: &scene.active_planes,
            tools: &scene.tools,
        },
        finishes: &scene.facet_finishes,
        material: &scene.material,
        environment: export::diagnostic_environment(scene, pose[0], export::ClassLight::Standard),
        want_fire: style.layers[3],
        want_scintillation: style.scintillation,
        pose: Some([pose[0], pose[1], scene.distance]),
    };
    let map = evaluate_optical_image(&request, cancelled).map_err(|error| {
        let reason = pleochroma_editor::optical_view::export::error_text(error);
        format!("Diagnostic pass: {reason}")
    })?;
    composite_optical(rgba, &optical_rgba(&map, style));
    Ok(diagnostics_status())
}
/// What a tilt view (the hover preview) of `scene` leaves out.
///
/// One sentence per effect: the hover preview does not draw the stone shadow or the tray
/// reflection. `None` when nothing is left out. Tilt videos draw both and use no note.
fn tilt_views_note(scene: &SceneSnapshot) -> Option<String> {
    omitted_effects_note(
        scene.stone_shadow_enabled(),
        scene.tray_reflection_applies(),
    )
}

/// The sentences of [`tilt_views_note`] for the effects that are on, joined by a space.
fn omitted_effects_note(stone_shadow: bool, tray_reflection: bool) -> Option<String> {
    let mut sentences = Vec::new();
    if stone_shadow {
        sentences.push("Tilt views do not show the stone shadow.");
    }
    if tray_reflection {
        sentences.push("Tilt views do not show the tray reflection.");
    }
    (!sentences.is_empty()).then(|| sentences.join(" "))
}

/// The line under a picture: what it shows, what it leaves out and whether light was lost.
fn status_line(diagnostics: Option<String>, note: Option<String>, lost_light: bool) -> String {
    let mut parts = vec![diagnostics.unwrap_or_else(picture_status)];
    parts.extend(note);
    if lost_light {
        parts.push(format!("{SOLVE_NOTE}."));
    }
    parts.join(" ")
}

/// What the status line says after "Unavailable: " when there is no finished stone.
fn unavailable(withheld: &Withheld) -> String {
    format!("{}.", withheld.reason())
}

/// How request `serial` is told that the finished stone was withheld for `reason`.
fn withheld(serial: u64, reason: &Withheld) -> Delivery {
    match reason {
        Withheld::Stale | Withheld::ViewportMoved => Delivery::SceneMoved { serial },
        Withheld::Unsolvable(_)
        | Withheld::Displaced
        | Withheld::Busy
        | Withheld::NotStarted(_)
        | Withheld::WindowClosed => Delivery::Unavailable {
            serial,
            message: unavailable(reason),
        },
    }
}
/// A hover request whose scene is captured and ready to be drawn.
struct Prepared {
    serial: u64,
    generation: u64,
    scene: SceneSnapshot,
    pose: [f32; 2],
    edge: u32,
    diagnostics: Option<OpticalPresentation>,
}

/// What the answer of the diagnostic pass means for the request.
#[derive(Debug, PartialEq, Eq)]
enum Overlaid {
    /// The status line to show.
    Status(String),
    /// The pass failed for this reason.
    Refused(String),
    /// The request was stopped during the pass.
    Stopped,
}

fn overlaid(answer: Result<String, String>, stopped: bool) -> Overlaid {
    match answer {
        Ok(status) => Overlaid::Status(status),
        Err(_) if stopped => Overlaid::Stopped,
        Err(message) => Overlaid::Refused(message),
    }
}

/// Serves one hover request: debounce, capture the finished scene, render the beauty
/// preview (and the diagnostics over it), and hand the image to `deliver`.
fn serve(
    request: Request,
    stopped: StopCheck<'_>,
    ctx: &Mutex<RenderContext>,
    deliver: &dyn Fn(Delivery),
) {
    // One worker owns the debounce; new requests replace its single pending slot.
    let start = Instant::now();
    while start.elapsed() < Duration::from_millis(90) && !stopped() {
        std::thread::sleep(Duration::from_millis(5));
    }
    if stopped() {
        return;
    }
    let delivery = match prepare(request, ctx, stopped) {
        Ok(prepared) => draw(prepared, stopped),
        Err(refused) => refused,
    };
    if let Some(delivery) = delivery {
        deliver(delivery);
    }
}

/// Resolves the finished stone and captures the scene of `request`.
///
/// # Errors
///
/// `None` when the request was stopped, otherwise what to tell the window: the reason to show,
/// or that the scene moved on.
fn prepare(
    request: Request,
    ctx: &Mutex<RenderContext>,
    stopped: StopCheck<'_>,
) -> Result<Prepared, Option<Delivery>> {
    let serial = request.serial;
    let generation = request.generation;
    let still_wanted = || -> Result<(), Option<Delivery>> {
        if stopped() {
            Err(None)
        } else if RenderContext::lock(ctx).scene_generation() != generation {
            Err(Some(Delivery::SceneMoved { serial }))
        } else {
            Ok(())
        }
    };
    let finished = match request.finished.map(|job| job.resolve(&stopped)) {
        None => None,
        Some(Ok(stone)) => Some(stone),
        Some(Err(reason)) => return Err(Some(withheld(serial, &reason))),
    };
    still_wanted()?;
    // The hover picture is path-traced, whatever the main view shows.
    let mut scene = SceneSnapshot::capture_finished_for_engine(
        ctx,
        finished.as_ref(),
        EngineSpec::default(),
    )
    .map_err(|message| Some(Delivery::Unavailable { serial, message }))?;
    // The hover preview shows the stone as designed, tipped about its own axis.
    scene.clear_stone_pose();
    still_wanted()?;
    Ok(Prepared {
        serial,
        generation,
        scene,
        pose: camera_pose_for_hover(request.axis, request.tilt).into(),
        edge: if request.inspect {
            INSPECT_EDGE
        } else {
            HOVER_EDGE
        },
        diagnostics: request.diagnostics,
    })
}

/// Draws the picture, the diagnostics and the status line; `None` when the request was stopped.
fn draw(prepared: Prepared, stopped: StopCheck<'_>) -> Option<Delivery> {
    let Prepared {
        serial,
        generation,
        mut scene,
        pose,
        edge,
        diagnostics,
    } = prepared;
    let (mut rgba, solve_report) = match render(&mut scene, pose, edge, stopped) {
        Ok(drawn) => drawn,
        Err(PoseRenderError::Cancelled) => return None,
        Err(refused) => {
            let message = refused.to_string();
            return Some(Delivery::Unavailable { serial, message });
        }
    };
    let mut classes = None;
    if let Some(style) = diagnostics {
        scene.optical_diagnostics = Some(style);
        let answer = overlay_diagnostics(&scene, style, pose, edge, &mut rgba, stopped);
        match overlaid(answer, stopped()) {
            Overlaid::Status(text) => classes = Some(text),
            Overlaid::Refused(message) => {
                return Some(Delivery::Unavailable { serial, message });
            }
            Overlaid::Stopped => return None,
        }
    }
    let status = status_line(classes, tilt_views_note(&scene), !solve_report.is_clean());
    if stopped() {
        return None;
    }
    Some(Delivery::Picture {
        serial,
        generation,
        edge,
        rgba,
        status,
    })
}

/// The hover pictures of one window: what was asked for last, and the worker that draws it.
pub(in crate::gui) struct HoverPreview {
    ui: slint::Weak<MainWindow>,
    shared: HoverShared,
    worker: LatestWorker<Request>,
}

impl HoverPreview {
    fn new(ui: &MainWindow, ctx: &Arc<Mutex<RenderContext>>) -> Self {
        let shared = HoverShared::new(ctx);
        let (weak, own) = (ui.as_weak(), shared.clone());
        let (lost_weak, lost) = (ui.as_weak(), shared.clone());
        let worker = LatestWorker::new_for_view(
            "tilt-hover-picture",
            |request: &Request| request.serial,
            move |request, turn: &Turn| {
                serve(request, &|| turn.superseded(), &own.ctx, &|delivery| {
                    publish(&weak, &own, delivery);
                });
            },
            move |serial, _| publish(&lost_weak, &lost, panicked(serial)),
        );
        Self::with_worker(ui, shared, worker)
    }

    fn with_worker(ui: &MainWindow, shared: HoverShared, worker: LatestWorker<Request>) -> Self {
        Self {
            ui: ui.as_weak(),
            shared,
            worker,
        }
    }

    /// Asks for the picture of the stone tilted by `tilt` degrees about axis `axis`.
    fn ask(&self, axis: i32, tilt: f32) {
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let Ok(axis_index) = usize::try_from(axis) else {
            return;
        };
        if !tilt.is_finite() {
            return;
        }
        let m = ui.global::<TiltModel>();
        m.set_hover_axis(axis);
        m.set_hover_tilt(tilt);
        HoverState::asked(None).write(&m);
        self.shared.set_shown(None);
        let serial = self.shared.latest.fetch_add(1, Ordering::AcqRel) + 1;
        // Its own statement: a context guard taken inside the `Request` literal would live
        // to the end of the literal's statement, and `finished_stone_job` locks the context
        // again (a self-deadlock on the UI thread).
        let generation = RenderContext::lock(&self.shared.ctx).scene_generation();
        let finished = match crate::gui::editor::finished_stone_job(&ui, &self.shared.ctx) {
            Ok(finished) => finished,
            Err(reason) => {
                // No honest finished stone to preview (the editor was busy): say so
                // instead of previewing the context's possibly half-cut planes. No older
                // picture is traced on.
                self.worker.cancel();
                let why = format!("Unavailable: {}", unavailable(&reason));
                HoverState::asked(Some(why)).write(&m);
                return;
            }
        };
        let request = Request {
            serial,
            generation,
            axis: axis_index,
            tilt,
            finished,
            diagnostics: m
                .get_hover_diagnostics()
                .then(|| crate::bridge::optical_overlay::presentation(&ui)),
            inspect: m.get_hover_inspect(),
        };
        if let Err(refused) = self.worker.submit(request) {
            let sentence =
                refusal_sentence("The hover picture could not be drawn", &refused.error);
            HoverState::asked(Some(sentence)).write(&m);
        }
    }

    /// Ends the picture and the inspection: the request that runs or waits is withdrawn and
    /// nothing of the last picture stays in the model. The diagnostics check box stays.
    fn cancel(&self) {
        self.shared.latest.fetch_add(1, Ordering::AcqRel);
        self.worker.cancel();
        self.shared.set_shown(None);
        if let Some(ui) = self.ui.upgrade() {
            let m = ui.global::<TiltModel>();
            HoverState::ended().write(&m);
            m.set_hover_inspect(false);
            m.set_hover_preview_image(slint::Image::default());
        }
    }

    /// Follows the stone while a picture is up.
    ///
    /// Does nothing without a picture or while the picture still shows the current scene.
    /// Otherwise the picture goes, and an open inspection asks for the same pose again in the
    /// next turn of the event loop.
    pub(in crate::gui) fn scene_moved(&self) {
        let Some(shown) = self.shared.shown() else {
            return;
        };
        if shown == RenderContext::lock(&self.shared.ctx).scene_generation() {
            return;
        }
        self.shared.set_shown(None);
        let Some(ui) = self.ui.upgrade() else {
            return;
        };
        let m = ui.global::<TiltModel>();
        if !m.get_hover_inspect() {
            HoverState::ended().write(&m);
            return;
        }
        HoverState::asked(None).write(&m);
        let weak = self.ui.clone();
        // Not from here: the stone is replaced inside callbacks that still hold the editor's
        // state, and `finished_stone_job` would answer that the editor was busy.
        slint::Timer::single_shot(Duration::ZERO, move || {
            if let Some(ui) = weak.upgrade()
                && ui.global::<TiltModel>().get_hover_inspect()
            {
                ask_again(&ui);
            }
        });
    }
}

pub(in crate::gui) fn setup_tilt_hover_preview_callback(
    ui: &MainWindow,
    ctx: &Arc<Mutex<RenderContext>>,
) -> Rc<HoverPreview> {
    let hover = Rc::new(HoverPreview::new(ui, ctx));
    let asking = Rc::clone(&hover);
    ui.global::<TiltModel>()
        .on_request_tilt_hover_preview(move |axis, tilt| asking.ask(axis, tilt));
    let closing = Rc::clone(&hover);
    ui.global::<TiltModel>()
        .on_cancel_hover(move || closing.cancel());
    hover
}

/// Hover pictures with a picture of `scene` on screen and a worker that does nothing.
#[cfg(test)]
pub(in crate::gui::tilt) fn showing_for_test(
    ui: &MainWindow,
    ctx: &Arc<Mutex<RenderContext>>,
    scene: u64,
) -> Rc<HoverPreview> {
    let worker = LatestWorker::new(
        "tilt-hover-picture",
        |request: &Request| request.serial,
        |_, _| {},
        |_, _| {},
    );
    let hover = HoverPreview::with_worker(ui, HoverShared::new(ctx), worker);
    hover.shared.set_shown(Some(scene));
    Rc::new(hover)
}

#[cfg(test)]
mod request_tests;
#[cfg(test)]
mod tests;
