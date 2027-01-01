//! The render Workers of the still queue's tests: what they were given, and the replies the
//! tests answer with or hold back.

use std::collections::BTreeMap;

use pleochroma::geometry::tool::ToolPrimitive;
use pleochroma_web::harness::Page;
use pleochroma_web_core::{
    host::native::workers::HeldReply,
    protocol::{FromWorker, ToWorker},
    scene::{EffectsSpec, SceneSpec},
};

use crate::{paths_stills::next_render_message, pictures::flat_chunk};

/// The most messages handled before a run counts as stuck.
pub const ROUNDS: usize = 6_000;

/// Runs the Workers until the next render message one of them is to handle is `wanted`,
/// computes it and keeps the reply back.
pub fn hold_reply(
    farm: &mut Farm,
    page: &Page,
    wanted: impl Fn(&Farm, &ToWorker) -> bool,
) -> HeldReply {
    let cancel_message = |message: &ToWorker| {
        matches!(
            message,
            ToWorker::WatchCancel { .. } | ToWorker::Cancel { .. }
        )
    };
    for _ in 0..ROUNDS {
        farm.look(page);
        let workers = page.workers();
        let waiting = workers.alive().into_iter().find(|worker| {
            workers
                .inbox(worker.id)
                .iter()
                .find(|message| !cancel_message(message))
                .is_some_and(|message| wanted(farm, message))
        });
        if let Some(worker) = waiting {
            while workers.inbox(worker.id).first().is_some_and(cancel_message) {
                let _ = workers.run_next(worker.id);
            }
            return workers.compute_next(worker.id).expect("a reply");
        }
        if !farm.step(page) {
            page.wait_ms(100);
        }
    }
    panic!("the wanted message never came");
}

/// The render Workers: chunks are answered with a flat light whose level follows the camera's
/// yaw, so two scenes give two pictures; everything else is run.
#[derive(Default)]
pub struct Farm {
    /// Pictures of this long edge are really traced.
    pub real_edge: Option<u32>,
    /// The render effects and cutting tools the Workers were given, by scene id.
    pub effects: BTreeMap<u64, EffectsSpec>,
    pub tools: BTreeMap<u64, Vec<ToolPrimitive>>,
    /// The scenes the Workers were given, by id (which rises with time).
    pub scenes: BTreeMap<u64, SceneSpec>,
    /// The HDR maps they were given, by the page's number of the map.
    pub maps: BTreeMap<u64, Vec<u8>>,
    /// Answers every PNG request with a failure.
    pub fail_pictures: bool,
}

impl Farm {
    /// Notes what waits in the Workers.
    pub fn look(&mut self, page: &Page) {
        let workers = page.workers();
        let _ = workers.boot();
        for worker in workers.alive() {
            for message in workers.inbox(worker.id) {
                match message {
                    // The first spec of an id is the render Workers' one: the picture
                    // Worker gets the same scene later, without its map.
                    ToWorker::SetScene { scene_id, spec } => {
                        self.scenes.entry(scene_id).or_insert(spec);
                    }
                    ToWorker::SetGeometryScene {
                        scene_id,
                        spec,
                        tools,
                    } => {
                        self.scenes.entry(scene_id).or_insert(spec);
                        self.tools.insert(scene_id, tools);
                    }
                    ToWorker::SetEffects { scene_id, effects } => {
                        self.effects.insert(scene_id, effects);
                    }
                    ToWorker::HdrMap { id, bytes } => {
                        self.maps.insert(id, bytes);
                    }
                    _ => {}
                }
            }
        }
    }

    /// Handles one message of a render Worker; `false` when none waits.
    pub fn step(&mut self, page: &Page) -> bool {
        self.look(page);
        let Some((id, message)) = next_render_message(page) else {
            return false;
        };
        let workers = page.workers();
        match message {
            chunk @ ToWorker::TraceChunk { scene_id, .. } => {
                let real = self.real_edge;
                let flat = self
                    .scenes
                    .get(&scene_id)
                    .filter(|spec| real != Some(spec.width.max(spec.height)));
                let Some(spec) = flat else {
                    let _ = workers.run_next(id);
                    return true;
                };
                let level = spec.camera.yaw.abs().mul_add(0.3, 0.05);
                let mut reply = flat_chunk(&chunk, spec.width * spec.height);
                if let FromWorker::ChunkResult { sums, .. } = &mut reply {
                    sums.fill([level; 3]);
                }
                workers.answer(id, reply);
            }
            ToWorker::Picture { scene_id, kind, .. } if self.fail_pictures => {
                workers.answer(
                    id,
                    FromWorker::PictureFailed {
                        scene_id,
                        kind,
                        message: "the test's encoder fails".to_owned(),
                    },
                );
            }
            _ => {
                let _ = workers.run_next(id);
            }
        }
        true
    }

    /// Runs the Workers until `done`.
    pub fn until(&mut self, page: &Page, what: &str, done: impl Fn(&Page) -> bool) {
        for _ in 0..ROUNDS {
            if done(page) {
                return;
            }
            if !self.step(page) {
                page.wait_ms(100);
            }
        }
        panic!("never: {what}");
    }

    /// The newest scene of a picture with the long edge `edge`.
    pub fn scene_of_edge(&self, edge: u32) -> Option<(u64, &SceneSpec)> {
        self.scenes
            .iter()
            .rev()
            .find(|(_, spec)| spec.width.max(spec.height) == edge)
            .map(|(id, spec)| (*id, spec))
    }
}
