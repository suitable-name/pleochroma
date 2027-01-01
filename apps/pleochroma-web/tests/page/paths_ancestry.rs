//! What the page shows of an Explore Further: whose child each path is, the moves it inherited,
//! and two histories that end in one design.

use pleochroma_cut_core::explore::EXPLORE_MODEL_VERSION;
use pleochroma_editor::explore_view::{
    form::NO_RATE_TEXT,
    observations::{has_measured_base, is_complete_run},
    step_rows,
    text::{RUN_KEPT_TEXT, path_title},
};
use pleochroma_web::{
    PathsModel, VariantsModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, ToWorker},
    solve::{ExploredData, SolveRequest, SolveResponse},
};
use slint::{ComponentHandle, Model};

use crate::paths::{go_to_paths, press_button, queued_explores, rich_text};

/// Computes the waiting Explore Paths job and holds its reply back: the Worker, the reply and
/// the result in it.
pub fn compute_explore(page: &Page) -> (WorkerId, FromWorker, ExploredData) {
    let _ = page.workers().boot();
    let workers = page.workers();
    let worker = workers
        .alive()
        .into_iter()
        .find(|worker| {
            workers.inbox(worker.id).iter().any(|message| {
                matches!(
                    message,
                    ToWorker::Solve {
                        request: SolveRequest::ExplorePaths { .. },
                        ..
                    }
                )
            })
        })
        .expect("the run waits in a Worker")
        .id;
    while !matches!(workers.inbox(worker).first(), Some(ToWorker::Solve { .. })) {
        assert!(workers.run_next(worker));
    }
    let reply = workers
        .compute_next(worker)
        .expect("the run computes")
        .message()
        .expect("the run answers");
    let data = match &reply {
        FromWorker::SolveResult { response, .. } => match response.as_ref() {
            SolveResponse::ExploredPaths(data) => data.as_ref().clone(),
            other => panic!("explored paths, got {other:?}"),
        },
        other => panic!("a solve result, got {other:?}"),
    };
    (worker, reply, data)
}

/// The card titles of the gallery.
fn card_titles(page: &Page) -> Vec<String> {
    page.ui()
        .global::<PathsModel>()
        .get_cards()
        .iter()
        .map(|card| card.title.to_string())
        .collect()
}

/// The titles `data`'s paths must show.
fn titles_of(data: &ExploredData) -> Vec<String> {
    data.result
        .paths
        .iter()
        .map(|path| path_title(&path.chain, path.family))
        .collect()
}

/// Opens the detail page of the first card and returns its steps' phrases.
fn first_card_steps(page: &Page) -> Vec<String> {
    let model = page.ui().global::<PathsModel>();
    model.invoke_open_detail(0);
    page.settle();
    let steps = model
        .get_detail_steps()
        .iter()
        .map(|step| step.phrase.to_string())
        .collect();
    model.set_detail_open(false);
    model.invoke_close_detail();
    page.settle();
    steps
}

/// The phrases the Steps section of `data`'s first path must show.
fn expected_steps(data: &ExploredData) -> Vec<String> {
    step_rows(&data.result, &data.result.paths[0])
        .into_iter()
        .map(|row| row.phrase)
        .collect()
}

/// Saves the first card as a variant and returns the note of the row named `title`.
fn saved_note(page: &Page, title: &str) -> String {
    page.ui().global::<PathsModel>().invoke_save_as_variant(0);
    page.settle();
    page.ui()
        .global::<VariantsModel>()
        .get_rows()
        .iter()
        .find(|row| row.name.as_str() == title)
        .unwrap_or_else(|| panic!("a variant named {title:?}"))
        .note
        .to_string()
}

fn start_fresh_run(page: &Page) {
    page.open_design(&rich_text());
    page.workers().finish_solves();
    go_to_paths(page);
    page.workers().finish_solves();
    press_button(page, "Explore Paths");
}

/// Answers a held `reply` with `data` in place of the result in it.
pub fn answer_with(page: &Page, worker: WorkerId, reply: &FromWorker, data: ExploredData) {
    let &FromWorker::SolveResult {
        job_id, elapsed_ms, ..
    } = reply
    else {
        panic!("a solve result");
    };
    page.workers().answer(
        worker,
        FromWorker::SolveResult {
            job_id,
            response: Box::new(SolveResponse::ExploredPaths(Box::new(data))),
            elapsed_ms,
        },
    );
}

#[test]
fn an_old_worker_result_is_discarded_and_the_current_run_is_reused() {
    Browser::new().page(|page| {
        start_fresh_run(page);
        let model = page.ui().global::<PathsModel>();
        let estimate = model.get_estimate_text();
        assert!(estimate.as_str().contains(NO_RATE_TEXT));
        let (worker, reply, mut stale) = compute_explore(page);
        assert!(is_complete_run(&stale.result));
        assert!(has_measured_base(&stale.result));
        assert!(stale.result.paths.len() >= 2, "the old reply contains usable paths");
        assert_eq!(stale.result.model_version, EXPLORE_MODEL_VERSION);
        stale.result.model_version = EXPLORE_MODEL_VERSION - 1;
        // A slow complete result would otherwise set the estimate as well as the cards.
        page.wait_ms(1_500);
        answer_with(page, worker, &reply, stale);
        assert!(!model.get_running());
        assert!(!model.get_has_result());
        assert_eq!(card_titles(page), [] as [String; 0]);
        assert!(model.get_breadcrumb().is_empty());
        assert_eq!(model.get_estimate_text(), estimate);
        let problem = model.get_status();
        assert!(problem.as_str().contains("different Design Paths model"));
        assert!(problem.as_str().contains("choose Explore Paths to run again"));

        press_button(page, "Explore Paths");
        assert_eq!(
            queued_explores(page).len(),
            1,
            "the stale result cannot satisfy the key",
        );
        let (worker, reply, current) = compute_explore(page);
        assert_eq!(current.result.model_version, EXPLORE_MODEL_VERSION);
        assert!(is_complete_run(&current.result));
        let titles = titles_of(&current);
        assert!(titles.len() >= 2, "the fresh run supplies visible paths");
        page.wait_ms(1_500);
        page.workers().answer(worker, reply);
        assert!(model.get_has_result());
        assert_eq!(card_titles(page), titles);
        assert!(model.get_estimate_text().as_str().contains("on this computer."));

        press_button(page, "Explore Again");
        assert!(queued_explores(page).is_empty(), "the current result is reused");
        assert_eq!(card_titles(page), titles);
        assert!(page.toasts().iter().any(|toast| toast.message == RUN_KEPT_TEXT));
    });
}

/// Puts the path of card `card` back on the run's base design. With the Quick budget no run finds
/// anything beyond a finished path of this design; a path that ends in the base still has the
/// base's weaknesses, and a run from it finds paths.
fn back_on_the_base(page: &Page, data: &mut ExploredData, card: usize) {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    let figures = data.result.base.figures.clone();
    let path = &mut data.result.paths[card];
    path.design = state.session.design.clone();
    path.figures = figures;
    data.path_masts[card].clone_from(&data.base_masts);
}

/// Fresh paths have no parent and no inherited moves; an extension's
/// paths carry the path explored from as parent and its moves as the exact start of their chain,
/// and the titles, detail steps and saved variants show that run's paths.
#[test]
fn fresh_and_further_paths_show_their_own_history() {
    Browser::new().page(|page| {
        start_fresh_run(page);
        let (worker, reply, mut fresh) = compute_explore(page);
        assert!(fresh.result.paths.len() >= 2, "two paths");
        let card = fresh.result.paths.len() - 1;
        back_on_the_base(page, &mut fresh, card);
        answer_with(page, worker, &reply, fresh.clone());
        page.workers().finish_solves();

        for path in &fresh.result.paths {
            assert_eq!(path.parent, None);
            assert_eq!(path.chain.len(), path.steps.len(), "no inherited move");
        }
        assert_eq!(card_titles(page), titles_of(&fresh));
        assert_eq!(first_card_steps(page), expected_steps(&fresh));
        let fresh_title = titles_of(&fresh).remove(0);
        assert!(!fresh_title.contains(", then "), "{fresh_title}");
        assert_eq!(saved_note(page, &fresh_title), "");

        page.ui()
            .global::<PathsModel>()
            .invoke_explore_further(i32::try_from(card).expect("a few cards"));
        page.settle();
        let (worker, reply, further) = compute_explore(page);
        page.workers().answer(worker, reply);
        page.workers().finish_solves();
        assert!(!further.result.paths.is_empty(), "the path is continued");
        let from = &fresh.result.paths[card];
        for path in &further.result.paths {
            assert_eq!(path.parent, Some(from.id));
            assert_eq!(path.chain.len(), from.chain.len() + path.steps.len());
            assert_eq!(&path.chain[..from.chain.len()], from.chain.as_slice());
        }
        assert_eq!(card_titles(page), titles_of(&further));
        assert_eq!(first_card_steps(page), expected_steps(&further));
        let further_title = titles_of(&further).remove(0);
        assert!(further_title.contains(", then "), "{further_title}");
        assert_eq!(saved_note(page, &further_title), "");
    });
}

/// Two paths with other moves that end in the same design are two
/// histories, so each is explored further by its own run. Fails while the run cache knows only
/// the design. The first run's answer is edited to give both paths one design.
#[test]
fn two_histories_of_one_design_are_two_runs() {
    Browser::new().page(|page| {
        start_fresh_run(page);
        let (worker, reply, mut data) = compute_explore(page);
        assert!(data.result.paths.len() >= 2, "two paths");
        assert_ne!(data.result.paths[0].chain, data.result.paths[1].chain);
        data.result.paths[1].design = data.result.paths[0].design.clone();
        data.path_masts[1] = data.path_masts[0].clone();
        answer_with(page, worker, &reply, data);
        page.workers().finish_solves();
        let model = page.ui().global::<PathsModel>();

        model.invoke_explore_further(0);
        page.settle();
        assert_eq!(queued_explores(page).len(), 1);
        page.workers().finish_solves();
        page.click("Back to Start");

        model.invoke_explore_further(1);
        page.settle();
        assert_eq!(
            queued_explores(page).len(),
            1,
            "another history, another run"
        );
    });
}
