//! The coordinator's batch router: how a [`Coordinator`] gets one.

use super::{Coordinator, LoadBook, Registry, Router};
use crate::{
    coordinator::{LaneTimeouts, OwnLaneSlot},
    serve::stream_hub::BatchSetup,
};
use std::sync::Arc;

impl Coordinator {
    /// The batch router, when viewers' preview batches are routed over every machine.
    ///
    /// `None` when there is no machine to route to: no own lane (not even a switched-off one
    /// that can be switched on) and no worker port.
    #[must_use]
    pub const fn batches(&self) -> Option<&Arc<Router>> {
        self.batches.as_ref()
    }

    /// Gives the coordinator its batch router, fed by the own lane (with `--render`, or when
    /// it can be switched on later) and by the joined computers.
    ///
    /// The router reads the own lane's setting each time it opens the lane, so a switch while
    /// the coordinator runs reaches it. With neither an own lane nor a worker port there is
    /// nothing to route to, and the coordinator is returned unchanged.
    ///
    /// # Errors
    ///
    /// The reason when the router's manager thread does not start: a coordinator whose router
    /// has no manager would neither place nor fail a viewer's batch, so it must not run.
    pub(crate) fn with_batches(self, setup: &Arc<BatchSetup>) -> Result<Self, String> {
        self.with_batches_from(setup, Router::new)
    }

    /// [`Self::with_batches`] with the step that starts the router given, so a test can have
    /// it fail.
    fn with_batches_from(
        mut self,
        setup: &Arc<BatchSetup>,
        start: impl FnOnce(
            Option<Arc<Registry>>,
            Option<(Arc<OwnLaneSlot>, Arc<BatchSetup>)>,
            Arc<LoadBook>,
            LaneTimeouts,
        ) -> Result<Arc<Router>, String>,
    ) -> Result<Self, String> {
        let own_possible = self.own.is_switchable() || self.own().is_some();
        if !own_possible && self.registry.is_none() {
            return Ok(self);
        }
        let own = own_possible.then(|| (Arc::clone(&self.own), Arc::clone(setup)));
        tracing::info!(
            "coordinator: the batch router is on (own lane: {}, worker port: {})",
            self.own().is_some(),
            self.registry.is_some()
        );
        self.batches = Some(start(
            self.registry.clone(),
            own,
            Arc::clone(&self.load),
            self.job_config().lane,
        )?);
        Ok(self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{cli::ComputeMode, coordinator::OwnLaneSetup};
    use pleochroma::renderer::gpu_backend::GpuBackend;

    /// A router that does not start fails the coordinator's start with its reason. Fails when
    /// the error is swallowed and the coordinator goes on without a router.
    #[test]
    fn a_router_that_does_not_start_fails_the_coordinator_with_its_reason() {
        let own = OwnLaneSetup {
            gpu: Arc::new(GpuBackend::disabled()),
            threads: 1,
            compute_mode: ComputeMode::OnlyCpu,
        };
        let started = Coordinator::new(None, Some(own), 0, 1 << 30)
            .with_batches_from(&Arc::new(BatchSetup::default()), |_, _, _, _| {
                Err("the batch router thread did not start: refused".to_owned())
            });
        let why = started.err().expect("the coordinator does not start");
        assert_eq!(why, "the batch router thread did not start: refused");
    }
}
