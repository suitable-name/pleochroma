//! The HUD over answers that carry no figures, or an incomplete Fire.

use pleochroma::observation::ObservationReason;
use pleochroma_web::{
    AppModel, MetricsModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, ToWorker, WorkerRole},
    solve::{
        MeasurementData, MetricsResultData, ScoredDesignData, ScoredUnder, SolveRequest,
        SolveResponse,
    },
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, open},
    drags::solid_tab,
};

/// The Worker whose next job is the HUD's, and that job's id, after running what is queued
/// before it.
fn waiting_metrics(page: &Page) -> Option<(WorkerId, u64)> {
    let workers = page.workers();
    for _ in 0..100 {
        page.wait_ms(20);
        let _ = workers.boot();
        // The job Workers only: the render Workers would trace the picture for minutes.
        let jobs = workers
            .alive()
            .into_iter()
            .filter(|worker| worker.role == Some(WorkerRole::Solve));
        for worker in jobs {
            loop {
                let head = workers.inbox(worker.id).into_iter().find(|message| {
                    !matches!(
                        message,
                        ToWorker::WatchCancel { .. } | ToWorker::Cancel { .. }
                    )
                });
                match head {
                    Some(ToWorker::Solve {
                        job_id,
                        request: SolveRequest::Metrics { .. },
                        ..
                    }) => return Some((worker.id, job_id)),
                    Some(_) if workers.run_next(worker.id) => {}
                    _ => break,
                }
            }
        }
    }
    None
}

/// Chooses another lighting, as the header's list does, and answers the HUD's job with
/// `result`.
fn answer_next_lighting(page: &Page, result: MetricsResultData) {
    let app = page.ui().global::<AppModel>();
    let count = i32::try_from(app.get_lighting_options().row_count()).expect("a short list");
    let index = (app.get_lighting_index() + 1) % count;
    app.set_lighting_index(index);
    app.invoke_lighting_changed(index);
    page.settle();
    let (worker, job_id) = waiting_metrics(page).expect("the new lighting is measured");
    page.workers().answer(
        worker,
        FromWorker::SolveResult {
            job_id,
            response: Box::new(SolveResponse::Metrics(result)),
            elapsed_ms: 1.0,
        },
    );
    page.wait_ms(100);
}

/// A result with placeholders for figures, in the state `measurement`.
const fn result(measurement: MeasurementData) -> MetricsResultData {
    MetricsResultData {
        brilliance_pct: 85.0,
        fire_index: 25.0,
        scintillation_pct: 75.0,
        windowing_pct: 5.0,
        extinction_pct: 5.0,
        scored_under: ScoredUnder::Preset(0),
        doubling_arcmin: 0.0,
        aset: None,
        measurement,
        fire_measured: false,
        scintillation_measured: false,
        active_energy: None,
        budget: None,
        appearance: None,
        ladder: None,
        head_deg: None,
        table_up: false,
    }
}

/// Fails when a view without a reference leaves the earlier numbers, or shows its
/// placeholders, or when an unmeasured Fire is drawn as measured.
#[test]
fn an_unmeasured_view_replaces_the_numbers_with_its_reason() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.wait_ms(600);
        page.workers().finish_solves();
        page.click("Render");
        page.wait_ms(600);
        page.workers().finish_solves();
        let metrics = page.ui().global::<MetricsModel>();
        assert!(metrics.get_has_metrics(), "a measured view first");

        answer_next_lighting(
            page,
            result(MeasurementData::Unavailable(
                ObservationReason::MissingReference,
            )),
        );
        assert!(!metrics.get_has_metrics());
        assert_eq!(
            metrics.get_status_text(),
            "No light in this view to measure."
        );
        assert!(page.has("No light in this view to measure."));
        assert!(!page.has("Brilliance:"));
        assert_eq!(metrics.get_scored_under_text(), "");

        answer_next_lighting(
            page,
            result(MeasurementData::Estimated(
                ObservationReason::PartialCoverage,
            )),
        );
        assert!(metrics.get_has_metrics(), "partial figures are figures");
        assert!(!metrics.get_fire_measured());
        assert!(!metrics.get_scintillation_measured());
    });
}

/// A measured view whose Brilliance, Fire, Scintillation and Windowing are zero.
const fn measured_zero() -> MetricsResultData {
    MetricsResultData {
        brilliance_pct: 0.0,
        fire_index: 0.0,
        scintillation_pct: 0.0,
        windowing_pct: 0.0,
        fire_measured: true,
        scintillation_measured: true,
        ..result(MeasurementData::Measured)
    }
}

/// Fails when the read-out shows a measured zero as missing or a missing Fire or
/// Scintillation as zero, keeps a number of the result before over a failure or a view
/// without light, or does not bring the numbers back.
#[test]
fn zero_is_not_missing() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.wait_ms(600);
        page.workers().finish_solves();
        page.click("Render");
        page.wait_ms(600);
        page.workers().finish_solves();

        answer_next_lighting(page, measured_zero());
        for said in ["0.0%", "0%", "Windowing: 0%"] {
            assert!(page.has(said), "{said}");
        }
        assert!(!page.has("Fire: not measured"));

        answer_next_lighting(
            page,
            MetricsResultData {
                scintillation_measured: false,
                ..measured_zero()
            },
        );
        assert!(page.has("0.0%"), "Fire stays a measured zero");
        assert!(page.has("Scintillation: not measured"));

        answer_next_lighting(
            page,
            MetricsResultData {
                fire_measured: false,
                scintillation_measured: false,
                measurement: MeasurementData::Estimated(ObservationReason::PartialCoverage),
                ..measured_zero()
            },
        );
        assert!(page.has("Fire: not measured"));
        assert!(page.has("Scintillation: not measured"));
        assert!(!page.has("0.0%"));
        assert!(page.has("Windowing: 0%"));

        for (reason, sentence) in [
            (
                ObservationReason::NoGeometry,
                "Metrics unavailable: there is no usable stone to measure",
            ),
            (
                ObservationReason::MissingReference,
                "No light in this view to measure.",
            ),
        ] {
            answer_next_lighting(page, result(MeasurementData::Unavailable(reason)));
            assert!(page.has(sentence), "{sentence}");
            for gone in ["Brilliance:", "0%", "Windowing: 0%", "Fire: not measured"] {
                assert!(!page.has(gone), "{sentence}: {gone}");
            }
        }

        answer_next_lighting(page, measured_zero());
        assert!(page.has("0.0%"));
        assert!(page.has("Windowing: 0%"));
        assert!(!page.has("No light in this view to measure."));
    });
}

/// Runs the queued jobs, answering every scoring of the editor card with no figures.
fn score_without_figures(page: &Page) {
    let workers = page.workers();
    for _ in 0..100 {
        page.wait_ms(20);
        let _ = workers.boot();
        let jobs = workers
            .alive()
            .into_iter()
            .filter(|worker| worker.role == Some(WorkerRole::Solve));
        for worker in jobs {
            loop {
                let head = workers.inbox(worker.id).into_iter().find(|message| {
                    !matches!(
                        message,
                        ToWorker::WatchCancel { .. } | ToWorker::Cancel { .. }
                    )
                });
                match head {
                    Some(ToWorker::Solve {
                        job_id,
                        request: SolveRequest::ScoreDesign { .. },
                        ..
                    }) => {
                        workers.answer(
                            worker.id,
                            FromWorker::SolveResult {
                                job_id,
                                response: Box::new(SolveResponse::DesignScored(ScoredDesignData {
                                    metrics: None,
                                    profiles: None,
                                })),
                                elapsed_ms: 1.0,
                            },
                        );
                        page.wait_ms(20);
                    }
                    Some(_) if workers.run_next(worker.id) => {}
                    _ => break,
                }
            }
        }
    }
}

/// Fails when the editor card of a stone without figures shows a number, does not say
/// that its figures were not measured, or lets an empty text be copied.
#[test]
fn an_editor_card_without_figures_says_not_measured_and_copies_nothing() {
    Browser::new().page(|page| {
        page.resize(1600, 2800);
        solid_tab(page);
        open(page, &center_points(41.0));
        score_without_figures(page);

        // Open or folded, by the room beside the picture.
        assert!(
            page.has("Brilliance, not measured") || page.has("Bril, not measured"),
            "{:?}",
            page.labels()
        );
        assert!(!page.has("Brilliance 0.0 %"));
        assert!(page.has("Copy the Figures"), "the card is on the page");
        assert!(!page.is_enabled("Copy the Figures"));
    });
}
