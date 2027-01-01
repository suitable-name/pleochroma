//! The UI harness's stand-in for the shader cache build: it reports progress and compiles
//! nothing, so the card's real watcher and Hide run without a graphics card.

use super::{Bar, HANDOFF, Progress, watch};
use crate::MainWindow;
use pleochroma::renderer::gpu_backend::GpuBackend;

/// A build that reports 3 of 9 fresh steps and compiles nothing, for as long as this lives.
#[must_use = "dropping it ends the build"]
pub struct ReportedBuild(());

impl Drop for ReportedBuild {
    fn drop(&mut self) {
        HANDOFF.update(|state| state.progress = Progress::default());
    }
}

/// Starts the card's watcher on a [`ReportedBuild`].
pub fn report_a_build(ui: &MainWindow) -> ReportedBuild {
    // Nothing is left pending, so no viewport waits for a device.
    HANDOFF.update(|state| {
        state.progress = Progress {
            running: true,
            ray: Bar::ready(1),
            path: Bar::running(3, 9),
            persistent: Some(true),
            fresh: true,
        };
    });
    watch(ui, GpuBackend::fresh_pipeline_compiles());
    ReportedBuild(())
}
