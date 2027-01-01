mod lane;
mod manager;
mod place;
mod queue;
mod state;

use crate::test_support::tiny_scene;
use pleochroma_net::messages::BatchItem;

/// One 4x4 item with the given id and 8 samples.
fn item(item_id: u32) -> BatchItem {
    BatchItem {
        item_id,
        scene: tiny_scene(),
        first_sample: 0,
        samples: 8,
        width: 4,
        height: 4,
    }
}

/// One 4x4 item per id.
fn items(ids: &[u32]) -> Vec<BatchItem> {
    ids.iter().map(|&id| item(id)).collect()
}
