//! Angle Sweep, the Optimize views, Tune and Design Paths: the behaviors of the browser ledger
//! that no other page test drives. Each test says what makes it fail.

use pleochroma_cut_core::Design;
use pleochroma_editor::{
    explore_view::text::{GONE_TEXT, KEPT_AS_TRIAL_TEXT, STALE_TEXT, applied_text},
    guide::solving_events::{PATHS_APPLIED, TUNE_NUDGED},
    sweep::CSV_COPIED,
    trials::TrialOrigin,
    tune_view::{TIER_AT_BEST, now_text},
};
use pleochroma_web::{
    AppModel, GuideModel, OptimizeModel, PathsModel, PreferencesModel, SweepModel, TierTableModel,
    TuneModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    jobs::{JobKey, Lane},
    protocol::{FromWorker, ToWorker, WorkerRole},
    solve::{
        ExploredData, RowMetricsData, SolveRequest, SolveResponse, SweepOutcomeData, SweepRowData,
    },
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, design_text, open},
    paths::{go_to_paths, press_button, queued_explores, rich_text},
    paths_ancestry::compute_explore,
    sweep::{
        angle, click_map, open_dialog, pavilion_form, range, run_one, select_tier, two_tier_form,
        waiting_sweep,
    },
    tune::{angle_of, finish, open_tune, rich_text as tune_rich_text, title},
};

/// Flat tier positions of the center-point design.
const P1: usize = 1;
const C1: usize = 3;

fn said(page: &Page, message: &str) -> bool {
    page.toasts().iter().any(|toast| toast.message == message)
}

fn open_design(page: &Page) -> Design {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.clone()
}

fn angles(design: &Design) -> Vec<f64> {
    design.tiers.iter().map(|tier| tier.angle_deg).collect()
}

fn same_angles(left: &Design, right: &Design) -> bool {
    let (left, right) = (angles(left), angles(right));
    left.len() == right.len()
        && left
            .iter()
            .zip(&right)
            .all(|(left, right)| (left - right).abs() < 1e-9)
}

/// The first columns of each CSV data line: tier, angle and the current mark.
fn csv_columns(text: &str) -> Vec<(String, String, String)> {
    text.lines()
        .skip(1)
        .map(|line| {
            let mut fields = line.split(',');
            let mut next = || fields.next().unwrap_or_default().to_owned();
            (next(), next(), next())
        })
        .collect()
}

/// Fails when the Edit menu lacks Angle Sweep... in the Advanced interface, or the
/// entry does not open the dialog.
#[test]
fn the_edit_menu_opens_the_angle_sweep() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        let model = page.ui().global::<SweepModel>();
        assert!(!model.get_dialog_open());
        page.click("Edit");
        page.click("Angle Sweep...");
        page.wait_ms(300);
        assert!(model.get_dialog_open());
    });
}

/// Fails when Copy CSV leaves nothing or another text on the clipboard, when a row is
/// missing or the design's own angle is not marked, or when Save CSV... downloads another text,
/// type or name than the table's.
#[test]
fn the_sweep_csv_goes_to_the_clipboard_and_a_download() {
    Browser::new().page(|page| {
        pavilion_form(page);
        run_one(page);
        page.click_control("Copy CSV");
        page.wait_ms(300);
        let copied = page.clipboard().expect("the clipboard holds the table");
        assert!(
            copied.starts_with("tier,angle_deg,current,valid,"),
            "{copied}"
        );
        let rows = csv_columns(&copied);
        let expected = [
            ("P1", "40.0000", "no"),
            ("P1", "41.0000", "yes"),
            ("P1", "42.0000", "no"),
            ("P1", "43.0000", "no"),
            ("P1", "44.0000", "no"),
        ]
        .map(|(a, b, c)| (a.to_owned(), b.to_owned(), c.to_owned()));
        assert_eq!(rows, expected);
        assert!(said(page, CSV_COPIED));

        page.click_control("Save CSV...");
        page.wait_ms(300);
        let downloads = page.downloads();
        assert_eq!(downloads.len(), 1);
        assert_eq!(downloads[0].mime, "text/csv");
        assert!(
            downloads[0].name.ends_with("P1 angle sweep.csv"),
            "{}",
            downloads[0].name
        );
        assert_eq!(downloads[0].bytes, copied.as_bytes());
    });
}

/// Fails when Escape does not close the dialog, or closes it and leaves the sweep
/// running: a Worker that does not stop within the graceful time is then terminated, one that
/// was never asked to stop is not.
#[test]
fn escape_closes_the_dialog_and_stops_a_running_sweep() {
    Browser::new().page(|page| {
        pavilion_form(page);
        page.click("Run Sweep");
        page.wait_ms(100);
        let (worker, _, _) = waiting_sweep(page);
        assert!(!page.workers().terminated().contains(&worker));
        page.press("Escape");
        page.wait_ms(100);
        assert!(!page.ui().global::<SweepModel>().get_dialog_open());
        assert!(!page.ui().global::<SweepModel>().get_running());
        page.wait_ms(31_000);
        assert!(page.workers().terminated().contains(&worker));
    });
}

/// Fails when a run of one holder is queued behind the other, or is refused
/// without saying which run holds the Worker.
#[test]
fn design_paths_and_the_sweep_refuse_each_other_by_name() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        page.workers().finish_solves();
        go_to_paths(page);
        page.workers().finish_solves();
        select_tier(page, P1);
        open_dialog(page);
        range(page, "40", "42", "1");
        page.click("Run Sweep");
        page.wait_ms(100);
        let sweep = page.ui().global::<SweepModel>();
        assert!(sweep.get_running());
        sweep.set_dialog_open(false);
        page.settle();

        // The button is disabled from the moment the sweep starts and says why, so the
        // press does nothing.
        let paths = page.ui().global::<PathsModel>();
        assert!(!paths.get_can_explore());
        assert_eq!(
            paths.get_explore_hint().as_str(),
            "Disabled while Angle Sweep is running."
        );
        press_button(page, "Explore Paths");
        assert_eq!(queued_explores(page).len(), 0);
        page.workers().finish_solves();
        // The view's figures are posted during a pause and share the analysis lane: they are
        // finished too, or the run would wait behind them.
        page.wait_ms(600);
        page.workers().finish_solves();

        press_button(page, "Explore Paths");
        assert_eq!(
            queued_explores(page).len(),
            1,
            "the analysis lane runs {:?}; {:?}",
            page.running_job(Lane::Analysis),
            paths.get_status()
        );
        sweep.set_dialog_open(true);
        page.settle();
        page.click("Run Sweep");
        page.wait_ms(100);
        assert!(!sweep.get_running());
        assert_eq!(
            sweep.get_notice().as_str(),
            "Disabled while Design Paths is running."
        );
    });
}

/// Fails when a tilt sweep over more than a hundred pairs starts without the question,
/// Cancel starts it, or Run Anyway does not.
#[test]
fn a_long_tilt_sweep_asks_before_it_runs() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &center_points(41.0));
        two_tier_form(page);
        // 40 to 42 by 0.1 is 21 angles, 33.5 to 35.5 by 0.25 is 9: 189 pairs.
        for (nth, step) in [(0, "0.1"), (1, "0.25")] {
            page.click_nth_control("Step (degrees)", nth);
            page.press("Ctrl+A");
            page.type_text(step);
        }
        page.click_control("Also Average the Tilt Performance (Slower)");
        page.settle();
        let model = page.ui().global::<SweepModel>();
        page.click_control("Run");
        page.wait_ms(100);
        assert_ne!(model.get_confirm_tilt_text().as_str(), "");
        assert!(!model.get_running());
        assert_ne!(page.running_job(Lane::Analysis), Some(JobKey::AngleSweep));
        page.click_control("Cancel");
        page.wait_ms(100);
        assert_eq!(model.get_confirm_tilt_text().as_str(), "");
        assert!(!model.get_running());

        page.click_control("Run");
        page.wait_ms(100);
        page.click_control("Run Anyway");
        page.wait_ms(100);
        assert!(model.get_running());
        let (_, _, request) = waiting_sweep(page);
        let SolveRequest::TwoTierSweep { params, .. } = request else {
            panic!("a two-tier sweep");
        };
        assert!(params.tilt_average);
    });
}

/// Fails when the arrow keys do not move the chosen pair on the map, Enter does not use
/// it, or Copy CSV and Save CSV... do not hand out every pair.
#[test]
fn the_map_is_walked_by_key_and_its_csv_leaves_the_page() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &center_points(41.0));
        two_tier_form(page);
        page.click_control("Run");
        page.wait_ms(100);
        page.workers().finish_solves();
        page.wait_ms(300);
        let model = page.ui().global::<SweepModel>();

        page.click_control("Copy CSV");
        page.wait_ms(300);
        let copied = page.clipboard().expect("the clipboard holds the pairs");
        // 3 across by 5 down, under one header line.
        assert_eq!(copied.lines().count(), 16, "{copied}");
        page.click_control("Save CSV...");
        page.wait_ms(300);
        let downloads = page.downloads();
        assert_eq!(downloads.len(), 1);
        assert_eq!(downloads[0].mime, "text/csv");
        assert_eq!(downloads[0].bytes, copied.as_bytes());

        // The steepest across (42) with the flattest down (33.5).
        click_map(page, 5.0 / 6.0, 0.1);
        let chosen = model.get_selected_cell_text();
        page.press("Left");
        assert_ne!(model.get_selected_cell_text(), chosen);
        page.press("Right");
        // The keys chose the pair, so it reads as the selected one, not as the pointed one.
        assert_eq!(
            model.get_selected_cell_text(),
            format!("Selected: {chosen}")
        );
        page.press("Return");
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert!((angle(page, P1) + 42.0).abs() < 1e-9, "{}", angle(page, P1));
        assert!((angle(page, C1) - 33.5).abs() < 1e-9, "{}", angle(page, C1));
    });
}

/// Fails when Look at This Design senses nothing or shows nothing, or Explore Paths
/// shows no card of the run.
#[test]
fn look_at_this_design_and_explore_paths_run_from_the_view() {
    Browser::new().page(|page| {
        page.open_design(&rich_text());
        page.workers().finish_solves();
        go_to_paths(page);
        page.workers().finish_solves();
        let model = page.ui().global::<PathsModel>();
        assert!(!model.get_has_sensing());
        press_button(page, "Look at This Design");
        page.workers().finish_solves();
        assert!(model.get_has_sensing());
        assert!(!model.get_has_result(), "a look is no run");
        press_button(page, "Explore Paths");
        page.workers().finish_solves();
        assert!(model.get_has_result());
        assert!(model.get_cards().row_count() > 0);
    });
}

/// Fails when the Paths view still asks for a design after one was opened: the buttons stayed
/// disabled until an edit or a change of the form.
#[test]
fn an_opened_design_can_be_looked_at_and_explored_at_once() {
    Browser::new().page(|page| {
        let model = page.ui().global::<PathsModel>();
        assert!(!model.get_can_explore(), "no design is open");
        assert_eq!(
            model.get_explore_hint().as_str(),
            "Open or create a design first."
        );
        page.open_design(&rich_text());
        page.workers().finish_solves();
        page.wait_ms(300);
        assert!(model.get_can_explore(), "{}", model.get_explore_hint());
        assert_eq!(model.get_explore_hint().as_str(), "");
    });
}

/// Fails when Explore Paths is greyed out for a design whose Optimize has no angle to turn:
/// every tier pinned, or "Only Selected Tiers" ticked with nothing selected.
#[test]
fn a_design_without_a_free_angle_can_be_explored() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        let tiers = open_design(page).tiers.len();
        for row in 0..tiers {
            let row = i32::try_from(row).expect("a handful of tiers");
            page.ui().global::<TierTableModel>().invoke_pin(row);
            page.wait_ms(300);
            page.workers().finish_solves();
            page.wait_ms(300);
        }
        // With every tier pinned Vary Anchored Tiers starts ticked, and Optimize turns the
        // pinned tiers about their hinges. Only without the tick is there no angle to turn.
        page.show_inspector_tab(2);
        page.wait_ms(300);
        let optimize = page.ui().global::<OptimizeModel>();
        assert!(optimize.get_vary_anchored(), "every tier is pinned");
        assert!(optimize.get_available(), "{}", optimize.get_hint());
        page.scroll_into_view(VARY_ANCHORED);
        page.click_control(VARY_ANCHORED);
        page.wait_ms(300);
        assert!(!optimize.get_vary_anchored());
        assert_can_explore(page);
    });
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        page.show_inspector_tab(2);
        page.wait_ms(300);
        page.scroll_into_view("Only Selected Tiers");
        page.click_control("Only Selected Tiers");
        page.wait_ms(300);
        assert_can_explore(page);
    });
}

const VARY_ANCHORED: &str = "Vary Anchored Tiers (Keeps Each Facet's Girdle Edge)";

/// Opens Paths on a design Optimize cannot turn, and presses Explore Paths once.
fn assert_can_explore(page: &Page) {
    // With the Optimize tab open the word "Optimize" is on the page twice, so the way to
    // Paths starts on the Tier tab.
    page.show_inspector_tab(0);
    page.settle();
    go_to_paths(page);
    page.workers().finish_solves();
    page.wait_ms(300);
    assert!(!page.ui().global::<OptimizeModel>().get_available());
    let paths = page.ui().global::<PathsModel>();
    assert!(paths.get_can_explore(), "{}", paths.get_explore_hint());
    assert_eq!(paths.get_explore_hint().as_str(), "");
    press_button(page, "Explore Paths");
    assert_eq!(queued_explores(page).len(), 1);
}

/// Fails when a segment does not switch the view, or the Simple interface shows the
/// segment, lacks the Explore Paths... button or cannot come back from Paths.
#[test]
fn the_optimize_views_switch_by_segment_and_by_the_simple_button() {
    Browser::new().page(|page| {
        open(page, &center_points(41.0));
        page.show_inspector_tab(2);
        page.settle();
        let tune = page.ui().global::<TuneModel>();
        let paths = page.ui().global::<PathsModel>();
        assert_eq!(page.control_enabled("Tune"), None);
        page.scroll_into_view("Explore Paths...");
        page.click("Explore Paths...");
        page.settle();
        assert!(paths.get_active());
        page.click("Back to Optimize");
        page.settle();
        assert!(!paths.get_active());

        page.click("Advanced Interface");
        page.wait_ms(300);
        page.click("Tune");
        page.wait_ms(300);
        assert!(tune.get_active() && !paths.get_active());
        page.click("Paths");
        page.wait_ms(300);
        assert!(paths.get_active() && !tune.get_active());
        page.click("Search");
        page.wait_ms(300);
        assert!(!paths.get_active() && !tune.get_active());
    });
}

/// Fails when entering the lesson's step leaves the Tune view showing, so the
/// learner has nothing to do, or Next cannot open the view.
#[test]
fn the_tune_step_starts_on_search_and_next_opens_the_tune_view() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        // The Rich Teaching Design, opened from its own text.
        page.open_design(&rich_text());
        page.wait_ms(300);
        page.workers().finish_solves();
        page.show_inspector_tab(2);
        page.settle();
        page.click("Tune");
        page.wait_ms(300);
        let tune = page.ui().global::<TuneModel>();
        assert!(tune.get_active());

        page.enter_lesson_step("optimizing-tune-by-hand", "Open the Tune view");
        page.wait_ms(300);
        assert!(!tune.get_active(), "the step starts on Search");
        let guide = page.ui().global::<GuideModel>();
        assert!(!guide.get_step_done());
        guide.invoke_go_on();
        page.wait_ms(300);
        assert!(tune.get_active(), "Next picks the Tune view");
    });
}

/// Fails when a nudge does not tell the lesson, or Set as Baseline does not move what
/// Revert This Tier goes back to (it would return 40.00 degrees).
#[test]
fn a_nudge_tells_the_lesson_and_revert_returns_to_the_set_baseline() {
    Browser::new().page(|page| {
        open_tune(page, &tune_rich_text());
        page.enter_lesson_step("optimizing-tune-by-hand", "Accept the pavilion");
        // Entering a step this way opens the lesson's first stage, which is the Search view;
        // a learner has opened Tune in the first step.
        page.click("Tune");
        page.click_control("+0.1");
        finish(page);
        assert!(
            page.lesson_events()
                .iter()
                .any(|event| event == TUNE_NUDGED)
        );
        page.scroll_into_view("Set as Baseline");
        page.click_control("Set as Baseline");
        finish(page);
        page.click_control("+0.1");
        finish(page);
        assert!((angle_of(page, 0) + 40.2).abs() < 1e-9);
        page.scroll_into_view("Revert This Tier");
        page.click_control("Revert This Tier");
        finish(page);
        assert!(
            (angle_of(page, 0) + 40.1).abs() < 1e-9,
            "{}",
            angle_of(page, 0)
        );
    });
}

/// Runs the Workers until the small sweep around `current` waits, and answers it with rows of
/// this brilliance.
#[track_caller]
fn answer_small_sweep(page: &Page, current: f64, rows: &[(f64, f32)]) {
    let workers = page.workers();
    let mut waiting = None;
    for _ in 0..100 {
        let _ = workers.boot();
        let jobs = workers
            .alive()
            .into_iter()
            .filter(|worker| worker.role != Some(WorkerRole::Render));
        for worker in jobs {
            // A sweep's cancel URL is posted ahead of it; running that message would compute
            // the sweep with it.
            let next = workers.inbox(worker.id).into_iter().find(|message| {
                !matches!(
                    message,
                    ToWorker::WatchCancel { .. } | ToWorker::Cancel { .. }
                )
            });
            match next {
                Some(ToWorker::Solve {
                    job_id,
                    request: SolveRequest::AngleSweep { .. },
                    ..
                }) => waiting = Some((worker.id, job_id)),
                Some(_) => {
                    let _ = workers.run_next(worker.id);
                }
                None => {}
            }
        }
        if waiting.is_some() {
            break;
        }
        page.wait_ms(100);
    }
    let (worker, job_id) = waiting.expect("the small sweep waits in a Worker");
    let rows = rows
        .iter()
        .map(|&(angle_deg, brilliance_pct)| SweepRowData {
            angle_deg,
            is_current: (angle_deg - current).abs() < 1e-9,
            metrics: Some(RowMetricsData {
                brilliance_pct,
                windowing_pct: 10.0,
                extinction_pct: 10.0,
                fire_index: 1.0,
                scintillation_pct: 20.0,
                yield_pct: None,
                warning_count: 0,
                has_girdle: true,
                tilt: None,
                aset: None,
                active_energy: None,
                budget: None,
                appearance: None,
                ladder: None,
            }),
            notes: Vec::new(),
        })
        .collect();
    let data = SweepOutcomeData {
        tier: 0,
        tier_name: "Pavilion Main".to_owned(),
        current_deg: current,
        requested: 4,
        cancelled: false,
        tilt_average: false,
        rows,
    };
    workers.answer(
        worker,
        FromWorker::SolveResult {
            job_id,
            response: Box::new(SolveResponse::AngleSwept(data)),
            elapsed_ms: 1.0,
        },
    );
    page.wait_ms(300);
}

/// Fails when the small sweep is not run for the picked tier or not drawn, Jump to Best
/// takes another row than the brightest, or jumps again from the best.
#[test]
fn jump_to_best_takes_the_brightest_row_of_the_small_sweep() {
    Browser::new().page(|page| {
        open_tune(page, &tune_rich_text());
        let rows = [(-39.0, 70.0), (-40.0, 75.0), (-41.0, 90.0), (-42.0, 60.0)];
        answer_small_sweep(page, -40.0, &rows);
        let model = page.ui().global::<TuneModel>();
        assert_eq!(model.get_sweep_state(), 2);
        assert!(model.get_can_jump());
        page.scroll_into_view("Jump to Best");
        page.click_control("Jump to Best");
        assert!(
            (angle_of(page, 0) + 41.0).abs() < 1e-9,
            "{}",
            angle_of(page, 0)
        );
        assert!(said(page, &now_text("Pavilion Main", -41.0)));
        // The chart leaves the picked tier's own angle out of what it is a sweep of, so it
        // still stands, with the tier now at its best: the button is off, and the handler
        // says so on its own as well.
        finish(page);
        assert!(!model.get_can_jump());
        model.invoke_jump_to_best();
        finish(page);
        assert!(said(page, TIER_AT_BEST));
        assert!((angle_of(page, 0) + 41.0).abs() < 1e-9);
    });
}

/// Fails when Pair With opens another mode, or puts another tier across or down than
/// the picked one and its partner.
#[test]
fn pair_with_opens_two_tiers_with_this_tier_across() {
    Browser::new().page(|page| {
        open_tune(page, &tune_rich_text());
        assert!(title(page).starts_with("PAVILION MAIN"), "{}", title(page));
        // The callback counts the entries after the combo's heading from 0; Crown Main is the
        // only other tier of this design that a sweep can vary.
        page.ui().global::<TuneModel>().invoke_pair_chosen(0);
        finish(page);
        let sweep = page.ui().global::<SweepModel>();
        assert!(sweep.get_dialog_open());
        assert_eq!(sweep.get_mode(), 1);
        let name_at = |index: i32| {
            let at = usize::try_from(index).expect("a choice");
            sweep.get_tier_names().row_data(at).expect("a name")
        };
        assert!(name_at(sweep.get_tier_index()).contains("Pavilion Main"));
        assert!(name_at(sweep.get_tier_b_index()).contains("Crown Main"));
    });
}

/// Runs a Quick run of the Rich design and opens its gallery: the run's answer and the title
/// of the first card.
fn gallery_of_a_run(page: &Page) -> (ExploredData, String) {
    page.resize(1600, 1000);
    page.open_design(&rich_text());
    page.workers().finish_solves();
    go_to_paths(page);
    page.workers().finish_solves();
    press_button(page, "Explore Paths");
    let (worker, reply, data) = compute_explore(page);
    page.workers().answer(worker, reply);
    page.workers().finish_solves();
    let model = page.ui().global::<PathsModel>();
    if !model.get_gallery_open() {
        press_button(page, "Gallery");
    }
    let title = model.get_cards().row_data(0).expect("a card").title;
    (data, title.to_string())
}

fn press_card(page: &Page, label: &str) {
    page.scroll_into_view(label);
    page.click(label);
    page.settle();
}

/// Fails when Apply does not make the card's path the design as one undo step, keeps
/// no trial of the design before and after, gives the lesson no event, does not apply again
/// after Undo brought the run's design back, or applies a path of a run made for a design
/// that has since been edited.
#[test]
fn apply_makes_the_path_one_undo_step_and_refuses_a_stale_run() {
    Browser::new().page(|page| {
        let (data, title) = gallery_of_a_run(page);
        let path = &data.result.paths[0].design;
        let before = open_design(page);
        let before_text = design_text(page);
        page.enter_lesson_step("optimizing-explore-paths", "Apply it, or leave it");
        press_card(page, &format!("Apply {title}"));
        page.workers().finish_solves();
        assert!(same_angles(&open_design(page), path));
        assert_ne!(design_text(page), before_text);
        assert!(said(page, &applied_text(&title)));
        assert!(page.lesson_events().iter().any(|e| e == PATHS_APPLIED));
        let kept = page.kept_trials();
        assert_eq!(kept.len(), 2);
        assert!(same_angles(&kept[0].design, &before));
        assert!(same_angles(&kept[1].design, path));

        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(design_text(page), before_text);
        page.workers().finish_solves();
        // Undo leads back to the very design of the run: its paths are current again.
        assert!(!page.ui().global::<PathsModel>().get_stale());
        press_card(page, &format!("Apply {title}"));
        page.workers().finish_solves();
        assert!(same_angles(&open_design(page), path));
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        page.workers().finish_solves();

        // A new edit makes another design, and the run is stale.
        page.ui().global::<TierTableModel>().invoke_nudge(0, 0.5);
        page.wait_ms(300);
        page.workers().finish_solves();
        let edited = design_text(page);
        assert_ne!(edited, before_text);
        assert!(page.ui().global::<PathsModel>().get_stale());
        press_card(page, &format!("Apply {title}"));
        assert!(said(page, STALE_TEXT));
        assert_eq!(design_text(page), edited);
    });
}

/// Fails when "Apply up to Here" takes another design than the one of that step, or a
/// step past the end changes anything. The card's step button is on the detail page only for
/// paths of several steps, so the callback is called as that button calls it.
#[test]
fn apply_up_to_here_takes_the_design_of_that_step() {
    Browser::new().page(|page| {
        let (data, _) = gallery_of_a_run(page);
        let path = &data.result.paths[0];
        let past = i32::try_from(path.steps.len() + 1).expect("a few steps");
        let before = design_text(page);
        let model = page.ui().global::<PathsModel>();
        model.invoke_apply_step(0, past);
        page.settle();
        assert!(said(page, GONE_TEXT));
        assert_eq!(design_text(page), before);
        model.invoke_apply_step(0, 1);
        page.settle();
        assert!(same_angles(&open_design(page), &path.steps[0].design));
        assert_ne!(design_text(page), before);
    });
}

/// Fails when Keep as Trial edits the design or keeps another one, or Dismiss leaves
/// the card shown or Show dismissed does not bring it back.
#[test]
fn keep_as_trial_and_dismiss_act_on_their_card_only() {
    Browser::new().page(|page| {
        let (data, title) = gallery_of_a_run(page);
        let path = &data.result.paths[0].design;
        let before = design_text(page);
        let model = page.ui().global::<PathsModel>();
        let shown = model.get_cards().row_count();

        // The Simple interface shows no Variants and no Trials, and offers neither here.
        // (Opening Paths through its segment switched to Advanced.)
        page.ui()
            .global::<PreferencesModel>()
            .set_simple_mode(true);
        page.settle();
        press_card(page, &format!("More actions for {title}"));
        assert!(page.has(&format!("Dismiss {title}")));
        for entry in ["Save as Variant", "Keep as Trial"] {
            assert!(!page.has(&format!("{entry} {title}")), "{entry}");
        }
        page.press("Escape");
        page.settle();
        page.ui()
            .global::<PreferencesModel>()
            .set_simple_mode(false);
        page.settle();
        press_card(page, &format!("More actions for {title}"));
        press_card(page, &format!("Keep as Trial {title}"));
        let kept = page.kept_trials();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].origin, TrialOrigin::PathCandidate);
        assert!(same_angles(&kept[0].design, path));
        assert_eq!(design_text(page), before);
        assert!(said(page, KEPT_AS_TRIAL_TEXT));

        press_card(page, &format!("More actions for {title}"));
        press_card(page, &format!("Dismiss {title}"));
        assert_eq!(model.get_cards().row_count(), shown - 1);
        assert_eq!(model.get_dismissed_count(), 1);
        // The "Show dismissed" link is drawn by the view and by the gallery alike.
        model.invoke_show_dismissed();
        page.settle();
        assert_eq!(model.get_cards().row_count(), shown);
        assert_eq!(design_text(page), before);
    });
}

/// Fails when Preview draws another stone than the card's path, edits the design, or
/// stays on the stone after the design is edited.
#[test]
fn a_preview_draws_the_path_and_an_edit_ends_it() {
    Browser::new().page(|page| {
        let (data, title) = gallery_of_a_run(page);
        let path = &data.result.paths[0].design;
        let before = design_text(page);
        press_card(page, &format!("Preview {title}"));
        let (drawn, masts) = page.previewed().expect("a candidate is on the stone");
        assert!(same_angles(&drawn, path));
        assert_eq!(masts.len(), path.tiers.len());
        let model = page.ui().global::<PathsModel>();
        assert_eq!(model.get_previewed(), 0);
        assert_eq!(design_text(page), before);

        page.ui().global::<TierTableModel>().invoke_move_tier(0, 1);
        page.wait_ms(300);
        assert_eq!(model.get_previewed(), -1);
        assert!(page.previewed().is_none());
    });
}
