//! The page side of the Worker pool: what the UI calls to render and to solve.
//!
//! It is built for wasm32, and natively with the feature `native-host` (or in this crate's
//! tests), where `native` stands in for the browser and a test drives it. What differs
//! between the two is behind the `port` module.
//!
//! # Use
//!
//! ```text
//! let pool = WorkerPool::new()?;                  // N render Workers + 1 solve Worker
//! pool.render().on_progress(|acc| { /* tonemap acc.sum() / acc.sample_count() */ });
//! pool.render().on_error(|message| { /* status strip */ });
//! pool.render().set_scene(spec);                  // new scene id, accumulation restarts
//! pool.render().start(DEFAULT_LIVE_SPP);          // trace until 256 spp
//! pool.render().cancel();                         // stop scheduling; in-flight results still merge
//! pool.render().on_picture(|result| { /* denoised RGBA or export PNG bytes */ });
//! pool.render().request_picture(PictureKind::DenoisedLive)?; // made in the picture Worker
//! pool.render().on_optical(|serial, result| { /* the merged pass image or why it failed */ });
//! pool.render().request_optical(serial, camera, projection, samples, (false, false))?;
//! pool.render().on_pattern_stack(|serial, result| { /* flags, stack, center figures */ });
//! pool.render().request_pattern_stack(serial)?;
//! pool.render().restart_workers()?;               // after a Worker gave up restarting
//! pool.set_hdr(id, bytes)?;                       // HDR map on render + analysis Workers
//! pool.clear_hdr()?;                              // ...and drop it again
//!
//! // The Solve Worker's jobs: the auto-solve, Optimize, Retarget and Deep Solve.
//! let response = pool.solve().solve(toml, SolveRequest::Solve).await; // in spawn_local
//! // An Optimize / Retarget search streams its progress while it runs:
//! let response = pool.solve().solve_with_progress(toml, request, |p| { /* p.message */ }).await;
//! // Every other job goes through its lane (`crate::jobs` has the rules); jobs that need
//! // no design pass `String::new()`:
//! let reply = pool.submit_job(Job {
//!     key: JobKey::Hud,
//!     design_toml: String::new(),
//!     request: SolveRequest::Metrics { params },
//!     progress: None,
//! })?;
//! let response = reply.await;                     // in spawn_local
//! ```
//!
//! # Rules the callers can rely on
//!
//! - Everything is single-threaded (the page's main thread); the types are `!Send` and
//!   cheap to clone (they are `Rc` handles).
//! - Callbacks are never run while the pool is borrowed, so a callback may call any pool
//!   method. They run from a Worker's `onmessage` (or the silence watchdog's timer) --
//!   and, for the failures a call itself finds, at the end of that call: a
//!   [`RenderPool`] method that posts to its Workers (`set_scene`, `start`,
//!   `restart_workers`, and [`WorkerPool::set_hdr`] / [`WorkerPool::clear_hdr`] through
//!   it) reports a post that failed through the error callback before it returns. A
//!   progress callback may call [`RenderPool::set_scene`] (the accumulator it is reading
//!   is replaced, not mutated).
//! - An HDR map is held by every render Worker and by the analysis Worker (the metrics
//!   HUD is scored under it); the copies together stay within the 1.5 GiB memory budget
//!   (`crate::hdr::admit_hdr`). The analysis client remembers the map, so an analysis
//!   Worker that is created after it was loaded, or replaced later, is given it too.
//! - Futures from [`SolveClient::solve`] resolve exactly once: `Ok` with the Worker's
//!   answer, or a [`crate::solve_error::SolveError`] when superseded by a newer request,
//!   cancelled, timed out (the Worker is then terminated and respawned), or the Worker
//!   crashed.
//! - Every job except the Solve Worker's (the auto-solve, Optimize, Retarget and Deep
//!   Solve) goes through [`WorkerPool::submit_job`]: the lane rules in [`crate::jobs`]
//!   decide which job runs, waits, is dropped or is refused, and a lane job never waits
//!   for the Solve Worker or stops it.
//! - A render Worker that crashes, or goes quiet for 30 s (longer for a chunk big enough
//!   to need it) while holding a chunk, is terminated and replaced, and the scene
//!   restarts; after three such replacements without a delivered chunk it stays failed
//!   for [`RenderPool::restart_workers`].
//! - Workers are loaded from [`crate::WORKER_LOADER_URL`].

mod engine;
mod gpu_events;
mod gpu_slot;
mod lanes;
#[cfg(not(target_arch = "wasm32"))]
pub mod native;
mod optical;
mod picture_worker;
mod port;
mod render_callbacks;
mod render_events;
mod render_pool;
mod render_spawn;
mod solve_client;
mod watchdog;

pub use lanes::Job;
pub use render_callbacks::{GpuEvent, PatternResult, PictureResult};
pub use render_pool::RenderPool;
pub use solve_client::{
    ANALYSIS_INACTIVITY_TIMEOUT_MS, DEFAULT_SOLVE_TIMEOUT_MS, SUPERSEDE_RESPAWN_AFTER_MS,
    SolveClient, SolveProgress,
};

use std::{cell::RefCell, rc::Rc};

use port::now_ms;

use crate::{
    hdr::{HdrAdmission, render_worker_count},
    jobs::Lane,
};

/// The HDR map the analysis Worker holds: its id and the file's bytes.
type HeldHdr = (u64, Rc<Vec<u8>>);

/// A Worker count or slot index as the `u32` the protocol carries. A page holds a handful
/// of Workers, so the saturation is unreachable.
fn slot_u32(count: usize) -> u32 {
    u32::try_from(count).unwrap_or(u32::MAX)
}

/// The whole pool: render Workers, the solve Worker, and the job lanes (each created on
/// first use; see [`crate::jobs`]).
///
/// # Why job lanes
///
/// A [`SolveClient`] runs one job at a time and a new call SUPERSEDES the running one,
/// terminating the Worker if it has run for 500 ms or more. The current-view metrics are
/// requested on every settled camera or light change, the tilt sweep and the other
/// readings run for seconds, and a figure a dialog waits for must not wait behind them.
/// So every job except the Solve Worker's goes through [`WorkerPool::submit_job`], which
/// runs it on one of three lazily spawned lane Workers ([`crate::jobs::Lane`]): the
/// analysis lane for the open design's readings (it holds the viewport's HDR map), the
/// figures lane for short answers a card or dialog waits for, and the planner lane for
/// the Rough Planner. The rules in [`crate::jobs`] decide which job runs, waits, is
/// dropped or is refused; [`WorkerPool::solve`] keeps its supersede rule for the
/// auto-solve, Optimize, Retarget and Deep Solve.
#[derive(Clone)]
pub struct WorkerPool {
    render: RenderPool,
    solve: SolveClient,
    analysis: Rc<RefCell<Option<SolveClient>>>,
    /// The map the analysis Worker is to hold (given to it when it is created, if it is
    /// not yet).
    analysis_hdr: Rc<RefCell<Option<HeldHdr>>>,
    /// The figures lane's Worker (spawned on first use): short answers a card or dialog
    /// waits for.
    figures: Rc<RefCell<Option<SolveClient>>>,
    /// The planner lane's Worker (spawned on first use): the Rough Planner's jobs.
    planner: Rc<RefCell<Option<SolveClient>>>,
    /// The job lanes' queues and running jobs ([`crate::jobs`] has the rules).
    lanes: Rc<RefCell<lanes::Lanes>>,
}

impl WorkerPool {
    /// Spawns `clamp(navigator.hardwareConcurrency - 1, 1, 8)` render Workers and one
    /// solve Worker. The Workers load in the background; calls made before they are
    /// ready are queued (a scene is sent to each render Worker as it becomes ready, a
    /// solve waits for the solve Worker).
    ///
    /// # Errors
    ///
    /// When there is no `window` or a Worker cannot be constructed (the script URL is
    /// missing, or Workers are blocked).
    pub fn new() -> Result<Self, String> {
        let cores =
            port::hardware_concurrency().ok_or("no window: the pool must run on the page")?;
        Self::with_render_workers(render_worker_count(cores))
    }

    /// Like [`Self::new`] with an explicit render-Worker count (at least 1).
    ///
    /// # Errors
    ///
    /// See [`Self::new`].
    pub fn with_render_workers(render_workers: u32) -> Result<Self, String> {
        Ok(Self {
            render: RenderPool::new(render_workers.max(1))?,
            solve: SolveClient::new()?,
            analysis: Rc::new(RefCell::new(None)),
            analysis_hdr: Rc::new(RefCell::new(None)),
            figures: Rc::new(RefCell::new(None)),
            planner: Rc::new(RefCell::new(None)),
            lanes: Rc::new(RefCell::new(lanes::Lanes::default())),
        })
    }

    /// The render side.
    #[must_use]
    pub const fn render(&self) -> &RenderPool {
        &self.render
    }

    /// The solve side.
    #[must_use]
    pub const fn solve(&self) -> &SolveClient {
        &self.solve
    }

    /// The analysis lane's Worker client (the metrics HUD, the tilt sweep, Angle Sweep,
    /// Tune's small sweep and Design Paths), spawning the Worker on the first call -- see
    /// the type's doc comment and [`crate::jobs`]. A Worker created while an HDR map is
    /// loaded is given the map before its first job.
    ///
    /// # Errors
    ///
    /// When the Worker cannot be constructed.
    pub fn analysis(&self) -> Result<SolveClient, String> {
        let hdr = self.analysis_hdr.borrow();
        Self::spawn_lazily(&self.analysis, hdr.as_ref())
    }

    /// The figures lane's Worker client (color solves, import solids, card scores, pattern
    /// measures and compare strip sides), spawning the Worker on the first call. It is never
    /// given the viewport's HDR map.
    ///
    /// # Errors
    ///
    /// When the Worker cannot be constructed.
    pub fn figures(&self) -> Result<SolveClient, String> {
        Self::spawn_lazily(&self.figures, None)
    }

    /// The planner lane's Worker client (the Rough Planner's jobs), spawning the Worker
    /// on the first call. It is never given the viewport's HDR map.
    ///
    /// # Errors
    ///
    /// When the Worker cannot be constructed.
    pub fn planner(&self) -> Result<SolveClient, String> {
        Self::spawn_lazily(&self.planner, None)
    }

    /// The Worker client of `lane`, spawning the lane's Worker on the first call.
    ///
    /// # Errors
    ///
    /// When the Worker cannot be constructed.
    pub fn lane_client(&self, lane: Lane) -> Result<SolveClient, String> {
        match lane {
            Lane::Analysis => self.analysis(),
            Lane::Figures => self.figures(),
            Lane::Planner => self.planner(),
        }
    }

    /// The client in `slot`, spawning the Worker on the first call; a Worker created
    /// with `hdr` loaded is given the map before its first job.
    fn spawn_lazily(
        slot: &RefCell<Option<SolveClient>>,
        hdr: Option<&HeldHdr>,
    ) -> Result<SolveClient, String> {
        if let Some(client) = slot.borrow().as_ref() {
            return Ok(client.clone());
        }
        let client = SolveClient::new()?;
        if let Some((id, bytes)) = hdr {
            client.set_hdr(*id, Rc::clone(bytes));
        }
        *slot.borrow_mut() = Some(client.clone());
        Ok(client)
    }

    /// Loads an HDR map under `id` on the render Workers and the analysis Worker (name it
    /// in `SceneSpec::hdr_id` and `MetricsParams::hdr_id`, and call
    /// [`RenderPool::set_scene`] afterwards).
    ///
    /// The map is never downsampled: the render Workers and the analysis Worker each hold
    /// a decoded copy, and when those would pass the 1.5 GiB budget render Workers are
    /// stopped until they fit. When the budget holds a single copy it is the render
    /// Worker's, and the analysis Worker is given none (the metrics then stay under the
    /// lighting preset: the admission's `analysis_copy` is `false`). The admission's
    /// `workers` is the new render-Worker count.
    ///
    /// # Errors
    ///
    /// The refusal text (file too large, not a Radiance file, more texels than the
    /// browser limit, or too large for even one render Worker). Nothing changes then.
    pub fn set_hdr(&self, id: u64, bytes: Vec<u8>) -> Result<HdrAdmission, String> {
        let bytes = Rc::new(bytes);
        let admission = self.render.set_hdr(id, &bytes, true)?;
        let held = admission.analysis_copy.then_some((id, bytes));
        self.hold_in_analysis(held);
        Ok(admission)
    }

    /// Drops the HDR map from every Worker and restores the full render-Worker count.
    ///
    /// # Errors
    ///
    /// When a replacement render Worker cannot be started.
    pub fn clear_hdr(&self) -> Result<(), String> {
        let cleared = self.render.clear_hdr();
        self.hold_in_analysis(None);
        cleared
    }

    /// Makes `held` the map the analysis Worker holds: given to the Worker now if there is
    /// one, and to one created later.
    fn hold_in_analysis(&self, held: Option<HeldHdr>) {
        if let Some(client) = self.analysis.borrow().as_ref() {
            match &held {
                Some((id, bytes)) => client.set_hdr(*id, Rc::clone(bytes)),
                None => client.clear_hdr(),
            }
        }
        *self.analysis_hdr.borrow_mut() = held;
    }
}
