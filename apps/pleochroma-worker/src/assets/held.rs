//! [`HeldAsset`]: the HDR map a coordinator holds for one job, so it can
//! answer a joined worker's `NEED_ASSET` without asking the viewer again.
//!
//! The bytes are pinned in memory for the job's lifetime, so an LRU eviction in the
//! on-disk [`AssetCache`](super::AssetCache) (another job's larger map, a write failure) cannot
//! make the coordinator lose the map mid-job and fail a joined worker's `NEED_ASSET`.

use pleochroma::renderer::env_map::EnvironmentMap;
use pleochroma_net::{messages::ContentHash, scene::HdrEnvironment};
use std::sync::Arc;

/// One job's HDR map as the coordinator holds it -- see the module doc comment.
pub struct HeldAsset {
    hdr: HdrEnvironment,
    bytes: Arc<Vec<u8>>,
    /// The decoded map, when the coordinator's own lane renders (pinned for the job).
    map: Option<Arc<EnvironmentMap>>,
}

impl HeldAsset {
    /// The map `hdr` names, whose verified `bytes` the job holds; `map` when the own lane
    /// needs it decoded.
    #[must_use]
    pub const fn new(
        hdr: HdrEnvironment,
        bytes: Arc<Vec<u8>>,
        map: Option<Arc<EnvironmentMap>>,
    ) -> Self {
        Self { hdr, bytes, map }
    }

    /// What the scene says about the map.
    #[must_use]
    pub const fn hdr(&self) -> &HdrEnvironment {
        &self.hdr
    }

    /// The map's SHA-256.
    #[must_use]
    pub const fn content_hash(&self) -> ContentHash {
        self.hdr.content_hash
    }

    /// The decoded map, if the coordinator decoded it (own lane).
    #[must_use]
    pub const fn map(&self) -> Option<&Arc<EnvironmentMap>> {
        self.map.as_ref()
    }

    /// The verified bytes, held in memory since the job resolved them (see the module doc
    /// comment).
    #[must_use]
    pub const fn bytes(&self) -> &Arc<Vec<u8>> {
        &self.bytes
    }
}
