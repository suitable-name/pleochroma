//! One still picture rendered on the render Workers, for File > Export PNG and for the still
//! queue: the same frozen [`StillScene`] goes through the same steps for both.
//!
//! # Pipeline
//!
//! 1. The run asks for the render lease as its borrower: `Borrower::Export` (refused while a
//!    render job renders) or `Borrower::RenderJob` (waits for anyone).
//! 2. Once granted, the scene goes to the pool (with a queued job's own HDR map), in the
//!    borrower's tenure of it, and is traced to its samples ([`RunEvent::Progress`]).
//! 3. The finished sum goes to the pool's picture Worker (`request_picture(Png)`), which runs
//!    the desktop's still export -- `tonemap_accumulation` for the color space, then
//!    `encode_png_with_icc` (`display::export_png`), after the live view's denoise when the
//!    scene asks for it -- off the page's thread. `pleochroma-web-core`'s
//!    `display::tests::web_export_bytes_equal_the_desktop_export_for_a_fixed_sum` pins the
//!    bytes to the desktop's calls.
//! 4. With Optical Diagnostics, the banded pass runs before the lease goes back (`bands`).
//! 5. The run gives the lease back (the live render resumes, or a waiting borrower
//!    continues) and then reports [`RunEvent::Finished`], so a download follows the release.
//!
//! Denoising a still needs about 100 bytes per pixel in the Worker (the sum, the guides and
//! the denoiser's buffers), so it is offered up to
//! [`MAX_DENOISE_PIXELS`](pleochroma_web_core::display::MAX_DENOISE_PIXELS).

mod bands;
mod capture;

pub use bands::{on_optical, wants_optical};
pub use capture::{CaptureOptions, capture, design_title, in_material, with_map};

use std::{cell::RefCell, rc::Rc};

use pleochroma_web_core::{
    host::PictureResult,
    protocol::PictureKind,
    render::Accumulator,
    render_lease::{Borrower, SceneWriter},
    still_queue::record::StillScene,
};

use super::{
    lease::{self, Handlers},
    live, live_ray, now_ms, optical,
};
use crate::{
    app::Ctx,
    io::download::{MIME_ASC, MIME_PNG},
    platform::out,
};

/// Where the HDR map of a scene that has one comes from.
pub enum RunMap {
    /// The scene already names the map the Workers hold (Export PNG).
    Live,
    /// A queued job's own stored bytes, given to the Workers when the run starts.
    Stored(Vec<u8>),
}

/// Why a run made no picture.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    /// A render Worker stopped.
    WorkerStopped,
    /// Anything else, in words.
    Failed(String),
}

/// A finished picture.
pub struct StillOutput {
    /// The PNG file.
    pub png: Vec<u8>,
    /// The diagnostics' companion text, when the scene asks for them.
    pub companion: Option<String>,
    /// The render time.
    pub seconds: f64,
    /// The accumulator's warning about light lost to failed field solves.
    pub solve_warning: Option<String>,
}

/// What a run tells whoever started it.
pub enum RunEvent {
    /// The status line and the progress from 0 to 1.
    Progress {
        /// The status line.
        text: String,
        /// How far.
        fraction: f32,
    },
    /// The run ended and the lease is given back.
    Finished(Result<StillOutput, RunError>),
}

/// Receives a run's events.
pub type OnRun = Rc<dyn Fn(&Ctx, RunEvent)>;

/// One run, from the request of the lease to its end.
struct Run {
    borrower: Borrower,
    /// Tells this run from an earlier one of the same borrower.
    serial: u64,
    scene: Rc<StillScene>,
    map: Option<Rc<Vec<u8>>>,
    /// The pool's scene of the run.
    scene_id: u64,
    started_ms: f64,
    /// The render time, once the picture is there.
    seconds: f64,
    encoding: bool,
    solve_warning: Option<String>,
    pass: Option<bands::Pass>,
    events: OnRun,
}

thread_local! {
    static RUNS: RefCell<Vec<Run>> = const { RefCell::new(Vec::new()) };
}

/// Lends the run `serial` of `borrower` to `change`; `None` when it has ended.
fn with_run<R>(borrower: Borrower, serial: u64, change: impl FnOnce(&mut Run) -> R) -> Option<R> {
    RUNS.with(|runs| {
        runs.borrow_mut()
            .iter_mut()
            .find(|run| run.borrower == borrower && run.serial == serial)
            .map(change)
    })
}

/// The pass of the run waiting for diagnostics band `serial`, taken out of it.
fn take_run_pass(serial: u64) -> Option<(Borrower, u64, bands::Pass, Rc<StillScene>)> {
    RUNS.with(|runs| {
        runs.borrow_mut().iter_mut().find_map(|run| {
            if run.pass.as_ref().is_some_and(|pass| pass.serial == serial) {
                let pass = run.pass.take()?;
                Some((run.borrower, run.serial, pass, Rc::clone(&run.scene)))
            } else {
                None
            }
        })
    })
}

fn remove(borrower: Borrower, serial: Option<u64>) -> Option<Run> {
    RUNS.with(|runs| {
        let mut runs = runs.borrow_mut();
        let at = runs.iter().position(|run| {
            run.borrower == borrower && serial.is_none_or(|serial| run.serial == serial)
        })?;
        Some(runs.remove(at))
    })
}

/// Whether `borrower` has a run that has not ended (it may still wait for the pool).
pub fn running(borrower: Borrower) -> bool {
    RUNS.with(|runs| runs.borrow().iter().any(|run| run.borrower == borrower))
}

/// Starts rendering `scene` for `borrower`, replacing that borrower's earlier run.
///
/// # Errors
///
/// The borrower that keeps the pool: nothing was started.
pub fn start(
    ctx: &Ctx,
    borrower: Borrower,
    scene: StillScene,
    map: RunMap,
    events: OnRun,
) -> Result<(), Borrower> {
    cancel(ctx, borrower);
    let serial = optical::next_serial();
    let map = match map {
        RunMap::Live => None,
        RunMap::Stored(bytes) => Some(Rc::new(bytes)),
    };
    RUNS.with(|runs| {
        runs.borrow_mut().push(Run {
            borrower,
            serial,
            scene: Rc::new(scene),
            map,
            scene_id: u64::MAX,
            started_ms: now_ms(),
            seconds: 0.0,
            encoding: false,
            solve_warning: None,
            pass: None,
            events,
        });
    });
    let handlers = Handlers {
        granted: Rc::new(move |ctx: &Ctx| granted(ctx, borrower, serial)),
        progress: Rc::new(move |ctx: &Ctx, acc: &Accumulator| {
            on_progress(ctx, borrower, serial, acc);
        }),
        picture: Rc::new(move |ctx: &Ctx, result: PictureResult| {
            on_picture(ctx, borrower, serial, result);
        }),
        failure: Rc::new(move |ctx: &Ctx| {
            finish(ctx, borrower, serial, Err(RunError::WorkerStopped));
        }),
        // Neither borrower of a still is ever preempted.
        lost: Rc::new(|_| {}),
    };
    lease::acquire(ctx, borrower, handlers).inspect_err(|_| {
        remove(borrower, Some(serial));
    })
}

/// Ends the run of `borrower` without a report and gives the lease back, or withdraws the
/// request for it.
pub fn cancel(ctx: &Ctx, borrower: Borrower) {
    if remove(borrower, None).is_some() {
        lease::release(ctx, borrower);
    }
}

/// Ends the run `serial`: the lease goes back first, then the report.
fn finish(ctx: &Ctx, borrower: Borrower, serial: u64, result: Result<StillOutput, RunError>) {
    let Some(run) = remove(borrower, Some(serial)) else {
        return;
    };
    lease::release(ctx, borrower);
    (run.events)(ctx, RunEvent::Finished(result));
}

/// Reports the status line of run `serial`.
fn set_status(ctx: &Ctx, borrower: Borrower, serial: u64, text: &str, fraction: f32) {
    if let Some(events) = with_run(borrower, serial, |run| Rc::clone(&run.events)) {
        events(
            ctx,
            RunEvent::Progress {
                text: text.to_owned(),
                fraction,
            },
        );
    }
}

/// The pool is this run's: set the scene and start tracing.
fn granted(ctx: &Ctx, borrower: Borrower, serial: u64) {
    let Some((scene, map)) = with_run(borrower, serial, |run| {
        (Rc::clone(&run.scene), run.map.clone())
    }) else {
        lease::release(ctx, borrower);
        return;
    };
    // Ends the run; nothing happens when a failure routed from the setup ended it already.
    let fail = |error: RunError| finish(ctx, borrower, serial, Err(error));
    let lost = || RunError::Failed("The renderer could not take the picture's scene.".to_owned());
    let Some(tenure) = lease::tenure(borrower) else {
        return fail(lost());
    };
    let pool = match live::ensure_pool(ctx) {
        Ok(pool) => pool,
        Err(error) => return fail(RunError::Failed(error)),
    };
    if pool.render().failed_worker_count() > 0 {
        return fail(RunError::WorkerStopped);
    }
    let mut spec = scene.spec.clone();
    if let Some(bytes) = map {
        match live::borrow_map(&pool, bytes.as_ref().clone()) {
            Ok(id) => spec.hdr_id = Some(id),
            Err(error) => {
                return fail(RunError::Failed(format!(
                    "The HDR map of this job cannot light the render: {error}"
                )));
            }
        }
    }
    let render = pool.render();
    let delivered = live_ray::deliver(
        ctx,
        render,
        spec,
        scene.tools.clone(),
        scene.engine,
        scene.effects.clone(),
        SceneWriter::Borrower(tenure),
    );
    if !delivered {
        return fail(lost());
    }
    let scene_id = render.scene_id();
    // A failure routed from the scene's setup has already ended this run.
    if with_run(borrower, serial, |run| run.scene_id = scene_id).is_none() {
        return;
    }
    super::gpu_gate::admit_if_ready(ctx, &pool);
    render.start(scene.samples);
    let text = if scene.engine.is_ray() {
        live_ray::progress(0, scene.samples)
    } else {
        format!("Rendering 0/{} spp...", scene.samples)
    };
    set_status(ctx, borrower, serial, &text, 0.0);
}

/// A pass of the run merged.
fn on_progress(ctx: &Ctx, borrower: Borrower, serial: u64, acc: &Accumulator) {
    // The pool traces nothing but the run's scene while the run holds it (it only reports
    // its current scene's passes), but it restarts that scene under a new id when it replaces
    // a crashed Worker: follow the id, so the restarted render still finishes.
    let Some((wanted, started, encoding, ray)) = with_run(borrower, serial, |run| {
        if !run.encoding {
            run.scene_id = acc.scene_id();
            run.solve_warning = acc.solve_warning();
        }
        (
            run.scene.samples,
            run.started_ms,
            run.encoding,
            run.scene.engine.is_ray(),
        )
    }) else {
        return;
    };
    if encoding {
        return;
    }
    let samples = acc.sample_count();
    let seconds = (now_ms() - started) / 1000.0;
    let text = if ray {
        live_ray::progress(samples, wanted)
    } else {
        format!("Rendering {samples}/{wanted} spp \u{b7} {seconds:.0} s")
    };
    set_status(
        ctx,
        borrower,
        serial,
        &text,
        samples as f32 / wanted.max(1) as f32,
    );
    if crate::workers::existing().is_some_and(|pool| pool.render().is_done()) {
        encode(ctx, borrower, serial);
    }
}

/// The samples are all in: tone map, (denoise,) encode in a Worker.
fn encode(ctx: &Ctx, borrower: Borrower, serial: u64) {
    let Some(pool) = crate::workers::existing() else {
        return;
    };
    let Some((color_space, denoise)) = with_run(borrower, serial, |run| {
        run.encoding = true;
        (run.scene.color_space, run.scene.denoise)
    }) else {
        return;
    };
    let kind = PictureKind::Png {
        color_space,
        denoise,
    };
    match pool.render().request_picture(kind) {
        Ok(_) => set_status(
            ctx,
            borrower,
            serial,
            if denoise {
                "Denoising and encoding the PNG..."
            } else {
                "Encoding the PNG..."
            },
            1.0,
        ),
        Err(error) => finish(ctx, borrower, serial, Err(RunError::Failed(error))),
    }
}

/// The Worker's PNG; any other picture of the pool is not the run's.
fn on_picture(ctx: &Ctx, borrower: Borrower, serial: u64, result: PictureResult) {
    if !matches!(result.kind, PictureKind::Png { .. }) {
        return;
    }
    let scene_id = result.scene_id;
    let Some((optical_pass, seconds, solve_warning)) = with_run(borrower, serial, |run| {
        (run.scene_id == scene_id).then(|| {
            run.seconds = (now_ms() - run.started_ms) / 1000.0;
            (
                run.scene.optical.is_some(),
                run.seconds,
                run.solve_warning.clone(),
            )
        })
    })
    .flatten() else {
        return;
    };
    match result.bytes {
        Ok(png) if optical_pass => bands::start(ctx, borrower, serial, &png),
        Ok(png) => {
            let output = StillOutput {
                png,
                companion: None,
                seconds,
                solve_warning,
            };
            finish(ctx, borrower, serial, Ok(output));
        }
        Err(error) => finish(ctx, borrower, serial, Err(RunError::Failed(error))),
    }
}

/// The desktop's companion text file name: the picture's extension replaced by `optical.txt`.
fn companion_file_name(file_name: &str) -> String {
    let stem = file_name
        .rsplit_once('.')
        .map_or(file_name, |(stem, _)| stem);
    format!("{stem}.optical.txt")
}

/// What the browser did not take, with its reason.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeliveryError {
    /// The picture, so nothing was downloaded.
    Picture(String),
    /// Only the companion text file; the picture was downloaded.
    Companion(String),
}

impl std::fmt::Display for DeliveryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Picture(reason) => write!(f, "The download failed: {reason}"),
            Self::Companion(reason) => write!(
                f,
                "The picture was downloaded, but its text file was not: {reason}"
            ),
        }
    }
}

/// Hands the picture and, with diagnostics, its companion text file to the browser.
///
/// # Errors
///
/// The browser took neither, or only the picture.
pub fn deliver_files(file_name: &str, output: &StillOutput) -> Result<(), DeliveryError> {
    out::download(file_name, MIME_PNG, &output.png).map_err(DeliveryError::Picture)?;
    if let Some(text) = &output.companion {
        out::download(&companion_file_name(file_name), MIME_ASC, text.as_bytes())
            .map_err(DeliveryError::Companion)?;
    }
    Ok(())
}
