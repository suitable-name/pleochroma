//! "Set as Baseline" that has to wait for a solve.

use pleochroma_editor::{
    baseline_view::SET_BASELINE_EDITED, guide::solving_events::SNAPSHOT_TAKEN,
};
use pleochroma_web::{
    BaselineModel, TrialsModel,
    harness::{Browser, Page},
};
use slint::ComponentHandle;

use crate::designs::{center_points, design_text, file_text, open, type_pavilion_angle};

fn ask(page: &Page) {
    page.ui().global::<BaselineModel>().invoke_set_baseline();
    page.settle();
}

/// How often a Baseline was said to be set.
fn said_set(page: &Page) -> usize {
    page.toasts()
        .iter()
        .filter(|toast| toast.message.starts_with("Baseline set"))
        .count()
}

/// Opens a design, lets nothing solve it and asks for it as the Baseline.
fn set_while_unsolved(page: &Page) {
    page.open_design(&center_points(41.0));
    page.wait_ms(300);
    ask(page);
    assert_eq!(said_set(page), 0, "the design must still be solving");
}

/// What tells one held Baseline from another: marker, label, design and origin.
fn held(page: &Page) -> (u64, String, String, String) {
    let (epoch, snapshot) = page.baseline().expect("a Baseline is held");
    (
        epoch,
        snapshot.label,
        file_text(&snapshot.design),
        format!("{:?}", snapshot.origin),
    )
}

fn solve_all(page: &Page) {
    page.workers().finish_solves();
    page.wait_ms(1500);
    page.workers().finish_solves();
}

fn reported(page: &Page) -> bool {
    page.lesson_events()
        .iter()
        .any(|event| event == SNAPSHOT_TAKEN)
}

/// A delayed Set does not put the next design's Baseline aside: its marker, label,
/// origin, design and figures stay, and no lesson sees a Baseline. Fails when the design
/// then open is set and announced.
#[test]
fn a_delayed_set_leaves_the_next_designs_baseline() {
    let figures = Browser::new().page(|page| {
        open(page, &center_points(39.0));
        solve_all(page);
        page.baseline_figures()
    });
    assert!(figures.is_some());
    Browser::new().page(|page| {
        set_while_unsolved(page);
        page.open_design(&center_points(39.0));
        page.wait_ms(300);
        page.enter_lesson_step("solving-raw-text", "Set a Baseline");
        let opened = held(page);
        solve_all(page);
        assert_eq!(held(page), opened);
        assert_eq!(page.baseline_figures(), figures);
        assert_eq!(said_set(page), 0);
        assert!(!reported(page));
    });
}

/// After an edit of the same design the waiting Set sets nothing and says why.
#[test]
fn a_delayed_set_after_an_edit_says_why() {
    Browser::new().page(|page| {
        set_while_unsolved(page);
        let opened = held(page);
        type_pavilion_angle(page, "43");
        page.enter_lesson_step("solving-raw-text", "Set a Baseline");
        solve_all(page);
        assert_eq!(held(page), opened);
        assert_eq!(said_set(page), 0);
        assert!(!reported(page));
        assert!(
            page.toasts()
                .iter()
                .any(|toast| toast.message == SET_BASELINE_EDITED)
        );
    });
}

/// A newer Baseline of the same design, set while the older Set still waits, stays.
#[test]
fn a_newer_baseline_is_not_replaced() {
    Browser::new().page(|page| {
        page.click("Advanced Interface");
        open(page, &center_points(41.0));
        page.press("Ctrl+Shift+K");
        type_pavilion_angle(page, "43");
        ask(page);
        let trials = page.ui().global::<TrialsModel>();
        trials.invoke_select(1);
        trials.invoke_set_as_baseline();
        page.settle();
        let newer = held(page);
        let kept = page.kept_trials();
        assert_eq!(newer.2, file_text(&kept[0].design));
        solve_all(page);
        assert_eq!(held(page), newer);
        assert_eq!(said_set(page), 1, "only the newer one");
    });
}

/// The control: a Set whose solve ends on an untouched design installs that design
/// with its own masts, once, however often it was pressed.
#[test]
fn an_untouched_set_installs_the_design_once() {
    Browser::new().page(|page| {
        set_while_unsolved(page);
        ask(page);
        let opened = held(page).0;
        solve_all(page);
        assert_eq!(said_set(page), 1);
        let (epoch, snapshot) = page.baseline().expect("a Baseline is held");
        assert!(epoch > opened);
        assert_eq!(file_text(&snapshot.design), design_text(page));
        assert_eq!(snapshot.solved.as_deref(), page.app().current_solved());
        assert!(snapshot.solved.is_some());
    });
}
