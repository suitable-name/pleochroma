//! Design Paths as a person uses them: a stopped run stays usable, the same request after a
//! stop is computed again, and an Explore Further has its own place in the run cache.

use pleochroma_cut_core::{
    Design,
    explore::ExploreResult,
    native::{DesignExtras, design_to_string},
};
use pleochroma_editor::{
    EditorSession,
    explore_view::{
        form::TILT_RATING_HINT,
        text::{
            INSPECTOR_RUNNING_TEXT, LOOK_NOTE_TEXT, PICTURE_FAILED_TAG, PICTURE_TRACING_TAG,
            PICTURES_FOOTER_TEXT, PREVIEW_FAILED_TEXT, rated_tilt_caption,
        },
    },
    guide::{lesson_start_spec, solving_events::PATHS_FINISHED},
};
use pleochroma_web::{
    AppModel, CompareModel, GuideModel, PathsModel, TierTableModel,
    harness::{Browser, Page, compare_before_side},
};
use pleochroma_web_core::{
    protocol::ToWorker,
    solve::{ExploreParams, SolveRequest},
};
use slint::{ComponentHandle, Model};

use crate::{
    paths_ancestry::{answer_with, compute_explore},
    paths_stills::pump_stills_with_good_pictures,
};

/// The Explore Paths lesson, which starts from the Rich Teaching Design.
const LESSON: &str = "optimizing-explore-paths";

/// The text of the Rich Teaching Design, the design the Explore Paths lesson starts from.
pub fn rich_text() -> String {
    text_of(&EditorSession::from_template(lesson_start_spec(5), 5).design)
}

/// The design file text of `design`.
fn text_of(design: &Design) -> String {
    design_to_string(design, None, &DesignExtras::default()).expect("the design saves")
}

/// Opens the Paths view and picks the Quick run.
pub fn go_to_paths(page: &Page) {
    page.click("Optimize");
    // The Search | Tune | Paths segment exists in Advanced only; Simple is the first start.
    if page.control_enabled("Tune").is_none() {
        page.click("Advanced Interface");
        page.wait_ms(300);
    }
    page.click("Paths");
    page.scroll_into_view("Quick");
    page.click("Quick");
}

/// Presses the button labelled `label` of the Paths view. The button is looked for as a
/// control: the Explore Paths lesson's title has the words of the run button, and it is in
/// view while the button may be scrolled out of it.
pub fn press_button(page: &Page, label: &str) {
    page.click_control(label);
}

/// The Explore Paths requests waiting in the Workers, not yet computed.
pub fn queued_explores(page: &Page) -> Vec<ExploreParams> {
    let _ = page.workers().boot();
    let workers = page.workers();
    workers
        .alive()
        .iter()
        .flat_map(|worker| workers.inbox(worker.id))
        .filter_map(|message| match message {
            ToWorker::Solve {
                request: SolveRequest::ExplorePaths { params, .. },
                ..
            } => Some(params),
            _ => None,
        })
        .collect()
}

/// The tags of the base tile and of every card, the base first.
pub fn picture_tags(page: &Page) -> Vec<String> {
    let model = page.ui().global::<PathsModel>();
    let cards = model.get_card_pictures();
    let tags: Vec<String> = std::iter::once(model.get_base_pictures())
        .chain(cards.iter())
        .map(|pictures| pictures.tag.to_string())
        .collect();
    tags
}

fn card_count(page: &Page) -> usize {
    page.ui().global::<PathsModel>().get_cards().row_count()
}

fn stopped_early(page: &Page) -> bool {
    page.ui().global::<PathsModel>().get_stopped_early()
}

/// What the Paths view holds, for a failure message.
fn told(page: &Page) -> String {
    let model = page.ui().global::<PathsModel>();
    format!(
        "design epoch {}, result {}, stopped {}, {} cards, view {}, {:?}",
        page.app().design_epoch,
        model.get_has_result(),
        stopped_early(page),
        card_count(page),
        page.ui().global::<AppModel>().get_view_tab(),
        page.toasts()
    )
}

/// Fails when the Paths view lacks one of the shared crate's fixed sentences, or when a push
/// leaves the held-back link of an earlier result standing.
#[test]
fn the_paths_view_shows_the_crates_sentences() {
    Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        go_to_paths(page);
        let model = page.ui().global::<PathsModel>();
        assert_eq!(model.get_tilt_rating_hint().as_str(), TILT_RATING_HINT);
        assert_eq!(
            model.get_inspector_running_text().as_str(),
            INSPECTOR_RUNNING_TEXT
        );
        assert_eq!(model.get_look_note().as_str(), LOOK_NOTE_TEXT);
        assert_eq!(model.get_footer_text().as_str(), PICTURES_FOOTER_TEXT);

        // "Close" pushes the view again; without a result the link is written empty.
        model.set_held_back_link("x".into());
        model.invoke_close_gallery();
        assert_eq!(model.get_held_back_link().as_str(), "");
    });
}

/// Fails when an edit leaves a result of the design before it unmarked, or still calls it
/// "Your design now".
#[test]
fn a_result_of_an_edited_design_is_marked() {
    Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        go_to_paths(page);
        page.workers().finish_solves();
        press_button(page, "Explore Paths");
        let (worker, reply, _) = compute_explore(page);
        page.workers().answer(worker, reply);
        page.workers().finish_solves();
        let model = page.ui().global::<PathsModel>();
        assert!(!model.get_stale(), "{}", told(page));

        page.ui().global::<TierTableModel>().invoke_nudge(0, 0.5);
        page.wait_ms(300);
        page.workers().finish_solves();
        assert!(model.get_stale(), "{}", told(page));
        assert_eq!(
            model.get_base_tile().title.as_str(),
            "Your design at the run"
        );
        assert_eq!(model.get_base_column().as_str(), "AT THE RUN");
    });
}

/// A run cancelled as it chooses its paths keeps them, with their
/// pictures and a working Preview. Fails when a mast list is missing: its tile says
/// "Picture unavailable" and Preview refuses with an error.
///
/// The card buttons of the gallery share their labels, so Preview is pressed through the
/// card's own callback.
#[test]
fn a_run_stopped_while_choosing_can_still_be_previewed() {
    Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        go_to_paths(page);
        page.workers().finish_solves();

        page.workers().cancel_on_progress("Choosing paths");
        press_button(page, "Explore Paths");
        page.workers().finish_solves();

        let model = page.ui().global::<PathsModel>();
        assert!(model.get_has_result());
        assert!(stopped_early(page), "the run was stopped");
        assert!(
            card_count(page) > 0,
            "the finished paths are shown: {}",
            told(page)
        );
        let tags = picture_tags(page);
        assert!(
            !tags.iter().any(|tag| tag == PICTURE_FAILED_TAG),
            "every design has masts to draw: {tags:?}"
        );

        model.invoke_preview(0);
        page.settle();
        assert_eq!(model.get_previewed(), 0);
        assert_eq!(page.ui().global::<AppModel>().get_view_tab(), 1, "Solid");
        assert!(
            !page
                .toasts()
                .iter()
                .any(|toast| toast.message == PREVIEW_FAILED_TEXT),
            "{:?}",
            page.toasts()
        );
    });
}

/// The control: a stopped answer that arrives after another design
/// was opened draws nothing and previews nothing.
#[test]
fn a_stopped_answer_for_a_replaced_design_is_dropped() {
    Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        go_to_paths(page);
        page.workers().finish_solves();
        page.workers().cancel_on_progress("Choosing paths");
        press_button(page, "Explore Paths");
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
        let held = workers.compute_next(worker).expect("the run computes");

        page.open_design(&crate::designs::center_points(41.0));
        page.workers().deliver(held);
        page.workers().finish_solves();

        let model = page.ui().global::<PathsModel>();
        assert!(
            !model.get_has_result(),
            "no card of the old design: {}",
            told(page)
        );
        assert_eq!(model.get_previewed(), -1);
    });
}

/// Opens the lesson and the Paths view, and runs a Quick run cancelled when `stage` is
/// reported.
fn run_cancelled_at(page: &Page, stage: &str) {
    page.ui()
        .global::<GuideModel>()
        .invoke_start_guide(LESSON.into());
    page.wait_ms(500);
    page.workers().finish_solves();
    go_to_paths(page);
    page.workers().finish_solves();
    page.workers().cancel_on_progress(stage);
    press_button(page, "Explore Paths");
    page.workers().finish_solves();
    assert!(stopped_early(page), "the run was stopped at {stage}");
}

fn finish_reported(page: &Page) -> bool {
    page.lesson_events()
        .iter()
        .any(|event| event == PATHS_FINISHED)
}

/// A run cancelled after the baseline and before any path is computed
/// again by "Explore Again". Fails when it is served from the cache: no job, no paths.
#[test]
fn a_run_stopped_before_any_path_is_computed_again() {
    Browser::new().page(|page| {
        run_cancelled_at(page, "Trying moves");
        assert_eq!(card_count(page), 0);
        assert!(!finish_reported(page), "a stop without paths is no finish");

        press_button(page, "Explore Again");
        assert_eq!(queued_explores(page).len(), 1, "a second submission");
        page.workers().finish_solves();
        assert!(!stopped_early(page), "{}", told(page));
        assert!(card_count(page) > 0, "the full gallery");
        assert!(finish_reported(page));
    });
}

/// A run cancelled with paths is shown and reported finished, then
/// computed again with its own pictures; the finished run is reused. Fails when "Explore
/// Again" submits nothing, or pictures filed by the request's key stay on the new cards.
#[test]
fn a_run_stopped_with_paths_is_computed_again_and_a_finished_one_reused() {
    Browser::new().page(|page| {
        run_cancelled_at(page, "Choosing paths");
        assert!(card_count(page) > 0, "{}", told(page));
        assert!(finish_reported(page), "a stop with paths finishes");
        press_button(page, "Gallery");
        pump_stills_with_good_pictures(page);
        let traced = picture_tags(page);
        assert!(traced.iter().all(String::is_empty), "{traced:?}");
        page.ui().global::<PathsModel>().invoke_close_gallery();
        page.settle();

        press_button(page, "Explore Again");
        assert_eq!(queued_explores(page).len(), 1, "a second submission");
        page.workers().finish_solves();
        assert!(!stopped_early(page));
        let fresh = picture_tags(page);
        assert_eq!(
            fresh.first().map(String::as_str),
            Some(PICTURE_TRACING_TAG),
            "the earlier run's pictures are not the new one's"
        );

        press_button(page, "Explore Again");
        assert_eq!(queued_explores(page).len(), 0, "a finished run is reused");
    });
}

/// Runs a Quick run on the open design and waits for it.
fn explore_open_design(page: &Page) {
    go_to_paths(page);
    page.workers().finish_solves();
    press_button(page, "Explore Paths");
    page.workers().finish_solves();
}

/// Fails when the gallery's footer says nothing about the tilt range of its figures, in either
/// interface.
#[test]
fn the_gallery_footer_names_the_rated_tilt_in_both_interfaces() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        page.wait_ms(300);
        page.open_design(&rich_text());
        page.workers().finish_solves();
        explore_open_design(page);
        if !page.ui().global::<PathsModel>().get_gallery_open() {
            press_button(page, "Gallery");
            page.settle();
        }
        let caption = rated_tilt_caption(30);
        assert!(page.has(&caption), "Advanced: {:?}", page.labels());
        page.click("Simple Interface");
        page.wait_ms(300);
        assert!(page.has(&caption), "Simple: {:?}", page.labels());
    });
}

/// The design of the path an Explore Further request starts from.
fn further_design(params: &ExploreParams) -> Design {
    let further = params.further.as_deref().expect("an Explore Further");
    let result: &ExploreResult = &further.result;
    result
        .paths
        .iter()
        .find(|path| path.id == further.path)
        .expect("the path is in the result")
        .design
        .clone()
}

/// "Compare..." shows the open design before the path, on every level. The masts of the run's base
/// are used only for a first level of the design as it is.
#[test]
fn compare_starts_from_the_open_design() {
    Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        go_to_paths(page);
        page.workers().finish_solves();
        press_button(page, "Explore Paths");
        let (worker, reply, first) = compute_explore(page);
        page.workers().answer(worker, reply);
        page.workers().finish_solves();
        assert!(card_count(page) > 0, "{}", told(page));
        let model = page.ui().global::<PathsModel>();
        let shown = || {
            model.invoke_compare(0);
            page.settle();
            let (design, has_masts) = compare_before_side().expect("a comparison is open");
            let compare = page.ui().global::<CompareModel>();
            let label = compare.get_before_label().to_string();
            compare.invoke_close();
            (text_of(&design), has_masts, label)
        };

        let (text, has_masts, label) = shown();
        assert_eq!(text, rich_text());
        assert!(has_masts, "the first level's masts fit the open design");
        assert_eq!(label, "Current Design");

        model.invoke_explore_further(0);
        page.settle();
        let further = text_of(&further_design(&queued_explores(page)[0]));
        // With the Quick budget no run finds anything beyond a finished path of this design,
        // and a level without a card has nothing to compare: its answer gets the first path.
        let (worker, reply, mut data) = compute_explore(page);
        data.result.paths = vec![first.result.paths[0].clone()];
        data.path_masts = vec![first.path_masts[0].clone()];
        answer_with(page, worker, &reply, data);
        page.workers().finish_solves();
        assert_eq!(card_count(page), 1, "{}", told(page));
        assert_ne!(model.get_breadcrumb().as_str(), "", "an extension");

        let (text, has_masts, label) = shown();
        assert_eq!(text, rich_text());
        assert_ne!(text, further);
        assert!(!has_masts, "the further level's masts are another design's");
        assert_eq!(label, "Current Design");
    });
}

/// An Explore Further and a fresh run of the same path design are
/// two requests. Fails when the second of them, in either order, is answered from the
/// cache with the other's parent and moves.
#[test]
fn explore_further_and_a_fresh_run_of_its_design_are_different_runs() {
    let path_text = Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        explore_open_design(page);
        let model = page.ui().global::<PathsModel>();

        model.invoke_explore_further(0);
        page.settle();
        let submitted = queued_explores(page);
        assert_eq!(submitted.len(), 1);
        let path_text = text_of(&further_design(&submitted[0]));
        page.workers().finish_solves();
        assert_ne!(model.get_breadcrumb().as_str(), "", "an extension");

        // The same ancestry again is the same result.
        page.click("Back to Start");
        model.invoke_explore_further(0);
        page.settle();
        assert_eq!(queued_explores(page).len(), 0, "a repeat hits the cache");
        assert_ne!(model.get_breadcrumb().as_str(), "");

        // The path's design, opened and explored fresh.
        page.open_design(&path_text);
        page.workers().finish_solves();
        press_button(page, "Explore Paths");
        let fresh = queued_explores(page);
        assert_eq!(fresh.len(), 1, "not the extension's result: {}", told(page));
        assert!(fresh[0].further.is_none());
        page.workers().finish_solves();
        assert_eq!(model.get_breadcrumb().as_str(), "");
        path_text
    });
    // The other order: the fresh run first, then the extension that reaches its design.
    Browser::new().page(|page| {
        page.open_design(&path_text);
        page.workers().finish_solves();
        explore_open_design(page);

        page.open_design(&rich_text());
        page.workers().finish_solves();
        press_button(page, "Explore Paths");
        page.workers().finish_solves();
        page.ui().global::<PathsModel>().invoke_explore_further(0);
        page.settle();
        let submitted = queued_explores(page);
        assert_eq!(submitted.len(), 1, "not the fresh run's result");
        assert!(submitted[0].further.is_some());
    });
}
