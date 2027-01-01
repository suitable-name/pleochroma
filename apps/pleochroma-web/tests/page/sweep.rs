//! The Angle Sweep dialog through its controls and the Worker's answers: who owns a sweep's
//! rows, what Use writes, and the two-tier map with Refine Around This.

use pleochroma_editor::{
    guide::solving_events::{TWO_TIER_APPLIED, TWO_TIER_SWEEP_RUN},
    sweep::DESIGN_MOVED_ON,
};
use pleochroma_web::{
    AppModel, GuideModel, InspectorModel, SweepModel, TierTableModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::{HeldReply, WorkerId},
    protocol::{FromWorker, ToWorker},
    solve::{SolveRequest, SolveResponse, SweepOutcomeData, SweepRowData},
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{center_points, design_text, open, type_pavilion_angle},
    sweep_refine::answer_grid,
    trials::trial_numbers,
};

/// Flat tier positions of the center-point design.
const P1: usize = 1;
const C1: usize = 3;

/// The angle of the tier at `tier`, signed as the design stores it.
pub fn angle(page: &Page, tier: usize) -> f64 {
    let app = page.app();
    let state = app.design.as_ref().expect("a design is open");
    state.session.design.tiers[tier].angle_deg
}

/// Selects the tier at `tier` in the tier table.
pub fn select_tier(page: &Page, tier: usize) {
    page.ui()
        .global::<TierTableModel>()
        .invoke_select_tier(i32::try_from(tier).expect("a small table"));
    page.wait_ms(300);
}

/// Opens the dialog, as Edit > Angle Sweep does, on the selected tier.
pub fn open_dialog(page: &Page) {
    page.ui().global::<SweepModel>().invoke_open_dialog();
    page.wait_ms(300);
    assert!(page.ui().global::<SweepModel>().get_dialog_open());
}

/// Types the One Tier range into the three fields.
pub fn range(page: &Page, from: &str, to: &str, step: &str) {
    for (field, text) in [
        ("From (degrees)", from),
        ("To (degrees)", to),
        ("Step (degrees)", step),
    ] {
        page.click_control(field);
        page.press("Ctrl+A");
        page.type_text(text);
    }
}

/// The angles of the shown rows.
fn row_angles(page: &Page) -> Vec<String> {
    page.ui()
        .global::<SweepModel>()
        .get_rows()
        .iter()
        .map(|row| row.angle.to_string())
        .collect()
}

/// Clicks the table row of `angle`.
fn click_angle(page: &Page, angle: &str) {
    // A row reads "Angle 42.00", with its status after a comma and its notes after a period
    // where it has them.
    let row = format!("Angle {angle}");
    let label = page
        .labels()
        .into_iter()
        .find(|label| {
            label.strip_prefix(&row).is_some_and(|rest| {
                rest.is_empty() || rest.starts_with(", ") || rest.starts_with(". ")
            })
        })
        .unwrap_or_else(|| panic!("no row of {angle}"));
    page.click(&label);
}

fn click_use(page: &Page) {
    let label = page.ui().global::<SweepModel>().get_use_label();
    page.click(&label);
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
}

/// Presses Run Sweep and lets the Workers finish it.
pub fn run_one(page: &Page) {
    page.click("Run Sweep");
    page.wait_ms(100);
    page.workers().finish_solves();
    page.wait_ms(300);
}

/// The Worker a sweep waits in, with the job and what it asks.
pub fn waiting_sweep(page: &Page) -> (WorkerId, u64, SolveRequest) {
    let workers = page.workers();
    let _booted = workers.boot();
    workers
        .alive()
        .into_iter()
        .find_map(|worker| {
            workers
                .inbox(worker.id)
                .into_iter()
                .find_map(|message| match message {
                    ToWorker::Solve {
                        job_id, request, ..
                    } if matches!(
                        request,
                        SolveRequest::AngleSweep { .. } | SolveRequest::TwoTierSweep { .. }
                    ) =>
                    {
                        Some((worker.id, job_id, request))
                    }
                    _ => None,
                })
        })
        .expect("a sweep is waiting")
}

/// Lets `worker` compute its job and holds the answer back.
pub fn held_answer(page: &Page, worker: WorkerId) -> HeldReply {
    let reply = page
        .workers()
        .compute_next(worker)
        .expect("a job waits in the Worker");
    assert!(reply.message().is_some(), "the job is answered");
    reply
}

fn last_toast(page: &Page) -> String {
    page.toasts()
        .pop()
        .map_or_else(String::new, |toast| toast.message)
}

/// The History tab on its Trials view.
fn trials(page: &Page) -> Vec<u32> {
    let inspector = page.ui().global::<InspectorModel>();
    page.show_inspector_tab(4);
    inspector.set_history_view(2);
    page.wait_ms(300);
    trial_numbers(page)
}

/// The center-point design in Advanced with the first pavilion tier's sweep form open.
pub fn pavilion_form(page: &Page) {
    page.click("Advanced Interface");
    open(page, &center_points(41.0));
    select_tier(page, P1);
    // The view's figures are done first: they would keep a sweep waiting in its lane.
    page.wait_ms(600);
    page.workers().finish_solves();
    open_dialog(page);
    range(page, "40", "44", "1");
}

/// Fails when the rows are not those of the typed range, the design's own angle is
/// not marked, Use writes the angle unsigned or not at all, keeps no trial, or is not one
/// undo step.
#[test]
fn use_writes_the_chosen_pavilion_angle_as_one_step_and_a_trial() {
    Browser::new().page(|page| {
        pavilion_form(page);
        let before = design_text(page);
        run_one(page);
        assert_eq!(
            row_angles(page),
            ["40.00", "41.00", "42.00", "43.00", "44.00"]
        );
        let current: Vec<String> = page
            .ui()
            .global::<SweepModel>()
            .get_rows()
            .iter()
            .filter(|row| row.is_current)
            .map(|row| row.angle.to_string())
            .collect();
        assert_eq!(current, ["41.00"]);
        // The first figure is the brilliance, higher is better: its marked cells hold the
        // largest number of the column.
        let column: Vec<(f64, bool)> = page
            .ui()
            .global::<SweepModel>()
            .get_rows()
            .iter()
            .filter_map(|row| row.cells.row_data(0))
            .filter_map(|cell| {
                let number = cell
                    .text
                    .trim_end_matches(|c: char| !c.is_ascii_digit())
                    .parse()
                    .ok()?;
                Some((number, cell.best))
            })
            .collect();
        let largest = column.iter().map(|cell| cell.0).fold(f64::MIN, f64::max);
        assert!(column.iter().any(|cell| cell.1), "{column:?}");
        assert!(
            column
                .iter()
                .all(|cell| !cell.1 || (cell.0 - largest).abs() < 1e-9),
            "{column:?}"
        );
        click_angle(page, "42.00");
        click_use(page);
        assert!((angle(page, P1) + 42.0).abs() < 1e-9, "{}", angle(page, P1));
        page.click("Close");
        assert_eq!(trials(page).len(), 1);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(design_text(page), before);
    });
}

/// The lesson. Fails when Use of a current run does not reach the step's goal.
#[test]
fn a_used_sweep_angle_completes_the_lessons_step() {
    Browser::new().page(|page| {
        page.open_template("Rich Teaching Design");
        page.wait_ms(300);
        page.workers().finish_solves();
        let main = page
            .ui()
            .global::<TierTableModel>()
            .get_rows()
            .iter()
            .position(|row| row.name == "Pavilion Main")
            .expect("the pavilion main");
        page.enter_lesson_step("optimizing-sweep", "Run a sweep and use an angle");
        assert!(!page.ui().global::<GuideModel>().get_step_done());
        select_tier(page, main);
        open_dialog(page);
        range(page, "40", "42", "1");
        run_one(page);
        click_angle(page, "42.00");
        let step = page.ui().global::<GuideModel>().get_step_index();
        click_use(page);
        assert!((angle(page, main) + 42.0).abs() < 1e-9);
        // A met step reads "Done" for 700 ms and then moves on.
        page.wait_ms(1000);
        assert_eq!(page.ui().global::<GuideModel>().get_step_index(), step + 1);
    });
}

/// Fails when Use writes rows of a design that has changed since the sweep ran, or
/// keeps a trial for it.
#[test]
fn use_after_a_design_change_is_refused() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        type_pavilion_angle(page, "41.5");
        page.workers().finish_solves();
        page.wait_ms(300);
        select_tier(page, P1);
        open_dialog(page);
        range(page, "40", "42", "1");
        run_one(page);
        click_angle(page, "42.00");
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        let before = design_text(page);
        let model = page.ui().global::<SweepModel>();
        assert_eq!(model.get_stale_text().as_str(), DESIGN_MOVED_ON);
        assert!(!model.get_selected_usable());
        // The button is off; the handler refuses on its own as well.
        model.invoke_use_selected();
        page.wait_ms(300);
        assert_eq!(last_toast(page), DESIGN_MOVED_ON);
        assert_eq!(design_text(page), before);
        page.click("Close");
        assert_eq!(trials(page), [] as [u32; 0]);
    });
}

/// Fails when a refused Use still completes the lesson's step.
#[test]
fn a_refused_use_gives_no_lesson_credit() {
    Browser::new().page(|page| {
        page.open_template("Rich Teaching Design");
        page.wait_ms(300);
        page.workers().finish_solves();
        // One step in the history, to take back under the open dialog.
        page.ui().global::<TierTableModel>().invoke_generate_steps(
            "Extra".into(),
            "30".into(),
            "0".into(),
            "1".into(),
            "0:12:96".into(),
            "".into(),
            false,
        );
        page.wait_ms(300);
        page.workers().finish_solves();
        let main = page
            .ui()
            .global::<TierTableModel>()
            .get_rows()
            .iter()
            .position(|row| row.name == "Pavilion Main")
            .expect("the pavilion main");
        page.enter_lesson_step("optimizing-sweep", "Run a sweep and use an angle");
        select_tier(page, main);
        open_dialog(page);
        range(page, "40", "42", "1");
        run_one(page);
        click_angle(page, "42.00");
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        let before = design_text(page);
        let step = page.ui().global::<GuideModel>().get_step_index();
        // The button is off; the handler refuses on its own as well.
        page.ui().global::<SweepModel>().invoke_use_selected();
        page.wait_ms(300);
        assert_eq!(last_toast(page), DESIGN_MOVED_ON);
        assert_eq!(design_text(page), before);
        page.wait_ms(1000);
        assert!(!page.ui().global::<GuideModel>().get_step_done());
        assert_eq!(page.ui().global::<GuideModel>().get_step_index(), step);
    });
}

/// Fails when the answer of a closed sweep puts rows into the sweep that was opened
/// and run after it.
#[test]
fn an_old_answer_brings_no_rows_into_a_newer_sweep() {
    Browser::new().page(|page| {
        pavilion_form(page);
        page.click("Run Sweep");
        page.wait_ms(100);
        let (worker, _, _) = waiting_sweep(page);
        let old = held_answer(page, worker);
        page.click("Close");
        open_dialog(page);
        range(page, "40", "41", "1");
        page.click("Run Sweep");
        page.wait_ms(100);
        page.workers().deliver(old);
        let model = page.ui().global::<SweepModel>();
        assert!(model.get_running(), "the newer sweep still runs");
        assert_eq!(row_angles(page), [] as [String; 0]);
        page.workers().finish_solves();
        page.wait_ms(300);
        assert_eq!(row_angles(page), ["40.00", "41.00"]);
    });
}

/// Fails when Cancel does not reach the job, or a stopped sweep's answer does not
/// show exactly the rows it finished.
#[test]
fn a_cancelled_sweep_keeps_the_two_rows_it_finished() {
    Browser::new().page(|page| {
        pavilion_form(page);
        page.click("Run Sweep");
        page.wait_ms(100);
        let (worker, job_id, _) = waiting_sweep(page);
        page.click_control("Cancel");
        let model = page.ui().global::<SweepModel>();
        assert!(model.get_cancelling());
        let row = |angle_deg| SweepRowData {
            angle_deg,
            is_current: false,
            metrics: None,
            notes: Vec::new(),
        };
        let response = SolveResponse::AngleSwept(SweepOutcomeData {
            tier: 1,
            tier_name: "P1".to_owned(),
            current_deg: -41.0,
            requested: 5,
            cancelled: true,
            tilt_average: false,
            rows: vec![row(-40.0), row(-41.0)],
        });
        page.workers().answer(
            worker,
            FromWorker::SolveResult {
                job_id,
                response: Box::new(response),
                elapsed_ms: 1.0,
            },
        );
        page.wait_ms(300);
        assert!(!model.get_running());
        assert!(!model.get_cancelling());
        assert_eq!(row_angles(page), ["40.00", "41.00"]);
    });
}

mod beside;
mod keys;
mod status;

/// The position of the tier named `name` in the sweep's tier lists.
fn choice(page: &Page, name: &str) -> i32 {
    let wanted = format!(" {name} ");
    let at = page
        .ui()
        .global::<SweepModel>()
        .get_tier_names()
        .iter()
        .position(|entry| entry.contains(&wanted))
        .unwrap_or_else(|| panic!("no tier {name}"));
    i32::try_from(at).expect("a small list")
}

/// The across list of Two Tiers.
pub const ACROSS: &str = "Across Tier to Sweep";
/// The down list of Two Tiers.
pub const DOWN: &str = "Down Tier to Sweep";

/// Picks the tier `name` in the Two Tiers list labelled `list`: opens it and steps to the
/// entry with the arrow keys.
pub fn pick_tier(page: &Page, list: &str, name: &str) {
    let model = page.ui().global::<SweepModel>();
    let at = if list == ACROSS {
        model.get_tier_index()
    } else {
        model.get_tier_b_index()
    };
    let wanted = choice(page, name);
    page.click_control(list);
    for _ in 0..wanted.abs_diff(at) {
        page.press(if wanted > at { "Down" } else { "Up" });
    }
    page.press("Escape");
    page.wait_ms(100);
    assert!(model.get_dialog_open(), "Escape closed the list alone");
}

/// The dialog in Two Tiers: P1 across (40 to 42 by 1), C1 down (33.5 to 35.5 by 0.5).
pub fn two_tier_form(page: &Page) {
    select_tier(page, P1);
    // The view's figures are done first: they would keep a sweep waiting in its lane.
    page.wait_ms(600);
    page.workers().finish_solves();
    open_dialog(page);
    page.click_control("Two Tiers");
    pick_tier(page, ACROSS, "P1");
    pick_tier(page, DOWN, "C1");
    // The across tier's three fields are drawn first, then the down tier's.
    for (field, nth, text) in [
        ("From (degrees)", 0, "40"),
        ("To (degrees)", 0, "42"),
        ("Step (degrees)", 0, "1"),
        ("From (degrees)", 1, "33.5"),
        ("To (degrees)", 1, "35.5"),
        ("Step (degrees)", 1, "0.5"),
    ] {
        page.click_nth_control(field, nth);
        page.press("Ctrl+A");
        page.type_text(text);
    }
    page.settle();
}

/// Clicks the heat map at the fractions `(x, y)` of its picture.
pub fn click_map(page: &Page, x: f32, y: f32) {
    let (left, top, width, height) = page.rect_of_id("SweepHeatmap::map");
    page.click_at((width.mul_add(x, left), height.mul_add(y, top)));
    page.wait_ms(100);
}

/// Fails when the pair is swapped, Refine takes the combos' tiers instead of the
/// swept ones, Use writes another pair or takes two undo steps, or a lesson event is raised
/// before its action.
#[test]
fn refine_and_use_act_on_the_swept_pair() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &center_points(41.0));
        page.enter_lesson_step(
            "optimizing-sweep-two-tiers",
            "Run a two-tier sweep and use a pair",
        );
        two_tier_form(page);
        let before = design_text(page);
        let events = |wanted: &str| page.lesson_events().iter().any(|event| event == wanted);
        page.click_control("Run");
        page.wait_ms(100);
        assert!(!events(TWO_TIER_SWEEP_RUN));
        answer_grid(page);
        let model = page.ui().global::<SweepModel>();
        assert_eq!((model.get_heat_cols(), model.get_heat_rows()), (3, 5));
        assert!(events(TWO_TIER_SWEEP_RUN));
        assert!(!events(TWO_TIER_APPLIED));

        // Off the diagonal: the steepest across, the flattest down.
        click_map(page, 5.0 / 6.0, 0.1);
        assert!(model.get_cell_selected());
        pick_tier(page, ACROSS, "C1");
        pick_tier(page, DOWN, "P1");
        page.click_control("Refine Around This");
        page.wait_ms(100);
        let (_, _, request) = waiting_sweep(page);
        let SolveRequest::TwoTierSweep { params, .. } = request else {
            panic!("Refine submits a two-tier sweep");
        };
        let plan = params.plan;
        assert_eq!((plan.tier_a, plan.tier_b), (1, 3));
        let mean = |angles: &[f64]| {
            let count = f64::from(u32::try_from(angles.len()).expect("a short axis"));
            angles.iter().map(|a| a.abs()).sum::<f64>() / count
        };
        assert!(
            (mean(&plan.angles_a) - 42.0).abs() < 0.6,
            "{:?}",
            plan.angles_a
        );
        assert!(
            (mean(&plan.angles_b) - 33.5).abs() < 0.3,
            "{:?}",
            plan.angles_b
        );
        assert_eq!(model.get_tier_index(), choice(page, "P1"));
        answer_grid(page);

        click_map(page, 0.05, 0.05);
        assert!(model.get_cells_usable());
        page.click_control("Use These Angles");
        // Read at once: the use meets the step, which moves on after its "Done" moment and
        // drops the step's events.
        assert!(events(TWO_TIER_APPLIED));
        page.wait_ms(300);
        page.workers().finish_solves();
        page.wait_ms(300);
        let first = |angles: &[f64]| angles[0].abs();
        assert!(
            (angle(page, P1) + first(&plan.angles_a)).abs() < 1e-9,
            "{}",
            angle(page, P1)
        );
        assert!(
            (angle(page, C1) - first(&plan.angles_b)).abs() < 1e-9,
            "{}",
            angle(page, C1)
        );
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        assert_eq!(design_text(page), before, "one Undo restores both");
    });
}

/// Fails when a map raises its run event again for anything but another run.
///
/// The event list of a step holds each event once, so the step is entered again after the
/// first map: whatever raises the event after that shows.
#[test]
fn a_map_raises_its_run_event_once() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &center_points(41.0));
        let enter = || {
            page.enter_lesson_step(
                "optimizing-sweep-two-tiers",
                "Run a two-tier sweep and use a pair",
            );
        };
        let ran = || {
            page.lesson_events()
                .iter()
                .any(|event| event == TWO_TIER_SWEEP_RUN)
        };
        enter();
        two_tier_form(page);
        page.click_control("Run");
        page.wait_ms(100);
        answer_grid(page);
        assert!(ran());
        enter();
        assert!(!ran(), "entering the step forgets the event");
        click_map(page, 5.0 / 6.0, 0.1);
        page.ui()
            .global::<SweepModel>()
            .invoke_heat_figure_changed(1);
        pick_tier(page, ACROSS, "P2");
        page.workers().finish_solves();
        page.wait_ms(2000);
        assert!(!ran(), "the shown map raised its event again");
        page.click_control("Run");
        page.wait_ms(100);
        assert!(!ran(), "a run that has not answered raises nothing");
        answer_grid(page);
        assert!(ran());
    });
}

/// Fails when Use with no pair selected writes, says anything or credits the lesson.
#[test]
fn use_without_a_selected_pair_does_nothing() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &center_points(41.0));
        page.enter_lesson_step(
            "optimizing-sweep-two-tiers",
            "Run a two-tier sweep and use a pair",
        );
        two_tier_form(page);
        page.click_control("Run");
        page.wait_ms(100);
        answer_grid(page);
        let model = page.ui().global::<SweepModel>();
        assert!(!model.get_cell_selected());
        assert!(!model.get_cells_usable());
        let before = design_text(page);
        let toasts = page.toasts().len();
        page.click_control("Use These Angles");
        // The disabled button does not react; the handler refuses on its own as well.
        model.invoke_use_cells();
        page.wait_ms(300);
        assert_eq!(design_text(page), before);
        assert_eq!(page.toasts().len(), toasts);
        assert!(
            page.lesson_events()
                .iter()
                .all(|event| event != TWO_TIER_APPLIED)
        );
    });
}

/// The map's value for a screen reader is the pair the arrow keys start from. Fails when it is
/// the pair under a resting pointer, or a pair at all while none is selected.
#[test]
fn the_map_names_the_selected_pair_wherever_the_pointer_rests() {
    const MAP: &str = "Angle Pair on the Heat Map";
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &center_points(41.0));
        two_tier_form(page);
        page.click_control("Run");
        page.wait_ms(100);
        answer_grid(page);
        let model = page.ui().global::<SweepModel>();
        assert!(!model.get_cell_selected());
        assert!(
            !page.value_of(MAP).contains('\u{b0}'),
            "no pair is selected"
        );

        // The click leaves the pointer on the pair it selects.
        click_map(page, 0.5, 0.5);
        let selected = page.value_of(MAP);
        assert!(selected.starts_with("Selected: "), "{selected}");
        page.press("Right");
        assert_ne!(page.value_of(MAP), selected);
        page.press("Left");
        assert_eq!(page.value_of(MAP), selected, "the keys lead back");

        let (left, top, width, height) = page.rect_of_id("SweepHeatmap::map");
        page.pointer_move(width.mul_add(0.9, left), height.mul_add(0.9, top));
        page.wait_ms(100);
        assert_eq!(page.value_of(MAP), selected);
        assert_ne!(model.get_selected_cell_text(), selected.as_str());
    });
}

/// Fails when a pair is applied, or refined, after its tiers were moved or removed:
/// the swept positions then hold other tiers, or nothing.
#[test]
fn a_reordered_or_removed_tier_refuses_the_map() {
    for change in ["reorder", "remove"] {
        Browser::new().page(|page| {
            page.resize(1600, 1000);
            open(page, &center_points(41.0));
            two_tier_form(page);
            page.click_control("Run");
            page.wait_ms(100);
            answer_grid(page);
            click_map(page, 5.0 / 6.0, 0.1);
            let model = page.ui().global::<SweepModel>();
            assert!(model.get_cells_usable());
            let swept = design_text(page);
            let table = page.ui().global::<TierTableModel>();
            if change == "reorder" {
                // P1 moves below P2.
                table.invoke_move_tier(1, 1);
            } else {
                // The down tier goes.
                table.invoke_remove_tier(3);
            }
            page.wait_ms(300);
            page.workers().finish_solves();
            page.wait_ms(300);
            let changed = design_text(page);
            assert_ne!(changed, swept, "{change}");
            assert!(!model.get_cells_usable(), "{change}");
            // The buttons are off; the handlers refuse on their own as well.
            model.invoke_use_cells();
            page.wait_ms(300);
            assert_eq!(last_toast(page), DESIGN_MOVED_ON, "{change}");
            assert_eq!(design_text(page), changed, "{change}");
            model.invoke_refine();
            page.wait_ms(300);
            assert!(!model.get_running(), "{change}");
            assert_eq!(design_text(page), changed, "{change}");
        });
    }
}

/// Fails when the dialog's own check of which sweep an answer belongs to is gone.
///
/// The job is the only one of its lane and still answers after Close, so nothing else drops
/// it: the answer arrives in a dialog that was opened again and has run nothing.
#[test]
fn an_answer_for_a_closed_dialog_is_dropped() {
    Browser::new().page(|page| {
        pavilion_form(page);
        page.click("Run Sweep");
        page.wait_ms(100);
        let (worker, _, _) = waiting_sweep(page);
        let reply = held_answer(page, worker);
        page.click("Close");
        open_dialog(page);
        page.workers().deliver(reply);
        page.wait_ms(300);
        let model = page.ui().global::<SweepModel>();
        assert_eq!(row_angles(page), [] as [String; 0]);
        assert!(!model.get_has_results());
        assert_eq!(model.get_status().as_str(), "");
        assert!(model.get_progress().abs() < f32::EPSILON);
    });
}

/// Fails when a map that answers after the design changed credits the lesson or can
/// be applied.
#[test]
fn a_map_of_an_earlier_design_is_not_applied_or_credited() {
    Browser::new().page(|page| {
        page.resize(1600, 1000);
        open(page, &center_points(41.0));
        type_pavilion_angle(page, "41.5");
        page.workers().finish_solves();
        page.wait_ms(300);
        page.enter_lesson_step(
            "optimizing-sweep-two-tiers",
            "Run a two-tier sweep and use a pair",
        );
        two_tier_form(page);
        page.click_control("Run");
        page.wait_ms(100);
        let _ = waiting_sweep(page);
        page.ui().global::<AppModel>().invoke_undo();
        page.wait_ms(300);
        let changed = design_text(page);
        answer_grid(page);
        click_map(page, 5.0 / 6.0, 0.1);
        page.ui().global::<SweepModel>().invoke_use_cells();
        page.wait_ms(300);
        assert_eq!(last_toast(page), DESIGN_MOVED_ON);
        assert_eq!(design_text(page), changed);
        let events = page.lesson_events();
        assert!(
            events
                .iter()
                .all(|event| event != TWO_TIER_SWEEP_RUN && event != TWO_TIER_APPLIED),
            "{events:?}"
        );
    });
}
