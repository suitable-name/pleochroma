//! The two ends of the analysis thread for a test: ask as [`super::request_metrics`] does,
//! answer as the thread does, with a result written by hand.
//!
//! Compiled for tests only (`test-fixtures`).

use pleochroma::optics::LightingPreset;
use pleochroma_editor::host_readings::HostReading;
use pleochroma_web_core::solve::{ScoredUnder, SolveResponse, host_readings::host_result};

use super::{Kind, metrics_job, worker};
use crate::app_state::AppState;

/// A metrics request that is the newest job but was not sent to the thread.
pub struct AskedMetrics(pub(super) worker::Job);

impl AskedMetrics {
    /// The head shadow and the material name of the request.
    #[must_use]
    pub fn inputs(&self) -> Option<(f32, &str)> {
        match &self.0.params {
            worker::Params::Metrics(params, _) => {
                Some((params.head_shadow_deg, params.material.name.as_str()))
            }
            worker::Params::Tilt(_) => None,
        }
    }
}

/// Makes the request for the app as it stands.
///
/// # Errors
///
/// As [`super::request_metrics`].
pub fn ask_metrics(state: &AppState) -> Result<AskedMetrics, String> {
    let (params, key, tools) = metrics_job(state)?;
    let policy = state.render.compute_policy();
    Ok(AskedMetrics(state.analysis.begin(
        Kind::Metrics,
        params,
        key,
        tools,
        policy,
    )))
}

/// Answers `asked` with `reading`, scored under the Grading tray, through the thread's own
/// conversion and acceptance.
pub fn answer_reading(state: &AppState, asked: &AskedMetrics, reading: &HostReading) {
    let tray = ScoredUnder::Preset(LightingPreset::IsoHemisphere.index());
    let response = SolveResponse::Metrics(host_result(reading, tray));
    worker::finish(
        &state.analysis.shared,
        &asked.0,
        worker::metrics_outcome(response),
    );
}
