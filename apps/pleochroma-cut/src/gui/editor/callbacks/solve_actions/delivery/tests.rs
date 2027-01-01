//! Tests of the delivery check.

use super::{
    super::{OPTIMIZE_RUN, RunProvenance, run_slot::RunSlot},
    Delivery, land, verdict,
};
use crate::gui::{
    editor::{callbacks::test_window::TestWindow, state::EditorState},
    long_jobs::JobTicket,
};
use pleochroma_cut_core::{ConstraintTier, Design, Edit, PreformSpec, ScheduleMeta};
use pleochroma_cut_ui_units::on_ui_thread;

fn brilliant() -> Design {
    Design::new(
        PreformSpec::block(2.0, 1.0, 2.0),
        ScheduleMeta::standard_round_brilliant(),
        ConstraintTier::standard_round_brilliant(),
    )
}

fn widen(window: &TestWindow) {
    window
        .state
        .borrow_mut()
        .apply(Edit::SetGirdleDiameterMm {
            girdle_diameter_mm: Some(8.0),
        })
        .expect("the edit applies");
}

#[test]
fn the_landing_verdict_puts_a_replaced_design_before_an_edit() {
    assert_eq!(verdict(true, true), Delivery::DesignReplaced);
    assert_eq!(verdict(true, false), Delivery::DesignReplaced);
    assert_eq!(verdict(false, true), Delivery::EditedSince);
    assert_eq!(verdict(false, false), Delivery::Current);
}

#[test]
fn a_run_that_lands_after_edit_and_undo_is_current() {
    let mut state = EditorState::fresh();
    let tier = ConstraintTier::standard_round_brilliant()
        .into_iter()
        .next()
        .expect("the fixture has a tier");
    state
        .apply(Edit::AddTier { index: 0, tier })
        .expect("the tier applies");
    let run = RunProvenance::capture(&state);
    let delivery = || verdict(run.design_replaced(), run.is_stale());
    assert_eq!(delivery(), Delivery::Current);

    state
        .apply(Edit::SetGirdleDiameterMm { girdle_diameter_mm: Some(8.0) })
        .expect("the edit applies");
    assert_eq!(delivery(), Delivery::EditedSince);
    state.undo().expect("the edit undoes");
    assert_eq!(delivery(), Delivery::Current);

    let copy = run.clone();
    assert!(!std::thread::spawn(move || copy.is_stale()).join().unwrap());
    state.replace_wholesale(EditorState::fresh());
    assert_eq!(delivery(), Delivery::DesignReplaced);
}

#[test]
fn a_landing_ends_its_own_run_once() {
    on_ui_thread(|| {
        type Change = fn(&TestWindow);
        let rows: [(Change, Delivery); 5] = [
            (|_| {}, Delivery::Current),
            (widen, Delivery::EditedSince),
            (
                |window| {
                    widen(window);
                    window.state.borrow_mut().undo().expect("the edit undoes");
                },
                Delivery::Current,
            ),
            (
                |window| {
                    window
                        .state
                        .borrow_mut()
                        .replace_wholesale(EditorState::fresh());
                },
                Delivery::DesignReplaced,
            ),
            (
                |_| {
                    OPTIMIZE_RUN.with_mut(RunSlot::take);
                },
                Delivery::NotAwaited,
            ),
        ];
        for (change, expected) in rows {
            let window = TestWindow::on(brilliant());
            let provenance = RunProvenance::capture(&window.state.borrow());
            let run = OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(7)));
            let landing = || {
                land(
                    &window.ui,
                    OPTIMIZE_RUN.with_mut(|slot| slot.take_run(run)),
                    &provenance,
                )
            };
            change(&window);
            assert_eq!(landing(), expected);
            assert!(OPTIMIZE_RUN.with(RunSlot::is_empty));
            assert_eq!(landing(), Delivery::NotAwaited, "the second landing");
        }

        let window = TestWindow::on(brilliant());
        let provenance = RunProvenance::capture(&window.state.borrow());
        let older = OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(7)));
        let newer = OPTIMIZE_RUN.with_mut(|slot| slot.hold(JobTicket::for_test(8)));
        let ticket = OPTIMIZE_RUN.with_mut(|slot| slot.take_run(older));
        assert_eq!(
            land(&window.ui, ticket, &provenance),
            Delivery::NotAwaited
        );
        assert!(OPTIMIZE_RUN.with(|slot| slot.awaits(newer)));
    });
}
