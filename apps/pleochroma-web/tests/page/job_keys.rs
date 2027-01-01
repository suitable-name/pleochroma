//! The job each page action submits, read where the lane runs it:
//! its key (`Page::running_job`), its payload (the Worker's inbox) and, through the lane rules,
//! which jobs it waits for, replaces or is refused by.

use pleochroma_cut_core::MaterialSelection;
use pleochroma_editor::baseline_view::Side;
use pleochroma_web::{
    AppModel, BaselineModel, LibraryModel, MetricsModel, StoneModel, SweepModel, TierTableModel,
    TiltModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId,
    jobs::{JobKey, Lane},
    protocol::ToWorker,
    solve::{SolveRequest, design_from_toml},
};
use slint::{ComponentHandle, Model};

use crate::designs::{
    PAVILION_ROW, center_points, center_points_design, file_text, open, rows, type_pavilion_angle,
};

/// The inspector's Stone tab.
const STONE: i32 = 5;

/// A job message waiting in a Worker.
struct Posted {
    worker: WorkerId,
    job_id: u64,
    design_toml: String,
    request: SolveRequest,
}

/// The one waiting job whose request `wanted` accepts.
fn posted(page: &Page, wanted: impl Fn(&SolveRequest) -> bool) -> Posted {
    let _ = page.workers().boot();
    let workers = page.workers();
    let mut found = Vec::new();
    for worker in workers.alive() {
        for message in workers.inbox(worker.id) {
            if let ToWorker::Solve {
                job_id,
                design_toml,
                request,
            } = message
                && wanted(&request)
            {
                found.push(Posted {
                    worker: worker.id,
                    job_id,
                    design_toml,
                    request,
                });
            }
        }
    }
    assert_eq!(found.len(), 1, "one job of the kind waits");
    found.remove(0)
}

/// Lets the Worker compute up to and including `job` and delivers its answer.
fn answer(page: &Page, job: &Posted) {
    let waits = || {
        page.workers().inbox(job.worker).iter().any(
            |message| matches!(message, ToWorker::Solve { job_id, .. } if *job_id == job.job_id),
        )
    };
    while waits() {
        assert!(page.workers().run_next(job.worker), "the Worker goes on");
    }
}

const fn is_cancel_of(message: &ToWorker, job: u64) -> bool {
    matches!(message, ToWorker::Cancel { job_id } if *job_id == job)
}

/// The color row's job: its payload's lightness, chroma and hue, and its optical path.
fn color_job(page: &Page) -> (Posted, [f64; 3], f64) {
    let job = posted(page, |request| {
        matches!(request, SolveRequest::BodyColor { .. })
    });
    let SolveRequest::BodyColor { params } = &job.request else {
        unreachable!("filtered above");
    };
    let (lch, path_mm) = (params.lch, params.path_mm);
    (job, lch, path_mm)
}

/// A sapphire (two color rows) with a girdle of 10 mm.
pub fn sapphire() -> String {
    let mut design = center_points_design(41.0);
    design.material = MaterialSelection {
        name: Some("Sapphire".to_owned()),
        ..MaterialSelection::default()
    };
    design.girdle_diameter_mm = Some(10.0);
    file_text(&design)
}

/// Opens `design`, lets its first figures arrive and holds an Angle Sweep in the analysis
/// lane, with its dialog out of the way.
pub fn hold_a_sweep(page: &Page, design: &str) {
    open(page, design);
    // Twice: the view's figures are posted after the first answers have arrived.
    for _ in 0..2 {
        page.wait_ms(600);
        page.workers().finish_solves();
    }
    assert_eq!(page.running_job(Lane::Analysis), None);
    assert!(page.ui().global::<MetricsModel>().get_has_metrics());

    page.ui()
        .global::<TierTableModel>()
        .invoke_select_tier(i32::try_from(PAVILION_ROW).expect("a row"));
    page.wait_ms(300);
    let sweep = page.ui().global::<SweepModel>();
    sweep.invoke_open_dialog();
    page.wait_ms(300);
    sweep.invoke_run();
    page.settle();
    assert_eq!(page.running_job(Lane::Analysis), Some(JobKey::AngleSweep));
    // Hiding the dialog leaves the sweep running; closing it would cancel the sweep.
    sweep.set_dialog_open(false);
    page.settle();
}

/// The camera moved by a person's orbit: new metrics are due.
pub fn orbit(page: &Page, yaw: f32, pitch: f32) {
    let distance = page.app().view.distance;
    let model = page.ui().global::<AppModel>();
    model.set_yaw(yaw);
    model.set_pitch(pitch);
    model.invoke_camera_changed(yaw, pitch, distance);
    page.wait_ms(600);
}

/// With the analysis lane held: the HUD waits (`JobKey::Hud` yields) and the tilt sweep is
/// refused by name (`JobKey::Tilt` holds); neither reaches the figures lane. When the sweep
/// ends the HUD runs under its own key and shows its figures. Fails when the HUD is submitted
/// under a figures key (it does not wait) or a holding key (it is refused and never runs),
/// or the tilt sweep under a queued key (no refusal).
#[test]
fn the_hud_waits_and_the_tilt_sweep_is_refused_behind_a_held_sweep() {
    Browser::new().page(|page| {
        hold_a_sweep(page, &sapphire());
        let sweep = posted(page, |request| {
            matches!(request, SolveRequest::AngleSweep { .. })
        });

        orbit(page, 0.3, 1.2);
        let metrics = page.ui().global::<MetricsModel>();
        assert!(metrics.get_pending(), "the HUD waits");
        assert_eq!(page.running_job(Lane::Analysis), Some(JobKey::AngleSweep));
        assert_eq!(page.running_job(Lane::Figures), None);

        let tilt = page.ui().global::<TiltModel>();
        tilt.invoke_toggle_dialog();
        page.settle();
        assert_eq!(
            tilt.get_status_text(),
            "Disabled while Angle Sweep is running."
        );
        assert!(!tilt.get_running());
        tilt.invoke_toggle_dialog();
        page.settle();

        answer(page, &sweep);
        assert_eq!(page.running_job(Lane::Analysis), Some(JobKey::Hud));
        let hud = posted(page, |request| {
            matches!(request, SolveRequest::Metrics { .. })
        });
        let SolveRequest::Metrics { params } = &hud.request else {
            unreachable!("filtered above");
        };
        assert!((params.yaw - 0.3).abs() < 1e-6 && (params.pitch - 1.2).abs() < 1e-6);
        answer(page, &hud);
        assert!(!metrics.get_pending());
        assert!(metrics.get_has_metrics());
        assert_eq!(page.running_job(Lane::Analysis), None);
    });
}

/// Each color row is its own job on the figures lane, beside a held sweep: a newer request
/// replaces the running solve of the same row only. Fails when a row is submitted as
/// `JobKey::Hud` (it waits behind the sweep) or every row as row zero.
#[test]
fn a_color_row_replaces_only_its_own_solve() {
    Browser::new().page(|page| {
        hold_a_sweep(page, &sapphire());
        assert_eq!(page.running_job(Lane::Figures), None);
        page.show_inspector_tab(STONE);
        page.settle();
        let stone = page.ui().global::<StoneModel>();
        stone.invoke_lch_open();
        page.settle();
        assert_eq!(stone.get_lch_axis_labels().row_count(), 2);
        let row = |row| Some(JobKey::BodyColor { row });
        assert_eq!(page.running_job(Lane::Figures), row(0));
        let (first, _, path_mm) = color_job(page);
        // 1.415 mm of optical path per millimetre of girdle width.
        assert!((path_mm - 14.15).abs() < 1e-3, "{path_mm}");

        stone.invoke_lch_edited(40.0, 30.0, 200.0);
        page.settle();
        assert_eq!(page.running_job(Lane::Figures), row(0), "replaced");
        answer(page, &first);
        let (newer, lch, _) = color_job(page);
        assert_eq!(lch, [40.0, 30.0, 200.0]);
        answer(page, &newer);

        assert_eq!(page.running_job(Lane::Figures), row(1));
        let (second_row, other, _) = color_job(page);
        assert_ne!(other, [40.0, 30.0, 200.0], "the other row's own color");

        stone.invoke_lch_edited(60.0, 30.0, 200.0);
        page.settle();
        assert_eq!(
            page.running_job(Lane::Figures),
            row(1),
            "a solve of row 0 replaces nothing of row 1"
        );
        answer(page, &second_row);
        assert_eq!(page.running_job(Lane::Figures), row(0));
        let (again, lch, _) = color_job(page);
        assert_eq!(lch, [60.0, 30.0, 200.0]);
        answer(page, &again);
        assert_eq!(page.running_job(Lane::Figures), row(1));
        let (last, ..) = color_job(page);
        answer(page, &last);

        assert_eq!(page.running_job(Lane::Figures), None);
        assert!(stone.get_lch_has_solution());
        assert_eq!(page.running_job(Lane::Analysis), Some(JobKey::AngleSweep));
    });
}

/// The pavilion angle of the design a job carries.
fn pavilion_of(job: &Posted) -> f64 {
    design_from_toml(&job.design_toml)
        .expect("the job's design reads")
        .tiers[PAVILION_ROW]
        .angle_deg
}

/// Two imported designs are two jobs, so the second waits and the first keeps running. The
/// second import is asked through the button's callback: the button itself is disabled while
/// an import runs. Fails when both imports are submitted under one sequence number (the first
/// is replaced and stored unmeasured).
#[test]
fn two_imports_are_two_jobs_beside_a_held_sweep() {
    Browser::new().page(|page| {
        hold_a_sweep(page, &sapphire());
        let library = page.ui().global::<LibraryModel>();
        let import = |file: &str, angle: f64| {
            page.pick_file(file, center_points(angle).into_bytes());
            library.invoke_import_files();
            page.wait_ms(1000);
        };
        let seq = |seq| Some(JobKey::ImportSolid { seq });
        let solve = |request: &SolveRequest| matches!(request, SolveRequest::Solve);

        import("first.psdd", 41.0);
        assert_eq!(page.running_job(Lane::Figures), seq(0));
        let first = posted(page, solve);
        assert!((pavilion_of(&first) + 41.0).abs() < 1e-9);

        import("second.psdd", 43.0);
        assert_eq!(page.running_job(Lane::Figures), seq(0), "not replaced");

        answer(page, &first);
        page.wait_ms(1000);
        assert_eq!(page.running_job(Lane::Figures), seq(1));
        let second = posted(page, solve);
        assert!((pavilion_of(&second) + 43.0).abs() < 1e-9);
        answer(page, &second);
        page.wait_ms(1000);

        assert_eq!(page.storage().records("entries").len(), 2);
        assert!(
            !page
                .toasts()
                .iter()
                .any(|toast| toast.message.contains("too large to measure")),
            "{:?}",
            page.toasts()
        );
        assert_eq!(page.running_job(Lane::Analysis), Some(JobKey::AngleSweep));
    });
}

/// Cancel stops the tilt sweep in its own Worker and leaves the edit's solve alone. Fails when
/// the sweep is submitted under another key (Cancel reaches nothing).
#[test]
fn cancelling_a_tilt_sweep_leaves_the_solve_alone() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.wait_ms(600);
        page.workers().finish_solves();
        let tilt = page.ui().global::<TiltModel>();
        tilt.invoke_toggle_dialog();
        page.wait_ms(300);
        assert_eq!(page.running_job(Lane::Analysis), Some(JobKey::Tilt));
        let sweep = posted(page, |request| matches!(request, SolveRequest::Tilt { .. }));
        let SolveRequest::Tilt { params } = &sweep.request else {
            unreachable!("filtered above");
        };
        assert_ne!(params.planes.len(), 0);

        tilt.set_open(false);
        page.settle();
        type_pavilion_angle(page, "43");
        let solve = posted(page, |request| matches!(request, SolveRequest::Solve));
        assert_ne!(solve.worker, sweep.worker);
        tilt.set_open(true);
        page.settle();
        tilt.invoke_cancel();
        page.settle();

        assert_eq!(tilt.get_status_text(), "Cancelling...");
        let inbox = |worker| page.workers().inbox(worker);
        assert!(
            inbox(sweep.worker)
                .iter()
                .any(|message| is_cancel_of(message, sweep.job_id))
        );
        assert!(
            !inbox(solve.worker)
                .iter()
                .any(|message| matches!(message, ToWorker::Cancel { .. }))
        );
        answer(page, &sweep);
        assert_eq!(
            tilt.get_status_text(),
            "Cancelled -- the curves on screen (if any) are unchanged."
        );
        assert!(!tilt.get_running());

        answer(page, &solve);
        assert_eq!(rows(page)[PAVILION_ROW].0, "43.00");
    });
}

/// Set as Baseline stops the score of the Baseline before it, and the new one is scored next.
/// Fails when the old score runs to its end first, which holds the new figures back.
#[test]
fn another_baseline_cancels_the_score_of_the_one_before() {
    Browser::new().page(|page| {
        let is_score = |request: &SolveRequest| matches!(request, SolveRequest::ScoreDesign { .. });
        let baseline = Some(JobKey::Card(Side::Baseline));
        open(page, &center_points(41.0));
        type_pavilion_angle(page, "43");
        let solve = posted(page, |request| matches!(request, SolveRequest::Solve));
        answer(page, &solve);
        page.wait_ms(600);
        assert_eq!(page.running_job(Lane::Figures), baseline);
        let old = posted(page, is_score);
        assert!((pavilion_of(&old) + 41.0).abs() < 1e-9, "as it was opened");

        page.ui().global::<BaselineModel>().invoke_set_baseline();
        page.settle();
        // A figures job takes no cancel message: its Worker is replaced.
        assert!(
            page.workers().terminated().contains(&old.worker),
            "the old score is stopped"
        );
        page.wait_ms(300);
        assert_eq!(page.running_job(Lane::Figures), baseline);
        let new = posted(page, is_score);
        assert!((pavilion_of(&new) + 43.0).abs() < 1e-9, "the design set");
        assert_eq!(page.baseline_figures(), None);
        answer(page, &new);
        assert!(page.baseline_figures().is_some());
    });
}

/// The sweep's progress reaches the dialog while it computes, and its curves when it ends.
#[test]
fn a_tilt_sweeps_progress_and_curves_reach_the_dialog() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.wait_ms(600);
        page.workers().finish_solves();
        let tilt = page.ui().global::<TiltModel>();
        tilt.invoke_toggle_dialog();
        page.wait_ms(300);
        let sweep = posted(page, |request| matches!(request, SolveRequest::Tilt { .. }));
        while !matches!(
            page.workers().inbox(sweep.worker).first(),
            Some(ToWorker::Solve { job_id, .. }) if *job_id == sweep.job_id
        ) {
            assert!(page.workers().run_next(sweep.worker));
        }

        let held = page
            .workers()
            .compute_next(sweep.worker)
            .expect("the sweep computes");
        page.settle();
        assert!(tilt.get_running());
        assert_ne!(tilt.get_status_text(), "Starting the tilt sweep...");

        page.workers().deliver(held);
        assert_eq!(tilt.get_status_text(), "Swept 4 axes of 181 points.");
        assert_eq!(tilt.get_brilliance_axes().row_count(), 4);
        assert_eq!(page.running_job(Lane::Analysis), None);
    });
}
