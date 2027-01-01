//! The immutable scene-effects record shared with frame snapshots.

use super::SceneIdentity;
use pleochroma_net::scene::effects::SceneEffects;
use std::sync::Arc;

impl SceneIdentity {
    /// `effects` as a shared, immutable snapshot: the cached one while it equals `effects`, a
    /// new one otherwise. Rebuilt only when the live record differs, so an idle frame snapshot
    /// clones an `Arc` instead of the record's `Vec`s and `String`.
    pub(crate) fn effects_snapshot(&mut self, effects: &SceneEffects) -> Arc<SceneEffects> {
        if let Some(shared) = &self.effects_snapshot
            && **shared == *effects
        {
            return Arc::clone(shared);
        }
        let shared = Arc::new(effects.clone());
        self.effects_snapshot = Some(Arc::clone(&shared));
        shared
    }
}
