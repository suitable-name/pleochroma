//! The popover draws the editor card's decoded light, the read-out
//! names what the view was scored under, and neither takes the other's values.
//!
//! Both answers are written by hand, so every expected text follows from the numbers here.

use pleochroma::{observation::ObservationReason, optics::raytracer::LightingPreset};
use pleochroma_web::{
    AppModel, MetricsModel, RenderModel, SolidModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, ToWorker, WorkerRole},
    solve::{
        ActiveEnergyData, FaceAppearanceData, HeadLadderData, LightBudgetData, MeasurementData,
        MetricsParams, MetricsResultData, RowMetricsData, ScoredDesignData, ScoredUnder,
        SolveRequest, SolveResponse,
    },
};
use slint::ComponentHandle;

use crate::{
    design_lighting::{map, press_button, show_panel},
    designs::{center_points, open},
    drags::solid_tab,
};

const TENT_16: &str = "Under Light Tent, head shadow 16\u{b0}";
const TENT_23: &str = "Under Light Tent, head shadow 23\u{b0}";

/// A HUD job that waits in a Worker.
pub type HudJob = (WorkerId, u64, MetricsParams);

/// The editor card's figures: a budget whose shares add to 100 with no leak, and 7 % of the
/// face dark by the head although the head keeps back 23 % of the light.
pub const fn card_figures() -> RowMetricsData {
    RowMetricsData {
        brilliance_pct: 41.0,
        windowing_pct: 9.0,
        extinction_pct: 31.0,
        fire_index: 9.0,
        scintillation_pct: 20.0,
        yield_pct: Some(30.0),
        warning_count: 0,
        has_girdle: true,
        tilt: None,
        aset: None,
        active_energy: Some(ActiveEnergyData {
            brilliance_pct: 41.0,
            glare_pct: 6.0,
            brightness_pct: 47.0,
            head_shadow_pct: 23.0,
            unresolved_pct: 0.0,
            samples: 1000,
            unresolved_bounds_error: false,
        }),
        budget: Some(LightBudgetData {
            brilliance_pct: 41.0,
            glare_pct: 6.0,
            head_shadow_pct: 23.0,
            leak_pct: 0.0,
            dark_sky_pct: 30.0,
            unresolved_pct: 0.0,
            samples: 1000,
        }),
        appearance: Some(FaceAppearanceData {
            lit_pct: 60.0,
            window_pct: 9.0,
            extinct_pct: 31.0,
            extinct_by_head_pct: 7.0,
        }),
        ladder: Some(HeadLadderData {
            brilliance: [52.0, 47.0, 41.0, 36.0, 30.0],
            glare: [6.0; 5],
            sky_brightness: [50.0, 51.0, 52.0],
        }),
    }
}

/// The view's answer: other numbers than the card's, a measured zero and its own budget.
pub const fn view_figures(
    scored_under: ScoredUnder,
    head_deg: Option<f32>,
    brilliance_pct: f32,
) -> MetricsResultData {
    MetricsResultData {
        brilliance_pct,
        fire_index: 25.0,
        scintillation_pct: 75.0,
        windowing_pct: 0.0,
        extinction_pct: 5.0,
        scored_under,
        doubling_arcmin: 0.0,
        aset: None,
        measurement: MeasurementData::Measured,
        fire_measured: true,
        scintillation_measured: true,
        active_energy: None,
        budget: Some(LightBudgetData {
            brilliance_pct,
            glare_pct: 8.0,
            head_shadow_pct: 5.0,
            leak_pct: 10.0,
            dark_sky_pct: 0.0,
            unresolved_pct: 0.0,
            samples: 1000,
        }),
        appearance: None,
        ladder: None,
        head_deg,
        table_up: false,
    }
}

fn answer(page: &Page, worker: WorkerId, job_id: u64, response: SolveResponse) {
    page.workers().answer(
        worker,
        FromWorker::SolveResult {
            job_id,
            response: Box::new(response),
            elapsed_ms: 1.0,
        },
    );
    page.wait_ms(100);
}

pub fn answer_view(page: &Page, job: &HudJob, result: MetricsResultData) {
    answer(page, job.0, job.1, SolveResponse::Metrics(result));
}

/// Runs what is queued, answering every scoring of the editor card with `card`, until a HUD
/// job waits or two seconds of the page's clock have passed.
pub fn drive(page: &Page, card: &RowMetricsData) -> Option<HudJob> {
    let workers = page.workers();
    for _ in 0..100 {
        page.wait_ms(20);
        let _ = workers.boot();
        let mut hud = None;
        // The render Workers stay as they are: nothing here reads a picture.
        for worker in workers
            .alive()
            .into_iter()
            .filter(|worker| worker.role == Some(WorkerRole::Solve))
        {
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
                        request: SolveRequest::Metrics { params },
                        ..
                    }) => {
                        hud = Some((worker.id, job_id, params));
                        break;
                    }
                    Some(ToWorker::Solve {
                        job_id,
                        request: SolveRequest::ScoreDesign { .. },
                        ..
                    }) => answer(
                        page,
                        worker.id,
                        job_id,
                        SolveResponse::DesignScored(ScoredDesignData {
                            metrics: Some(card.clone()),
                            profiles: None,
                        }),
                    ),
                    Some(_) if workers.run_next(worker.id) => {}
                    _ => break,
                }
            }
        }
        if hud.is_some() {
            return hud;
        }
    }
    None
}

/// The design open on the Solid tab with the card scored as `card`, then the Render tab under
/// Light Tent with its first HUD job waiting.
fn start(page: &Page, card: &RowMetricsData) -> HudJob {
    start_with(page, card, &center_points(41.0))
}

/// [`start`] with `design` as the design file's text.
pub fn start_with(page: &Page, card: &RowMetricsData, design: &str) -> HudJob {
    page.resize(1600, 2800);
    // The page starts on the Render tab; the card is scored on the Solid tab first.
    solid_tab(page);
    open(page, design);
    assert!(
        drive(page, card).is_none(),
        "the Solid tab measures no view"
    );
    let app = page.ui().global::<AppModel>();
    let tent = LightingPreset::LightTent.index();
    app.set_lighting_index(tent);
    app.invoke_lighting_changed(tent);
    page.settle();
    page.click("Render");
    let job = drive(page, card).expect("the view is measured");
    assert_eq!(job.2.preset_index, tent);
    job
}

/// Sets the Head Shadow as its slider does.
pub fn set_head(page: &Page, degrees: f32) {
    let render = page.ui().global::<RenderModel>();
    render.set_head_shadow_deg(degrees);
    render.invoke_settings_edited();
    page.settle();
}

/// Opens the popover over the editor card.
fn open_popover(page: &Page) {
    solid_tab(page);
    page.ui().global::<SolidModel>().set_figures_help_open(true);
    page.wait_ms(300);
}

fn caption(page: &Page) -> String {
    page.ui()
        .global::<MetricsModel>()
        .get_scored_under_text()
        .to_string()
}

/// Fails when the popover draws no budget, draws the view's numbers, loses a measured zero,
/// the ladder's mark or the head's share of the face, repeats the heading, grows the block
/// "For comparison", or changes with a view that is answered while it is open.
#[test]
fn popover_uses_decoded_editor_values() {
    Browser::new().page(|page| {
        let card = card_figures();
        let job = start(page, &card);
        answer_view(
            page,
            &job,
            view_figures(ScoredUnder::Preset(job.2.preset_index), Some(16.0), 77.0),
        );
        assert!(page.has(TENT_16));
        assert!(page.has("77%"));
        assert!(page.has("Windowing: 0%"), "a measured zero");

        set_head(page, 23.0);
        let late = drive(page, &card).expect("the new head is measured");
        open_popover(page);
        let check = || {
            // Twice: the figures card's Brilliance row and the popover's legend entry, which
            // carry the same words.
            assert_eq!(page.count("Brilliance 41.0 %"), 2);
            for said in [
                "Glare 6.0 %",
                "Head shadow 23.0 %",
                "Leak 0.0 %",
                "Dark sky 30.0 %",
                "16\u{b0} \u{b7} 30 cm 41.0 %",
                "Where the light goes",
            ] {
                assert_eq!(page.count(said), 1, "{said}");
            }
            assert_eq!(
                page.description_of("16\u{b0} \u{b7} 30 cm 41.0 %"),
                "scored at this angle"
            );
            assert!(!page.has("Unresolved 0.0 %"));
            assert!(!page.has("Brilliance 77.0 %"));
            assert!(!page.has("Brilliance 11.0 %"));
            assert!(!page.has("For comparison"));
            assert!(page.has("7 % of the face shows your own shadow."));
            assert!(page.has(
                "The figures add up those lists. This card: Under the grading tray, head \
                 shadow 16\u{b0}."
            ));
        };
        check();
        answer_view(
            page,
            &late,
            view_figures(ScoredUnder::Preset(late.2.preset_index), Some(23.0), 11.0),
        );
        assert_eq!(caption(page), TENT_23);
        check();
    });
}

/// Fails when a light without a budget draws shares, or an unlit view keeps numbers or a
/// caption, says other words, or stays so after a new input.
#[test]
fn a_light_without_a_budget_and_an_unlit_view_show_words() {
    Browser::new().page(|page| {
        let card = RowMetricsData {
            budget: None,
            ladder: None,
            ..card_figures()
        };
        let job = start(page, &card);
        answer_view(
            page,
            &job,
            MetricsResultData {
                measurement: MeasurementData::Unavailable(ObservationReason::MissingReference),
                fire_measured: false,
                scintillation_measured: false,
                budget: None,
                ..view_figures(ScoredUnder::Preset(job.2.preset_index), None, 0.0)
            },
        );
        assert!(page.has("No light in this view to measure."));
        assert!(!page.has("Brilliance:"));
        assert!(!page.has("Windowing: 0%"));
        assert_eq!(caption(page), "");

        set_head(page, 23.0);
        let next = drive(page, &card).expect("a new input is measured");
        answer_view(
            page,
            &next,
            view_figures(ScoredUnder::Preset(next.2.preset_index), Some(23.0), 77.0),
        );
        assert!(page.has(TENT_23));
        assert!(page.has("Brilliance:"));
        assert!(!page.has("No light in this view to measure."));

        open_popover(page);
        assert_eq!(
            page.count("Brilliance 41.0 % + Glare 6.0 % = Brightness 47.0 %"),
            1
        );
        assert!(!page.has("Leak 0.0 %"));
    });
}

/// Fails when a held map is not named by its file, a map the Worker did not hold loses the
/// ending, or a removed map's name or ending stays.
#[test]
fn the_read_out_names_the_map_the_request_named() {
    Browser::new().page(|page| {
        let card = card_figures();
        let job = start(page, &card);
        let tent = ScoredUnder::Preset(job.2.preset_index);
        answer_view(page, &job, view_figures(tent, Some(16.0), 77.0));

        page.drop_file("studio.hdr", map(1));
        let held = drive(page, &card).expect("the map's view is measured");
        let id = held.2.hdr_id.expect("the request names the map");
        answer_view(
            page,
            &held,
            view_figures(ScoredUnder::HdrMap(id), None, 77.0),
        );
        assert!(page.has("Under studio.hdr, no head shadow"));
        assert!(!page.has(TENT_16));

        set_head(page, 23.0);
        let missing = drive(page, &card).expect("measured again");
        assert!(missing.2.hdr_id.is_some());
        answer_view(page, &missing, view_figures(tent, Some(23.0), 77.0));
        assert!(page.has("Under Light Tent, head shadow 23\u{b0}, map not loaded"));
        assert!(!page.has("Under studio.hdr, no head shadow"));

        show_panel(page);
        press_button(page, "Use HDR: studio.hdr");
        let removed = drive(page, &card).expect("measured without the map");
        assert_eq!(removed.2.hdr_id, None);
        answer_view(page, &removed, view_figures(tent, Some(23.0), 77.0));
        assert_eq!(caption(page), TENT_23);
        assert!(page.has(TENT_23));
    });
}

/// Fails when an answer for an earlier head angle, arriving after the next request left,
/// changes the numbers or the caption.
#[test]
fn a_late_head_angle_answer_changes_nothing() {
    Browser::new().page(|page| {
        let card = card_figures();
        let job = start(page, &card);
        let tent = ScoredUnder::Preset(job.2.preset_index);
        answer_view(page, &job, view_figures(tent, Some(16.0), 77.0));

        set_head(page, 23.0);
        let earlier = drive(page, &card).expect("the head at 23 is measured");
        set_head(page, 30.0);
        // Past the debounce, so the request for 30 has been sent.
        page.wait_ms(300);
        answer_view(page, &earlier, view_figures(tent, Some(23.0), 11.0));
        assert_eq!(caption(page), TENT_16);
        assert!(page.has("77%"));
        assert!(!page.has("11%"));

        let latest = drive(page, &card).expect("the head at 30 is measured");
        assert_eq!(latest.2.head_shadow_deg.to_bits(), 30.0_f32.to_bits());
        answer_view(page, &latest, view_figures(tent, Some(30.0), 66.0));
        assert_eq!(caption(page), "Under Light Tent, head shadow 30\u{b0}");
        assert!(page.has("66%"));
    });
}
