//! The Render Workers' side of a picture for the tests of what lies over it: trace chunks are
//! answered with flat light, every other message is run.

use std::collections::BTreeMap;

use pleochroma_web::{RenderModel, harness::Page};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, ToWorker},
    render::partition_len,
};
use slint::ComponentHandle;

/// Chunks of the newest scene answered per [`Tracer::picture`]: at least one whole pass.
const CHUNKS: usize = 12;

/// The answer to the chunk request `chunk` of a frame of `pixels` pixels: flat light.
pub fn flat_chunk(chunk: &ToWorker, pixels: u32) -> FromWorker {
    let &ToWorker::TraceChunk {
        scene_id,
        first_pixel,
        stride,
        sample_offset,
        spp,
    } = chunk
    else {
        panic!("a chunk request, got {chunk:?}");
    };
    let own = partition_len(pixels, first_pixel, stride);
    FromWorker::ChunkResult {
        scene_id,
        first_pixel,
        stride,
        sample_offset,
        spp,
        sums: vec![[0.2; 3]; usize::try_from(own).expect("a small count")],
        elapsed_ms: 1.0,
    }
}

/// The pixel counts of the scenes the Workers were given.
#[derive(Default)]
pub struct Tracer {
    pixels: BTreeMap<u64, u32>,
}

impl Tracer {
    /// The first message waiting in any Worker that this round may handle.
    fn next(&self, page: &Page, traced: usize) -> Option<(WorkerId, ToWorker)> {
        let workers = page.workers();
        let newest = self.pixels.keys().next_back().copied();
        workers.alive().into_iter().find_map(|worker| {
            workers
                .inbox(worker.id)
                .into_iter()
                .find(|message| match message {
                    ToWorker::WatchCancel { .. } | ToWorker::Cancel { .. } => false,
                    ToWorker::TraceChunk { scene_id, .. } => {
                        traced < CHUNKS || Some(*scene_id) != newest
                    }
                    _ => true,
                })
                .map(|message| (worker.id, message))
        })
    }

    /// Runs the Workers until the newest scene has a picture on screen.
    pub fn picture(&mut self, page: &Page) {
        page.wait_ms(500);
        let mut traced = 0;
        let mut idle = 0;
        for _ in 0..600 {
            let workers = page.workers();
            let _ = workers.boot();
            let Some((id, message)) = self.next(page, traced) else {
                idle += 1;
                if idle > 5 {
                    break;
                }
                page.wait_ms(100);
                continue;
            };
            idle = 0;
            match message {
                ToWorker::SetScene { scene_id, ref spec }
                | ToWorker::SetGeometryScene {
                    scene_id, ref spec, ..
                } => {
                    self.pixels.insert(scene_id, spec.width * spec.height);
                    let _ = workers.run_next(id);
                }
                chunk @ ToWorker::TraceChunk { scene_id, .. } => {
                    let Some(&pixels) = self.pixels.get(&scene_id) else {
                        let _ = workers.run_next(id);
                        continue;
                    };
                    if self.pixels.keys().next_back() == Some(&scene_id) {
                        traced += 1;
                    }
                    workers.answer(id, flat_chunk(&chunk, pixels));
                }
                _ => {
                    let _ = workers.run_next(id);
                }
            }
        }
        page.wait_ms(500);
    }

    /// Handles `message`, the oldest of `worker`: a chunk of a scene seen here is answered
    /// without tracing it, anything else is run.
    pub fn pass_by(&self, page: &Page, worker: WorkerId, message: &ToWorker) {
        let workers = page.workers();
        if let ToWorker::TraceChunk { scene_id, .. } = message
            && let Some(&pixels) = self.pixels.get(scene_id)
        {
            workers.answer(worker, flat_chunk(message, pixels));
        } else {
            let _ = workers.run_next(worker);
        }
    }

    /// A chunk request of the newest scene still waiting, with its scene's pixel count.
    pub fn waiting_chunk(&self, page: &Page) -> Option<(WorkerId, ToWorker, u32)> {
        let workers = page.workers();
        let (&scene, &pixels) = self.pixels.iter().next_back()?;
        workers.alive().into_iter().find_map(|worker| {
            workers
                .inbox(worker.id)
                .into_iter()
                .find(|message| {
                    matches!(message, ToWorker::TraceChunk { scene_id, .. } if *scene_id == scene)
                })
                .map(|message| (worker.id, message, pixels))
        })
    }
}

/// The size of the picture on screen; `(0, 0)` when there is none.
pub fn picture_size(page: &Page) -> (u32, u32) {
    let size = page.ui().global::<RenderModel>().get_frame().size();
    (size.width, size.height)
}
