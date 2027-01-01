//! The Trials view: the picked trial on the stone, and what other areas share of it.

use pleochroma_editor::guide::solving_events::PATHS_PREVIEWED;
use pleochroma_web::{
    AppModel, DeepSolveModel, InspectorModel, OptimizeModel, TrialsModel, VariantsModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, ToWorker, WorkerRole},
    solve::{SolveOutcome, SolveRequest, SolveResponse},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, design_text, open, type_pavilion_angle},
    material_editor::undo_steps,
};

/// A refused "Re-score Trials" names the run that is in the way, and starts once that run is
/// over.
#[test]
fn a_rescore_in_the_browser_names_the_deep_solve() {
    Browser::new().page(|page| {
        open_trials(page, &center_points(41.0));
        // Kept while unsolved and edited again at once: nothing scores it by itself.
        type_pavilion_angle(page, "43");
        page.press("Ctrl+Shift+K");
        type_pavilion_angle(page, "44");
        page.workers().finish_solves();
        page.wait_ms(1500);
        let model = page.ui().global::<TrialsModel>();
        assert!(model.get_rescore_needed());

        page.ui().global::<DeepSolveModel>().set_running(true);
        model.invoke_rescore();
        page.settle();
        let said = page.toasts().pop().expect("a message");
        assert_eq!(
            said.message,
            "Deep Solve is running. Wait for it to finish or cancel it first."
        );
        assert!(!model.get_rescoring());

        page.ui().global::<DeepSolveModel>().set_running(false);
        model.invoke_rescore();
        assert!(model.get_rescoring());
    });
}

/// The Advanced interface, `design` open and solved, and the History tab on its Trials view.
pub fn open_trials(page: &Page, design: &str) {
    page.click("Advanced Interface");
    open(page, design);
    show_trials(page);
}

/// The History tab on its Trials view.
pub fn show_trials(page: &Page) {
    let inspector = page.ui().global::<InspectorModel>();
    page.show_inspector_tab(4);
    inspector.set_history_view(2);
    page.settle();
}

/// The numbers of the trials the list shows.
pub fn trial_numbers(page: &Page) -> Vec<u32> {
    page.labels()
        .iter()
        .filter_map(|label| {
            label
                .strip_prefix("Trial ")?
                .split_once(',')?
                .0
                .parse()
                .ok()
        })
        .collect()
}

/// The accessible label of the row of trial `number`.
pub fn row_label(page: &Page, number: u32) -> String {
    let start = format!("Trial {number},");
    page.labels()
        .into_iter()
        .find(|label| label.starts_with(&start))
        .unwrap_or_else(|| panic!("no row of trial {number}"))
}

pub fn click_row(page: &Page, number: u32) {
    let label = row_label(page, number);
    page.click(&label);
}

/// Every Worker with a job `wanted` waiting, with that job's id.
pub fn waiting_jobs(page: &Page, wanted: fn(&SolveRequest) -> bool) -> Vec<(WorkerId, u64)> {
    let workers = page.workers();
    workers
        .alive()
        .into_iter()
        .flat_map(|worker| {
            workers
                .inbox(worker.id)
                .into_iter()
                .filter_map(move |message| match message {
                    ToWorker::Solve {
                        job_id, request, ..
                    } if wanted(&request) => Some((worker.id, job_id)),
                    _ => None,
                })
        })
        .collect()
}

/// The Worker a plain solve waits in, and that job's id.
pub fn waiting_solve(page: &Page) -> (WorkerId, u64) {
    waiting_jobs(page, |request| matches!(request, SolveRequest::Solve))
        .pop()
        .expect("a solve waits in a Worker")
}

/// Runs the real Optimize search on the open design.
pub fn run_optimize(page: &Page) {
    page.ui().global::<OptimizeModel>().invoke_run();
    page.settle();
    page.workers().finish_solves();
    page.wait_ms(300);
    assert!(
        page.ui().global::<OptimizeModel>().get_can_apply(),
        "the search proposed no change: {}",
        page.ui().global::<OptimizeModel>().get_status()
    );
}

/// Keeps trial 1 solved at 41 degrees, trial 2 at 43 and trial 3 at 44 without their masts,
/// and leaves the design at 44, solved.
fn keep_three(page: &Page) {
    open_trials(page, &center_points(41.0));
    page.press("Ctrl+Shift+K");
    for angle in ["43", "44"] {
        type_pavilion_angle(page, angle);
        page.press("Ctrl+Shift+K");
        page.workers().finish_solves();
        page.wait_ms(300);
    }
    // The view card's figures are done too: they would keep a preview's solve waiting for
    // the job lane, in no Worker yet.
    page.wait_ms(1000);
    page.workers().finish_solves();
    assert_eq!(page.kept_trials().len(), 3);
}

/// Two trials, the first one picked, and `text` typed into its note field and not entered.
fn type_a_note(page: &Page, text: &str) {
    open_trials(page, &center_points(41.0));
    page.press("Ctrl+Shift+K");
    type_pavilion_angle(page, "43");
    page.press("Ctrl+Shift+K");
    page.workers().finish_solves();
    page.wait_ms(300);
    click_row(page, 1);
    page.scroll_into_view("Trial Note");
    page.click_control("Trial Note");
    page.type_text(text);
}

/// A way out of the note field.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    Restore,
    SameRow,
    OtherRow,
    OtherTab,
    StepsView,
    SaveAsVariant,
    Delete,
}

fn leave(page: &Page, way: Way) {
    match way {
        Way::Restore => {
            page.scroll_into_view("Restore");
            page.click_control("Restore");
        }
        Way::SameRow => click_row(page, 1),
        Way::OtherRow => click_row(page, 2),
        Way::OtherTab => page.show_inspector_tab(0),
        Way::StepsView => page.ui().global::<InspectorModel>().set_history_view(0),
        Way::SaveAsVariant => {
            page.scroll_into_view("Save as Variant...");
            page.click_control("Save as Variant...");
        }
        // The tier table has a Delete button of its own, drawn before the Trials view's.
        Way::Delete => page.click_nth_control("Delete", 1),
    }
    page.wait_ms(500);
    page.workers().finish_solves();
    page.wait_ms(500);
}

/// Fails when a note typed and not entered is lost by a button, a row, another view or
/// another tab, or when the variant of the trial lacks it.
#[test]
fn a_note_that_was_not_entered_survives_every_way_out() {
    for way in [
        Way::Restore,
        Way::SameRow,
        Way::OtherRow,
        Way::OtherTab,
        Way::StepsView,
        Way::SaveAsVariant,
        Way::Delete,
    ] {
        Browser::new().page(|page| {
            type_a_note(page, "steeper");
            leave(page, way);
            if way == Way::Delete {
                assert_eq!(trial_numbers(page), [2]);
                // A render Worker that a loaded machine starves says so ("Render: ..."),
                // which is no word about the trial.
                assert!(
                    page.toasts()
                        .iter()
                        .all(|toast| toast.kind != "error" || toast.message.starts_with("Render: ")),
                    "{:?}",
                    page.toasts()
                );
                return;
            }
            if way == Way::SaveAsVariant {
                page.ui().global::<InspectorModel>().set_history_view(1);
                page.wait_ms(500);
                let variants = page.ui().global::<VariantsModel>();
                assert_eq!(variants.get_rows().row_count(), 1);
                let row = variants.get_rows().row_data(0).expect("the variant");
                assert_eq!(row.name.as_str(), "Trial 1");
                assert_eq!(row.note.as_str(), "steeper");
            }
            show_trials(page);
            page.wait_ms(300);
            let label = row_label(page, 1);
            assert!(label.contains("steeper"), "{way:?}: {label}");
        });
    }
}

/// Fails when a note over the limit is cut, or an action or a row runs over it.
#[test]
fn a_refused_note_stops_the_action_and_stays_in_the_field() {
    Browser::new().page(|page| {
        let long = "a".repeat(201);
        let sentence = "Use a shorter note: a trial note holds 200 characters, this one has 201.";
        type_a_note(page, &long);
        let design = design_text(page);
        let steps = undo_steps(page);
        leave(page, Way::Restore);
        assert_eq!(design_text(page), design);
        assert_eq!(undo_steps(page), steps);
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.kind == "error" && toast.message == sentence),
            "{:?}",
            page.toasts()
        );
        assert_eq!(page.value_of("Trial Note"), long);
        assert_eq!(page.description_of("Trial Note"), sentence);

        leave(page, Way::OtherRow);
        let model = page.ui().global::<TrialsModel>();
        assert_eq!(model.get_selected(), 1, "the row stays picked");
        assert_eq!(page.value_of("Trial Note"), long);

        assert_eq!(
            model.invoke_commit_trial_note("x".into(), "a".into()).as_str(),
            pleochroma_editor::trials::TRIAL_GONE_TEXT
        );
    });
}

/// The pavilion angle of the design the stone previews.
fn previewed(page: &Page) -> Option<f64> {
    page.previewed()
        .map(|(design, _)| design.tiers[1].angle_deg)
}

/// The trial shown before leaves the stone at once when an unsolved one is picked; the
/// new one shows its own design and masts, quietly, once, and a second click takes it off.
/// Fails when trial 1 stays on the stone while trial 2 is being solved.
#[test]
fn switching_to_an_unsolved_trial_takes_the_previous_stone_off() {
    Browser::new().page(|page| {
        keep_three(page);
        page.enter_lesson_step("solving-trials", "Restore the first trial");
        let open_design = design_text(page);
        click_row(page, 1);
        assert_eq!(previewed(page), Some(-41.0));
        let model = page.ui().global::<TrialsModel>();
        assert_eq!(
            model.get_selected_preview(),
            pleochroma_editor::trials::PREVIEW_SHOWN_TEXT
        );
        assert_eq!(
            model.get_selected_hint(),
            pleochroma_editor::trials::PICKED_SHOWN_HINT
        );

        click_row(page, 2);
        assert_eq!(previewed(page), None);
        assert_eq!(
            model.get_selected_preview(),
            pleochroma_editor::trials::PREVIEW_SOLVING_TEXT
        );
        assert_eq!(
            model.get_selected_hint(),
            pleochroma_editor::trials::PICKED_HINT
        );
        assert_eq!(
            waiting_jobs(page, |request| matches!(request, SolveRequest::Solve)).len(),
            1
        );
        page.workers().finish_solves();
        page.wait_ms(1000);
        let (design, masts) = page.previewed().expect("trial 2 is on the stone");
        assert_eq!(design.tiers[1].angle_deg, -43.0);
        // sin 43: trial 2's own first pavilion mast.
        assert!((masts[1].mast - 0.6820).abs() < 1e-4, "{}", masts[1].mast);
        assert!(!page.lesson_events().iter().any(|e| e == PATHS_PREVIEWED));

        // The Render tab draws the open design: the card and the row say where the trial
        // is shown, and take it back with the Solid tab.
        let app = page.ui().global::<AppModel>();
        app.set_view_tab(0);
        app.invoke_view_tab_changed(0);
        page.wait_ms(500);
        assert_eq!(
            model.get_selected_preview(),
            pleochroma_editor::trials::PREVIEW_OTHER_VIEW_TEXT
        );
        assert_eq!(
            model.get_selected_hint(),
            pleochroma_editor::trials::PICKED_HINT
        );
        app.set_view_tab(1);
        app.invoke_view_tab_changed(1);
        page.wait_ms(500);
        assert_eq!(
            model.get_selected_preview(),
            pleochroma_editor::trials::PREVIEW_SHOWN_TEXT
        );

        click_row(page, 2);
        assert_eq!(previewed(page), None);
        assert_eq!(design_text(page), open_design);
    });
}

/// An answer for the trial picked before changes nothing.
#[test]
fn a_late_preview_answer_does_not_replace_the_newer_pick() {
    Browser::new().page(|page| {
        keep_three(page);
        click_row(page, 2);
        let (worker, _) = waiting_solve(page);
        let held = page
            .workers()
            .compute_next(worker)
            .expect("trial 2 is being solved");
        click_row(page, 3);
        page.workers().deliver(held);
        assert_eq!(previewed(page), None);
        page.workers().finish_solves();
        assert_eq!(previewed(page), Some(-44.0));
    });
}

/// How a preview solve can fail.
#[derive(Debug, Clone, Copy)]
enum Failure {
    /// The Worker takes no message.
    RefusedJob,
    /// An answer that carries no solved depths.
    Unsolved,
    /// The Worker cannot read the design.
    Invalid,
    /// The Worker dies.
    DeadWorker,
}

fn answer(page: &Page, response: SolveResponse) {
    let (worker, job_id) = waiting_solve(page);
    page.workers().answer(
        worker,
        FromWorker::SolveResult {
            job_id,
            response: Box::new(response),
            elapsed_ms: 0.0,
        },
    );
}

/// The Workers that run solve jobs, the figures Worker among them.
fn solve_workers(page: &Page) -> Vec<WorkerId> {
    page.workers()
        .alive()
        .into_iter()
        .filter(|worker| worker.role == Some(WorkerRole::Solve))
        .map(|worker| worker.id)
        .collect()
}

/// Picks trial 2 and makes its solve fail in the way of `failure`.
fn pick_and_fail(page: &Page, failure: Failure) {
    let refused = solve_workers(page);
    if matches!(failure, Failure::RefusedJob) {
        page.workers().refuse_spawns(Some("refused"));
        for &worker in &refused {
            page.workers().refuse_posts(worker, Some("refused"));
        }
    }
    click_row(page, 2);
    match failure {
        Failure::RefusedJob => {
            page.wait_ms(300);
            page.workers().refuse_spawns(None);
            for worker in refused {
                page.workers().refuse_posts(worker, None);
            }
        }
        Failure::Unsolved => answer(
            page,
            SolveResponse::Solved(SolveOutcome {
                solved: None,
                error: Some("no depths".to_owned()),
                status_text: String::new(),
                status_is_problem: true,
                warnings: Vec::new(),
                planes: Vec::new(),
                too_many_planes: false,
                tier_count: 5,
            }),
        ),
        Failure::Invalid => answer(
            page,
            SolveResponse::InvalidDesign {
                message: "broken".to_owned(),
            },
        ),
        Failure::DeadWorker => {
            let (worker, _) = waiting_solve(page);
            page.workers().crash(worker, "boom");
        }
    }
    page.wait_ms(300);
}

/// Every way the preview solve can fail says why and leaves the open design on the
/// stone; a click on the picked row clears it and the next one tries again. Fails when
/// the previous stone stays and nothing is said.
#[test]
fn a_failed_preview_says_why_and_can_be_tried_again() {
    for failure in [
        Failure::RefusedJob,
        Failure::Unsolved,
        Failure::Invalid,
        Failure::DeadWorker,
    ] {
        Browser::new().page(|page| {
            keep_three(page);
            click_row(page, 1);
            pick_and_fail(page, failure);
            assert_eq!(previewed(page), None, "{failure:?}");
            let said = page.toasts().pop().expect("a message");
            assert_eq!(said.kind, "error", "{failure:?}");
            assert!(
                said.message.starts_with("Trial 2 cannot be shown."),
                "{failure:?}: {}",
                said.message
            );
            page.workers().finish_solves();

            click_row(page, 2);
            click_row(page, 2);
            page.workers().finish_solves();
            assert_eq!(previewed(page), Some(-43.0), "{failure:?}");
        });
    }
}
