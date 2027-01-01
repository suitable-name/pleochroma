//! What there is to keep, and what Keep, Discard and Close do on each surface.

use super::*;
use crate::{CompareModel, EditorModel};
use pleochroma::geometry::meet_solver::MeetConstraint;
use slint::platform::WindowEvent;
use std::cell::Cell;

/// A design with one tier and no scale reference: it cannot solve.
fn unsolvable() -> Design {
    let mut design = Design::fresh(PreformSpec::block(2.0, 1.0, 2.0), 96, 4, 1.62);
    design.tiers.push(ConstraintTier {
        angle_deg: 30.0,
        name: "A".to_owned(),
        indices: vec![0.0, 24.0, 48.0, 72.0],
        constraint: MeetConstraint::MeetExisting,
        imported_meet: None,
        original_notes: None,
        detached: Vec::new(),
    });
    design
}

#[test]
fn only_an_optimize_comparison_has_something_to_keep() {
    on_ui_thread(|| {
        let _bench = bench(proposal(0));
        let guard = keep_target(ResultBasis::of(&EditorSession::fresh()));
        let optimize = CompareOrigin::Optimize;

        show(Surface::Embedded, optimize, guard.clone(), job(1));
        assert_eq!(keep_guard(), Some(guard.clone()));

        let retarget = CompareOrigin::Retarget;
        show(Surface::Embedded, retarget, KeepGuard::ViewOnly, job(1));
        assert_eq!(keep_guard(), None, "view only");

        let mut broken = job(1);
        broken.sides.1 = Some(side_input(unsolvable(), "broken".to_owned()));
        show(Surface::Embedded, optimize, guard.clone(), broken);
        assert_eq!(keep_guard(), None, "a side does not solve");

        replace_live(NewLive {
            surface: Surface::Embedded,
            origin: optimize,
            guard,
            ..new_live()
        });
        assert_eq!(keep_guard(), None, "not built yet");

        release_all();
        assert_eq!(keep_guard(), None, "no session");
        release_all();
    });
}

#[test]
fn keep_and_discard_act_on_the_pane_and_the_window_only_closes() {
    on_ui_thread(|| {
        let (design, outcome) = optimizable();
        let bench = bench(design);
        let applies = Rc::new(Cell::new(0));
        let previews = Rc::new(RefCell::new(Vec::new()));
        let editor = bench.ui.global::<EditorModel>();
        let counted = Rc::clone(&applies);
        editor.on_optimize_apply(move || counted.set(counted.get() + 1));
        let seen = Rc::clone(&previews);
        editor.on_optimize_preview_toggled(move |on| seen.borrow_mut().push(on));

        let basis = ResultBasis::of(&bench.deps.state.borrow().session);
        let guard = KeepGuard::Optimize {
            outcome: Box::new(outcome.clone()),
            basis,
        };
        hold_result(&bench.deps, outcome);
        let open_pane = || {
            show(
                Surface::Embedded,
                CompareOrigin::Optimize,
                guard.clone(),
                job(1),
            );
        };
        let open_window = || {
            let origin = CompareOrigin::Snapshot;
            show(Surface::Window, origin, KeepGuard::ViewOnly, job(2));
        };
        let pane = bench.ui.global::<CompareModel>();
        let popped = bench.window.global::<CompareModel>();

        open_pane();
        open_window();
        pane.invoke_keep();
        assert!(!pane.get_is_open());
        assert_eq!(applies.get(), 1);

        open_pane();
        bench
            .deps
            .state
            .borrow()
            .pending_optimize
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        pane.invoke_keep();
        assert!(pane.get_is_open());
        assert_eq!(applies.get(), 1);
        let toast = bench.ui.get_toast_message();
        assert!(
            toast.starts_with("The change you compared is no longer the pending one"),
            "{toast}"
        );

        pane.invoke_discard();
        assert!(!pane.get_is_open());
        assert_eq!(*previews.borrow(), [false]);

        open_pane();
        popped.invoke_keep();
        popped.invoke_discard();
        popped.invoke_reference_changed(1);
        assert!(popped.get_is_open() && pane.get_is_open());
        assert_eq!((applies.get(), previews.borrow().len()), (1, 1));

        let window_closed = || {
            assert!(!popped.get_is_open());
            assert!(!bench.window.window().is_visible());
            assert!(pane.get_is_open(), "the pane is untouched");
        };
        bench.window.show().expect("the window shows");
        popped.invoke_close();
        window_closed();

        open_window();
        bench.window.show().expect("the window shows");
        bench
            .window
            .window()
            .dispatch_event(WindowEvent::CloseRequested);
        window_closed();
        release_all();
    });
}
