use super::{
    super::{
        Admission, WaitEnd,
        worker::tests::{brilliant, edit_a_tier, editor_on, hold, range_low, waiting_keys},
    },
    *,
};
use crate::gui::window_local;
use pleochroma_cut_ui_units::on_ui_thread;
use pleochroma_editor::ri_range::test_ranges;

/// A design that chose the estimate.
fn estimate_design() -> Design {
    let mut design = brilliant();
    design.ri_range_choice = RiRangeChoice::Estimate;
    design
}

/// An ended admission (design cleared, replaced, another epoch) is a
/// final estimate, never "computing", and the preview of it names no wait. The old mapping gave
/// `Computing`, which registered a waiter that was answered at once and pushed again, without end.
#[test]
fn an_ended_admission_is_a_final_estimate() {
    assert_eq!(estimate_of(&Admission::Ended), Estimate::Unavailable);
    assert_eq!(
        estimate_of(&Admission::Wait(WaitFor::Trace)),
        Estimate::Computing
    );
    let text = preview_text(&estimate_design(), 1.54, Estimate::Unavailable);
    assert!(!text.contains("computing"), "{text}");
}

/// The estimate, the words of the preview and the need for a waiter for each admission: only a
/// trace that is due or running is called "computing".
#[test]
fn an_unsolved_design_is_not_called_computing() {
    let range = Arc::new(test_ranges::range(1.5, None, None));
    let cases = [
        (
            Admission::Wait(WaitFor::Trace),
            Estimate::Computing,
            "Pleochroma estimate (computing...)",
            true,
        ),
        (
            Admission::Wait(WaitFor::Solve),
            Estimate::Unsolved,
            "Pleochroma estimate (shown once the design is solved)",
            false,
        ),
        (
            Admission::Ended,
            Estimate::Unavailable,
            "Pleochroma estimate (unavailable)",
            false,
        ),
        (
            Admission::Ready(range),
            Estimate::NoRange,
            "Pleochroma estimate (no range found)",
            false,
        ),
    ];
    for (admission, expected, text, waits) in cases {
        let estimate = estimate_of(&admission);
        assert_eq!(estimate, expected);
        assert_eq!(preview_text(&estimate_design(), 1.54, estimate), text);
        assert_eq!(needs_waiter(RiRangeChoice::Estimate, estimate), waits, "{text}");
    }
    assert!(!needs_waiter(RiRangeChoice::Off, Estimate::Unsolved));
    assert!(!needs_waiter(RiRangeChoice::Off, Estimate::Computing));
}

/// `standing_changed` rewrites the line only for the stored estimate, registers the waiter for a
/// trace, and never touches a missing or borrowed editor.
#[test]
fn the_preview_follows_the_standing_of_the_open_design() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let field = ui.global::<RiFieldModel>();
        field.set_preview("kept".into());
        standing_changed(&ui);
        assert_eq!(field.get_preview(), "kept", "no editor");

        let state = Rc::new(RefCell::new(editor_on(brilliant())));
        setup(&ui, &state, &Arc::new(Mutex::new(RenderContext::default())));
        hold(&state.borrow(), None);
        field.set_preview("kept".into());
        standing_changed(&ui);
        assert_eq!(field.get_preview(), "kept", "not the estimate");

        assert!(apply_choice(
            &mut state.borrow_mut(),
            RiRangeChoice::Estimate
        ));
        standing_changed(&ui);
        assert_eq!(
            field.get_preview(),
            "Pleochroma estimate (computing...)"
        );
        assert_eq!(waiting_keys(), [DesignKey::of(&state.borrow())]);

        edit_a_tier(&mut state.borrow_mut());
        standing_changed(&ui);
        assert_eq!(
            field.get_preview(),
            "Pleochroma estimate (shown once the design is solved)"
        );
        assert_eq!(waiting_keys().len(), 1);

        field.set_preview("kept".into());
        let guard = state.borrow_mut();
        standing_changed(&ui);
        drop(guard);
        assert_eq!(field.get_preview(), "kept", "a borrowed editor");
    });
}

/// An Ended answer registers no new waiter, and neither does a failed
/// trace: only a computing estimate of the Estimate choice waits.
#[test]
fn an_ended_answer_registers_no_new_waiter() {
    for end in [WaitEnd::Superseded, WaitEnd::Failed, WaitEnd::Unsolved] {
        let estimate = estimate_after(&Settled::Ended(end));
        assert_eq!(estimate, Estimate::Unavailable, "{end:?}");
        assert!(!needs_waiter(RiRangeChoice::Estimate, estimate), "{end:?}");
    }
    assert!(needs_waiter(RiRangeChoice::Estimate, Estimate::Computing));
    assert!(!needs_waiter(RiRangeChoice::Off, Estimate::Computing));
}

/// Whatever the range worker answers (a failed trace, a replaced
/// document), the field's single waiter slot is free again, so the Design Settings preview never
/// stays on "(computing...)" with a waiter that will not be answered.
#[test]
fn an_ended_wait_frees_the_fields_waiter_slot() {
    let waiting = || FIELD.with(|field| field.waiting);
    for end in [WaitEnd::Superseded, WaitEnd::Failed, WaitEnd::Unsolved] {
        FIELD.with_mut(|field| field.waiting = true);
        let state = state_after_settled(&Settled::Ended(end));
        assert!(!waiting(), "an ended wait ({end:?}) must free the slot");
        assert!(state.is_none(), "no editor is registered in this test");
    }

    let editor = Rc::new(RefCell::new(EditorState::fresh()));
    FIELD.with_mut(|field| {
        field.editor = Rc::downgrade(&editor);
        field.waiting = true;
    });
    let found = state_after_settled(&Settled::Ready(range_low(1.6)));
    assert!(!waiting(), "a landed range frees the slot");
    assert!(found.is_some_and(|found| Rc::ptr_eq(&found, &editor)));
    window_local::release_all();
}

/// The waiter flag and the editor handle go with the window, so the next window registers its
/// own waiter.
#[test]
fn a_new_window_starts_with_no_waiter_and_no_stamp() {
    let state = Rc::new(RefCell::new(EditorState::fresh()));
    FIELD.with_mut(|field| {
        field.editor = Rc::downgrade(&state);
        field.waiting = true;
    });
    let named = |names: Vec<&str>| names.iter().filter(|name| name.ends_with(" FIELD")).count();
    assert_eq!(named(window_local::registered()), 1);
    assert_eq!(named(window_local::held()), 0, "the row keeps nothing alive");

    window_local::release_all();
    FIELD.peek(|field| {
        assert!(!field.waiting);
        assert!(field.editor.upgrade().is_none());
    });
}

/// One waiter is registered at a time, and an answer that comes inside the call finds the row
/// not borrowed.
#[test]
fn one_waiter_is_registered_at_a_time() {
    on_ui_thread(|| {
        let ui = MainWindow::new().expect("the window is built");
        let st = editor_on(brilliant());
        let key = DesignKey::of(&st);
        hold(&st, None);
        refresh_when_traced(&ui, key.clone());
        refresh_when_traced(&ui, key.clone());
        assert_eq!(waiting_keys().len(), 1);

        hold(&st, Some(1.6));
        FIELD.with_mut(|field| field.waiting = false);
        refresh_when_traced(&ui, key);
        assert!(!FIELD.with(|field| field.waiting), "answered inside the call");
        window_local::release_all();
    });
}
