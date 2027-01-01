//! Viewing an imported run next to the live one.
//!
//! While an import is on screen the counters, optics, validation figures and charts show the
//! imported run; the setup panel and the run buttons keep following the live worker, and live
//! snapshots do not touch the display. "Return to Live" restores the latest live data.

use std::{path::Path, sync::Arc};

use super::{
    Gui,
    apply::{apply_display, apply_point, clamp_i32, clear_display},
};
use crate::{StoneMetrics, TrainingController, stats::TrainingRunStats};

/// One line describing the imported run.
pub fn import_label(file_name: &str, mode: &str, tier: &str, iterations: usize) -> String {
    format!("Imported Run: {file_name} — {mode}, tier {tier}, {iterations} iterations")
}

/// Shows an imported run's figures in the display properties.
fn apply_import(c: &TrainingController<'_>, run: &TrainingRunStats) {
    c.set_has_metrics(true);
    c.set_iteration(clamp_i32(run.total_iterations));
    c.set_episode(clamp_i32(run.total_episodes));
    c.set_total_steps(clamp_i32(run.total_steps));
    c.set_mean_return(run.final_return);
    // A missing value in the file means none yet, never zero; the has-flags carry that.
    c.set_has_best(run.best_score.is_some());
    c.set_best_score(run.best_score.unwrap_or_default());
    c.set_has_validation(run.val_score.is_some());
    c.set_val_score(run.val_score.unwrap_or_default());
    c.set_has_deployed_score(run.val_deployed_score.is_some());
    c.set_val_deployed_score(run.val_deployed_score.unwrap_or_default());
    let gap = run.generalization_gap.filter(|gap| {
        run.telemetry
            .as_ref()
            .and_then(|telemetry| telemetry.generalization.as_ref())
            .and_then(|diagnostic| diagnostic.difference)
            .is_some_and(|drop| pleochroma::cast::f64_to_f32(drop).to_bits() == gap.to_bits())
    });
    c.set_has_gap(gap.is_some());
    c.set_generalization_gap(gap.unwrap_or_default());
    c.set_has_optics(true);
    c.set_display_design_title(run.active_design_title.as_str().into());
    c.set_baseline_metrics(StoneMetrics {
        brilliance: run.baseline_brilliance,
        windowing: run.baseline_windowing,
        extinction: run.baseline_extinction,
        yield_pct: run.baseline_yield_pct,
    });
    c.set_current_metrics(StoneMetrics {
        brilliance: run.final_brilliance,
        windowing: run.final_windowing,
        extinction: run.final_extinction,
        yield_pct: run.final_yield_pct,
    });
    let last = run.metrics_history.last();
    c.set_solid_closed(last.is_none_or(|p| p.solid_closed));
    c.set_steps_per_sec(last.map_or(0.0, |p| p.steps_per_sec));
    c.set_val_brilliance(last.and_then(|p| p.val_brilliance).unwrap_or_default());
    c.set_val_windowing(last.and_then(|p| p.val_windowing).unwrap_or_default());
    apply_point(c, last);
    if let Some(update) = run
        .telemetry
        .as_ref()
        .and_then(|telemetry| telemetry.updates.last())
    {
        super::apply::apply_loss(c, update.imitation_loss().value());
    }
}

impl Gui {
    /// A run file was read on the background thread.
    pub(super) fn finish_import(&self, path: &Path, result: Result<Arc<TrainingRunStats>, String>) {
        self.with_c(|c| c.set_busy_text("".into()));
        match result {
            Err(reason) => {
                let name = path.display();
                self.log("ERROR", format!("Failed to import '{name}': {reason}"));
            }
            Ok(run) => self.show_import(path, run),
        }
    }

    fn show_import(&self, path: &Path, run: Arc<TrainingRunStats>) {
        let file_name = path.file_name().map_or_else(
            || path.display().to_string(),
            |n| n.to_string_lossy().into_owned(),
        );
        let mut label = import_label(&file_name, &run.mode, &run.model_tier, run.total_iterations);
        if let Some(reason) = run.holdout_lineage.exclusion_reason() {
            label.push(' ');
            label.push_str(reason);
        }
        if run.legacy_evaluation_counts {
            self.log(
                "IMPORT",
                "Earlier candidate evaluation counts have unknown completeness.",
            );
        }
        self.with_c(|c| {
            apply_import(c, &run);
            c.set_import_label(label.as_str().into());
            c.set_viewing_import(true);
        });
        self.log(
            "IMPORT",
            format!(
                "{label}, lowest training endpoint score {}",
                run.best_score
                    .map_or_else(|| "—".to_owned(), |b| format!("{b:.1}"))
            ),
        );
        self.charts.borrow_mut().set_imported(Some(run));
    }

    /// Leaves the import view and restores the latest live data.
    pub(super) fn return_to_live(&self) {
        self.charts.borrow_mut().set_imported(None);
        let live = self.live.borrow();
        self.with_c(|c| {
            c.set_viewing_import(false);
            c.set_import_label("".into());
            match &live.snapshot {
                Some(snapshot) => {
                    apply_display(c, snapshot);
                    apply_point(c, live.point.as_ref());
                    if let Some(loss) = live.update_loss {
                        super::apply::apply_loss(c, loss.value());
                    }
                }
                None => clear_display(c),
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::stats::observations::{LossAvailability, RunTelemetry, UpdateBoundary, UpdateEvent};
    use pleochroma_ai::training::{ImitationMetrics, TrainingMetrics};

    #[test]
    fn the_label_names_file_mode_tier_and_length() {
        assert_eq!(
            import_label("run.json", "Retarget", "M", 120),
            "Imported Run: run.json — Retarget, tier M, 120 iterations"
        );
    }

    fn telemetry_with(
        events: Vec<crate::stats::observations::UpdateEvent>,
    ) -> crate::stats::observations::RunTelemetry {
        let mut telemetry = crate::stats::observations::RunTelemetry::new();
        telemetry.updates = events;
        telemetry
    }

    type LossCase = (
        &'static str,
        RunTelemetry,
        LossAvailability,
        bool,
        f32,
        &'static str,
    );

    fn ledger_event(
        ppo: Option<TrainingMetrics>,
        imitation: Option<&ImitationMetrics>,
    ) -> UpdateEvent {
        UpdateEvent {
            rollout: 0,
            boundary: UpdateBoundary::Iteration,
            received_after_iteration: 1,
            adam_before: 0,
            adam_generation: 0,
            adam_after: u64::from(
                imitation.is_some_and(|metrics| metrics.updates > 0)
                    || ppo
                        .as_ref()
                        .is_some_and(|metrics| metrics.applied_minibatches > 0),
            ),
            host_secs: 1.0,
            weight_export_secs: 0.0,
            ppo,
            imitation: imitation.copied(),
        }
    }

    fn loss_cases() -> [LossCase; 5] {
        [
            (
                "measured zero",
                telemetry_with(vec![ledger_event(
                    None,
                    Some(&ImitationMetrics {
                        updates: 1,
                        attempted_minibatches: 1,
                        loss: 0.0,
                        ..ImitationMetrics::default()
                    }),
                )]),
                LossAvailability::Measured(0.0),
                true,
                0.0,
                "0",
            ),
            (
                "measured value",
                telemetry_with(vec![ledger_event(
                    None,
                    Some(&ImitationMetrics {
                        updates: 1,
                        attempted_minibatches: 1,
                        loss: 0.25,
                        ..ImitationMetrics::default()
                    }),
                )]),
                LossAvailability::Measured(0.25),
                true,
                0.25,
                "0.250",
            ),
            (
                "PPO refusal",
                telemetry_with(vec![ledger_event(
                    Some(TrainingMetrics {
                        attempted_minibatches: 1,
                        refused_minibatches: 1,
                        refused_kl: Some(1.0),
                        early_stopped: true,
                        ..TrainingMetrics::default()
                    }),
                    None,
                )]),
                LossAvailability::Ppo,
                false,
                0.0,
                "",
            ),
            (
                "round without support",
                telemetry_with(vec![ledger_event(
                    None,
                    Some(&ImitationMetrics {
                        updates: 0,
                        attempted_minibatches: 1,
                        unsupported_minibatches: 1,
                        ..ImitationMetrics::default()
                    }),
                )]),
                LossAvailability::NoSupervision,
                false,
                0.0,
                "",
            ),
            (
                "non-finite loss",
                telemetry_with(vec![ledger_event(
                    None,
                    Some(&ImitationMetrics {
                        updates: 0,
                        attempted_minibatches: 1,
                        skipped_minibatches: 1,
                        loss: f32::NAN,
                        ..ImitationMetrics::default()
                    }),
                )]),
                LossAvailability::NonFinite,
                false,
                0.0,
                "",
            ),
        ]
    }

    struct HeadlessPlatform;

    impl slint::platform::Platform for HeadlessPlatform {
        fn create_window_adapter(
            &self,
        ) -> Result<std::rc::Rc<dyn slint::platform::WindowAdapter>, slint::PlatformError> {
            Ok(
                slint::platform::software_renderer::MinimalSoftwareWindow::new(
                    slint::platform::software_renderer::RepaintBufferType::NewBuffer,
                ),
            )
        }
    }

    /// MET-01: the imported view shows a measured zero in the KPI and Loss chart, and a PPO,
    /// no-support or non-finite ledger event as unavailable in both.
    #[test]
    fn the_imported_view_shows_a_measured_zero_and_hides_unavailable_ledger_events() {
        use super::super::charts::{ChartKind, ChartView};
        use slint::ComponentHandle;

        const VIEW: ChartView = ChartView {
            logical: (600.0_f32.to_bits(), 200.0_f32.to_bits()),
            physical: (600, 200),
            scale_bits: 1.0_f32.to_bits(),
            recent: false,
        };
        slint::platform::set_platform(Box::new(HeadlessPlatform)).expect("headless Slint platform");
        let window = crate::AppWindow::new().expect("headless window");
        let (worker, commands, events, liveness) =
            super::super::worker_handle::WorkerHandle::test_channels();
        let settings_directory = tempfile::tempdir().expect("private settings directory");
        let settings = super::super::settings::SettingsStore::new(
            super::super::settings::Settings::default(),
            Some(settings_directory.path().join("settings.json")),
        );
        let gui = Gui::attach(&window, settings, worker);
        let _keep_channels_alive = (commands, events, liveness);
        let c = window.global::<TrainingController>();
        let cases = loss_cases();
        for (name, telemetry, availability, shown, value, latest) in cases {
            assert_eq!(
                telemetry.updates.last().unwrap().imitation_loss(),
                availability,
                "{name}"
            );
            let mut run = super::super::charts::test_run(vec![super::super::charts::test_point(1)]);
            run.telemetry = Some(telemetry);
            gui.finish_import(Path::new("run.json"), Ok(Arc::new(run)));
            assert!(c.get_viewing_import(), "{name}");
            assert_eq!(c.get_has_loss(), shown, "{name}");
            assert_eq!(c.get_imitation_loss(), value, "{name}");
            let chart = gui
                .charts
                .borrow_mut()
                .refresh(ChartKind::Loss, VIEW)
                .expect("loss chart");
            assert_eq!(chart.has_data, shown, "{name}");
            if shown {
                assert_eq!(chart.latest.as_str(), latest, "{name}");
            }
        }
        // The first rollout has no update at all: its point carries NoUpdate and the ledger is
        // empty.
        let mut point = super::super::charts::test_point(1);
        point.imitation_loss_availability = Some(LossAvailability::NoUpdate);
        let mut run = super::super::charts::test_run(vec![point]);
        run.telemetry = Some(telemetry_with(Vec::new()));
        gui.finish_import(Path::new("first-rollout.json"), Ok(Arc::new(run)));
        assert!(!c.get_has_loss());
        assert_eq!(c.get_imitation_loss(), 0.0);
        let chart = gui
            .charts
            .borrow_mut()
            .refresh(ChartKind::Loss, VIEW)
            .expect("loss chart");
        assert!(!chart.has_data);
    }
}
