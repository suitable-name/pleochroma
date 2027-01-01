//! What became of a Re-Fit or a turn is told at the stone, the answer lands on its stone
//! whatever else was done meanwhile, and a press that turns nothing is no edit.

use pleochroma_cut_core::rough_plan::saved::format::parse_and_validate_plan;
use pleochroma_editor::rough_planner::axis::stone::{
    ACTION_LOCK, ACTION_POSE, ACTION_REASON, ACTION_REFIT, FITTED_AGAIN_NOTE, FITTING_AGAIN_NOTE,
    NO_FIT_NOTE,
};
use pleochroma_web::{
    RoughStoneRow,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::{HeldReply, WorkerId},
    protocol::{FromWorker, ToWorker},
    solve::{
        SolveRequest, SolveResponse,
        rough::{RoughAnswer, RoughJob},
    },
};
use slint::Model;

use super::STONES;
use crate::planner_setup::{
    block, design, entry, export, finish, import, open_planner, open_saved, planner, press_control,
    press_plan, save_as, type_into,
};

const REPLACED: &str = "The layouts were replaced meanwhile, so the piece was not fitted again.";

/// Plans a 40 mm block of a known Crystal Axis from the designs of `files` with at most
/// `stones` stones to a layout, and unfolds the stone rows.
fn planned_wide(page: &Page, files: &[(&str, u32, f64)], stones: i32) {
    for &(file, number, pavilion) in files {
        import(page, file, &design(number, pavilion, false));
    }
    open_planner(page);
    planner(page).set_max_stones(stones);
    block(page, "40");
    planner(page).invoke_axis_make_set();
    finish(page);
    press_plan(page);
    finish(page);
    press_control(page, STONES);
}

const ONE_DESIGN: [(&str, u32, f64); 1] = [("a.psdd", 1, 41.0)];

fn row(page: &Page, stone: usize) -> RoughStoneRow {
    planner(page)
        .get_stone_rows()
        .row_data(stone)
        .expect("the stone's row")
}

/// Presses the button of `action` of stone `stone`.
fn act(page: &Page, stone: i32, action: i32, text: &str) {
    planner(page).invoke_stone_action(stone, action, text.into());
    page.settle();
}

/// The planner Worker whose next job is a re-fit, and that job's number.
fn waiting_refit(page: &Page) -> (WorkerId, u64) {
    let workers = page.workers();
    for _ in 0..8 {
        let _ = workers.boot();
        for worker in workers.alive() {
            for message in workers.inbox(worker.id) {
                if let ToWorker::Solve {
                    job_id,
                    request: SolveRequest::RoughPlanner(RoughJob::Refit { .. }),
                    ..
                } = message
                {
                    return (worker.id, job_id);
                }
            }
        }
        // A lane takes one job at a time, so the jobs ahead (an Undo asks for new figures)
        // are answered first.
        for worker in workers.alive() {
            if !workers.inbox(worker.id).is_empty() {
                let _ = workers.run_next(worker.id);
            }
        }
        page.settle();
    }
    panic!("no re-fit is waiting");
}

/// Computes the waiting re-fit and keeps its reply back.
fn hold_refit(page: &Page) -> HeldReply {
    let (worker, _) = waiting_refit(page);
    let workers = page.workers();
    // A job's cancel URL is posted ahead of it.
    while workers
        .inbox(worker)
        .first()
        .is_some_and(|message| matches!(message, ToWorker::WatchCancel { .. }))
    {
        let _ = workers.run_next(worker);
    }
    workers.compute_next(worker).expect("the re-fit computes")
}

#[test]
fn a_re_fit_says_at_its_stone_how_it_ended() {
    Browser::new().page(|page| {
        planned_wide(page, &ONE_DESIGN, 2);
        // The re-fit drops this pose, so it is an undo step also when it finds the same piece
        // again.
        act(page, 0, ACTION_POSE, "1");
        act(page, 0, ACTION_REFIT, "");
        let working = row(page, 0);
        assert_eq!(working.note, FITTING_AGAIN_NOTE);
        assert!(working.working);
        assert!(!row(page, 1).working);
        assert_eq!(planner(page).get_axis_note(), "");
        // Only the Reason of a stone that is worked on can change.
        act(page, 0, ACTION_LOCK, "");
        assert!(!row(page, 0).locked);
        assert_eq!(row(page, 0).note, FITTING_AGAIN_NOTE);

        finish(page);
        let done = row(page, 0);
        assert_eq!(done.note, FITTED_AGAIN_NOTE);
        assert_eq!(done.note_level, 1);
        assert!(!done.working);
        assert_eq!(planner(page).get_axis_note(), "");

        press_control(page, "Undo");
        page.settle();
        assert_eq!(row(page, 0).note, "");

        act(page, 0, ACTION_REFIT, "");
        let (worker, job_id) = waiting_refit(page);
        page.workers().answer(
            worker,
            FromWorker::SolveResult {
                job_id,
                response: Box::new(SolveResponse::RoughPlanner(RoughAnswer::Refitted(None))),
                elapsed_ms: 1.0,
            },
        );
        page.settle();
        let failed = row(page, 0);
        assert_eq!(failed.note, NO_FIT_NOTE);
        assert_eq!(failed.note_level, 3);
        assert!(!failed.working);
        assert_eq!(planner(page).get_axis_note(), "");
    });
}

#[test]
fn a_refused_design_rule_value_is_told_at_that_rule() {
    const REFUSED: &str = "Tolerance must be a number in degrees.";
    Browser::new().page(|page| {
        planned_wide(page, &[("a.psdd", 1, 41.0), ("b.psdd", 2, 43.0)], 1);
        // The rule of one design belongs to the selected design row.
        planner(page).invoke_select_group(0, 0);
        page.settle();
        let shown = planner(page).get_design_rule_entry();
        let designs = [
            entry(page, "a.psdd").item.id,
            entry(page, "b.psdd").item.id,
        ];
        assert!(designs.contains(&i64::from(shown)), "{shown}");
        let edit = |field: i32, text: &str| {
            planner(page).invoke_rule_edit(shown, field, text.into());
            page.settle();
        };
        edit(0, "2");
        edit(3, "abc");
        assert_eq!(planner(page).get_design_rule_error(), REFUSED);
        assert_eq!(planner(page).get_axis_note(), "");
        edit(3, "5");
        assert_eq!(planner(page).get_design_rule_error(), "");

        edit(3, "abc");
        planner(page).invoke_select_result(1);
        page.settle();
        assert_ne!(planner(page).get_design_rule_entry(), shown);
        assert_eq!(planner(page).get_design_rule_error(), "");
        assert_eq!(planner(page).get_axis_note(), "");
    });
}

#[test]
fn two_refits_and_another_selection_both_arrive() {
    Browser::new().page(|page| {
        planned_wide(page, &ONE_DESIGN, 2);
        act(page, 0, ACTION_REFIT, "");
        act(page, 1, ACTION_REFIT, "");
        planner(page).invoke_select_group(0, 0);
        page.settle();
        type_into(page, "Carat (ct)", "12");
        act(page, 0, ACTION_REASON, "why");
        finish(page);
        for stone in [0, 1] {
            assert_eq!(row(page, stone).note, FITTED_AGAIN_NOTE, "{stone}");
        }
        assert_eq!(row(page, 0).reason, "why");
        // Each re-fit found the very piece it started from, which is no undo step: the Reason
        // is the newest one.
        press_control(page, "Undo");
        page.settle();
        assert_eq!(row(page, 0).reason, "");
    });

    Browser::new().page(|page| {
        planned_wide(page, &ONE_DESIGN, 1);
        press_control(page, "Free Orientation");
        finish(page);
        planner(page).invoke_select_group(0, 0);
        page.settle();
        type_into(page, "Carat (ct)", "12");
        let (x, y, width, height) = page.rect_of_id("FitView::view_area");
        let centre = (x + width / 2.0, y + height / 2.0);
        page.drag(centre, (centre.0 + 70.0, centre.1 + 30.0));
        finish(page);
        assert_eq!(planner(page).get_free_stone(), 0);
        assert!(row(page, 0).status.starts_with("overridden"));
        act(page, 0, ACTION_LOCK, "");
        assert_eq!(planner(page).get_free_stone(), -1);
        assert_eq!(row(page, 0).note, "");
    });
}

#[test]
fn a_refit_for_replaced_layouts_says_so() {
    Browser::new().page(|page| {
        planned_wide(page, &ONE_DESIGN, 2);
        let _ = save_as(page, "Kept");
        planner(page).set_results_tab(0);
        page.settle();
        act(page, 0, ACTION_REFIT, "");
        let held = hold_refit(page);
        open_saved(page, "Kept");
        assert_ne!(planner(page).get_loaded_banner(), "");
        page.workers().deliver(held);
        finish(page);
        assert!(page.toasts().iter().any(|toast| toast.message == REPLACED));
        assert!(!planner(page).get_results_unsaved());
        for note in planner(page).get_stone_rows().iter().map(|row| row.note) {
            assert_eq!(note, "");
        }
    });

    Browser::new().page(|page| {
        planned_wide(page, &ONE_DESIGN, 2);
        act(page, 0, ACTION_REFIT, "");
        let held = hold_refit(page);
        press_plan(page);
        assert!(planner(page).get_running());
        page.workers().deliver(held);
        page.settle();
        assert!(planner(page).get_running());
        assert_eq!(planner(page).get_stone_rows().row_count(), 0);

        planner(page).invoke_cancel();
        finish(page);
        assert!(planner(page).get_results_unsaved());
        assert_eq!(row(page, 0).note, FITTED_AGAIN_NOTE);
    });
}

#[test]
fn a_re_fitted_stone_keeps_the_yield_right() {
    Browser::new().page(|page| {
        planned_wide(page, &ONE_DESIGN, 2);
        act(page, 0, ACTION_REFIT, "");
        finish(page);
        assert_eq!(row(page, 0).note, FITTED_AGAIN_NOTE);
        let _ = save_as(page, "Fitted");
        let plan = parse_and_validate_plan(&export(page, "Fitted")).expect("an exported plan opens");
        let layout = &plan.layouts[0];
        let stones: f64 = layout.stones.iter().map(|stone| stone.volume_mm3).sum();
        let block = 40.0 * 15.0 * 10.0;
        assert!(
            (layout.yield_fraction - stones / block).abs() < 1e-9,
            "{} {stones}",
            layout.yield_fraction
        );
    });
}

#[test]
fn a_click_that_turns_nothing_is_no_undo_step() {
    Browser::new().page(|page| {
        planned_wide(page, &ONE_DESIGN, 1);
        // The newest undo step is now this Reason.
        act(page, 0, ACTION_REASON, "why");
        press_control(page, "Free Orientation");
        finish(page);
        let before = row(page, 0).status;
        let (x, y, width, height) = page.rect_of_id("FitView::view_area");
        let centre = (x + width / 2.0, y + height / 2.0);
        page.pointer_down(centre.0, centre.1);
        page.pointer_up(centre.0, centre.1);
        finish(page);
        assert_eq!(row(page, 0).status, before);
        press_control(page, "Undo");
        page.settle();
        assert_eq!(row(page, 0).reason, "");
        press_control(page, "Redo");
        page.settle();
        assert_eq!(row(page, 0).reason, "why");

        page.drag(centre, (centre.0 + 70.0, centre.1 + 30.0));
        finish(page);
        assert!(row(page, 0).status.starts_with("overridden"));
        press_control(page, "Undo");
        page.settle();
        assert_eq!(row(page, 0).status, before);
        assert_eq!(row(page, 0).reason, "why");
        assert_eq!(planner(page).get_free_stone(), 0);
    });
}
