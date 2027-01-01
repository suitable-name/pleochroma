//! The state the lanes of one test batch share, built in one place: a new field of
//! [`LaneShared`] is added here once.

use super::{
    BatchContext, DesignAccum, LaneShared, LiveProgress, PreviewItem, PreviewPipeline, Tally,
    build_items,
};
use crate::gui::batch::{batch_queue::WorkQueue, preview_cache::PreviewThumbnailCache};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, atomic::AtomicBool},
};

/// The state the lanes of one test batch share, owned.
pub(in crate::gui::batch::preview) struct LaneParts {
    pub queue: Arc<WorkQueue<PreviewItem>>,
    pub design_state: Mutex<HashMap<i64, DesignAccum>>,
    pub tally: Tally,
    pub progress: Arc<Mutex<LiveProgress>>,
    pub cancel: Arc<AtomicBool>,
    cache: PreviewThumbnailCache,
    design_total: u32,
}

impl LaneParts {
    /// The parts of a batch over `entry_ids`, both views of each queued.
    pub fn new(entry_ids: &[i64]) -> Self {
        Self {
            queue: Arc::new(WorkQueue::new(build_items(entry_ids))),
            design_state: Mutex::new(HashMap::new()),
            tally: Tally::default(),
            progress: Arc::new(Mutex::new(LiveProgress::default())),
            cancel: Arc::new(AtomicBool::new(false)),
            cache: PreviewThumbnailCache::for_tests(),
            design_total: u32::try_from(entry_ids.len()).expect("a test holds few designs"),
        }
    }

    /// The shared state over these parts: one remote lane, no local one, requests of ten.
    pub fn shared<'a>(&'a self, ctx: &'a BatchContext<'a>) -> LaneShared<'a> {
        LaneShared {
            ctx,
            queue: &self.queue,
            design_state: &self.design_state,
            tally: &self.tally,
            progress: &self.progress,
            cancel: &self.cancel,
            design_total: self.design_total,
            local_lane_total: 0,
            remote_lane_total: 1,
            remote_batch_size: 10,
            pipeline: PreviewPipeline::Lanes,
            sit_out_toasted: AtomicBool::new(false),
            remote_over: std::sync::OnceLock::new(),
            thumbnail_cache: &self.cache,
        }
    }
}
