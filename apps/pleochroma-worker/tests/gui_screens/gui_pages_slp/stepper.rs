//! Window checks of the number stepper: its grid, typed numbers, the hold-to-repeat behaviour
//! (on Settings), the switched-off stepper of Render computers and typing on Help another
//! coordinator.

use super::support::{Ints, press, settings_page, type_text};
use crate::{
    click_label,
    gui_parts::{expect, labelled, window},
};
use pleochroma_worker::gui::app::{
    AppWindow, RenderState, SettingsState, StepperTiming, WorkerModeState,
};
use slint::{
    ComponentHandle,
    platform::{Key, PointerEventButton, WindowEvent},
};
use std::{cell::RefCell, rc::Rc};
use uiprobe::prelude::*;

/// The numbers a page sent, in order.
type Sent = Rc<RefCell<Vec<i32>>>;

/// Render computers with 4 render threads of 16, and what its stepper sends.
fn render_threads(enabled: bool) -> Result<(AppWindow, Sent), Finding> {
    let window = window(2)?;
    let state = window.global::<RenderState>();
    state.set_loaded(true);
    state.set_max_threads(16);
    state.set_own_threads(4);
    state.set_can_change(enabled);
    let sent = Sent::default();
    state.on_set_threads({
        let sent = Rc::clone(&sent);
        move |threads| sent.borrow_mut().push(threads)
    });
    pump(200);
    Ok((window, sent))
}

/// True when Space reaches the stepper after some number of Tab presses (each number in a
/// fresh window, so a Space on another control does not move the walk).
fn keyboard_reaches_the_threads(enabled: bool) -> Result<bool, Finding> {
    for tabs in 1..=40 {
        let (window, sent) = render_threads(enabled)?;
        for _ in 0..tabs {
            press(&window, Key::Tab);
        }
        type_text(&window, " ");
        if !sent.borrow().is_empty() {
            return Ok(true);
        }
    }
    Ok(false)
}

/// A switched-off stepper sends nothing: not for a click, not for the accessible action, not
/// for typing and not for the keyboard. The same stepper switched on does.
pub(super) fn disabled_stepper_sends_nothing() -> Result<(), Finding> {
    let (off, sent) = render_threads(false)?;
    click_label(&off, "Increase Render threads")?;
    click_label(&off, "Decrease Render threads")?;
    for button in labelled(&off, "Increase Render threads") {
        button.invoke_accessible_default_action();
    }
    pump(200);
    expect(
        sent.borrow().is_empty(),
        "a switched-off stepper stepped on a click",
    )?;
    click_label(&off, "Render threads: 4")?;
    expect(
        labelled(&off, "Render threads, type a number").is_empty(),
        "a switched-off stepper opened its field",
    )?;
    type_text(&off, "8");
    press(&off, Key::Return);
    expect(
        sent.borrow().is_empty(),
        "a switched-off stepper took a typed number",
    )?;
    expect(
        !keyboard_reaches_the_threads(false)?,
        "a switched-off stepper takes the keyboard focus",
    )?;

    expect(
        keyboard_reaches_the_threads(true)?,
        "the keyboard does not reach a switched-on stepper",
    )?;
    let (on, sent) = render_threads(true)?;
    click_label(&on, "Increase Render threads")?;
    expect(
        sent.borrow().as_slice() == [5],
        "a switched-on stepper does not step on a click",
    )
}

/// A button held while the stepper is switched off lets go, also when it is switched on again.
pub(super) fn switching_off_releases_a_held_button() -> Result<(), Finding> {
    let (window, sent) = render_threads(true)?;
    let (period, delay) = hold_timing(&window);
    let button = hold(&window, "Increase Render threads")?;
    expect(sent.borrow().len() == 1, "the press did not step at once")?;
    let state = window.global::<RenderState>();
    state.set_can_change(false);
    pump(1);
    advance((delay + 3) * period);
    state.set_can_change(true);
    pump(1);
    advance((delay + 3) * period);
    release(&window, button);
    expect(
        sent.borrow().len() == 1,
        "the button stayed held after the stepper was switched off",
    )
}

/// A number typed on Help another coordinator is sent for the slots and the render threads,
/// clamped to 1 to 16 slots and 0 to the thread count.
pub(super) fn typing_on_the_help_page() -> Result<(), Finding> {
    let window = window(7)?;
    let state = window.global::<WorkerModeState>();
    state.set_loaded(true);
    state.set_mode(0);
    state.set_max_threads(16);
    state.set_slots(2);
    state.set_threads(0);
    let slots = Sent::default();
    let threads = Sent::default();
    state.on_set_slots({
        let slots = Rc::clone(&slots);
        move |value| slots.borrow_mut().push(value)
    });
    state.on_set_threads({
        let threads = Rc::clone(&threads);
        move |value| threads.borrow_mut().push(value)
    });
    pump(200);
    for (field, typed, sent, expected) in [
        ("Slots: 2", "6", &slots, 6),
        ("Slots: 2", "40", &slots, 16),
        ("Slots: 2", "0", &slots, 1),
        ("Render threads: automatic", "3", &threads, 3),
        ("Render threads: automatic", "99", &threads, 16),
    ] {
        click_label(&window, field)?;
        type_text(&window, typed);
        press(&window, Key::Return);
        expect(
            sent.borrow().last() == Some(&expected),
            &format!("{typed} typed into {field} did not send {expected}"),
        )?;
    }
    Ok(())
}

/// From a bound the stepper goes to the next multiple of its step, so the default can
/// be reached again; it never lands off the grid (1, 9, 17).
pub(super) fn stepper_grid() -> Result<(), Finding> {
    let (window, ints, _) = settings_page(1)?;
    let state = window.global::<SettingsState>();
    let last = || ints.borrow().last().cloned();
    state.set_max_connections(8);
    pump(100);
    click_label(&window, "Decrease Connections")?;
    expect(
        last() == Some(("max_connections".to_owned(), 1)),
        "stepping down from 8 did not stop at the bound 1",
    )?;
    state.set_max_connections(1);
    pump(100);
    click_label(&window, "Increase Connections")?;
    expect(
        last() == Some(("max_connections".to_owned(), 8)),
        "stepping up from the bound left the grid of 8",
    )?;
    state.set_max_connections(64);
    pump(100);
    click_label(&window, "Decrease Connections")?;
    expect(
        last() == Some(("max_connections".to_owned(), 56)),
        "stepping down from 64 did not go to 56",
    )
}

/// A number typed into the stepper is taken on Enter, clamped to its bounds (1 to 1024).
pub(super) fn stepper_typed_number() -> Result<(), Finding> {
    let (window, ints, _) = settings_page(1)?;
    let state = window.global::<SettingsState>();
    state.set_max_connections(8);
    pump(100);
    let last = || ints.borrow().last().cloned();
    click_label(&window, "Connections: 8")?;
    type_text(&window, "300");
    press(&window, Key::Return);
    expect(
        last() == Some(("max_connections".to_owned(), 300)),
        "a typed number was not taken as typed",
    )?;
    click_label(&window, "Connections: 8")?;
    type_text(&window, "5000");
    press(&window, Key::Return);
    expect(
        last() == Some(("max_connections".to_owned(), 1024)),
        "a number above the bound was not clamped to it",
    )?;
    click_label(&window, "Connections: 8")?;
    type_text(&window, "0");
    press(&window, Key::Return);
    expect(
        last() == Some(("max_connections".to_owned(), 1)),
        "a number below the bound was not clamped to it",
    )
}

/// One click steps once; a button held down keeps stepping, each step from the one
/// before it (the page has not answered yet), and stops when it is let go.
pub(super) fn stepper_hold_repeats() -> Result<(), Finding> {
    let (window, ints, _) = settings_page(1)?;
    let state = window.global::<SettingsState>();
    state.set_max_connections(1);
    pump(100);
    click_label(&window, "Increase Connections")?;
    expect(
        ints.borrow().len() == 1,
        "one click did not step exactly once",
    )?;
    ints.borrow_mut().clear();
    // The page has not answered, so each repeat continues from the one before it.
    let values = |ints: &Ints| ints.borrow().iter().map(|(_, v)| *v).collect::<Vec<_>>();
    let (period, delay) = hold_timing(&window);
    expect(
        period > 0 && delay > 0,
        "the stepper's timing global reads as zero",
    )?;
    let button = hold(&window, "Increase Connections")?;
    expect(values(&ints) == [8], "the press did not step at once")?;
    // Mock time: just short of the delay nothing was repeated, just past it one step was.
    advance(delay * period - 1);
    expect(
        values(&ints) == [8],
        "the stepper repeated before its delay ran out",
    )?;
    advance(10);
    expect(
        values(&ints) == [8, 16],
        "the stepper did not repeat when its delay ran out",
    )?;
    advance(3 * period);
    expect(
        values(&ints) == [8, 16, 24, 32, 40],
        "the stepper did not repeat once per period",
    )?;
    release(&window, button);
    advance(5 * period);
    expect(
        values(&ints).len() == 5,
        "the stepper kept stepping after the button was let go",
    )
}

/// Holding at a bound stops at the bound and never passes it, up and down.
pub(super) fn stepper_hold_stops_at_the_bounds() -> Result<(), Finding> {
    let (window, ints, _) = settings_page(1)?;
    let state = window.global::<SettingsState>();
    let values = |ints: &Ints| ints.borrow().iter().map(|(_, v)| *v).collect::<Vec<_>>();
    // 1017 is one step under the upper bound 1024.
    let (period, delay) = hold_timing(&window);
    state.set_max_connections(1017);
    pump(100);
    let button = hold(&window, "Increase Connections")?;
    advance((delay + 10) * period);
    release(&window, button);
    expect(
        values(&ints) == [1024],
        "holding at the upper bound stepped past it or more than once",
    )?;
    ints.borrow_mut().clear();
    // 17 steps down to 16, 8 and the lower bound 1.
    state.set_max_connections(17);
    pump(100);
    let button = hold(&window, "Decrease Connections")?;
    advance((delay + 10) * period);
    release(&window, button);
    expect(
        values(&ints) == [16, 8, 1],
        "holding down did not stop at the lower bound",
    )
}

/// The period (ms) and the number of periods the number stepper waits before it repeats, read
/// from the `StepperTiming` global that `Stepper` itself runs on, so the checks cannot drift from
/// the stepper.
fn hold_timing(window: &AppWindow) -> (u64, u64) {
    let timing = window.global::<StepperTiming>();
    (
        u64::try_from(timing.get_period_ms()).unwrap_or(0),
        u64::try_from(timing.get_delay_ticks()).unwrap_or(0),
    )
}

/// Moves mock time on by `ms` in steps of one millisecond, so every timer that falls due in
/// between fires on its own (`pump` advances the testing backend's clock by exactly its argument).
fn advance(ms: u64) {
    for _ in 0..ms {
        pump(1);
    }
}

/// Presses the left button on the control with `label` and keeps it down; the position is
/// returned for `release`.
fn hold(window: &AppWindow, label: &str) -> Result<slint::LogicalPosition, Finding> {
    let found = labelled(window, label);
    let Some(button) = found.first() else {
        return Err(Finding::simple(
            "pages",
            format!("the window has no control named {label}"),
        ));
    };
    let at = button.absolute_position();
    let size = button.size();
    let position = slint::LogicalPosition::new(at.x + size.width / 2.0, at.y + size.height / 2.0);
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    window.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    pump(0);
    Ok(position)
}

/// Lets go of the button `hold` pressed.
fn release(window: &AppWindow, position: slint::LogicalPosition) {
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
    pump(0);
}
