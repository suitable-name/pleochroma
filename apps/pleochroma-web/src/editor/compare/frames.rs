//! The compare dialog's frames: the solid pair drawn on the page and the traced pair on the
//! render pool under the compare trace lease.
//!
//! Solid frames use `pleochroma_solid::preview` at the shared pose and the slot's physical
//! pixel size; the Overlay layout's difference layer comes from both pick buffers
//! (`difference_overlay`). A pose change bumps the frame generation and redraws the solid
//! pair at once; the traced pair waits for the drag's end and the settle debounce, takes the
//! `Borrower::CompareTrace` lease and traces one side then the other (the path tracer's
//! denoised picture, or the ray tracer's sum when its passes finish). A pose change while
//! tracing restarts inside the held lease; closing or Solid gives the lease back.

use std::{cell::RefCell, rc::Rc, time::Duration};

use pleochroma::{
    geometry::tool::ToolPrimitive,
    renderer::engine::{EngineSpec, RayOptions, RenderEngine},
};
use pleochroma_editor::compare_view::{
    session::{
        FrameKind, Renderer, TRACED_SETTLE_MS, TRACED_SPP, TracedProgress, pair_refusal,
        picture_stopped_text, picture_unavailable_text, traced_may_start,
    },
    sizes::{placeholder_rgba, traced_size},
};
use pleochroma_web_core::{
    display::live_rgba,
    host::PictureResult,
    protocol::PictureKind,
    render::Accumulator,
    render_lease::{Borrower, SceneWriter, Tenure},
    scene::{CameraSpec, EffectsSpec, SceneSpec, design_effects_spec, ray_refusal_of_spec},
    settings::{SceneInputs, render_material, scene_spec_with_frosting},
};
use slint::{ComponentHandle, Image, Timer, TimerMode};

use super::{push_status, with_session};

mod solid;
use crate::{
    CompareModel,
    app::Ctx,
    render::{
        gpu_gate,
        lease::{self, Handlers},
        live, live_ray, rgba_image,
    },
};
use solid::redraw_solid;

/// The frame timer of the traced debounce.
#[derive(Default)]
struct FrameRuntime {
    timer: Timer,
}

thread_local! {
    static FRAME_RT: RefCell<FrameRuntime> = RefCell::new(FrameRuntime::default());
    static TRACE: RefCell<Option<ActiveTrace>> = const { RefCell::new(None) };
}

/// A traced pair in flight.
struct ActiveTrace {
    /// The trace's tenure of the render pool.
    tenure: Tenure,
    session_id: u64,
    generation: u64,
    renderer: Renderer,
    engine: EngineSpec,
    frame_size: (u32, u32),
    side: usize,
    scene_id: Option<u64>,
    picture_requested: bool,
    images: [Option<Image>; 2],
    spp: [u32; 2],
    refusals: [Option<String>; 2],
}

/// Stops the traced timer and forgets any active trace of the closed or replaced session.
pub(super) fn reset() {
    stop_timer();
    TRACE.with(|trace| *trace.borrow_mut() = None);
}

fn stop_timer() {
    FRAME_RT.with(|rt| {
        if let Ok(rt) = rt.try_borrow() {
            rt.timer.stop();
        }
    });
}

/// Stops a pending trace and gives the compare trace lease back, so the live view resumes.
pub(super) fn release_lease(ctx: &Ctx) {
    stop_timer();
    TRACE.with(|trace| *trace.borrow_mut() = None);
    lease::release(ctx, Borrower::CompareTrace);
}

/// The engine a compare traced frame runs: the path tracer's default engine, or the ray
/// tracer with its fixed default options (8 taps, Fire).
fn engine_for(renderer: Renderer) -> EngineSpec {
    if renderer == Renderer::Ray {
        EngineSpec {
            engine: RenderEngine::RayTraced,
            ray: RayOptions::default(),
        }
    } else {
        EngineSpec::default()
    }
}

/// Schedules the traced trace after `delay` (the pose settle debounce, or the next turn).
fn schedule_traced(ctx: &Ctx, delay: Duration) {
    let c = ctx.clone();
    let wait = if delay.is_zero() {
        Duration::from_millis(1)
    } else {
        delay
    };
    FRAME_RT.with(|rt| {
        if let Ok(rt) = rt.try_borrow() {
            rt.timer
                .start(TimerMode::SingleShot, wait, move || submit_traced(&c));
        }
    });
}

/// Requests the frames of the current view: a new generation, the solid pair at once and,
/// for a traced renderer, the traced pair after `traced_delay`.
pub(super) fn request_frames(ctx: &Ctx, traced_delay: Duration) {
    let Some((ready, renderer, size, drag_held)) =
        with_session(|s| (s.compare.is_some(), s.renderer, s.size_px, s.drag_held))
    else {
        return;
    };
    if !ready {
        push_status(ctx);
        return;
    }
    with_session(|s| {
        s.frames.bump();
        s.trace_note = None;
        s.ray_notices.clear();
        s.traced_progress = if s.renderer.is_traced() {
            TracedProgress::Waiting
        } else {
            TracedProgress::Done
        };
    });
    TRACE.with(|trace| *trace.borrow_mut() = None);
    redraw_solid(ctx);
    push_status(ctx);
    if renderer.is_traced() && size.0 > 0 && size.1 > 0 {
        if !drag_held {
            schedule_traced(ctx, traced_delay);
        }
    } else {
        stop_timer();
    }
}

/// A drag on the picture began: the traced render never starts while it is held.
pub(super) fn drag_begin(_ctx: &Ctx) {
    with_session(|s| s.drag_held = true);
    stop_timer();
}

/// The drag ended: a traced render that was waiting starts after the settle debounce.
pub(super) fn drag_end(ctx: &Ctx) {
    let Some((traced, waiting, ready, size)) = with_session(|s| {
        s.drag_held = false;
        (
            s.renderer.is_traced(),
            s.traced_progress == TracedProgress::Waiting,
            s.compare.is_some(),
            s.size_px,
        )
    }) else {
        return;
    };
    let idle = TRACE.with(|trace| trace.borrow().is_none());
    if traced && waiting && ready && idle && size.0 > 0 && size.1 > 0 {
        schedule_traced(ctx, Duration::from_millis(TRACED_SETTLE_MS));
    }
}

/// The traced debounce fired: starts the traced pair, taking the compare trace lease when
/// it is not already held.
fn submit_traced(ctx: &Ctx) {
    let Some((ready, traced, size, drag_held)) = with_session(|s| {
        (
            s.compare.is_some(),
            s.renderer.is_traced(),
            s.size_px,
            s.drag_held,
        )
    }) else {
        return;
    };
    if !ready || !traced || size.0 == 0 || size.1 == 0 || !traced_may_start(drag_held) {
        return;
    }
    if lease::holder() == Some(Borrower::CompareTrace) {
        start_trace(ctx);
        return;
    }
    let handlers = Handlers {
        granted: Rc::new(on_granted as fn(&Ctx)),
        progress: Rc::new(on_progress as fn(&Ctx, &Accumulator)),
        picture: Rc::new(on_picture as fn(&Ctx, PictureResult)),
        failure: Rc::new(on_failure as fn(&Ctx)),
        lost: Rc::new(on_lost as fn(&Ctx)),
    };
    if lease::acquire(ctx, Borrower::CompareTrace, handlers).is_err() {
        let note = "The comparison waits for another render to finish.".to_owned();
        with_session(|s| {
            s.trace_note = Some(note);
            s.traced_progress = TracedProgress::Waiting;
        });
        push_status(ctx);
    }
}

/// The pool granted the lease (or granted it again after an export): trace the current
/// view, or give the lease back when the compare dialog no longer wants a trace.
fn on_granted(ctx: &Ctx) {
    let wanted = with_session(|s| {
        s.compare.is_some()
            && s.renderer.is_traced()
            && s.size_px.0 > 0
            && s.size_px.1 > 0
            && !s.drag_held
    })
    .unwrap_or(false);
    if wanted {
        start_trace(ctx);
    } else {
        lease::release(ctx, Borrower::CompareTrace);
    }
}

/// Starts tracing the current view from the before side inside the held lease.
fn start_trace(ctx: &Ctx) {
    let Some((session_id, generation, renderer, frame_size)) = with_session(|s| {
        if s.compare.is_none() || !s.renderer.is_traced() || s.size_px.0 == 0 || s.size_px.1 == 0 {
            return None;
        }
        Some((
            s.id,
            s.frames.generation(),
            s.renderer,
            traced_size(s.size_px),
        ))
    })
    .flatten() else {
        return;
    };
    let engine = engine_for(renderer);
    let Some(tenure) = lease::tenure(Borrower::CompareTrace) else {
        return;
    };
    TRACE.with(|trace| {
        *trace.borrow_mut() = Some(ActiveTrace {
            tenure,
            session_id,
            generation,
            renderer,
            engine,
            frame_size,
            side: 0,
            scene_id: None,
            picture_requested: false,
            images: [None, None],
            spp: [TRACED_SPP; 2],
            refusals: [None, None],
        });
    });
    with_session(|s| {
        if s.id == session_id {
            s.traced_progress = TracedProgress::Rendering { side: 1 };
            s.trace_note = None;
            s.ray_notices.clear();
        }
    });
    push_status(ctx);
    trace_side(ctx, generation, 0);
}

/// One side's prepared trace scene or the placeholder that stands for it.
enum Prepared {
    Placeholder,
    /// The browser cannot draw this side: the reason stands in the status line.
    Refused(&'static str),
    Scene(Box<PreparedScene>),
}

/// The parts of a prepared trace scene.
struct PreparedScene {
    spec: SceneSpec,
    tools: Vec<ToolPrimitive>,
    effects: EffectsSpec,
}

/// Prepares side `side`'s trace scene at `frame_size`, or its placeholder.
fn prepare_side(
    ctx: &Ctx,
    generation: u64,
    side: usize,
    frame_size: (u32, u32),
) -> Option<Prepared> {
    with_session(|s| {
        if s.compare.is_none() || s.frames.generation() != generation {
            return None;
        }
        let shared = s.shared_side(side)?;
        if shared.stone.planes.is_empty() || shared.material.is_err() {
            return Some(Prepared::Placeholder);
        }
        let state = &s.sides[side];
        let Some(solved) = state.solved.as_deref() else {
            return Some(Prepared::Placeholder);
        };
        let design = Rc::clone(&state.design);
        let pose = s.pose;
        let app = ctx.state.borrow();
        let mut settings = app.settings.clone();
        settings.link_material = true;
        let custom: &[pleochroma::optics::materials::GemMaterial] = &s.materials;
        let Ok(material) = render_material(&settings, Some(design.as_ref()), custom) else {
            return Some(Prepared::Placeholder);
        };
        let mut spec = scene_spec_with_frosting(
            &settings,
            &SceneInputs {
                planes: &shared.stone.planes,
                material: &material,
                custom_materials: custom,
                library: &app.custom_records,
                width: frame_size.0,
                height: frame_size.1,
                hdr_id: None,
            },
            &shared.stone.frosted,
        );
        spec.camera = CameraSpec {
            yaw: pose.yaw,
            pitch: pose.pitch,
            distance: pose.distance,
        };
        if let Some(reason) = ray_refusal_of_spec(engine_for(s.renderer), &spec) {
            return Some(Prepared::Refused(reason.message()));
        }
        let effects = design_effects_spec(
            design.as_ref(),
            Some(material.name.as_str()),
            custom,
            Some(solved),
            app.faceting_machine.into(),
        );
        let tools = shared.stone.tools.clone();
        Some(Prepared::Scene(Box::new(PreparedScene {
            spec,
            tools,
            effects,
        })))
    })
    .flatten()
}

/// Traces side `side` (0 before, 1 after) of the view `generation`.
fn trace_side(ctx: &Ctx, generation: u64, side: usize) {
    let Some((frame_size, engine, tenure)) = TRACE.with(|trace| {
        trace
            .borrow()
            .as_ref()
            .filter(|trace| trace.generation == generation)
            .map(|trace| (trace.frame_size, trace.engine, trace.tenure))
    }) else {
        return;
    };
    let Some(prepared) = prepare_side(ctx, generation, side, frame_size) else {
        return;
    };
    let scene = match prepared {
        Prepared::Scene(scene) => scene,
        Prepared::Placeholder => {
            let image = rgba_image(frame_size.0, frame_size.1, &placeholder_rgba(frame_size));
            finish_side(ctx, generation, side, image, TRACED_SPP, None);
            return;
        }
        Prepared::Refused(reason) => {
            finish_failed_side(ctx, generation, side, frame_size, reason.to_owned());
            return;
        }
    };
    let PreparedScene {
        spec,
        tools,
        effects,
    } = *scene;
    let pool = match live::ensure_pool(ctx) {
        Ok(pool) => pool,
        Err(reason) => {
            finish_failed_side(
                ctx,
                generation,
                side,
                frame_size,
                format!("The render Workers could not be started: {reason}."),
            );
            return;
        }
    };
    let render = pool.render();
    // The sentence about what this side's picture leaves out goes into the status line.
    let note = |sentence: Option<&str>| {
        with_session(|s| s.ray_notices.set(side, sentence));
    };
    let writer = SceneWriter::Borrower(tenure);
    if !live_ray::deliver_noting(render, note, spec, tools, engine, effects, writer) {
        return;
    }
    push_status(ctx);
    gpu_gate::admit_if_ready(ctx, &pool);
    let scene_id = render.scene_id();
    let current = TRACE.with(|trace| {
        let mut slot = trace.borrow_mut();
        let Some(active) = slot.as_mut() else {
            return false;
        };
        if active.generation != generation {
            return false;
        }
        active.scene_id = Some(scene_id);
        active.picture_requested = false;
        true
    });
    if !current {
        return;
    }
    render.start(TRACED_SPP);
}

/// One side's trace failed before its scene could be traced: it gets the placeholder and
/// `reason` in the status line.
fn finish_failed_side(
    ctx: &Ctx,
    generation: u64,
    side: usize,
    frame_size: (u32, u32),
    reason: String,
) {
    let image = rgba_image(frame_size.0, frame_size.1, &placeholder_rgba(frame_size));
    finish_side(ctx, generation, side, image, TRACED_SPP, Some(reason));
}

/// The step one finished side takes.
enum SideStep {
    Ignore,
    Next(u64),
    Done(Box<ActiveTrace>),
}

/// Stores side `side`'s traced image and moves to the after side or finishes the pair.
fn finish_side(
    ctx: &Ctx,
    generation: u64,
    side: usize,
    image: Image,
    spp: u32,
    refusal: Option<String>,
) {
    let step = TRACE.with(|trace| {
        let mut slot = trace.borrow_mut();
        let Some(active) = slot.as_mut() else {
            return SideStep::Ignore;
        };
        if active.generation != generation {
            return SideStep::Ignore;
        }
        if side == 0 {
            active.images[0] = Some(image);
            active.spp[0] = spp;
            active.refusals[0] = refusal;
            active.side = 1;
            active.scene_id = None;
            return SideStep::Next(active.session_id);
        }
        active.images[1] = Some(image);
        active.spp[1] = spp;
        active.refusals[1] = refusal;
        slot.take()
            .map_or(SideStep::Ignore, |active| SideStep::Done(Box::new(active)))
    });
    match step {
        SideStep::Ignore => {}
        SideStep::Next(session_id) => {
            with_session(|s| {
                if s.id == session_id {
                    s.traced_progress = TracedProgress::Rendering { side: 2 };
                }
            });
            push_status(ctx);
            trace_side(ctx, generation, 1);
        }
        SideStep::Done(completed) => finish_pair(ctx, generation, *completed),
    }
}

/// Shows a completed traced pair when it belongs to the current view.
fn finish_pair(ctx: &Ctx, generation: u64, mut completed: ActiveTrace) {
    let images = [
        completed.images[0].take().unwrap_or_default(),
        completed.images[1].take().unwrap_or_default(),
    ];
    let note = pair_refusal([completed.refusals[0].take(), completed.refusals[1].take()]);
    let spp = completed.spp;
    let session_id = completed.session_id;
    let accepted = with_session(|s| {
        if s.id != session_id {
            return false;
        }
        let renderer = s.renderer;
        if s.frames.accept(FrameKind::Traced, generation, renderer) {
            s.traced_progress = TracedProgress::Done;
            s.traced_spp = spp;
            s.trace_note = note;
            true
        } else {
            false
        }
    })
    .unwrap_or(false);
    if !accepted {
        return;
    }
    if let Some(ui) = ctx.ui.upgrade() {
        let model = ui.global::<CompareModel>();
        model.set_before_image(images[0].clone());
        model.set_after_image(images[1].clone());
    }
    push_status(ctx);
}

/// A pass merged: on the finished ray sum the side's image is made here; on the finished
/// path sum the pool's picture Worker is asked for the denoised frame.
fn on_progress(ctx: &Ctx, acc: &Accumulator) {
    let info = TRACE.with(|trace| {
        trace.borrow().as_ref().map(|trace| {
            (
                trace.session_id,
                trace.generation,
                trace.side,
                trace.renderer,
                trace.scene_id,
                trace.picture_requested,
                trace.frame_size,
            )
        })
    });
    let Some((
        session_id,
        generation,
        side,
        renderer,
        Some(scene_id),
        picture_requested,
        frame_size,
    )) = info
    else {
        return;
    };
    if acc.scene_id() != scene_id {
        return;
    }
    let live_view = with_session(|s| {
        s.id == session_id && s.frames.generation() == generation && s.renderer.is_traced()
    })
    .unwrap_or(false);
    if !live_view {
        return;
    }
    let samples = acc.sample_count();
    if samples == 0 {
        return;
    }
    let Some(pool) = crate::workers::existing() else {
        return;
    };
    let render = pool.render();
    if !render.is_done() {
        return;
    }
    if renderer == Renderer::Ray {
        let rgba = live_rgba(acc.sum(), samples);
        let image = rgba_image(acc.width(), acc.height(), &rgba);
        finish_side(ctx, generation, side, image, samples, None);
        return;
    }
    if picture_requested {
        return;
    }
    let marked = TRACE.with(|trace| {
        let mut slot = trace.borrow_mut();
        let Some(active) = slot.as_mut() else {
            return false;
        };
        if active.generation != generation || active.scene_id != Some(scene_id) {
            return false;
        }
        active.picture_requested = true;
        true
    });
    if !marked {
        return;
    }
    if let Err(error) = render.request_picture(PictureKind::DenoisedLive) {
        finish_failed_side(
            ctx,
            generation,
            side,
            frame_size,
            picture_unavailable_text(renderer, &format!("{error}.")),
        );
    }
}

/// The picture Worker's denoised traced side arrived.
fn on_picture(ctx: &Ctx, result: PictureResult) {
    if !matches!(result.kind, PictureKind::DenoisedLive) {
        return;
    }
    let info = TRACE.with(|trace| {
        trace.borrow().as_ref().map(|trace| {
            (
                trace.generation,
                trace.side,
                trace.renderer,
                trace.scene_id,
                trace.frame_size,
            )
        })
    });
    let Some((generation, side, renderer, Some(scene_id), frame_size)) = info else {
        return;
    };
    if result.scene_id != scene_id {
        return;
    }
    match result.bytes {
        Ok(bytes) if bytes.len() == frame_size.0 as usize * frame_size.1 as usize * 4 => {
            let image = rgba_image(frame_size.0, frame_size.1, &bytes);
            finish_side(ctx, generation, side, image, result.sample_count, None);
        }
        Ok(_) => finish_failed_side(
            ctx,
            generation,
            side,
            frame_size,
            picture_unavailable_text(renderer, "the picture has the wrong size."),
        ),
        Err(error) => finish_failed_side(
            ctx,
            generation,
            side,
            frame_size,
            picture_unavailable_text(renderer, &format!("{error}.")),
        ),
    }
}

/// A render Worker failed: the trace stops and the compare gives the pool back.
fn on_failure(ctx: &Ctx) {
    TRACE.with(|trace| *trace.borrow_mut() = None);
    stop_timer();
    with_session(|s| {
        s.traced_progress = TracedProgress::Done;
        s.trace_note = Some(picture_stopped_text(s.renderer));
    });
    push_status(ctx);
    lease::release(ctx, Borrower::CompareTrace);
}

/// Another borrower took the pool (an export): the half-traced side is dropped; the lease
/// comes back here through `on_granted` afterwards.
fn on_lost(ctx: &Ctx) {
    TRACE.with(|trace| *trace.borrow_mut() = None);
    stop_timer();
    with_session(|s| {
        if s.renderer.is_traced() {
            s.traced_progress = TracedProgress::Waiting;
            s.trace_note = None;
        }
    });
    push_status(ctx);
}
