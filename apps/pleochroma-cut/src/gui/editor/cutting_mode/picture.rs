//! The picture of the stone on the page of Cutting Mode, drawn on a thread of its own.
//!
//! Every picture is drawn from a [`PictureRequest`]: the stone of the open steps, the cuts made
//! on the page, the highlighted tier, the direction the editor looks from and the size the page
//! reports. Nothing of the editor's viewport is changed, so nothing has to be put back.

use super::{Session, with_session};
use crate::{
    CuttingModeModel, MainWindow, SolidPreviewModel,
    gui::{
        latest_worker::{LatestWorker, Turn},
        render::{camera_handles, camera_lighting::device_pixels},
        solid_preview::{cut_slider::CutPosition, rgba_pixel_buffer},
        thread_start::refusal_sentence,
    },
};
use pleochroma::{
    geometry::{
        meet_solver::SolvedTier,
        stone_metrics::{SolidStatus, build_solid_mesh},
    },
    optics::materials::GemMaterial,
};
use pleochroma_cut_core::{Design, PreformSpec};
use pleochroma_solid::preview::{
    CameraPose, DEFAULT_MESH_BOUNDING_RADIUS, PlanJob, PreviewPipeline, RenderedFrame, ViewMode,
    ViewSerial, build_planned_frame_themed,
    camera::{Framing, FreeBand, RESET_POSE},
    view::ReplanBasis,
};
use slint::{ComponentHandle, Image, Rgba8Pixel, SharedPixelBuffer, SharedString};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// The smallest edge of the picture area, in logical pixels, that is drawn.
const MIN_EDGE_PX: f32 = 8.0;
/// Said when the angles of the view make no camera.
const NO_CAMERA: &str = "The stone after this step cannot be drawn.";
/// Said when the drawing failed, or could not be started.
const NOT_DRAWN: &str = "The picture of the stone could not be drawn";

/// What every picture of the open steps is drawn from. Built on the worker that solves.
pub(super) struct StepStone {
    pub(super) design: Arc<Design>,
    pub(super) masts: Vec<SolvedTier>,
    pub(super) n_d: f64,
    pub(super) radius: f64,
}

impl StepStone {
    /// The stone of `design` with its solved `masts`; `custom` is the library's custom materials.
    pub(super) fn new(design: Arc<Design>, masts: Vec<SolvedTier>, custom: &[GemMaterial]) -> Self {
        let n_d = design.effective_refractive_index_with(custom);
        let radius = rough_radius(&design.preform).unwrap_or(DEFAULT_MESH_BOUNDING_RADIUS);
        Self {
            design,
            masts,
            n_d,
            radius,
        }
    }
}

/// The distance from the centre to the farthest corner of the rough, or `None` when its planes
/// close no solid. No step draws a stone bigger than this one.
fn rough_radius(preform: &PreformSpec) -> Option<f64> {
    match build_solid_mesh(&preform.planes()) {
        SolidStatus::Closed(mesh) => Some(
            mesh.positions
                .iter()
                .map(|position| position.length())
                .fold(0.0_f64, f64::max),
        ),
        _ => None,
    }
}

/// One picture to draw.
pub(super) struct PictureRequest {
    /// The preparation the steps belong to.
    pub(super) ticket: u64,
    pub(super) stone: Arc<StepStone>,
    /// The cuts made ([`steps_after`]).
    pub(super) steps: Option<usize>,
    /// The tier to highlight.
    pub(super) table_row: usize,
    /// The way the cutter looks at the stone in the editor.
    pub(super) angles: CameraPose,
    /// Device pixels.
    pub(super) size: (u32, u32),
    pub(super) scale: f32,
    pub(super) tint_preform: bool,
    pub(super) high_contrast: bool,
}

/// The answer to a [`PictureRequest`].
pub(super) enum Drawn {
    /// The picture of the step.
    Stone(SharedPixelBuffer<Rgba8Pixel>),
    /// Why there is none.
    Nothing(String),
}

/// What the window adds to a request.
#[derive(Clone, Copy)]
pub(super) struct Look {
    pub(super) angles: CameraPose,
    pub(super) scale: f32,
    pub(super) tint_preform: bool,
    pub(super) high_contrast: bool,
}

/// The camera of a picture of `size`: the angles of `angles`, framed so that a stone of
/// `radius` is whole, and centred, because nothing lies over this picture.
pub(super) fn picture_camera(angles: CameraPose, radius: f64, size: (u32, u32)) -> CameraPose {
    let band = FreeBand::new(size.0 as f32, size.1 as f32, 0.0, 0.0);
    CameraPose {
        distance: Framing::of(radius, band).distance,
        pan: [0.0, 0.0],
        ..angles
    }
}

/// Draws the frame of `request` as `camera` sees it.
fn frame_from(
    pipeline: &mut PreviewPipeline,
    request: &PictureRequest,
    camera: CameraPose,
) -> Option<RenderedFrame> {
    pipeline.set_display_scale(request.scale);
    let stone = &request.stone;
    let job = PlanJob {
        design: Arc::clone(&stone.design),
        // Nothing is solved.
        basis: ReplanBasis::Current {
            masts: stone.masts.clone(),
        },
        camera,
        size: request.size,
        selected_tier: Some(request.table_row),
        n_d: stone.n_d,
        view_mode: ViewMode::Solid,
        view_serial: ViewSerial::next(),
        generation: 0,
        tint_preform: request.tint_preform,
        enlarged_panel: None,
        cut_steps: request.steps,
    };
    pipeline.render_planned(build_planned_frame_themed(job, request.high_contrast))
}

/// Draws the frame of `request` with the camera of its own size.
fn frame(pipeline: &mut PreviewPipeline, request: &PictureRequest) -> Option<RenderedFrame> {
    let camera = picture_camera(request.angles, request.stone.radius, request.size);
    frame_from(pipeline, request, camera)
}

/// The picture of `request`, or why there is none. Never a picture of another step or size.
pub(super) fn draw(pipeline: &mut PreviewPipeline, request: &PictureRequest) -> Drawn {
    let Some(frame) = frame(pipeline, request) else {
        return Drawn::Nothing(NO_CAMERA.to_owned());
    };
    // A held-over stone belongs to another step; another size means the raster refused this one.
    if frame.held_over || pipeline.size() != request.size {
        return Drawn::Nothing(frame.status);
    }
    Drawn::Stone(rgba_pixel_buffer(pipeline.solid_rgba(), pipeline.size()))
}

/// A request on its way to the worker.
pub(super) struct Queued {
    request: PictureRequest,
    #[cfg(feature = "ui-harness")]
    _work: crate::harness_support::view_work::ViewWork,
}

impl From<PictureRequest> for Queued {
    fn from(request: PictureRequest) -> Self {
        Self {
            request,
            #[cfg(feature = "ui-harness")]
            _work: crate::harness_support::view_work::ViewWork::drawing(),
        }
    }
}

/// The drawing state of the worker thread.
struct Painter {
    pipeline: PreviewPipeline,
    broken: Arc<AtomicBool>,
}

impl Painter {
    fn paint(&mut self, request: &PictureRequest) -> Drawn {
        // A panic may have left the old pipeline half written.
        if self.broken.swap(false, Ordering::Relaxed) {
            self.pipeline = PreviewPipeline::new();
        }
        draw(&mut self.pipeline, request)
    }
}

/// The worker that draws the pictures of the window `ui`. Its thread starts with the first
/// request.
pub(super) fn worker(ui: slint::Weak<MainWindow>) -> LatestWorker<Queued> {
    let broken = Arc::new(AtomicBool::new(false));
    let mut painter = Painter {
        pipeline: PreviewPipeline::new(),
        broken: Arc::clone(&broken),
    };
    let answers = ui.clone();
    LatestWorker::new(
        "cutting-mode-picture",
        |queued: &Queued| queued.request.ticket,
        move |queued: Queued, _: &Turn| {
            let drawn = painter.paint(&queued.request);
            let _ = answers.upgrade_in_event_loop(move |ui| {
                // The whole request moves in, so its token lives until the answer has landed.
                let held = queued;
                landed(&ui, held.request.ticket, drawn);
            });
        },
        move |ticket: u64, _: &str| {
            broken.store(true, Ordering::Relaxed);
            let _ = ui.upgrade_in_event_loop(move |ui| {
                landed(&ui, ticket, Drawn::Nothing(format!("{NOT_DRAWN}.")));
            });
        },
    )
}

/// The picture of the page showing. `None` without a stone, without a plan, without a step at the
/// position, before the picture reported a size, and while one of its edges is under 8 px.
pub(super) fn request_of(session: &Session, look: &Look) -> Option<PictureRequest> {
    let stone = session.stone.as_ref()?;
    let plan = session.plan.as_ref()?;
    let step = plan.steps.get(session.position)?;
    let (width, height) = session.picture_size?;
    if width < MIN_EDGE_PX || height < MIN_EDGE_PX {
        return None;
    }
    Some(PictureRequest {
        ticket: session.ticket,
        stone: Arc::clone(stone),
        steps: steps_after(session.position, plan.steps.len()),
        table_row: step.table_row,
        angles: look.angles,
        size: (
            device_pixels(width * look.scale),
            device_pixels(height * look.scale),
        ),
        scale: look.scale,
        tint_preform: look.tint_preform,
        high_contrast: look.high_contrast,
    })
}

/// Whether a report of this size and theme needs a new picture.
pub(super) fn is_new(
    drawn_for: Option<(f32, f32, bool)>,
    size: (f32, f32),
    high_contrast: bool,
) -> bool {
    drawn_for != Some((size.0, size.1, high_contrast))
}

/// The cuts made on the page of step `position` (from 0) of `count` steps; `None` is the
/// finished stone.
pub(super) const fn steps_after(position: usize, count: usize) -> Option<usize> {
    CutPosition::from_steps(position.saturating_add(1), count).steps()
}

/// Asks the worker for the picture of the page showing, if there is one to draw.
pub(super) fn ask(ui: &MainWindow) {
    let look = Look {
        angles: camera_handles::shown_camera().unwrap_or(RESET_POSE),
        scale: ui.window().scale_factor(),
        tint_preform: ui.global::<SolidPreviewModel>().get_tint_preform_planes(),
        high_contrast: crate::gui::preferences::high_contrast_enabled(),
    };
    let submitted = with_session(|session| {
        let request = request_of(session, &look)?;
        let (width, height) = session.picture_size?;
        session.drawn_for = Some((width, height, look.high_contrast));
        #[cfg(feature = "ui-harness")]
        crate::harness_support::note_cutting_picture();
        Some(session.picture.as_ref()?.submit(Queued::from(request)))
    });
    if let Some(Err(refused)) = submitted {
        show(
            ui,
            Drawn::Nothing(refusal_sentence(NOT_DRAWN, &refused.error)),
        );
    }
}

/// Puts the answer of a request on the page.
pub(super) fn show(ui: &MainWindow, drawn: Drawn) {
    let model = ui.global::<CuttingModeModel>();
    match drawn {
        Drawn::Stone(buffer) => {
            model.set_stone_image(Image::from_rgba8(buffer));
            model.set_stone_drawn(true);
            model.set_stone_problem(SharedString::new());
        }
        Drawn::Nothing(reason) => {
            model.set_stone_image(Image::default());
            model.set_stone_drawn(false);
            model.set_stone_problem(reason.into());
        }
    }
}

/// Takes the picture off the page.
pub(super) fn blank(ui: &MainWindow) {
    let model = ui.global::<CuttingModeModel>();
    model.set_stone_image(Image::default());
    model.set_stone_drawn(false);
    model.set_stone_problem(SharedString::new());
}

/// An answer of the worker: shown only on the open page it was drawn for.
pub(super) fn landed(ui: &MainWindow, ticket: u64, drawn: Drawn) {
    if with_session(|session| session.ticket != ticket)
        || !ui.global::<CuttingModeModel>().get_open()
    {
        return;
    }
    show(ui, drawn);
}

#[cfg(test)]
mod tests;
