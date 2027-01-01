//! Batch visibility in the running render registry.

use crate::control::renders::{self, ActiveRenderStart, RenderGuard};

/// How the connection's running batches show in the render registry: the entry exists exactly
/// while at least one batch is unfinished, not through the idle linger after the last one.
#[derive(Default)]
pub(super) struct Listing {
    /// The entry to list, or `None` when this connection is not listed at all.
    pub(super) start: Option<ActiveRenderStart>,
    /// The live entry while a batch is unfinished.
    guard: Option<RenderGuard>,
}

impl Listing {
    /// A batch was admitted: list the connection if it is not listed yet.
    pub(super) fn running(&mut self) {
        if self.guard.is_none() {
            self.guard = self.start.clone().map(renders::begin);
        }
    }

    /// No batch is unfinished any more: take the entry off the list.
    pub(super) fn idle(&mut self) {
        self.guard = None;
    }
}

#[cfg(test)]
mod tests {
    use super::Listing;
    use crate::control::renders::{self, ActiveRenderStart};

    /// A later batch of the same session is listed again, as a render of its own with a new
    /// id, and only one entry at a time. Fails when the session keeps one entry for its whole
    /// life, or lists no second one after the first went.
    #[test]
    fn each_later_batch_gets_a_running_entry_of_its_own() {
        let book = renders::RenderBook::new(crate::serve::warmup::Tracker::new());
        let _bound = book.bind_thread();
        let mut listing = Listing {
            start: Some(ActiveRenderStart {
                device: "later-batch-test".to_owned(),
                fingerprint: String::new(),
                kind: pleochroma_net::admin::status::RenderKind::Batch,
                engine: "path".to_owned(),
                width: 4,
                height: 4,
                target: None,
                route: renders::RenderRoute::new(true, 0),
            }),
            ..Listing::default()
        };
        let listed = || -> Vec<u64> { book.snapshot().iter().map(|render| render.id).collect() };

        listing.running();
        listing.running();
        let first = listed();
        assert_eq!(first.len(), 1, "one entry while batches are unfinished");
        listing.idle();
        assert_eq!(listed(), [] as [u64; 0]);
        listing.running();
        let second = listed();
        assert_eq!(second.len(), 1, "the later batch is listed");
        assert_ne!(second, first, "as an entry of its own");
    }
}
