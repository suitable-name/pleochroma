//! The Tilt to Window badge of the Tilt Performance dialog, over sweep answers that go
//! through the page's own answer handler. The dialog is opened through its model, the other
//! steps through its controls; the texts are written by hand. The chart's hover readout is
//! checked over the same answers.

use pleochroma_web::{
    TiltModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    protocol::{FromWorker, ToWorker, WorkerRole},
    solve::{SolveRequest, SolveResponse, TiltAxisData, TiltResultData, TiltToWindowStateData},
};
use slint::{ComponentHandle, Model};

use crate::designs::{center_points, open, type_pavilion_angle};

const SWEPT: &str = "Swept 4 axes of 181 points.";

/// The Worker whose next job is the tilt sweep, and that job's id, after running what is
/// queued before it.
fn waiting_sweep(page: &Page) -> (WorkerId, u64) {
    let workers = page.workers();
    for _ in 0..100 {
        page.wait_ms(20);
        let _ = workers.boot();
        // Solve Workers only: a render Worker would trace the picture over and over.
        let solvers = workers
            .alive()
            .into_iter()
            .filter(|worker| worker.role == Some(WorkerRole::Solve));
        for worker in solvers {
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
                        request: SolveRequest::Tilt { .. } | SolveRequest::TiltWithTools { .. },
                        ..
                    }) => return (worker.id, job_id),
                    Some(_) if workers.run_next(worker.id) => {}
                    _ => break,
                }
            }
        }
    }
    panic!("no tilt sweep waits in a Worker");
}

/// Answers the waiting sweep with `response` without computing it.
fn answer(page: &Page, response: SolveResponse) {
    let (worker, job_id) = waiting_sweep(page);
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

/// A finished sweep of four flat axes with the tilt to window `state` at `degrees`.
fn curves(state: TiltToWindowStateData, degrees: Option<f32>) -> SolveResponse {
    let axis = |azimuth_deg| TiltAxisData {
        azimuth_deg,
        brilliance: vec![50.0; 181],
        extinction: vec![20.0; 181],
        windowing: vec![5.0; 181],
        extras: None,
    };
    SolveResponse::TiltCurves(TiltResultData {
        axes: [0.0, 45.0, 90.0, 135.0].map(axis).to_vec(),
        tilt_to_window_state: state,
        tilt_to_window_deg: degrees,
    })
}

fn crossed(degrees: f32) -> SolveResponse {
    curves(TiltToWindowStateData::Crossed, Some(degrees))
}

/// Computes the solve of the last edit, leaving a waiting sweep alone.
fn solve_the_edit(page: &Page) {
    let workers = page.workers();
    let _ = workers.boot();
    let is_solve = |message: &ToWorker| {
        matches!(
            message,
            ToWorker::Solve {
                request: SolveRequest::Solve,
                ..
            }
        )
    };
    let worker = workers
        .alive()
        .into_iter()
        .find(|worker| workers.inbox(worker.id).iter().any(is_solve))
        .expect("the edit's solve waits")
        .id;
    while workers.inbox(worker).iter().any(is_solve) {
        assert!(workers.run_next(worker), "the Worker goes on");
    }
    page.wait_ms(300);
}

/// Every badge text the page draws.
fn badges(page: &Page) -> Vec<String> {
    page.labels()
        .into_iter()
        .filter(|label| label.starts_with("Tilt to Window") || label.starts_with("No window to"))
        .collect()
}

fn assert_badge(page: &Page, want: &str, when: &str) {
    assert_eq!(badges(page), [want], "{when}");
}

fn assert_no_badge(page: &Page, when: &str) {
    assert_eq!(badges(page), [] as [String; 0], "{when}");
}

/// Opens a design and the dialog on it, with its first sweep waiting.
fn open_sweeping(page: &Page) {
    open(page, &center_points(41.0));
    page.wait_ms(600);
    page.workers().finish_solves();
    page.ui().global::<TiltModel>().invoke_toggle_dialog();
    page.wait_ms(300);
}

fn rerun(page: &Page) {
    page.click_control("Re-run");
    page.settle();
}

/// What the badge reads after each answer and while there is none.
///
/// Fails when the badge stays over a running, failed, cancelled, superseded or stale sweep,
/// when an unavailable answer draws one, when 90 or 0 degrees reads as "No window", when
/// 89.6 is rounded to 90, or when closing and reopening loses the latest one.
#[test]
fn tilt_readiness_controls_the_badge() {
    Browser::new().page(|page| {
        open_sweeping(page);
        let tilt = page.ui().global::<TiltModel>();
        assert!(tilt.get_running());
        assert_no_badge(page, "the first sweep runs");
        answer(page, crossed(0.0));
        assert_eq!(tilt.get_status_text(), SWEPT);
        assert_badge(page, "Tilt to Window 0\u{b0}", "open table-up");

        for (response, want) in [
            (crossed(89.6), Some("Tilt to Window 89.6\u{b0}")),
            (crossed(90.0), Some("Tilt to Window 90\u{b0}")),
            (
                curves(TiltToWindowStateData::Never, None),
                Some("No window to 90\u{b0}"),
            ),
            (curves(TiltToWindowStateData::Unavailable, None), None),
            (crossed(37.0), Some("Tilt to Window 37\u{b0}")),
        ] {
            rerun(page);
            assert_no_badge(page, "a sweep runs");
            answer(page, response);
            assert_eq!(badges(page).first().map(String::as_str), want);
            assert_eq!(badges(page).len(), usize::from(want.is_some()), "{want:?}");
        }

        rerun(page);
        answer(
            page,
            SolveResponse::AnalysisFailed {
                message: "the sweep stopped".to_owned(),
                missing_anchor: false,
            },
        );
        assert_eq!(
            tilt.get_status_text(),
            "The tilt sweep could not run: the sweep stopped"
        );
        assert_eq!(tilt.get_brilliance_axes().row_count(), 4, "curves stay");
        assert_no_badge(page, "after a failure");

        rerun(page);
        let _ = waiting_sweep(page);
        page.click_control("Cancel");
        answer(page, SolveResponse::Cancelled);
        assert_eq!(
            tilt.get_status_text(),
            "Cancelled -- the curves on screen (if any) are unchanged."
        );
        assert_no_badge(page, "after a cancel");

        // The stone changes while a sweep runs: its answer is for the earlier stone.
        rerun(page);
        page.click_control("Close the Tilt Performance dialog");
        type_pavilion_angle(page, "43");
        solve_the_edit(page);
        tilt.invoke_toggle_dialog();
        page.settle();
        assert_no_badge(page, "reopened while the earlier sweep runs");
        answer(page, crossed(12.0));
        assert!(tilt.get_curves_stale());
        assert_no_badge(page, "a superseded answer");

        // The stone is the swept one again: the curves and their badge are current.
        page.click_control("Close the Tilt Performance dialog");
        type_pavilion_angle(page, "41");
        solve_the_edit(page);
        tilt.invoke_toggle_dialog();
        page.wait_ms(500);
        assert!(!tilt.get_curves_stale());
        assert_badge(page, "Tilt to Window 12\u{b0}", "the swept stone again");

        // A newer stone, swept: the latest badge, also after closing and reopening.
        page.click_control("Close the Tilt Performance dialog");
        type_pavilion_angle(page, "43");
        solve_the_edit(page);
        tilt.invoke_toggle_dialog();
        page.settle();
        assert_no_badge(page, "reopened on a changed stone");
        answer(page, crossed(52.0));
        assert_badge(page, "Tilt to Window 52\u{b0}", "the new sweep");
        page.click_control("Close the Tilt Performance dialog");
        assert_no_badge(page, "closed");
        tilt.invoke_toggle_dialog();
        page.wait_ms(500);
        assert_badge(page, "Tilt to Window 52\u{b0}", "reopened");
        assert_eq!(tilt.get_status_text(), SWEPT);
        assert!(
            tilt.get_lighting_note()
                .starts_with("Scored under the Grading tray")
        );
    });
}

/// The hover readout at the right end of the plot, in a window so low that the dialog scrolls.
///
/// Fails when the scroll bar lies over the plot's end, or when +89 degrees reads the sample of
/// +90.
#[test]
fn the_chart_reads_to_its_right_end() {
    Browser::new().page(|page| {
        open_sweeping(page);
        let SolveResponse::TiltCurves(mut swept) = crossed(37.0) else {
            panic!("a finished sweep");
        };
        swept.axes[0].brilliance[179] = 10.0;
        swept.axes[0].brilliance[180] = 90.0;
        answer(page, SolveResponse::TiltCurves(swept));
        page.resize(780, 600);
        page.scroll(390.0, 300.0, 0.0, -2000.0);
        page.wait_ms(200);
        let edge = |label: &str| {
            let found = page.rects_of(label);
            let [(x, y, width, _)] = found[..] else {
                panic!("one label {label:?}: {found:?}");
            };
            (x, x + width, y)
        };
        let (left, _, _) = edge("-90\u{b0} (edge-on)");
        let (_, right, labels_y) = edge("90\u{b0} (edge-on)");
        for (degrees, want) in [(89.0, "Brilliance 10%"), (90.0, "Brilliance 90%")] {
            let from_end = (right - left) * (90.0 - degrees) / 180.0;
            page.pointer_move(right - from_end - 0.5, labels_y - 60.0);
            page.wait_ms(100);
            assert!(
                page.has(want),
                "at {degrees} degrees: {:?}",
                page.labels()
                    .into_iter()
                    .filter(|label| label.starts_with("Brilliance"))
                    .collect::<Vec<_>>()
            );
        }
    });
}

/// Beside the three face-up badges on a wide window, on its own line on a phone.
///
/// Fails when the badge shares the phone-width row, leaves the window or takes its own line
/// on a wide one.
#[test]
fn the_tilt_badge_takes_its_own_line_on_a_phone() {
    const EXTINCTION: &str = "Face-Up Extinction (0\u{b0}, 0\u{b0} (length))";
    Browser::new().page(|page| {
        open_sweeping(page);
        answer(page, crossed(37.0));

        let (_, wide_y, ..) = page.rect_of_id("TiltBadge::words");
        assert!((wide_y - page.top_of(EXTINCTION)).abs() < 40.0, "one row");

        page.resize(390, 800);
        let (x, y, width, _) = page.rect_of_id("TiltBadge::words");
        assert!(y > page.top_of(EXTINCTION) + 40.0, "its own line");
        assert!(width > 200.0, "{width}");
        assert!(x >= 0.0 && x + width <= 390.0, "{x} {width}");
    });
}
