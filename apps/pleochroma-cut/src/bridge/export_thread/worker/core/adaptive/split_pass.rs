//! One adaptive pass over several engines: [`PassEngines`] splits the live tiles of a [`Pass`]
//! between this computer and the remote workers, traces the shares at the same time, and merges
//! them into the frame's two buffers.
//!
//! # Split
//!
//! By tile, through [`TileAssignment`]: sticky across passes (a tile keeps its engine while it
//! stays live), moved only when its engine fails.
//!
//! # Merge
//!
//! Every engine returns `(pass total, odd-sample total)` per live pixel, each formed from zero in
//! ascending sample order, and the pair is **added** to the frame's `sum` and `half_b` -- exactly
//! the step the local passes take. This computer adds its own tiles in place while the remote
//! replies are in flight; a reply is added when it arrives at the join. Each pixel belongs to one
//! tile and each tile to one engine, so the order of the additions does not matter and the frame
//! equals a local pass's. Convergence is decided afterwards, from the merged frame, by the caller
//! (`AdaptiveRun::finish_pass`), never on a worker.
//!
//! # A remote failure
//!
//! A worker that errors, goes silent, or returns pixels that do not fit what was asked is taken
//! out ([`TileAssignment::fail`]) and its tiles of **this** pass are traced here, so the pass
//! completes; its tiles then belong to the next living engine for the rest of the render. With no
//! engine of this computer to fall back on (`RemoteOnly`) the render fails instead.

use super::{
    super::super::types::AccumulationOutcome,
    assignment::TileAssignment,
    cpu_pass::{self, CpuTables, PassEnd},
    remote_lane::RemoteLane,
};
use crate::{
    bridge::{
        export_thread::{batch::ExportCtx, remote::LivePassFailure},
        progress_note::ProgressNote,
    },
    gui::thread_start::{refusal_sentence, start_scoped},
};
use glam::Vec3;
use pleochroma::renderer::{
    adaptive::{LiveTiles, Pass},
    gpu_backend::GpuAccumulate,
};
use pleochroma_net::messages::scatter_live;
use std::{
    cell::OnceCell,
    sync::atomic::{AtomicBool, Ordering},
    thread,
};

/// Traces `pass` here: on the GPU while `gpu_usable`, otherwise (or once the GPU declines) on the
/// CPU, whose tables the first pass there puts into `tables`.
pub(super) fn trace_here<'a>(
    ctx: &'a ExportCtx<'_>,
    tables: &OnceCell<CpuTables<'a>>,
    gpu_usable: &mut bool,
    pass: &Pass,
    sum: &mut [Vec3],
    half_b: &mut [Vec3],
    cancel: &AtomicBool,
) -> PassEnd {
    if pass.live.is_empty() {
        return PassEnd::Traced;
    }
    if *gpu_usable && !ctx.gpu_retired.load(Ordering::Relaxed) {
        match ctx.try_gpu_live(pass, sum, half_b, cancel) {
            GpuAccumulate::Done => return PassEnd::Traced,
            GpuAccumulate::Cancelled => return PassEnd::Cancelled,
            GpuAccumulate::Declined(reason) => {
                tracing::debug!(reason, "GPU declined, the CPU renders this pass");
                *gpu_usable = false;
            }
            GpuAccumulate::Refused(error) => {
                tracing::warn!(%error, "GPU refused the pass, the CPU renders it");
                *gpu_usable = false;
            }
        }
    }
    let tables = tables.get_or_init(|| CpuTables::of(ctx));
    cpu_pass::trace_live_pass(ctx, tables, pass, sum, half_b, cancel)
}

/// The render's early end for a pass that was not traced.
fn finished(end: PassEnd) -> Result<(), AccumulationOutcome> {
    match end {
        PassEnd::Traced => Ok(()),
        PassEnd::Cancelled => Err(AccumulationOutcome::Cancelled),
        PassEnd::Failed(why) => Err(AccumulationOutcome::Failed(why)),
    }
}

/// What a worker answered: the tiles it was asked for and what it made of them.
type Reply = (LiveTiles, Result<Vec<(Vec3, Vec3)>, LivePassFailure>);

/// The engines of one adaptive render and who traces which tile.
pub(super) struct PassEngines<'a, 'c, 'e> {
    ctx: &'a ExportCtx<'c>,
    cancel: &'a AtomicBool,
    /// Whether this computer's GPU may still be offered a share.
    gpu_usable: bool,
    /// Whether this computer takes tiles (engine 0 when it does).
    local: bool,
    assignment: TileAssignment,
    lane: RemoteLane<'e>,
    /// The tables of the CPU passes; empty while every pass ran on the graphics card.
    tables: OnceCell<CpuTables<'a>>,
}

impl<'a, 'c, 'e> PassEngines<'a, 'c, 'e> {
    /// The engines for a frame of `tiles` tiles: this computer first (unless the lane says it
    /// sits out), then the lane's workers. `gpu_usable` is whether this computer's GPU is offered
    /// its shares.
    pub(super) fn new(
        ctx: &'a ExportCtx<'c>,
        cancel: &'a AtomicBool,
        gpu_usable: bool,
        lane: RemoteLane<'e>,
        tiles: usize,
    ) -> Self {
        let local = lane.local_participates();
        let engines = usize::from(local) + lane.engines.len();
        Self {
            ctx,
            cancel,
            gpu_usable,
            local,
            assignment: TileAssignment::new(tiles, engines),
            lane,
            tables: OnceCell::new(),
        }
    }

    /// The assignment as it stands (tests read it).
    #[cfg(test)]
    pub(super) const fn assignment(&self) -> &TileAssignment {
        &self.assignment
    }

    /// The tables of the CPU passes as they stand (tests read them).
    #[cfg(test)]
    pub(super) const fn tables(&self) -> &OnceCell<CpuTables<'a>> {
        &self.tables
    }

    /// Traces every live tile of `pass` and adds the result to `sum` and `half_b`.
    ///
    /// Returns a note about a remote worker that was lost during the pass, if one was.
    ///
    /// # Errors
    ///
    /// `Cancelled` when `cancel` ended the pass; `Failed` when a remote worker failed and no
    /// engine of this computer can take over.
    pub(super) fn trace(
        &mut self,
        pass: &Pass,
        sum: &mut [Vec3],
        half_b: &mut [Vec3],
    ) -> Result<Option<ProgressNote>, AccumulationOutcome> {
        let (width, height, tile) = (pass.live.width(), pass.live.height(), pass.live.tile());
        let share = |tiles: &[u32]| Pass {
            first_sample: pass.first_sample,
            spp: pass.spp,
            live: LiveTiles::from_indices(width, height, tile, tiles.to_vec()),
        };
        let parts = self.assignment.split(pass.live.indices());
        let first_remote = usize::from(self.local);
        let samples = (pass.first_sample, pass.spp);
        let (ctx, cancel, local) = (self.ctx, self.cancel, self.local);
        let scene = self.lane.scene.as_ref();
        let assignment = &self.assignment;
        let gpu_usable = &mut self.gpu_usable;
        let engines = &mut self.lane.engines;
        let tables = &self.tables;

        let mut here = PassEnd::Traced;
        let mut replies = Vec::new();
        thread::scope(|scope| {
            let mut running = Vec::new();
            if let Some(scene) = scene {
                for (index, engine) in engines.iter_mut().enumerate() {
                    let slot = first_remote + index;
                    let tiles = parts.get(slot).map_or(&[][..], Vec::as_slice);
                    if tiles.is_empty() || !assignment.is_alive(slot) {
                        continue;
                    }
                    let live = share(tiles).live;
                    match start_scoped("export-remote-tiles", scope, move || {
                        let result = engine.trace(scene, samples, &live, cancel);
                        (live, result)
                    }) {
                        Ok(task) => running.push((slot, task)),
                        Err(error) => {
                            let why = refusal_sentence("The remote lane could not start", &error);
                            replies.push((slot, (
                                share(tiles).live,
                                Err(LivePassFailure::Broken(why)),
                            )));
                        }
                    }
                }
            }
            // This computer's share runs here while the workers trace theirs.
            if local && let Some(tiles) = parts.first().filter(|tiles| !tiles.is_empty()) {
                let mine = share(tiles);
                here = trace_here(ctx, tables, gpu_usable, &mine, sum, half_b, cancel);
            }
            for (slot, handle) in running {
                let reply = handle.join().unwrap_or_else(|_| {
                    let tiles = parts.get(slot).map_or(&[][..], Vec::as_slice);
                    (
                        share(tiles).live,
                        Err(LivePassFailure::Broken(
                            "the remote lane stopped unexpectedly".to_owned(),
                        )),
                    )
                });
                replies.push((slot, reply));
            }
        });
        finished(here)?;
        replies.sort_unstable_by_key(|(slot, _)| *slot);
        self.merge(pass, replies, sum, half_b)
    }

    /// Adds the replies of the workers to `sum` and `half_b`; the tiles of a lost one are traced
    /// here, and the note says so.
    fn merge(
        &mut self,
        pass: &Pass,
        replies: Vec<(usize, Reply)>,
        sum: &mut [Vec3],
        half_b: &mut [Vec3],
    ) -> Result<Option<ProgressNote>, AccumulationOutcome> {
        let first_remote = usize::from(self.local);
        let mut note: Option<ProgressNote> = None;
        for (slot, (live, result)) in replies {
            // Taken for every reply, so a failed one's losses are not told with a later pass.
            let lost = self.lane.engines[slot - first_remote].take_lost();
            let merged = result.and_then(|pixels| {
                if scatter_live(&live, &pixels, sum, half_b) {
                    Ok(())
                } else {
                    Err(LivePassFailure::Broken(
                        "the pixels it sent do not fit the tiles it was asked for".to_owned(),
                    ))
                }
            });
            match merged {
                Ok(()) => self.ctx.note_solve_failures(&lost),
                Err(LivePassFailure::Cancelled) => return Err(AccumulationOutcome::Cancelled),
                Err(failure) => {
                    if !self.local {
                        return Err(AccumulationOutcome::Failed(format!(
                            "The coordinator failed: {failure}"
                        )));
                    }
                    let heir = self.assignment.fail(slot);
                    let missing = Pass {
                        first_sample: pass.first_sample,
                        spp: pass.spp,
                        live,
                    };
                    finished(trace_here(
                        self.ctx,
                        &self.tables,
                        &mut self.gpu_usable,
                        &missing,
                        sum,
                        half_b,
                        self.cancel,
                    ))?;
                    let who = if heir == Some(0) {
                        "this computer traces its tiles from here on"
                    } else {
                        "its tiles move to the next computer"
                    };
                    let said = format!("The coordinator stopped ({failure}); {who}.");
                    note = ProgressNote::joined(note, Some(ProgressNote::new(said)));
                }
            }
        }
        Ok(note)
    }
}
