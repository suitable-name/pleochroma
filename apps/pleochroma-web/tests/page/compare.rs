//! The compare dialog after a failed side.

use pleochroma_web::{
    BaselineModel, CompareModel, InspectorModel, VariantsModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, WorkerRole},
    solve::{SolveRequest, SolveResponse},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, open, type_pavilion_angle},
    trials::{waiting_jobs, waiting_solve},
};

/// Saves the open design as a variant.
fn save_variant(page: &Page) {
    let model = page.ui().global::<VariantsModel>();
    model.invoke_begin_save(-1);
    page.settle();
    model.invoke_submit_form();
    page.wait_ms(500);
}

/// Two variants (41 and 43 degrees), neither of which carries masts, chosen for comparison.
pub fn two_variants(page: &Page) {
    page.click("Advanced Interface");
    open(page, &center_points(41.0));
    let inspector = page.ui().global::<InspectorModel>();
    page.show_inspector_tab(4);
    inspector.set_history_view(1);
    page.settle();
    save_variant(page);
    type_pavilion_angle(page, "43");
    page.workers().finish_solves();
    save_variant(page);
    let model = page.ui().global::<VariantsModel>();
    assert_eq!(model.get_choices().row_count(), 3);
    model.set_compare_first(1);
    model.set_compare_second(2);
    // The view card's figures are done first: they would keep the comparison's jobs waiting.
    page.wait_ms(1000);
    page.workers().finish_solves();
}

/// Opens the two variants in the compare dialog; both sides wait for their solves.
pub fn compare_variants(page: &Page) {
    page.ui()
        .global::<VariantsModel>()
        .invoke_compare_pictures();
    page.wait_ms(300);
}

fn status(page: &Page) -> String {
    page.ui().global::<CompareModel>().get_status().to_string()
}

fn solve_workers(page: &Page) -> Vec<WorkerId> {
    page.workers()
        .alive()
        .into_iter()
        .filter(|worker| worker.role == Some(WorkerRole::Solve))
        .map(|worker| worker.id)
        .collect()
}

fn refuse(page: &Page, workers: &[WorkerId], reason: Option<&str>) {
    page.workers().refuse_spawns(reason);
    for &worker in workers {
        page.workers().refuse_posts(worker, reason);
    }
}

fn finish(page: &Page) {
    // Twice: a side's figures jobs are posted while the page reacts to its solve, behind the
    // view card's own.
    for _ in 0..2 {
        page.workers().finish_solves();
        page.wait_ms(1000);
    }
}

/// How one side's solve is made to fail.
#[derive(Debug, Clone, Copy)]
enum Failure {
    /// The Worker dies with the side's job: a failure that arrives later.
    Crash,
    /// The Worker takes no further message: the side's job is turned down when it is posted.
    Refused,
}

/// Makes side `side` fail in the way of `failure`, leaving the other side healthy.
fn fail_side(page: &Page, side: usize, failure: Failure) {
    let workers = solve_workers(page);
    match failure {
        Failure::Crash => {
            compare_variants(page);
            if side == 1 {
                let (worker, _) = waiting_solve(page);
                assert!(page.workers().run_next(worker));
            }
            let (worker, _) = waiting_solve(page);
            page.workers().crash(worker, "boom");
        }
        Failure::Refused => {
            // Refusing before the comparison turns down both. Side 0 is posted at once and
            // side 1 is the next post to that Worker: refusing that one post turns down side
            // 1 alone (a lasting refusal would also turn down side 0's figures jobs).
            if side == 0 {
                refuse(page, &workers, Some("refused"));
                compare_variants(page);
                finish(page);
                refuse(page, &workers, None);
            } else {
                compare_variants(page);
                for &worker in &workers {
                    page.workers().refuse_next_post(worker, "refused");
                }
            }
        }
    }
    finish(page);
}

/// Each side in turn, failing at once or later, ends the wait and is named; the healthy
/// side is not. Fails when such an answer is ignored and the dialog waits for ever.
#[test]
fn a_failed_side_is_named_and_the_other_is_not() {
    for (side, failure) in [
        (0, Failure::Crash),
        (1, Failure::Crash),
        (1, Failure::Refused),
    ] {
        Browser::new().page(|page| {
            two_variants(page);
            fail_side(page, side, failure);
            let status = status(page);
            let [failed, healthy] = [["Before", "After"][side], ["Before", "After"][1 - side]];
            assert!(
                status.contains(&format!("{failed} does not solve:")),
                "{failure:?} {side}: {status}"
            );
            assert!(
                !status.contains(&format!("{healthy} does not solve:")),
                "{failure:?} {side}: {status}"
            );
            assert_eq!(
                page.compared_sides().map(|sides| sides[1 - side]),
                Some(true),
                "the healthy side is measured"
            );
            page.ui().global::<CompareModel>().invoke_close();
            assert!(!page.ui().global::<CompareModel>().get_is_open());
        });
    }
}

/// A refusal from the start turns down both sides, and the dialog does not wait.
#[test]
fn a_refusal_from_the_start_ends_both_sides() {
    Browser::new().page(|page| {
        two_variants(page);
        fail_side(page, 0, Failure::Refused);
        let status = status(page);
        assert!(status.contains("Before does not solve:"), "{status}");
        assert!(status.contains("After does not solve:"), "{status}");
    });
}

/// The Baseline comparison of a design with one changed angle: both sides carry masts.
pub fn snapshot_compare(page: &Page) {
    open(page, &center_points(41.0));
    page.ui().global::<BaselineModel>().invoke_set_baseline();
    page.wait_ms(300);
    type_pavilion_angle(page, "43");
    page.workers().finish_solves();
    // The view card's figures are posted during the pause: done too, or they would keep
    // the comparison's jobs waiting.
    page.wait_ms(1500);
    page.workers().finish_solves();
}

pub fn open_snapshot(page: &Page) {
    page.ui().global::<CompareModel>().invoke_open_snapshot();
    page.wait_ms(300);
}

/// A table-up measurement that fails is put down to its side, the strip says why, and
/// the other side keeps its figures.
#[test]
fn a_failed_table_up_is_put_down_to_its_side() {
    for side in [0_usize, 1] {
        Browser::new().page(|page| {
            snapshot_compare(page);
            open_snapshot(page);
            let table_up = |page: &Page| {
                waiting_jobs(page, |request| {
                    matches!(request, SolveRequest::MeasureTableUp { .. })
                })
                .pop()
                .expect("a table-up job waits")
                .0
            };
            if side == 1 {
                let worker = table_up(page);
                assert!(page.workers().run_next(worker));
            }
            let worker = table_up(page);
            page.workers().crash(worker, "boom");
            finish(page);
            let note = page.ui().global::<CompareModel>().get_metric_note();
            let name = ["Before", "After"][side];
            assert!(note.starts_with(&format!("{name}: ")), "{side}: {note}");
            let mut expected = [true, true];
            expected[side] = false;
            assert_eq!(page.compared_sides(), Some(expected));
        });
    }
}

/// The control and the late answer: two good sides fill the strip and turn together,
/// and an old failure that arrives after a close and reopen changes nothing.
#[test]
fn an_old_answer_leaves_the_reopened_comparison_alone() {
    Browser::new().page(|page| {
        two_variants(page);
        compare_variants(page);
        let (worker, job_id) = waiting_solve(page);
        let model = page.ui().global::<CompareModel>();
        model.invoke_close();
        compare_variants(page);
        page.workers().answer(
            worker,
            FromWorker::SolveResult {
                job_id,
                response: Box::new(SolveResponse::InvalidDesign {
                    message: "old".to_owned(),
                }),
                elapsed_ms: 0.0,
            },
        );
        finish(page);
        assert!(!status(page).contains("does not solve"), "{}", status(page));
        assert!(model.get_metric_rows().row_count() > 0);
        assert_eq!(page.compared_sides(), Some([true, true]));

        let images = || {
            [model.get_before_image(), model.get_after_image()].map(|image| {
                image
                    .to_rgba8()
                    .map(|pixels| pixels.as_bytes().to_vec())
                    .expect("a picture")
            })
        };
        let start = images();
        model.invoke_orbit(60.0, 30.0);
        finish(page);
        let turned = images();
        assert_ne!(turned[0], start[0], "the before stone turned");
        assert_ne!(turned[1], start[1], "the after stone turned");
    });
}
