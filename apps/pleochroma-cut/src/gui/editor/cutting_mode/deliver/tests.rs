//! What a preparation that ends without a page does to the screen, the gate and the retry.

use super::*;
use crate::gui::{
    background::CancelOnDrop, editor::cutting_mode::test_page, window_local::release_all,
};
use pleochroma_cut_ui_units::on_ui_thread;

/// The ticket and the watch of the page that is open.
fn current() -> (u64, Watch) {
    with_session(|session| {
        (
            session.ticket,
            session.watch.clone().expect("a page is open"),
        )
    })
}

fn failure(sentence: &str, again: Again) -> PrepareFailure {
    PrepareFailure {
        sentence: sentence.to_owned(),
        again,
    }
}

#[test]
fn a_failed_preparation_is_noted_and_told_once() {
    on_ui_thread(|| {
        release_all();
        let (ui, _state) = test_page::open_page(test_page::round());
        let model = ui.global::<CuttingModeModel>();
        let (ticket, watch) = current();
        prepared(
            &ui,
            ticket,
            watch.clone(),
            Ok(Err(failure("x", Again::WhenTheDesignChanges))),
        );
        assert_eq!(model.get_error(), "x");
        assert!(!model.get_busy());
        with_session(|session| {
            assert!(!session.preparing && session.retry.is_none());
            assert!(!session.gate.allows(&watch));
        });
        prepared(
            &ui,
            ticket + 1,
            watch,
            Ok(Err(failure("old", Again::WhenTheDesignChanges))),
        );
        assert_eq!(model.get_error(), "x");

        release_all();
        let (ui, _state) = test_page::open_page(test_page::round());
        let (ticket, watch) = current();
        for again in [true, true, false] {
            with_session(|session| session.retry = None);
            prepared(&ui, ticket, watch.clone(), Ok(Err(failure("x", Again::Later))));
            with_session(|session| {
                assert_eq!(session.gate.allows(&watch), again);
                assert_eq!(session.retry.is_some(), again);
            });
        }
        release_all();
    });
}

#[test]
fn a_lost_preparation_is_told_like_a_failed_one() {
    on_ui_thread(|| {
        for (lost, sentence) in [
            (
                Lost::NotStarted("no threads left".into()),
                "The cutting steps could not be prepared: the worker thread could not be created (no threads left).",
            ),
            (
                Lost::Panicked,
                "The cutting steps could not be prepared: the work stopped because of an internal error.",
            ),
        ] {
            release_all();
            let (ui, _state) = test_page::open_page(test_page::round());
            let model = ui.global::<CuttingModeModel>();
            let (ticket, watch) = current();
            model.set_busy(true);
            with_session(|session| {
                session.preparing = true;
                session.solving = Some(CancelOnDrop::new());
            });
            prepared(&ui, ticket, watch.clone(), Err(lost));
            assert_eq!(model.get_error(), sentence);
            assert!(!model.get_busy());
            with_session(|session| {
                assert!(!session.preparing && session.solving.is_none());
                assert!(session.gate.allows(&watch));
            });
        }

        release_all();
        let (ui, _state) = test_page::open_page(test_page::round());
        let (ticket, watch) = current();
        with_session(|session| session.solving = Some(CancelOnDrop::new()));
        prepared(&ui, ticket + 1, watch, Err(Lost::Panicked));
        assert_eq!(ui.global::<CuttingModeModel>().get_error(), "");
        with_session(|session| assert!(session.solving.is_some()));
        release_all();
    });
}

#[test]
fn marks_that_could_not_be_read_are_told_on_the_page() {
    on_ui_thread(|| {
        let lost = Lost::NotStarted("no threads left".into());
        for old in [false, true] {
            release_all();
            let (ui, state) = test_page::open_page(test_page::round());
            let model = ui.global::<CuttingModeModel>();
            let (ticket, watch) = current();
            model.set_busy(true);
            with_session(|session| {
                session.loading = Some(test_page::loading(&state));
                session.preparing = true;
            });
            marks_unread(&ui, ticket + u64::from(old), &watch, &lost);
            let waiting = with_session(|session| session.loading.is_some() && session.preparing);
            assert_eq!(waiting, old);
            assert_eq!(model.get_busy(), old);
            assert_eq!(
                model.get_error(),
                if old {
                    ""
                } else {
                    "Your cutting progress could not be read: the worker thread could not be created (no threads left)."
                }
            );
            with_session(|session| assert!(session.gate.allows(&watch)));
        }
        release_all();
    });
}
