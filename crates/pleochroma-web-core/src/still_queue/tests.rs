//! Fixtures of the still queue's tests: a small scene and stores that run commits the way the
//! app's transaction does.

use std::collections::BTreeMap;

use pleochroma::{
    optics::raytracer::LightingPreset, render_setup::Backdrop, renderer::engine::EngineSpec,
};

use super::{
    commit::{Commit, Conflict, StoredRow},
    plan::{Command, NewStill, Refusal, Situation},
    queue::{StillQueue, Stored},
    record::{STILL_RECORD_VERSION, StillMeta, StillScene},
};
use crate::scene::{
    CameraSpec, EffectsSpec, FinishSpec, LightingSpec, MaterialSpec, PlaneData, SceneSpec,
};

mod commands;
mod records;
mod runs;

const NOW: Situation = Situation {
    now_ms: 1_000,
    owned_elsewhere: false,
};
const OTHER_TAB: Situation = Situation {
    now_ms: 1_000,
    owned_elsewhere: true,
};

/// A cube of side 2 lit by the daylight preset: 64 x 48, 16 samples, 4 bounces, sRGB.
fn scene() -> StillScene {
    let face = |normal: [f32; 3]| PlaneData { normal, d: -1.0 };
    StillScene {
        version: STILL_RECORD_VERSION,
        design_title: "Round".to_string(),
        spec: SceneSpec {
            planes: vec![
                face([1.0, 0.0, 0.0]),
                face([-1.0, 0.0, 0.0]),
                face([0.0, 1.0, 0.0]),
                face([0.0, -1.0, 0.0]),
                face([0.0, 0.0, 1.0]),
                face([0.0, 0.0, -1.0]),
            ],
            finishes: FinishSpec::AllPolished,
            material: MaterialSpec::catalogue("Diamond"),
            camera: CameraSpec {
                yaw: 0.35,
                pitch: 1.15,
                distance: 3.0,
            },
            lighting: LightingSpec::new(
                LightingPreset::Daylight,
                1.0,
                0.8,
                1.2,
                Backdrop::from_index(2),
                16.0,
            ),
            max_bounces: 4,
            width: 64,
            height: 48,
            hdr_id: None,
        },
        tools: Vec::new(),
        engine: EngineSpec::default(),
        effects: EffectsSpec::default(),
        samples: 16,
        color_space: 0,
        denoise: false,
        optical: None,
        map: None,
    }
}

fn enqueue_of(scene: StillScene, map: Option<Vec<u8>>) -> Command {
    Command::Enqueue(Box::new(NewStill {
        scene,
        file_name: "gem.png".to_string(),
        map,
    }))
}

/// The four stores, and the queue that reads them.
#[derive(Default)]
struct Page {
    jobs: BTreeMap<i64, String>,
    scenes: BTreeMap<i64, String>,
    maps: BTreeMap<String, Vec<u8>>,
    next_id: Option<i64>,
    queue: StillQueue,
}

impl Page {
    /// What the app's transaction does with `commit`.
    fn store(&mut self, commit: &Commit) -> Result<(), Conflict> {
        let jobs = &self.jobs;
        commit.check(self.next_id, |id| {
            StoredRow::of(jobs.get(&id).map(String::as_str))
        })?;
        for copy in &commit.copy_scenes {
            let text = self.scenes[&copy.from].clone();
            self.scenes.insert(copy.to, text);
        }
        for (id, text) in &commit.put_scenes {
            self.scenes.insert(*id, text.clone());
        }
        for put in &commit.put_metas {
            self.jobs.insert(put.meta.id, put.text.clone());
        }
        for (sha, bytes) in &commit.put_maps {
            self.maps.insert(sha.clone(), bytes.clone());
        }
        for delete in &commit.delete_rows {
            self.jobs.remove(&delete.id);
            self.scenes.remove(&delete.id);
        }
        for sha in &commit.delete_maps {
            self.maps.remove(sha);
        }
        if commit.next_id.is_some() {
            self.next_id = commit.next_id;
        }
        Ok(())
    }

    fn run_as(&mut self, command: Command, situation: Situation) -> Result<Commit, Refusal> {
        let commit = self.queue.plan(command, situation)?;
        self.store(&commit).expect("no other tab wrote");
        self.queue.apply(&commit);
        Ok(commit)
    }

    fn run(&mut self, command: Command) -> Commit {
        self.run_as(command, NOW).expect("the command applies")
    }

    fn add(&mut self) {
        self.run(enqueue_of(scene(), None));
    }

    /// Three waiting jobs, ids 1, 2 and 3.
    fn three() -> Self {
        let mut page = Self::default();
        for _ in 0..3 {
            page.add();
        }
        page
    }

    fn stored(&self) -> Stored {
        Stored {
            jobs: self.jobs.iter().map(|(id, t)| (*id, t.clone())).collect(),
            maps: self.maps.keys().cloned().collect(),
            next_id: self.next_id,
        }
    }

    /// The page loaded again from the same stores; the load's commit is run.
    fn reload(&mut self, owned_elsewhere: bool) {
        let (queue, commit) = StillQueue::load(self.stored(), owned_elsewhere);
        self.queue = queue;
        self.store(&commit).expect("the load commits");
        self.queue.apply(&commit);
    }

    fn ids(&self) -> Vec<i64> {
        self.queue.rows().iter().map(|row| row.id).collect()
    }

    fn meta(&self, id: i64) -> &StillMeta {
        self.queue.row(id).expect("the job is listed")
    }

    fn states(&self) -> Vec<&str> {
        self.queue.rows().iter().map(|r| r.state.as_str()).collect()
    }

    /// Starts the queue and its first waiting job.
    fn render_next(&mut self) -> (i64, u32) {
        self.run(Command::StartQueue);
        self.run(Command::BeginNext).started.expect("a job starts")
    }
}
