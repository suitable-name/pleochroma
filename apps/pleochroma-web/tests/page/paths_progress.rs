//! Design Paths' progress line and bar, and what a new run and an Explore Further ask for.

use pleochroma_cut_core::{
    explore::{DEFAULT_MAX_PATHS, ExploreBudget, ScoredOn, Switch},
    native::{DesignExtras, design_to_string},
};
use pleochroma_web::{
    PathsModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, ToWorker, WorkerRole},
    solve::{ExploreParams, SolveRequest, design_to_toml},
};
use slint::{ComponentHandle, Model};

use crate::{
    paths::{go_to_paths, press_button, rich_text},
    paths_ancestry::compute_explore,
};

/// The Explore Paths job waiting in a Worker, with what was posted for it.
struct WaitingRun {
    worker: WorkerId,
    role: Option<WorkerRole>,
    job_id: u64,
    design_toml: String,
    params: ExploreParams,
}

fn waiting_run(page: &Page) -> WaitingRun {
    let _ = page.workers().boot();
    let workers = page.workers();
    workers
        .alive()
        .into_iter()
        .find_map(|worker| {
            workers
                .inbox(worker.id)
                .into_iter()
                .find_map(|message| match message {
                    ToWorker::Solve {
                        job_id,
                        design_toml,
                        request: SolveRequest::ExplorePaths { params, .. },
                    } => Some(WaitingRun {
                        worker: worker.id,
                        role: worker.role,
                        job_id,
                        design_toml,
                        params,
                    }),
                    _ => None,
                })
        })
        .expect("a run waits in a Worker")
}

/// The open design as the Worker job carries it.
fn open_design_toml(page: &Page) -> String {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    design_to_toml(&state.session.design).expect("the design encodes")
}

/// Opens the lesson design and the Paths view.
fn paths_on_rich(page: &Page) {
    page.open_design(&rich_text());
    page.workers().finish_solves();
    go_to_paths(page);
    page.workers().finish_solves();
}

/// The stage line and the bar as the page shows them.
fn shown(page: &Page) -> (String, f32, String) {
    let model = page.ui().global::<PathsModel>();
    (
        model.get_stage_text().to_string(),
        model.get_progress(),
        page.value_of("Paths Progress"),
    )
}

/// The page shows each report of the run as it comes, and a new
/// stage starts its own fraction: 1 of 4, 3 of 4, then 1 of 5. Fails when the page keeps the
/// old stage's high count (75 percent stays) or words the line itself.
#[test]
fn each_stage_has_its_own_fraction_on_the_page() {
    Browser::new().page(|page| {
        paths_on_rich(page);
        press_button(page, "Explore Paths");
        let run = waiting_run(page);
        for (message, fraction, percent) in [
            ("Trying moves: 1 of 4", 0.25_f32, "25 percent"),
            ("Trying moves: 3 of 4", 0.75, "75 percent"),
            ("Refining 1 of 5", 0.2, "20 percent"),
        ] {
            page.workers().answer(
                run.worker,
                FromWorker::Progress {
                    job_id: run.job_id,
                    message: message.to_owned(),
                    fraction: Some(fraction),
                },
            );
            assert_eq!(
                shown(page),
                (message.to_owned(), fraction, percent.to_owned())
            );
        }
        // A report of another job moves nothing.
        page.workers().answer(
            run.worker,
            FromWorker::Progress {
                job_id: run.job_id + 100,
                message: "Scoring 1 of 2".to_owned(),
                fraction: Some(0.5),
            },
        );
        assert_eq!(shown(page).0, "Refining 1 of 5");
    });
}

/// The form's choices are the new run's inputs, and an Explore
/// Further sends the same inputs from the card's own path, on this computer. Fails when a
/// control is not read, when the extension is sent as a new run or for the open design.
#[test]
fn a_new_run_and_an_extension_carry_their_own_inputs() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        paths_on_rich(page);
        // "What May Change" is open from the start; the run card is folded.
        for label in [
            "Keep Meet Points",
            "Rate Tilt Over \u{b1}90\u{b0}, all tilts",
            "Run",
        ] {
            page.scroll_into_view(label);
            page.click_control(label);
        }
        for (field, text) in [("Refine Steps", "1"), ("Paths Seed", "5")] {
            page.scroll_into_view(field);
            page.click_control(field);
            page.type_text(text);
        }
        press_button(page, "Explore Paths");

        let fresh = waiting_run(page);
        assert_eq!(fresh.role, Some(WorkerRole::Solve), "this computer");
        assert!(fresh.params.further.is_none());
        assert_eq!(fresh.design_toml, open_design_toml(page));
        let config = fresh.params.config;
        assert_eq!(config.seed, 5);
        assert_eq!(config.tilt_rating_range_deg, 90);
        assert_eq!(config.max_paths, DEFAULT_MAX_PATHS);
        assert_eq!(config.budget.refine_evaluations, 1);
        let quick = ExploreBudget::quick();
        assert_eq!(config.budget.seeds_per_family, quick.seeds_per_family);
        assert_eq!(config.budget.families, quick.families);
        assert!(!fresh.params.options.switches.is_on(Switch::KeepMeetPoints));
        assert!(fresh.params.options.switches.is_on(Switch::AddFacets));
        assert_eq!(fresh.params.options.block, None);

        let (worker, reply, data) = compute_explore(page);
        page.workers().answer(worker, reply);
        page.workers().finish_solves();
        assert_eq!(data.result.scored_on, ScoredOn::ThisComputer);
        let parent = data.result.paths.first().expect("the run finds a path");

        let model = page.ui().global::<PathsModel>();
        if !model.get_gallery_open() {
            press_button(page, "Gallery");
        }
        let title = model.get_cards().row_data(0).expect("a card").title;
        let more = format!("More actions for {title}");
        page.scroll_into_view(&more);
        page.click(&more);
        page.click(&format!("Explore Further from {title}"));

        let extension = waiting_run(page);
        assert_eq!(extension.role, Some(WorkerRole::Solve), "this computer");
        let further = extension.params.further.as_deref().expect("an extension");
        assert_eq!(further.path, parent.id);
        assert_eq!(further.result, data.result);
        let parent_text = design_to_toml(&parent.design).expect("the path's design encodes");
        assert_eq!(extension.design_toml, parent_text);
        assert_ne!(
            extension.design_toml, fresh.design_toml,
            "a distinct parent"
        );
        assert_eq!(extension.params.config, config);
        assert_eq!(extension.params.options, fresh.params.options);
        assert_eq!(
            extension.params.specific_gravity,
            fresh.params.specific_gravity
        );
        let open = page.app().design.as_ref().map(|state| {
            design_to_string(&state.session.design, None, &DesignExtras::default())
                .expect("the design saves")
        });
        assert_eq!(
            open.as_deref(),
            Some(rich_text().as_str()),
            "nothing is edited"
        );
    });
}
