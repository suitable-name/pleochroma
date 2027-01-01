//! Optimize's "Only Selected Tiers" and a lesson run that finds nothing to change.

use pleochroma_cut_core::Design;
use pleochroma_web::{
    AppModel, GuideModel, OptimizeModel, TierTableModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    protocol::{FromWorker, ToWorker},
    solve::{OptimizeResultData, SolveRequest, SolveResponse},
};
use slint::ComponentHandle;

use crate::{
    designs::{center_points, design_text, open},
    trials::{run_optimize, waiting_jobs},
};

fn design(page: &Page) -> Design {
    let app = page.app();
    app.design
        .as_ref()
        .expect("a design is open")
        .session
        .design
        .clone()
}

fn optimize(page: &Page) -> OptimizeModel<'_> {
    page.ui().global::<OptimizeModel>()
}

fn toggle_row(page: &Page, row: i32) {
    page.ui()
        .global::<TierTableModel>()
        .invoke_toggle_multi(row);
    page.wait_ms(300);
}

const fn is_optimize(request: &SolveRequest) -> bool {
    matches!(request, SolveRequest::Optimize { .. })
}

/// The tier lists of the Optimize requests that wait, one per request.
fn submitted(page: &Page) -> Vec<Option<Vec<u32>>> {
    let workers = page.workers();
    workers
        .alive()
        .into_iter()
        .flat_map(|worker| workers.inbox(worker.id))
        .filter_map(|message| match message {
            ToWorker::Solve {
                request: SolveRequest::Optimize { params, .. },
                ..
            } => Some(params.only_tiers),
            _ => None,
        })
        .collect()
}

/// Run is refused: no request leaves the page and the design stays.
fn assert_refused(page: &Page, hint: &str) {
    assert!(
        !optimize(page).get_available(),
        "{}",
        optimize(page).get_hint()
    );
    assert!(
        optimize(page).get_hint().contains(hint),
        "{}",
        optimize(page).get_hint()
    );
    let before = design_text(page);
    optimize(page).invoke_run();
    page.wait_ms(100);
    assert_eq!(submitted(page), Vec::<Option<Vec<u32>>>::new());
    assert!(!optimize(page).get_running());
    assert_eq!(design_text(page), before);
}

/// With "Only Selected Tiers" ticked, an empty selection and a selection of tiers
/// that cannot turn disable Optimize with a hint and send nothing; one eligible tier confines
/// the run and its changes to that tier. Unticked, the run is unrestricted. Fails when
/// the empty selection is dropped and the whole design is searched.
#[test]
fn only_selected_tiers_never_widens_to_the_whole_design() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        // At 43 degrees the pavilion tier alone has a gain to find; near 36 it has none.
        open(page, &center_points(43.0));
        page.show_inspector_tab(2);
        page.wait_ms(300);
        assert!(optimize(page).get_available(), "unrestricted to begin with");
        optimize(page).set_keep_look(false);
        page.scroll_into_view("Only Selected Tiers");
        page.click_control("Only Selected Tiers");
        page.wait_ms(300);
        assert!(optimize(page).get_only_selected());
        assert_refused(page, "no tier is selected");

        // The girdle is vertical: nothing about it can turn.
        toggle_row(page, 0);
        assert_refused(page, "None of the selected tiers can change");

        toggle_row(page, 0);
        toggle_row(page, 1);
        assert!(
            optimize(page).get_available(),
            "{}",
            optimize(page).get_hint()
        );
        let before = design(page);
        let before_text = design_text(page);
        optimize(page).invoke_run();
        page.settle();
        assert_eq!(submitted(page), [Some(vec![1])]);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert!(
            optimize(page).get_can_apply(),
            "{}",
            optimize(page).get_status()
        );
        optimize(page).invoke_apply();
        page.wait_ms(300);
        let after = design(page);
        let changed: Vec<usize> = before
            .tiers
            .iter()
            .zip(&after.tiers)
            .enumerate()
            .filter(|(_, (was, is))| was.angle_deg.to_bits() != is.angle_deg.to_bits())
            .map(|(index, _)| index)
            .collect();
        assert_eq!(changed, [1]);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(design_text(page), before_text);

        // Unticked: the whole design again.
        page.scroll_into_view("Only Selected Tiers");
        page.click_control("Only Selected Tiers");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        optimize(page).invoke_run();
        page.settle();
        assert_eq!(submitted(page), [None]);
    });
}

/// An Optimize answer that changes no tier.
const fn nothing_found() -> OptimizeResultData {
    OptimizeResultData {
        provenance: None,
        before: [10.0, 10.0, 80.0],
        before_score: 1.0,
        before_yield_loss_pct: 0.0,
        after: [10.0, 10.0, 80.0],
        after_score: 1.0,
        after_yield_loss_pct: 0.0,
        evaluations: 100,
        changes: Vec::new(),
        cancelled: false,
        polish_evaluations: 0,
        polish_improvement: 0.0,
        material_note: None,
        keep_look: false,
        look_label: None,
        look_lines: Vec::new(),
    }
}

const LESSON: &str = "optimizing-optimize";

/// A run that finds nothing leaves the lesson on its run step with Apply disabled;
/// the next run's result moves it on, Apply completes the apply step and one Undo restores the
/// angles. Fails when the lesson moves to a result it cannot apply.
#[test]
fn a_lesson_run_that_changes_nothing_stays_on_the_run_step() {
    Browser::new().page(|page| {
        page.ui()
            .global::<GuideModel>()
            .invoke_start_guide(LESSON.into());
        page.settle();
        page.wait_ms(500);
        page.workers().finish_solves();
        page.wait_ms(300);
        page.enter_lesson_step(LESSON, "Run a short search");
        let guide = page.ui().global::<GuideModel>();
        let step = guide.get_step_index();
        let model = optimize(page);
        model.set_weight_windowing("4".into());
        model.set_budget_text("100".into());
        // As the lesson's earlier step leaves it.
        model.set_keep_look(false);
        let before = design_text(page);

        model.invoke_run();
        page.settle();
        let (worker, job_id) = waiting_jobs(page, is_optimize)
            .pop()
            .expect("the run waits in a Worker");
        page.workers().answer(
            worker,
            FromWorker::SolveResult {
                job_id,
                response: Box::new(SolveResponse::Optimized(nothing_found())),
                elapsed_ms: 0.0,
            },
        );
        page.wait_ms(3000);
        assert!(!model.get_running());
        assert!(!model.get_can_apply());
        // A result without a changed angle has no list and nothing to explain.
        assert_eq!(model.get_change_note(), "");
        assert!(!guide.get_step_done());
        assert_eq!(guide.get_step_index(), step);
        assert_eq!(page.lesson_events(), Vec::<String>::new());
        model.invoke_apply();
        assert_eq!(design_text(page), before);

        // The retry finds a change.
        run_optimize(page);
        page.wait_ms(3000);
        assert_eq!(guide.get_step_index(), step + 1);

        page.enter_lesson_step(LESSON, "Apply the result");
        let apply_step = guide.get_step_index();
        model.invoke_apply();
        page.wait_ms(3000);
        page.workers().finish_solves();
        assert_ne!(design_text(page), before);
        assert_eq!(guide.get_step_index(), apply_step + 1);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(design_text(page), before);
    });
}
