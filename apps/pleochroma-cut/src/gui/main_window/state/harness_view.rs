//! For the UI harness: results written by hand, delivered to the view card through the
//! receiver the render thread uses.

use super::view_receiver;
use crate::{
    MainWindow, ViewportModel,
    bridge::render_thread::{ViewFigures, ViewScoredUnder},
};
use pleochroma::{color::metrics::GemOpticalMetrics, optics::raytracer::LightingPreset};
use slint::ComponentHandle;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// A result written by hand is on the card of the window that is open.
static HAND_RESULT_SHOWN: AtomicBool = AtomicBool::new(false);

/// The receiver of the render thread's own results. The first result written by hand ends it: a
/// measurement still running would take the card back at a moment no scenario can choose.
pub(super) fn render_thread_receiver() -> impl Fn(&MainWindow, ViewFigures) + Send + Clone + 'static
{
    HAND_RESULT_SHOWN.store(false, Ordering::Relaxed);
    let receive = view_receiver();
    move |ui: &MainWindow, figures: ViewFigures| {
        if !HAND_RESULT_SHOWN.load(Ordering::Relaxed) {
            receive(ui, figures);
        }
    }
}

/// One result of the figures worker, for the stone on the card, under the grading tray and
/// table up.
#[derive(Clone, Copy)]
pub struct HarnessResult<'a> {
    /// The request it answers; a later request has a higher number.
    pub request: u64,
    /// The figures.
    pub metrics: GemOpticalMetrics,
    /// The head shadow it was scored with, degrees.
    pub head_deg: f32,
    /// The traced material.
    pub material: Option<&'a str>,
    /// The own material of the shown library design.
    pub own_material: Option<&'a str>,
}

/// Takes one result, as the render thread hands it over.
type ReceiveFigures = Box<dyn Fn(&MainWindow, ViewFigures)>;

/// One receiver of the view card, which keeps the newest request it has taken.
pub struct HarnessViewReceiver(ReceiveFigures);

impl Default for HarnessViewReceiver {
    fn default() -> Self {
        Self(Box::new(view_receiver()))
    }
}

impl HarnessViewReceiver {
    /// Delivers `result` as the render thread does, whose own results stay away from now on.
    pub fn deliver(&self, ui: &MainWindow, result: &HarnessResult<'_>) {
        HAND_RESULT_SHOWN.store(true, Ordering::Relaxed);
        let scored_under = ViewScoredUnder {
            lighting_label: pleochroma_editor::rating::caption_lighting(
                LightingPreset::IsoHemisphere,
            )
            .to_owned(),
            head_deg: Some(result.head_deg),
            has_budget: result.metrics.budget.is_some(),
            table_up: true,
        };
        let stone = ui.global::<ViewportModel>().get_figures_stone();
        let figures = ViewFigures {
            request: result.request,
            metrics: result.metrics,
            scored_under: Some(Arc::new(scored_under)),
            material: result.material.map(Arc::from),
            own_material: result.own_material.map(Arc::from),
            stone: Some(Arc::from(stone.as_str())),
            failure: None,
        };
        (self.0)(ui, figures);
    }
}

/// `metrics` as a first result, with a head of 16 degrees and no material.
pub fn harness_push_view_metrics(ui: &MainWindow, metrics: &GemOpticalMetrics) {
    HarnessViewReceiver::default().deliver(
        ui,
        &HarnessResult {
            request: 1,
            metrics: *metrics,
            head_deg: 16.0,
            material: None,
            own_material: None,
        },
    );
}
