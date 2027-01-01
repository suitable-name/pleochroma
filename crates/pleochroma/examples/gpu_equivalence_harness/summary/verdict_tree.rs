//! Typed verdicts shared by the console, JSON report and process exit.

use pleochroma::{
    optics::raytracer::Estimator,
    renderer::gpu::frame::{FrameDispatch, FramePath},
};

use super::json_string;

pub struct DispatchEvidence {
    pub first: FrameDispatch,
    pub chunks: usize,
    pub tuples: usize,
    pub samples_per_pixel: u32,
}

impl DispatchEvidence {
    fn json(&self) -> String {
        let (path, stages) = match &self.first.path {
            FramePath::Megakernel => ("megakernel", &[][..]),
            FramePath::Staged(stages) => ("staged", stages.as_slice()),
            FramePath::Sorted => ("sorted", &[][..]),
            FramePath::LegacyWavefront => ("legacy_wavefront", &[][..]),
        };
        let estimator = match self.first.estimator {
            Estimator::Branching => "branching",
            Estimator::ExitCollection => "exit_collection",
        };
        format!(
            r#"{{ "path": "{path}", "stage_ends": {stages:?}, "estimator": "{estimator}", "pipeline_class": {}, "completed_chunks": {}, "tuples": {}, "samples_per_pixel": {} }}"#,
            self.first.pipeline_class, self.chunks, self.tuples, self.samples_per_pixel,
        )
    }
}

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) enum ProbeStatus {
    Passed,
    Failed,
    Inconclusive,
    Skipped,
}

impl ProbeStatus {
    pub(super) const fn label(self) -> &'static str {
        match self {
            Self::Passed => "passed",
            Self::Failed => "failed",
            Self::Inconclusive => "inconclusive",
            Self::Skipped => "skipped",
        }
    }
}

pub(super) struct Probe {
    pub(super) id: String,
    comparisons: usize,
    mandatory: bool,
    status: ProbeStatus,
    reason: Option<String>,
    dispatch: Option<DispatchEvidence>,
}

impl Probe {
    pub(super) fn measured(
        id: &str,
        comparisons: usize,
        passed: Option<bool>,
        detail: Option<String>,
    ) -> Self {
        let status = match passed {
            Some(true) if comparisons > 0 => ProbeStatus::Passed,
            Some(_) => ProbeStatus::Failed,
            None => ProbeStatus::Inconclusive,
        };
        let reason = detail.or_else(|| match status {
            ProbeStatus::Failed if comparisons == 0 => Some("no comparisons".to_owned()),
            ProbeStatus::Failed => Some("comparison outside its acceptance budget".to_owned()),
            _ => None,
        });
        Self {
            id: id.to_owned(),
            comparisons,
            mandatory: true,
            status,
            reason,
            dispatch: None,
        }
    }

    pub(super) fn diagnostic(id: &str, comparisons: usize, observation: String) -> Self {
        Self {
            id: id.to_owned(),
            comparisons,
            mandatory: false,
            status: ProbeStatus::Passed,
            reason: Some(observation),
            dispatch: None,
        }
    }

    pub(super) fn skipped(id: &str, reason: &str) -> Self {
        Self {
            id: id.to_owned(),
            comparisons: 0,
            mandatory: true,
            status: ProbeStatus::Skipped,
            reason: Some(reason.to_owned()),
            dispatch: None,
        }
    }

    pub(super) fn dispatch(id: &str, dispatch: DispatchEvidence) -> Self {
        let reason = format!(
            "{:?}, {:?}, class {:#x}, {} observed chunks, {} spp",
            dispatch.first.path,
            dispatch.first.estimator,
            dispatch.first.pipeline_class,
            dispatch.chunks,
            dispatch.samples_per_pixel
        );
        let mut probe =
            Self::measured(id, dispatch.tuples, Some(dispatch.chunks > 0), Some(reason));
        probe.dispatch = Some(dispatch);
        probe
    }

    pub(super) const fn passed(&self) -> bool {
        matches!(self.status, ProbeStatus::Passed)
    }

    pub(super) const fn mandatory(&self) -> bool {
        self.mandatory
    }

    pub(super) const fn accepts_group(&self) -> bool {
        !self.mandatory || self.passed()
    }

    pub(super) fn display(&self) {
        let reason = self.reason.as_deref().unwrap_or("");
        println!(
            "  {}: {} ({} comparisons) {reason}",
            self.id,
            self.status.label(),
            self.comparisons
        );
    }

    pub(super) fn json(&self) -> String {
        let reason = self
            .reason
            .as_deref()
            .map_or_else(|| "null".to_owned(), json_string);
        let dispatch = self
            .dispatch
            .as_ref()
            .map_or_else(|| "null".to_owned(), DispatchEvidence::json);
        format!(
            r#"{{ "id": {}, "mandatory": {}, "status": "{}", "comparisons": {}, "reason": {reason}, "dispatch": {dispatch} }}"#,
            json_string(&self.id),
            self.mandatory,
            self.status.label(),
            self.comparisons
        )
    }
}
