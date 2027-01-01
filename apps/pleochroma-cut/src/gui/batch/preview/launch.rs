//! What a preview batch freezes when it starts: the custom materials and color zones every
//! design is resolved against, and the lane plan its settings and mode decide.

use super::{
    engine::{LocalGpu, PreviewPipeline, pipeline_for, producer_count},
    wiring::{PreviewBatchSettings, PreviewMode},
};
use crate::{
    gui::batch::{
        batch_queue::{LanePlan, Pool, lane_totals, local_lane_count, remote_lane_count},
        stored_materials::StoredMaterials,
    },
    settings::{
        LiveComputeTarget, WorkerSettings,
        model::clamp_remote_preview_batch_size,
    },
};
use pleochroma::renderer::engine::{EngineSpec, RenderEngine};
use pleochroma_vault::db::sqlite::Database;
use std::sync::{Arc, Mutex};

/// The vault state read ONCE for the whole batch, so every design resolves a material name
/// against the same custom-material list and draws with the same zones.
pub(super) struct LaunchInputs {
    pub(super) materials: StoredMaterials,
}

impl LaunchInputs {
    /// Reads the custom materials and the stored zones.
    ///
    /// # Errors
    ///
    /// A sentence saying that no previews were generated and why: a design naming a custom
    /// material would be given a replacement while the list is unreadable.
    pub(super) fn read(db: &Mutex<Database>) -> Result<Self, String> {
        let materials = StoredMaterials::read(db)
            .map_err(|e| format!("No previews were generated: {e:#}."))?;
        Ok(Self { materials })
    }
}

/// What the settings and the mode decide about a batch before any design is resolved.
pub(super) struct PreparedBatch {
    pub(super) solid: bool,
    pub(super) ray_draft: bool,
    pub(super) engine: EngineSpec,
    pub(super) plan: LanePlan,
    /// The one remote endpoint, if one is configured and this batch may use it.
    pub(super) remote_worker: Option<WorkerSettings>,
    pub(super) pipeline: PreviewPipeline,
    pub(super) local_lane_total: u32,
    /// The largest number of remote dispatchers.
    pub(super) remote_lane_total: u32,
    /// The dispatchers started at once; the rest follow the first connection.
    pub(super) dispatchers_at_start: u32,
    pub(super) remote_batch_size: usize,
}

impl PreparedBatch {
    /// Decides the engine, the lane plan and the lane totals of a batch of `design_total`
    /// designs; takes the worker out of `settings`. It contacts nobody.
    ///
    /// # Errors
    ///
    /// A sentence saying that no previews were generated, for Remote Only without a
    /// coordinator.
    pub(super) fn new(
        settings: &mut PreviewBatchSettings,
        design_total: usize,
    ) -> Result<Self, String> {
        let solid = settings.mode == PreviewMode::Solid;
        let ray_draft = settings.mode == PreviewMode::Ray;
        let engine = if ray_draft {
            EngineSpec {
                engine: RenderEngine::RayTraced,
                ..Default::default()
            }
        } else {
            settings.engine
        };
        let local_only =
            solid || ray_draft || !crate::bridge::render_thread::remote_allowed(engine);
        // Solid pictures are cheap enough that shipping scenes to a remote would cost more than
        // drawing them, so that mode never uses it.
        let remote_worker = if local_only {
            None
        } else {
            settings.worker.take()
        };
        // See `gui::batch::batch_queue::LanePlan` for what each `LiveComputeTarget` runs.
        let target = if local_only {
            LiveComputeTarget::LocalOnly
        } else {
            settings.live_compute_target
        };
        let plan = LanePlan::for_target(target, remote_worker.is_some())
            .map_err(|none| none.sentence("No previews were generated"))?;
        let pipeline = pipeline_for(solid, ray_draft || engine.is_ray());
        let (local_lane_total, remote_lane_total) = lane_totals(
            plan,
            local_pool(pipeline, design_total),
            Pool {
                cap: remote_lane_count(settings.remote_batch_lanes),
                work: design_total,
            },
        );
        // Unless the cutter chose a count, the first connection decides about the others.
        let dispatchers_at_start = if settings.remote_batch_lanes_user_set {
            remote_lane_total
        } else {
            remote_lane_total.min(1)
        };
        Ok(Self {
            solid,
            ray_draft,
            engine,
            plan,
            remote_worker,
            pipeline,
            local_lane_total,
            remote_lane_total,
            dispatchers_at_start,
            remote_batch_size: clamp_remote_preview_batch_size(settings.remote_preview_batch_size)
                as usize,
        })
    }
}

impl PreparedBatch {
    /// The graphics card of the batch's stream, acquired once per batch: adapter acquisition and
    /// the megakernel compile are far too slow to repeat per picture. A thread of its own
    /// acquires it, so the remote dispatchers and the first local pictures start at once; it is
    /// not joined, so a batch that finishes first never waits for the compile. Nothing is
    /// acquired when no stream runs here: solid pictures, the Ray-Traced engine, `RemoteOnly`,
    /// and a build without the `gpu` feature.
    ///
    /// The second value is the refusal when that thread could not start: no stream opens then,
    /// and the local pictures of this batch are traced on the processor.
    pub(super) fn start_gpu(&self) -> (Arc<LocalGpu>, Option<std::io::Error>) {
        let gpu = Arc::new(LocalGpu::new());
        let refused = if self.plan.run_local && self.pipeline == PreviewPipeline::Stream {
            let gpu = Arc::clone(&gpu);
            crate::gui::thread_start::start_thread("preview-gpu", move || gpu.acquire()).err()
        } else {
            None
        };
        (gpu, refused)
    }
}

/// The local side of a batch over `design_total` designs. A local lane claims whole designs; the
/// Stream pipeline runs producer threads instead (`producer_count`), which claim whole designs
/// too, and its total is the one the dialog shows.
fn local_pool(pipeline: PreviewPipeline, design_total: usize) -> Pool {
    let cap = if pipeline == PreviewPipeline::Stream {
        let cores = std::thread::available_parallelism().map_or(1, std::num::NonZeroUsize::get);
        producer_count(cores)
    } else {
        local_lane_count()
    };
    Pool {
        cap,
        work: design_total,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        gui::batch::{batch_queue::NoCoordinator, preview_cache::PreviewThumbnailCache},
        settings::model::GPU_REMOTE_BATCH_LANES,
    };
    use pleochroma_cut_test_support::markdown::Page;
    use std::{io::ErrorKind, net::TcpListener};

    fn settings(target: LiveComputeTarget, mode: PreviewMode) -> PreviewBatchSettings {
        PreviewBatchSettings {
            engine: EngineSpec::default(),
            machine: pleochroma::optics::raytracer::surface::FacetingMachine::DEFAULT,
            worker: None,
            live_compute_target: target,
            preview_size: 8,
            preview_spp: 1,
            remote_batch_lanes: 4,
            remote_batch_lanes_user_set: false,
            remote_preview_batch_size: 10,
            mode,
            thumbnail_cache: PreviewThumbnailCache::for_tests(),
        }
    }

    /// The preview batch is refused before it reads anything, and only when it may use the
    /// remote at all.
    #[test]
    fn a_batch_that_cannot_start_says_why() {
        let remote_only = |mode| settings(LiveComputeTarget::RemoteOnly, mode);
        let refused = PreparedBatch::new(&mut remote_only(PreviewMode::Full), 3);
        assert_eq!(
            refused.err(),
            Some(NoCoordinator.sentence("No previews were generated"))
        );
        for mode in [PreviewMode::Solid, PreviewMode::Ray] {
            let batch = PreparedBatch::new(&mut remote_only(mode), 3).expect("a local batch");
            assert!(batch.plan.run_local, "{mode:?}");
        }
        let mut with_worker = PreviewBatchSettings {
            worker: Some(WorkerSettings::default()),
            remote_batch_lanes_user_set: true,
            ..remote_only(PreviewMode::Full)
        };
        let batch = PreparedBatch::new(&mut with_worker, 3).expect("a remote batch");
        assert!(batch.plan.run_remote && !batch.plan.run_local);
    }

    #[test]
    fn one_design_starts_one_local_lane() {
        let solid = |designs| {
            let mut local = settings(LiveComputeTarget::LocalOnly, PreviewMode::Solid);
            PreparedBatch::new(&mut local, designs).expect("a local batch")
        };
        let one = solid(1);
        assert_eq!(one.local_lane_total, 1);
        assert_eq!(one.remote_lane_total, 0);
        let many = solid(5000);
        assert_eq!(
            many.local_lane_total,
            u32::try_from(local_lane_count()).expect("a few lanes")
        );
        assert_eq!(many.remote_lane_total, 0);
        assert_eq!(local_pool(PreviewPipeline::Stream, 1).work, 1);
        assert_eq!(local_pool(PreviewPipeline::Lanes, 1).work, 1);
        assert_eq!(local_pool(PreviewPipeline::Lanes, 5000).work, 5000);
        let mut both = PreviewBatchSettings {
            worker: Some(WorkerSettings::default()),
            remote_batch_lanes_user_set: true,
            ..settings(LiveComputeTarget::Both, PreviewMode::Full)
        };
        let batch = PreparedBatch::new(&mut both, 1).expect("a batch");
        assert_eq!(batch.remote_lane_total, 1);
    }

    /// The launch dials nobody and starts with one dispatcher unless the cutter chose a number.
    #[test]
    fn preparing_a_batch_contacts_nobody() {
        let folder = tempfile::tempdir().expect("a folder");
        // With certificates in place a dial would really go out.
        let _server = pleochroma_net::tls::test_pki::loopback_mtls(folder.path());
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        listener.set_nonblocking(true).expect("a nonblocking listener");
        let worker = WorkerSettings {
            address: listener.local_addr().expect("an address").to_string(),
            cert_dir: folder.path().to_str().expect("a UTF-8 path").to_owned(),
            ..WorkerSettings::default()
        };
        for (target, user_set, designs, expected) in [
            (LiveComputeTarget::Both, false, 10, (1, 4)),
            (LiveComputeTarget::Both, true, 10, (4, 4)),
            (LiveComputeTarget::LocalOnly, false, 10, (0, 0)),
            (LiveComputeTarget::Both, false, 1, (1, 1)),
        ] {
            let mut asked = PreviewBatchSettings {
                worker: Some(worker.clone()),
                remote_batch_lanes_user_set: user_set,
                ..settings(target, PreviewMode::Full)
            };
            let batch = PreparedBatch::new(&mut asked, designs).expect("a batch");
            assert_eq!(
                (batch.dispatchers_at_start, batch.remote_lane_total),
                expected,
                "{target:?} {user_set} {designs}"
            );
            assert_eq!(
                listener.accept().map_err(|error| error.kind()).err(),
                Some(ErrorKind::WouldBlock),
                "{target:?} {user_set} {designs}: nobody dialled"
            );
        }
    }

    #[test]
    fn the_settings_page_says_when_the_other_dispatchers_start() {
        let page = Page::open("docs/settings.md");
        let count = format!("uses {GPU_REMOTE_BATCH_LANES} dispatcher instead of");
        assert!(page.flat().contains(&count), "{count}");
        assert!(page.flat().contains(
            "The first connection of the batch tells which it is; the other dispatchers start \
             after it."
        ));
    }

    /// The card is acquired for a stream on this computer and for nothing else. The one start
    /// is refused, so no row acquires a card.
    #[test]
    fn a_batch_without_a_stream_starts_no_gpu_thread() {
        let batch = |pipeline, target| PreparedBatch {
            solid: false,
            ray_draft: false,
            engine: EngineSpec::default(),
            plan: LanePlan::for_target(target, true).expect("the plan has a side"),
            remote_worker: None,
            pipeline,
            local_lane_total: 1,
            remote_lane_total: 0,
            dispatchers_at_start: 0,
            remote_batch_size: 1,
        };
        for (pipeline, target, expected) in [
            (
                PreviewPipeline::Lanes,
                LiveComputeTarget::LocalOnly,
                (false, false),
            ),
            (
                PreviewPipeline::Stream,
                LiveComputeTarget::RemoteOnly,
                (false, false),
            ),
            (
                PreviewPipeline::Stream,
                LiveComputeTarget::LocalOnly,
                (true, true),
            ),
        ] {
            let fault = crate::harness_support::refuse_next_thread("preview-gpu");
            let (_gpu, refused) = batch(pipeline, target).start_gpu();
            assert_eq!(
                (refused.is_some(), fault.reached()),
                expected,
                "{pipeline:?} {target:?}"
            );
        }
    }

    /// A refused GPU thread is handed to the caller, and no stream opens, so the batch's
    /// local pictures are traced on the processor.
    #[cfg(feature = "gpu")]
    #[test]
    fn a_refused_gpu_thread_is_handed_to_the_caller() {
        let batch = PreparedBatch {
            solid: false,
            ray_draft: false,
            engine: EngineSpec::default(),
            plan: LanePlan::for_target(LiveComputeTarget::LocalOnly, false)
                .expect("the plan has a side"),
            remote_worker: None,
            pipeline: pipeline_for(false, false),
            local_lane_total: 1,
            remote_lane_total: 0,
            dispatchers_at_start: 0,
            remote_batch_size: 1,
        };
        let fault = crate::harness_support::refuse_next_thread("preview-gpu");
        let (_gpu, refused) = batch.start_gpu();
        assert!(refused.is_some());
        assert!(fault.reached());
    }
}
