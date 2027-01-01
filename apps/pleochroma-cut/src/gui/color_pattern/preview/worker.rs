//! The threads of the stage: the Stone render, the stone's outline, the pictures of the two
//! places and the pictures of the picker and the gallery.

use super::{
    super::{
        colors::SwatchStone,
        pictures::{PictureWorker, PostFailure, PostPicture},
        render_caches::{RenderCaches, SharedStone, SolvedStone},
        stage_painter::{PostPainted, StagePainter},
    },
    OutlineKey, OutlineMm, Post, PostOutline, render_design,
};
use crate::gui::{latest_worker::LatestWorker, thread_start::refusal_sentence};
use glam::Vec3;
use pleochroma::{
    optics::{
        fluorescence::Fluorescence, materials::GemMaterial, raytracer::surface::FacetingMachine,
    },
    render_setup::Backdrop,
};
use pleochroma_cut_core::{Design, material::pattern::ColorPattern};
use pleochroma_editor::color_pattern::cross_section::{scene_oriented, stone_outline_mm};
use std::sync::{
    Arc,
    atomic::{AtomicU64, Ordering},
};

/// One Current Design render to make.
pub(super) struct Request {
    pub(super) ticket: u64,
    /// The number of the design taken ([`ShownDesign::id`]): each is solved once.
    ///
    /// [`ShownDesign::id`]: super::super::session::ShownDesign::id
    pub(super) stone_id: u64,
    pub(super) design: Arc<Design>,
    /// The plain material; the render thread applies the pattern to it.
    pub(super) base: Arc<GemMaterial>,
    pub(super) pattern: Arc<ColorPattern>,
    /// The stone width the zones are resolved at, millimeters.
    pub(super) width_mm: f64,
    /// The physics color data of the material, as the viewport traces it.
    pub(super) physics_color: Option<Arc<Fluorescence>>,
    /// The faceting machine the design's surface finish is traced with.
    pub(super) machine: FacetingMachine,
    pub(super) size: (u32, u32),
    /// The tray both frames stand on.
    pub(super) backdrop: Backdrop,
}

/// One stone outline to make: it needs the design and the frame of the pattern.
pub(super) struct OutlineJob {
    pub(super) key: OutlineKey,
    pub(super) design: Arc<Design>,
    pub(super) pattern: Arc<ColorPattern>,
    pub(super) width_mm: f64,
    pub(super) slice_pos: f64,
    /// The stone's Crystal Axis, for a pattern that follows it.
    pub(super) c_axis: Option<Vec3>,
}

/// The threads that render the Current Design preview, work out the stone's outline and draw the
/// pictures of the window.
pub(in crate::gui::color_pattern) struct PreviewWorker {
    worker: LatestWorker<Request>,
    pub(super) outlines: LatestWorker<OutlineJob>,
    pub(in crate::gui::color_pattern) painter: StagePainter,
    pub(in crate::gui::color_pattern) pictures: PictureWorker,
    ticket: Arc<AtomicU64>,
    /// How many Stone renders were asked for, taken or refused.
    #[cfg(any(test, feature = "ui-harness"))]
    pub(in crate::gui::color_pattern) asked: std::cell::Cell<u32>,
    /// The size of the last Stone render asked for.
    #[cfg(test)]
    pub(in crate::gui::color_pattern) last_size: std::cell::Cell<(u32, u32)>,
}

impl PreviewWorker {
    /// Starts the threads. The `post` functions are called ON A WORKER THREAD with each finished
    /// render, outline or picture and must hop to the UI thread themselves.
    pub(in crate::gui::color_pattern) fn new(
        post: Post,
        post_outline: PostOutline,
        post_painted: PostPainted,
        post_picture: PostPicture,
        post_failure: PostFailure,
    ) -> Self {
        let pictures = PictureWorker::new(post_picture, post_failure);
        Self::with_stone(
            SharedStone::default(),
            post,
            post_outline,
            post_painted,
            pictures,
        )
    }

    /// [`Self::new`] on the solved stone `shared`.
    pub(super) fn with_stone(
        shared: SharedStone,
        post: Post,
        post_outline: PostOutline,
        post_painted: PostPainted,
        pictures: PictureWorker,
    ) -> Self {
        let ticket = Arc::new(AtomicU64::new(0));
        let latest = Arc::clone(&ticket);
        let on_failure = Arc::clone(&post);
        let mut caches = RenderCaches::new();
        let render_shared = shared.clone();
        let worker = LatestWorker::new(
            "color-pattern-preview",
            |request: &Request| request.ticket,
            move |request, _| {
                if latest.load(Ordering::SeqCst) != request.ticket {
                    return;
                }
                render_design(&request, &latest, &render_shared, &mut caches, &mut |result| {
                    post(request.ticket, result);
                });
            },
            move |ticket, _| on_failure(ticket, Err("The preview could not be drawn.".to_owned())),
        );
        let outlines = outline_worker(post_outline, move |job: &OutlineJob| {
            let stone = shared.of(job.key.design, &job.design);
            draw_outline(job, &stone)
        });
        Self::of(
            worker,
            outlines,
            StagePainter::new(post_painted),
            pictures,
            ticket,
        )
    }

    const fn of(
        worker: LatestWorker<Request>,
        outlines: LatestWorker<OutlineJob>,
        painter: StagePainter,
        pictures: PictureWorker,
        ticket: Arc<AtomicU64>,
    ) -> Self {
        Self {
            worker,
            outlines,
            painter,
            pictures,
            ticket,
            #[cfg(any(test, feature = "ui-harness"))]
            asked: std::cell::Cell::new(0),
            #[cfg(test)]
            last_size: std::cell::Cell::new((0, 0)),
        }
    }

    /// Workers whose threads are always refused, so nothing is rendered.
    #[cfg(test)]
    pub(in crate::gui::color_pattern) fn without_threads() -> Self {
        Self::of(
            LatestWorker::without_thread(),
            LatestWorker::without_thread(),
            StagePainter::without_thread(),
            PictureWorker::without_thread(),
            Arc::new(AtomicU64::new(0)),
        )
    }

    /// [`Self::without_threads`] with a picture worker that takes jobs and never answers.
    #[cfg(test)]
    pub(in crate::gui::color_pattern) fn with_idle_pictures() -> Self {
        Self {
            pictures: PictureWorker::idle(),
            ..Self::without_threads()
        }
    }

    /// The newest ticket.
    pub(in crate::gui::color_pattern) fn current(&self) -> u64 {
        self.ticket.load(Ordering::SeqCst)
    }

    /// Cancels the render in flight (it will not be posted) and returns the next ticket.
    pub(in crate::gui::color_pattern) fn next_ticket(&self) -> u64 {
        self.ticket.fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Whether a render is still for the newest request.
    pub(super) fn accepts(&self, ticket: u64) -> bool {
        ticket == self.current()
    }

    /// Queues a render.
    ///
    /// # Errors
    ///
    /// The sentence for a thread that cannot start.
    pub(super) fn submit(&self, request: Request) -> Result<(), String> {
        #[cfg(any(test, feature = "ui-harness"))]
        self.asked.set(self.asked.get() + 1);
        #[cfg(test)]
        self.last_size.set(request.size);
        match self.worker.submit(request) {
            Ok(_) => Ok(()),
            Err(refused) => Err(refusal_sentence(
                "The preview could not be drawn",
                &refused.error,
            )),
        }
    }
}

pub(super) fn outline_worker(
    post: PostOutline,
    outline: impl Fn(&OutlineJob) -> OutlineMm + Send + 'static,
) -> LatestWorker<OutlineJob> {
    let failed = Arc::clone(&post);
    LatestWorker::new(
        "color-pattern-outline",
        |job: &OutlineJob| job.key,
        move |job, _| post(job.key, outline(&job)),
        move |key, _| failed(key, None),
    )
}

fn draw_outline(job: &OutlineJob, stone_solved: &SolvedStone) -> OutlineMm {
    let stone = SwatchStone {
        path_mm: 1.0,
        width_mm: job.width_mm,
        host: None,
    };
    let scene = scene_oriented(&job.pattern, &stone, job.c_axis);
    stone_outline_mm(&scene, &stone_solved.geometry.planes, job.slice_pos)
}
