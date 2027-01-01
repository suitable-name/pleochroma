//! The still-picture queue: pictures of the Paths cards and the "Your design now" tile traced
//! by the render Workers under the view's lighting. (The detail page's rock maps are pattern
//! maps on the figures Worker, not stills; see `editor::paths::detail`.)
//!
//! # The lease
//!
//! The queue borrows the render pool through the render lease (`render::lease`,
//! `Borrower::Stills`) once for the whole queue; there is no running flag of its own, the lease
//! says who holds the pool. While the queue holds the lease the live render is paused and the
//! pool's passes and pictures come here; when the queue gives the lease back the live render
//! resumes. The GPU render path is not used for stills: each request's scene is set with the
//! default Path-Traced engine and the concave tools, with GPU admission cleared.
//!
//! # One request
//!
//! The request's scene becomes the pool's scene under a fresh scene id (the page's one scene
//! delivery, `live_ray`, with the concave tools), which only the queue's current tenure of the
//! pool may do; it is traced through the pool's
//! chunk loop to the request's samples per pixel. When the scene is done the pool's picture
//! Worker is asked for `PictureKind::DenoisedLive`; its RGBA8 bytes become the Slint image
//! passed to the queue's `on_picture` callback. Then the next request starts, and after the
//! last one the lease is given back (`lease::release`).
//!
//! Every request ends in exactly one `on_picture` call, with `None` when its picture could not
//! be made (a refused picture, bytes of the wrong size, a scene a render Worker cannot build;
//! with a failed render Worker every waiting request). [`cancel_all`] abandons the queue without a call: navigating away is no
//! failure.
//!
//! # When an export takes the pool
//!
//! An Export PNG preempts the queue (`on_lost`): the request in flight goes back to the front
//! of the queue, and when the export has given the pool back the queue is granted it again
//! (`on_granted`) and starts that request afresh. A running export goes first and the queue
//! waits. Someone else holding the pool when a queue is asked for makes the queue wait in the
//! lease until the pool reaches it. `cancel_all` empties the queue and releases the lease (or
//! withdraws the waiting request).

use super::{
    lease::{self, Handlers},
    live, live_ray, rgba_image,
};
use crate::app::{
    Ctx,
    diagnostics::console_warn,
    push::{MessageKind, show_message},
};
use pleochroma::{geometry::tool::ToolPrimitive, renderer::engine::EngineSpec};
use pleochroma_cut_core::explore::PathId;
use pleochroma_web_core::{
    host::PictureResult,
    protocol::PictureKind,
    render::Accumulator,
    render_lease::{Borrower, SceneWriter, Tenure},
    scene::{EffectsSpec, SceneSpec},
};
use slint::Image;
use std::{cell::RefCell, collections::VecDeque, rc::Rc};

/// Which picture of a tile a still is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PicKind {
    /// The face-up picture.
    FaceUp,
    /// The picture at the card's rocked pose.
    Rocked,
    /// The base design at the card's rocked pose (the hover swap).
    BaseRocked,
}

/// What a landed still is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StillTag {
    /// A picture of the "Your design now" tile.
    Base(PicKind),
    /// A picture of the card of a path.
    Card(PathId, PicKind),
    /// A traced map of the detail page of a path: the path and the map's index there. No still
    /// request carries it: the detail page's rock maps are pattern maps of the figures Worker
    /// (`editor::paths::detail`).
    Detail(PathId, usize),
}

/// One still picture to trace.
///
/// Its own scene (the still builder's frame and pose under the live light), the concave
/// tools cut out of its planes and its samples per pixel.
pub struct StillRequest {
    /// What the landed picture is.
    pub tag: StillTag,
    /// The scene to trace.
    pub spec: SceneSpec,
    /// The concave tools cut out of `spec`'s planes; empty for a flat stone.
    pub tools: Vec<ToolPrimitive>,
    /// Samples per pixel to trace to.
    pub spp: u32,
}

/// A queue's receiver: the request's tag and its picture, `None` when it could not be made.
pub type OnPicture = Rc<dyn Fn(StillTag, Option<Image>)>;

/// The request in flight: the request, the scene id the pool gave its scene and the number
/// of its start.
struct Current {
    request: StillRequest,
    /// The pool's scene of the request. A restart after a Worker crash gives it a later id,
    /// which is taken over when the picture is asked for.
    scene_id: u64,
    started: u64,
}

/// The queue's state on the page thread.
struct Queue {
    /// The requests not yet started, in order.
    pending: VecDeque<StillRequest>,
    /// The request being traced, or waiting for its picture.
    current: Option<Current>,
    /// Where each request's outcome goes.
    on_picture: Option<OnPicture>,
    /// `true` once the finished sum went to the pool's picture Worker.
    picture_requested: bool,
    /// How many requests were started, to tell one start from a later one.
    starts: u64,
    /// The queue's tenure of the render pool; `None` while it waits or has none.
    tenure: Option<Tenure>,
}

impl Queue {
    const fn new() -> Self {
        Self {
            pending: VecDeque::new(),
            current: None,
            on_picture: None,
            picture_requested: false,
            starts: 0,
            tenure: None,
        }
    }
}

thread_local! {
    static QUEUE: RefCell<Queue> = const { RefCell::new(Queue::new()) };
}

/// Traces `requests` one by one through the render Workers under the render lease.
///
/// The lease is `Borrower::Stills`, held once for the whole queue, and each request's outcome
/// goes to `on_picture`. An empty `requests` cancels the queue; a new call replaces the queue
/// in flight.
pub fn queue(ctx: &Ctx, requests: Vec<StillRequest>, on_picture: OnPicture) {
    if requests.is_empty() {
        cancel_all(ctx);
        return;
    }
    QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        queue.pending = VecDeque::from(requests);
        queue.current = None;
        queue.picture_requested = false;
        queue.on_picture = Some(on_picture);
    });
    let handlers = Handlers {
        granted: Rc::new(on_granted as fn(&Ctx)),
        progress: Rc::new(on_progress as fn(&Ctx, &Accumulator)),
        picture: Rc::new(on_worker_picture as fn(&Ctx, PictureResult)),
        failure: Rc::new(on_failure as fn(&Ctx)),
        lost: Rc::new(on_lost as fn(&Ctx)),
    };
    if lease::acquire(ctx, Borrower::Stills, handlers).is_err() {
        fail_all(ctx);
    }
}

/// Ends the queue as failed: the lease is given back and every request still waiting or in
/// flight is reported without a picture.
fn fail_all(ctx: &Ctx) {
    let (tags, callback) = QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        let mut tags: Vec<StillTag> = queue.pending.drain(..).map(|request| request.tag).collect();
        if let Some(current) = queue.current.take() {
            tags.insert(0, current.request.tag);
        }
        queue.picture_requested = false;
        queue.tenure = None;
        (tags, queue.on_picture.take())
    });
    lease::release(ctx, Borrower::Stills);
    if let Some(callback) = callback {
        for tag in tags {
            callback(tag, None);
        }
    }
}

/// Whether a borrower holds the render pool (the live render is paused).
#[must_use]
pub fn pool_leased() -> bool {
    lease::holder().is_some()
}

/// Empties the queue and gives the render lease back, or withdraws the waiting request.
pub fn cancel_all(ctx: &Ctx) {
    QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        queue.pending.clear();
        queue.current = None;
        queue.picture_requested = false;
        queue.on_picture = None;
        queue.tenure = None;
    });
    lease::release(ctx, Borrower::Stills);
}

/// The pool is ours (again): trace the first request of the queue.
fn on_granted(ctx: &Ctx) {
    let tenure = lease::tenure(Borrower::Stills);
    QUEUE.with(|queue| queue.borrow_mut().tenure = tenure);
    start_next(ctx);
}

/// Starts the next request of the queue with a scene of its own, or gives the lease back when
/// the queue is empty.
fn start_next(ctx: &Ctx) {
    // Without a tenure the queue waits for the pool; its requests stay as they are.
    let Some(tenure) = QUEUE.with(|queue| queue.borrow().tenure) else {
        return;
    };
    let next = QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        queue.picture_requested = false;
        queue.starts += 1;
        let started = queue.starts;
        queue.current = queue.pending.pop_front().map(|request| Current {
            request,
            scene_id: 0,
            started,
        });
        queue.current.as_ref().map(|current| {
            (
                current.request.spec.clone(),
                current.request.tools.clone(),
                current.request.spp,
                started,
            )
        })
    });
    let Some((spec, tools, spp, started)) = next else {
        lease::release(ctx, Borrower::Stills);
        return;
    };
    let Ok(pool) = live::ensure_pool(ctx) else {
        fail_all(ctx);
        return;
    };
    let render = pool.render();
    render.set_gpu_admitted(false);
    // The default engine leaves nothing out of a scene, so there is no notice to show.
    let delivered = live_ray::deliver_noting(
        render,
        |_| {},
        spec,
        tools,
        EngineSpec::default(),
        EffectsSpec::default(),
        SceneWriter::Borrower(tenure),
    );
    if !delivered {
        return;
    }
    // A failure routed from the scene's setup has already ended this request.
    if !still_current(started) {
        return;
    }
    render.start(spp.max(1));
    let scene_id = render.scene_id();
    QUEUE.with(|queue| {
        if let Some(current) = queue.borrow_mut().current.as_mut() {
            current.scene_id = scene_id;
        }
    });
}

/// Whether the request started as number `started` is still the one in flight.
fn still_current(started: u64) -> bool {
    QUEUE.with(|queue| {
        queue
            .borrow()
            .current
            .as_ref()
            .is_some_and(|current| current.started == started)
    })
}

/// A pass of the current still merged: once the scene is done, its sum goes to the pool's
/// picture Worker for the RGBA picture.
fn on_progress(ctx: &Ctx, acc: &Accumulator) {
    let Some(pool) = crate::workers::existing() else {
        return;
    };
    // While the queue holds the pool only its own scenes are traced, and a restart after a
    // Worker crash gives the request's scene a later id.
    let ours = QUEUE.with(|queue| {
        let queue = queue.borrow();
        !queue.picture_requested
            && queue
                .current
                .as_ref()
                .is_some_and(|current| current.scene_id != 0 && acc.scene_id() >= current.scene_id)
    });
    if !ours {
        return;
    }
    let render = pool.render();
    if !render.is_done() {
        return;
    }
    if let Some(warning) = acc.solve_warning() {
        show_message(ctx, MessageKind::Warning, &format!("{warning}."));
    }
    match render.request_picture(PictureKind::DenoisedLive) {
        Ok(_) => QUEUE.with(|queue| {
            let mut queue = queue.borrow_mut();
            queue.picture_requested = true;
            if let Some(current) = queue.current.as_mut() {
                current.scene_id = acc.scene_id();
            }
        }),
        // No picture can be made of it: this request fails and the queue goes on.
        Err(error) => {
            console_warn(&format!("a still picture could not be asked for: {error}"));
            fail_current(ctx);
        }
    }
}

/// Reports the request in flight without a picture and starts the next one.
fn fail_current(ctx: &Ctx) {
    let failed = QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        queue.picture_requested = false;
        let current = queue.current.take()?;
        Some((current.request.tag, queue.on_picture.clone()))
    });
    if let Some((tag, Some(callback))) = failed {
        callback(tag, None);
    }
    start_next(ctx);
}

/// The pool's answer for the current still: RGBA8 bytes of the right size become the Slint
/// image, a refusal or other bytes are a failed request. Either goes to the queue's
/// `on_picture` callback; then the next request starts.
fn on_worker_picture(ctx: &Ctx, result: PictureResult) {
    if !matches!(result.kind, PictureKind::DenoisedLive) {
        return;
    }
    let landed = QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        let ours = queue.picture_requested
            && queue
                .current
                .as_ref()
                .is_some_and(|current| current.scene_id == result.scene_id);
        if !ours {
            return None;
        }
        queue.picture_requested = false;
        let current = queue.current.take()?;
        Some((
            current.request.tag,
            current.request.spec.width,
            current.request.spec.height,
            queue.on_picture.clone(),
        ))
    });
    let Some((tag, width, height, callback)) = landed else {
        return;
    };
    let expected = u64::from(width) * u64::from(height) * 4;
    let picture = match result.bytes {
        Ok(rgba) if u64::try_from(rgba.len()).ok() == Some(expected) => {
            Some(rgba_image(width, height, &rgba))
        }
        Ok(rgba) => {
            console_warn(&format!(
                "a still picture has {} bytes, not {expected}",
                rgba.len()
            ));
            None
        }
        Err(error) => {
            console_warn(&format!("a still picture failed: {error}"));
            None
        }
    };
    if let Some(callback) = callback {
        callback(tag, picture);
    }
    start_next(ctx);
}

/// The pool failed. A scene it stopped (a Worker could not build it) fails the request of that
/// scene and the queue goes on; with a failed Worker every waiting request fails.
fn on_failure(ctx: &Ctx) {
    let scene_only = crate::workers::existing().is_some_and(|pool| {
        let render = pool.render();
        render.failed_worker_count() == 0
            && render.scene_failed()
            && QUEUE.with(|queue| {
                queue
                    .borrow()
                    .current
                    .as_ref()
                    .is_some_and(|current| current.scene_id == render.scene_id())
            })
    });
    if scene_only {
        fail_current(ctx);
    } else {
        fail_all(ctx);
    }
}

/// Another borrower took the pool (an Export PNG): the request in flight goes back to the
/// front of the queue and starts again when the pool is granted again.
fn on_lost(_ctx: &Ctx) {
    QUEUE.with(|queue| {
        let mut queue = queue.borrow_mut();
        queue.picture_requested = false;
        queue.tenure = None;
        if let Some(current) = queue.current.take() {
            queue.pending.push_front(current.request);
        }
    });
}
