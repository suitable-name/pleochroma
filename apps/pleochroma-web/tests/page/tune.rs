//! The Tune view: an action acts on the tier on screen, and a tier is accepted only with its
//! trial; the tiers come in the shared tuning order, and Next Tier passes over the
//! accepted and the driven ones.

use pleochroma_cut_core::{History, TierId};
use pleochroma_editor::{
    EditorSession, guide::solving_events::TUNE_ACCEPTED, session::InlineAngle, trials::TrialOrigin,
    tune_view::ACCEPT_NOT_RECORDED,
};
use pleochroma_web::{
    AppModel, SweepModel, TierTableModel, TuneModel,
    harness::{Browser, Page},
};
use pleochroma_web_core::{
    host::native::workers::WorkerId, protocol::WorkerRole, solve::SolveRequest,
};
use slint::{ComponentHandle, Model};

use crate::{
    designs::{PAVILION_ROW, center_points, center_points_design, design_text, file_text, open},
    stones::rich,
    trials::waiting_jobs,
};

/// The Tune view on the first pavilion tier of a solved design.
fn tune_pavilion(page: &Page) {
    page.click("Advanced Interface");
    open(page, &center_points(41.0));
    page.show_inspector_tab(2);
    page.settle();
    page.click("Tune");
    page.wait_ms(300);
    page.ui().global::<TuneModel>().invoke_select_tier(1);
    page.wait_ms(300);
    assert!(page.ui().global::<TuneModel>().get_has_selection());
}

/// A basis whose sweep cannot be drawn is told at its first pick and not at a second one.
#[test]
fn a_basis_that_cannot_be_drawn_is_told_once() {
    const TOLD: &str = "Material Unobtainium is not in the library";
    Browser::new().page(|page| {
        let mut design = center_points_design(41.0);
        design.material.name = Some("Unobtainium".to_owned());
        page.click("Advanced Interface");
        open(page, &file_text(&design));
        page.show_inspector_tab(2);
        page.settle();
        page.click("Tune");
        finish(page);

        let app = || page.ui().global::<AppModel>();
        let told_now = || app().get_toast_visible() && app().get_message().contains(TOLD);
        let pick = |tier: i32| {
            app().set_toast_visible(false);
            page.ui().global::<TuneModel>().invoke_select_tier(tier);
            finish(page);
        };
        pick(1);
        assert!(
            page.toasts().iter().any(|said| said.message.contains(TOLD)),
            "{:?}",
            page.toasts()
        );
        pick(2);
        assert!(told_now(), "the first refusal of the second tier is told");
        pick(1);
        assert!(!told_now(), "the first tier was told before");
        pick(2);
        assert!(!told_now(), "the second tier was told before");
    });
}

/// No small sweep is asked for while the Paths view covers Tune, and one is when it is back.
#[test]
fn tune_rests_behind_paths() {
    fn is_sweep(request: &SolveRequest) -> bool {
        matches!(request, SolveRequest::AngleSweep { .. })
    }
    Browser::new().page(|page| {
        open_tune(page, &rich_text());
        finish(page);
        page.click("Paths");
        page.wait_ms(300);
        assert!(!page.ui().global::<TuneModel>().get_chosen());
        let before = waiting_jobs(page, is_sweep).len();
        // The pavilion main moves below the girdle. The selection follows the moved tier, so
        // it must be one with an angle to sweep.
        let opened = design_text(page);
        page.ui().global::<TierTableModel>().invoke_move_tier(0, 1);
        page.wait_ms(1500);
        assert_ne!(design_text(page), opened);
        assert_eq!(waiting_jobs(page, is_sweep).len(), before);
        // The move's solve and the view's figures are done first: they would keep a sweep
        // waiting in its lane, out of every Worker's sight. None may turn up behind them.
        for _ in 0..30 {
            let workers = page.workers();
            let _ = workers.boot();
            for worker in workers.alive() {
                if worker.role != Some(WorkerRole::Render) {
                    assert!(waiting_jobs(page, is_sweep).is_empty(), "asked behind Paths");
                    let _ = workers.run_next(worker.id);
                }
            }
            page.wait_ms(100);
        }

        page.click("Tune");
        page.wait_ms(1500);
        assert!(page.ui().global::<TuneModel>().get_chosen());
        assert!(page.ui().global::<TuneModel>().get_has_selection());
        assert_ne!(waiting_jobs(page, is_sweep), [] as [(WorkerId, u64); 0]);
    });
}

/// The design positions of the ticked rows.
fn ticked(page: &Page) -> Vec<i32> {
    page.ui()
        .global::<TuneModel>()
        .get_tiers()
        .iter()
        .filter(|row| row.accepted)
        .map(|row| row.tier)
        .collect()
}

fn tier_id(page: &Page, position: usize) -> TierId {
    let app = page.app();
    let design = &app.design.as_ref().expect("a design").session.design;
    design.tier_id_at(position).expect("a tier")
}

/// Lets the timers run and the solve Workers answer.
pub fn finish(page: &Page) {
    page.wait_ms(300);
    page.workers().finish_solves();
    page.wait_ms(300);
}

/// How the design changes under a list that is not rebuilt.
#[derive(Debug, Clone, Copy)]
enum Change {
    Reorder,
    Removal,
    Replacement,
}

/// The three actions that consume the list.
#[derive(Debug, Clone, Copy)]
enum Action {
    Accept,
    Pair,
    Revert,
}

/// A list left behind by the design (the view off screen, so it is not rebuilt) takes
/// no Accept, Pair With or Revert. Fails when the draft is applied to whatever tier now sits
/// at its position, or a trial is kept or the sweep opened on it.
#[test]
fn actions_of_a_list_behind_the_design_are_refused() {
    for change in [Change::Reorder, Change::Removal, Change::Replacement] {
        for action in [Action::Accept, Action::Pair, Action::Revert] {
            Browser::new().page(|page| {
                tune_pavilion(page);
                page.click("Search");
                page.wait_ms(300);
                let table = page.ui().global::<TierTableModel>();
                match change {
                    Change::Reorder => table.invoke_move_tier(1, 1),
                    Change::Removal => table.invoke_remove_tier(1),
                    // The same tiers at the same positions, in another design.
                    Change::Replacement => page.open_design(&center_points(39.0)),
                }
                if matches!(change, Change::Replacement) && page.has("Discard") {
                    page.click("Discard");
                }
                finish(page);
                let before = design_text(page);

                let model = page.ui().global::<TuneModel>();
                match action {
                    Action::Accept => {
                        let _ = model.invoke_accept();
                    }
                    Action::Pair => model.invoke_pair_chosen(1),
                    Action::Revert => model.invoke_revert_tier(),
                }
                finish(page);
                assert_eq!(design_text(page), before, "{change:?} {action:?}");
                assert!(page.kept_trials().is_empty(), "{change:?} {action:?}");
                assert!(ticked(page).is_empty(), "{change:?} {action:?}");
                assert!(
                    !page.ui().global::<SweepModel>().get_dialog_open(),
                    "{change:?} {action:?}"
                );
            });
        }
    }
}

/// The control: a fresh Accept takes the typed angle, keeps one Tune trial of exactly
/// that design and ticks that tier, which stays ticked where it moves.
#[test]
fn a_fresh_accept_keeps_one_trial_and_ticks_its_tier() {
    Browser::new().page(|page| {
        tune_pavilion(page);
        page.enter_lesson_step("optimizing-tune-by-hand", "Accept the pavilion");
        // Entering a step this way opens the lesson's first stage, which is the Search view;
        // the list's ticks are drawn while Tune is on screen.
        page.click("Tune");
        page.wait_ms(300);
        let id = tier_id(page, PAVILION_ROW);
        let model = page.ui().global::<TuneModel>();
        model.set_angle_text("43.00".into());
        model.invoke_angle_typed("43.00".into());
        model.invoke_accept();
        // Read at once: the accept meets the step, which moves on after its "Done" moment and
        // drops the step's events.
        assert!(page.lesson_events().iter().any(|e| e == TUNE_ACCEPTED));
        finish(page);
        let angle = page
            .app()
            .design
            .as_ref()
            .expect("a design")
            .session
            .design
            .tiers[PAVILION_ROW]
            .angle_deg;
        assert!((angle + 43.0).abs() < 1e-9, "{angle}");
        let kept = page.kept_trials();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].origin, TrialOrigin::Tune);
        assert_eq!(file_text(&kept[0].design), design_text(page));
        let ticks = ticked(page);
        assert_eq!(ticks.len(), 1);
        let position = usize::try_from(ticks[0]).expect("a position");
        assert_eq!(tier_id(page, position), id);
    });
}

/// Types `text` into the angle box without Enter.
fn typed(page: &Page, text: &str) {
    let model = page.ui().global::<TuneModel>();
    model.set_angle_text(text.into());
    model.invoke_angle_typed(text.into());
}

/// The signed angles of the design's tiers.
fn tier_angles(page: &Page) -> Vec<f64> {
    let app = page.app();
    let design = &app.design.as_ref().expect("a design").session.design;
    design.tiers.iter().map(|tier| tier.angle_deg).collect()
}

fn assert_pavilion(page: &Page, degrees: f64) {
    let angle = tier_angles(page)[PAVILION_ROW];
    assert!((angle + degrees).abs() < 1e-9, "{angle}, not {degrees}");
}

fn undo(page: &Page) {
    page.ui().global::<AppModel>().invoke_undo();
    finish(page);
}

/// A fresh page on the pavilion tier with `text` typed and not entered.
fn with_typed(text: &str, check: impl FnOnce(&Page) + Send) {
    Browser::new().page(|page| {
        tune_pavilion(page);
        finish(page);
        typed(page, text);
        check(page);
    });
}

/// Fails when a typed angle is lost, or applied to another tier or design, by any button or
/// change of the view.
#[test]
fn a_typed_tune_angle_counts_for_every_button() {
    // A nudge starts from the typed angle, in two undo steps.
    with_typed("43.1", |page| {
        page.ui().global::<TuneModel>().invoke_nudge(0.1);
        finish(page);
        assert_pavilion(page, 43.2);
        undo(page);
        undo(page);
        assert_pavilion(page, 41.0);
    });
    // Another objective or a hidden curve keeps the text.
    with_typed("43.1", |page| {
        let before = design_text(page);
        let model = page.ui().global::<TuneModel>();
        model.set_figure_index(1);
        model.invoke_figure_changed();
        model.invoke_toggle_metric(0);
        finish(page);
        assert_eq!(model.get_angle_text(), "43.1");
        assert_eq!(design_text(page), before);
    });
    // Another tier, or another view.
    for leave in [
        (|page: &Page| page.ui().global::<TuneModel>().invoke_select_tier(0)) as fn(&Page),
        |page| page.click("Search"),
    ] {
        with_typed("43.1", |page| {
            let mut expected = tier_angles(page);
            expected[PAVILION_ROW] = -43.1;
            leave(page);
            finish(page);
            assert_eq!(tier_angles(page), expected);
        });
    }
    // A refused text stays and accepts nothing.
    with_typed("999", |page| {
        let model = page.ui().global::<TuneModel>();
        assert!(!model.invoke_accept());
        finish(page);
        assert!(page.kept_trials().is_empty());
        assert!(page.toasts().iter().any(|toast| toast.kind == "error"));
        assert_eq!(model.get_angle_text(), "999");
    });
    // Entered twice is one undo step.
    with_typed("43.1", |page| {
        let model = page.ui().global::<TuneModel>();
        model.invoke_angle_entered();
        model.invoke_angle_entered();
        finish(page);
        assert_pavilion(page, 43.1);
        undo(page);
        assert_pavilion(page, 41.0);
    });
    // The card's own Set as Baseline holds the design with the typed angle.
    with_typed("43.1", |page| {
        page.ui().global::<TuneModel>().invoke_set_baseline();
        finish(page);
        assert_pavilion(page, 43.1);
    });
    // The tier is removed: the typed angle goes in first, so one Undo brings the tier back
    // with it.
    with_typed("43.1", |page| {
        let mut expected = tier_angles(page);
        expected.remove(PAVILION_ROW);
        page.ui().global::<TierTableModel>().invoke_remove_tier(1);
        finish(page);
        assert_eq!(tier_angles(page), expected);
        let dropped = "The tier was removed, so the angle typed for it was dropped.";
        assert!(page.toasts().iter().all(|toast| toast.message != dropped));
        undo(page);
        assert_pavilion(page, 43.1);
    });
    // Another design takes nothing of the text.
    with_typed("43.1", |page| {
        page.open_design(&center_points(39.0));
        if page.has("Discard") {
            page.click("Discard");
        }
        finish(page);
        let model = page.ui().global::<TuneModel>();
        model.invoke_select_tier(1);
        finish(page);
        assert!(tier_angles(page).iter().all(|a| (a.abs() - 43.1).abs() > 1e-9));
        assert_eq!(model.get_angle_text(), "39.00");
    });
}

/// The control for the other two: on a fresh list Pair With opens the sweep and Revert
/// goes back to the Baseline's angle.
#[test]
fn a_fresh_pair_and_revert_act_on_the_shown_tier() {
    Browser::new().page(|page| {
        tune_pavilion(page);
        let opened = design_text(page);
        let model = page.ui().global::<TuneModel>();
        model.invoke_nudge(0.5);
        finish(page);
        assert_ne!(design_text(page), opened);
        model.invoke_revert_tier();
        finish(page);
        assert_eq!(design_text(page), opened);
        model.invoke_pair_chosen(1);
        finish(page);
        assert!(page.ui().global::<SweepModel>().get_dialog_open());
    });
}

/// The Tune view of `design`, its first tier picked by the view itself.
pub fn open_tune(page: &Page, design: &str) {
    page.resize(1600, 2400);
    page.click("Advanced Interface");
    open(page, design);
    page.show_inspector_tab(2);
    page.settle();
    page.click("Tune");
    page.wait_ms(300);
}

/// The names of the listed tiers, in the order listed.
fn listed(page: &Page) -> Vec<String> {
    page.ui()
        .global::<TuneModel>()
        .get_tiers()
        .iter()
        .map(|row| row.name.to_string())
        .collect()
}

/// The title over the picked tier.
pub fn title(page: &Page) -> String {
    page.ui().global::<TuneModel>().get_title().to_string()
}

pub fn angle_of(page: &Page, position: usize) -> f64 {
    let app = page.app();
    let design = &app.design.as_ref().expect("a design").session.design;
    design.tiers[position].angle_deg
}

/// The design file text of the Rich Teaching Design in Quartz.
pub fn rich_text() -> String {
    file_text(&rich("Quartz"))
}

const CROWN_ROW: &str = "C1 Crown Main, 34.50\u{b0}";

/// The Rich design lists Pavilion Main then Crown Main and picks
/// the first; a tenth of a degree nudges it once; Accept says the exact caption and keeps
/// that design; Next Tier goes to Crown Main and then has nothing left. Fails with another
/// ordering rule, or when the accepted Pavilion Main is not passed over.
#[test]
fn the_rich_design_tunes_in_order_and_next_passes_over_the_accepted_tier() {
    Browser::new().page(|page| {
        open_tune(page, &rich_text());
        assert_eq!(listed(page), ["Pavilion Main", "Crown Main", "Girdle"]);
        assert_eq!(title(page), "PAVILION MAIN (P1) 40.00\u{b0}");
        page.click_control("+0.1");
        finish(page);
        assert_eq!(title(page), "PAVILION MAIN (P1) 40.10\u{b0}");
        assert!((angle_of(page, 0) + 40.1).abs() < 1e-9);

        page.click_control("Accept");
        finish(page);
        assert!(page.toasts().iter().any(|said| {
            said.kind == "success" && said.message == "Pavilion Main accepted and kept as a trial."
        }));
        let kept = page.kept_trials();
        assert_eq!(kept.len(), 1);
        assert_eq!(kept[0].origin, TrialOrigin::Tune);
        assert_eq!(file_text(&kept[0].design), design_text(page));
        assert!(page.has("P1 Pavilion Main, 40.10\u{b0}, accepted"));

        page.click_control("Next Tier");
        finish(page);
        assert_eq!(title(page), "CROWN MAIN (C1) 34.50\u{b0}");
        assert_eq!(page.control_enabled("Next Tier"), Some(false));
    });
}

/// The cutter's order is kept, and Next Tier passes over an accepted tier that would
/// come next in it. The control: before Accept the same press picks that tier.
#[test]
fn a_custom_order_is_kept_and_skips_only_what_is_accepted() {
    Browser::new().page(|page| {
        open_tune(page, &rich_text());
        page.click_control("Dn");
        finish(page);
        assert_eq!(listed(page), ["Crown Main", "Pavilion Main", "Girdle"]);

        page.click(CROWN_ROW);
        finish(page);
        page.click_control("Next Tier");
        finish(page);
        assert!(title(page).starts_with("PAVILION MAIN"), "{}", title(page));

        page.click_control("Accept");
        finish(page);
        page.click(CROWN_ROW);
        finish(page);
        assert!(title(page).starts_with("CROWN MAIN"), "{}", title(page));
        assert_eq!(page.control_enabled("Next Tier"), Some(false));
    });
}

/// The center-point design with its second pavilion tier following the first.
fn driven_design() -> String {
    let mut session = EditorSession::with_history(center_points_design(41.0), History::new());
    let applied = session.set_tier_angle_from_text(2, "=P1+1");
    assert!(
        matches!(applied, Ok(InlineAngle::Applied(_))),
        "{applied:?}"
    );
    file_text(&session.design)
}

/// A driven tier is listed with what it follows, cannot be picked and Next Tier
/// passes over it, while a nudge of the tier it follows still moves it. Fails when the
/// browser offers a driven tier for tuning.
#[test]
fn a_driven_tier_is_never_offered_for_tuning() {
    Browser::new().page(|page| {
        open_tune(page, &driven_design());
        assert_eq!(listed(page), ["P1", "C1", "P2", "G1"]);
        assert!(title(page).starts_with("P1 "), "{}", title(page));
        let follower = page
            .labels()
            .into_iter()
            .find(|label| label.starts_with("P2 P2, 42.00\u{b0}, follows "))
            .expect("the driven row says what it follows");
        page.click(&follower);
        finish(page);
        assert!(title(page).starts_with("P1 "), "{}", title(page));

        page.click("C1 C1, 34.50\u{b0}");
        finish(page);
        assert!(title(page).starts_with("C1 "), "{}", title(page));
        page.click_control("Next Tier");
        finish(page);
        assert!(title(page).starts_with("P1 "), "{}", title(page));

        page.click_control("+0.1");
        finish(page);
        assert!((angle_of(page, 2) + 42.1).abs() < 1e-9);
    });
}

/// How the angle stands when Accept is refused.
#[derive(Debug, Clone, Copy)]
enum Draft {
    Typed,
    Entered,
    TypedOnAMovedTier,
}

fn position_of(page: &Page, id: TierId) -> usize {
    let app = page.app();
    let design = &app.design.as_ref().expect("a design").session.design;
    design.index_of_tier_id(id).expect("the tier")
}

fn undo_steps(page: &Page) -> usize {
    let app = page.app();
    let state = app.design.as_ref().expect("a design");
    state.session.history().len_undo()
}

/// A refused Accept commits nothing and keeps the typed angle; the retry takes it with one
/// edit, trial, tick and lesson event on the same tier. Fails when the angle is applied
/// before the refusal.
#[test]
fn a_refused_accept_keeps_the_typed_angle_for_the_retry() {
    for draft in [Draft::Typed, Draft::Entered, Draft::TypedOnAMovedTier] {
        Browser::new().page(|page| {
            tune_pavilion(page);
            page.enter_lesson_step("optimizing-tune-by-hand", "Accept the pavilion");
            page.click("Tune");
            page.wait_ms(300);
            let id = tier_id(page, PAVILION_ROW);
            if matches!(draft, Draft::TypedOnAMovedTier) {
                page.ui().global::<TierTableModel>().invoke_move_tier(1, 1);
                finish(page);
                assert_ne!(position_of(page, id), PAVILION_ROW);
            }
            let position = position_of(page, id);
            let row = i32::try_from(position).expect("a row");
            let model = page.ui().global::<TuneModel>();
            model.invoke_select_tier(row);
            finish(page);
            let original = tier_angles(page);
            let steps = undo_steps(page);
            let mut expected = original.clone();
            expected[position] = -43.0;

            typed(page, "43.00");
            if matches!(draft, Draft::Entered) {
                model.invoke_angle_entered();
                finish(page);
                assert_eq!(tier_angles(page), expected, "{draft:?}");
            }
            let before = (design_text(page), undo_steps(page), title(page));

            assert!(!page.while_trials_busy(|| model.invoke_accept()), "{draft:?}");
            finish(page);
            let after = (design_text(page), undo_steps(page), title(page));
            assert_eq!(after, before, "{draft:?}");
            assert!(page.kept_trials().is_empty(), "{draft:?}");
            assert_eq!(ticked(page), [] as [i32; 0], "{draft:?}");
            assert!(!page.lesson_events().iter().any(|e| e == TUNE_ACCEPTED));
            assert_eq!(model.get_angle_text(), "43.00", "{draft:?}");
            let said = page.toasts().pop().expect("a message");
            assert_eq!(
                (said.kind.as_str(), said.message.as_str()),
                ("warning", ACCEPT_NOT_RECORDED)
            );

            assert!(model.invoke_accept(), "{draft:?}");
            // Read at once: the step moves on and drops its events.
            let events = page.lesson_events();
            let credited = events.iter().filter(|e| *e == TUNE_ACCEPTED).count();
            assert_eq!(credited, 1, "{draft:?} {events:?}");
            finish(page);
            assert_eq!(tier_angles(page), expected, "{draft:?}");
            assert_eq!(position_of(page, id), position, "{draft:?}");
            assert_eq!(undo_steps(page), steps + 1, "{draft:?}");
            assert_eq!(ticked(page), [row], "{draft:?}");
            let kept = page.kept_trials();
            assert_eq!(kept.len(), 1, "{draft:?}");
            assert_eq!(kept[0].origin, TrialOrigin::Tune);
            assert_eq!(file_text(&kept[0].design), design_text(page));

            undo(page);
            assert_eq!(tier_angles(page), original, "{draft:?}");
        });
    }
}

/// Without a recorded trial there is no tick, no success message and no lesson
/// credit. Fails when the refusal is ignored and all three are claimed.
#[test]
fn a_refused_trial_accepts_nothing() {
    Browser::new().page(|page| {
        tune_pavilion(page);
        page.enter_lesson_step("optimizing-tune-by-hand", "Accept the pavilion");
        let model = page.ui().global::<TuneModel>();
        page.while_trials_busy(|| model.invoke_accept());
        finish(page);
        assert_eq!(ticked(page).len(), 0);
        assert!(!page.lesson_events().iter().any(|e| e == TUNE_ACCEPTED));
        let said = page.toasts().pop().expect("a message");
        assert_eq!(
            (said.kind.as_str(), said.message.as_str()),
            ("warning", ACCEPT_NOT_RECORDED)
        );
        assert!(page.kept_trials().is_empty());
    });
}
