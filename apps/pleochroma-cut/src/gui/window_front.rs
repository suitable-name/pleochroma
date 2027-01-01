//! Brings a window of the app in front of the others.
//!
//! `show` alone does nothing for a window that is open already, so an action whose result is in
//! another window goes through here: it shows the window, restores it from the taskbar, gives the
//! keyboard a home in it and takes the focus.

use crate::{KeyboardModel, MainWindow};
use slint::{
    ComponentHandle,
    winit_030::{WinitWindowAccessor, winit},
};
use tracing::warn;

#[cfg(test)]
thread_local! {
    /// The windows this thread brought forward, oldest first. Every unit test has a thread of its own.
    static RAISED: std::cell::RefCell<Vec<&'static str>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// The names of the windows this thread brought forward, oldest first.
#[cfg(test)]
pub fn raised_windows() -> Vec<&'static str> {
    RAISED.with(|raised| raised.borrow().clone())
}

/// Shows `window`, restores it from minimized and brings it in front.
///
/// # Errors
///
/// The platform refused to show the window; nothing else was done to it.
pub fn show_in_front<W>(window: &W) -> Result<(), slint::PlatformError>
where
    W: ComponentHandle + 'static,
    for<'a> KeyboardModel<'a>: slint::Global<'a, W>,
{
    #[cfg(any(test, feature = "ui-harness"))]
    {
        let full = std::any::type_name::<W>();
        let name = full.rsplit("::").next().unwrap_or(full);
        if crate::harness_support::take_window_refusal(name) {
            return Err(slint::PlatformError::Other(
                "refused by the UI harness".into(),
            ));
        }
        #[cfg(test)]
        RAISED.with(|raised| raised.borrow_mut().push(name));
    }
    #[cfg(feature = "ui-harness")]
    crate::harness_support::note_raised(std::any::type_name::<W>());
    raise_after(window.show(), || {
        window.window().set_minimized(false);
        super::keyboard_home::shown(window);
        // Without a winit window there is nothing to focus.
        let _ = window.window().with_winit_window(winit::window::Window::focus_window);
    })
}

/// Hides a window that is kept for the next time, as its title bar does.
pub fn hide_kept<W>(window: &W)
where
    W: ComponentHandle + 'static,
    for<'a> KeyboardModel<'a>: slint::Global<'a, W>,
{
    super::keyboard_home::hidden(window);
    if let Err(error) = window.hide() {
        warn!("Could not hide a window: {error}");
    }
}

/// [`show_in_front`] for the main window, which is the working window from now on. The focus
/// event that says so arrives later than the next message on some systems.
pub fn bring_main_forward(ui: &MainWindow) {
    if let Err(error) = show_in_front(ui) {
        warn!("Could not show the main window: {error}");
    }
    super::messages::work_in_main();
}

/// Runs `raise` when the window could be shown, else passes the refusal on.
fn raise_after<E>(shown: Result<(), E>, raise: impl FnOnce()) -> Result<(), E> {
    shown?;
    raise();
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use pleochroma_cut_ui_units::{on_ui_thread, pump};
    use slint::ComponentHandle;

    use super::{bring_main_forward, hide_kept, raise_after, show_in_front};
    use crate::{
        HelpWindow, KeyboardModel, LocateWindow, MainWindow,
        gui::{
            keyboard_home,
            messages::{self, MessageKind, seams},
        },
    };

    #[test]
    fn a_window_comes_forward_and_the_next_message_is_there() {
        on_ui_thread(|| {
            let raised = Cell::new(false);
            assert_eq!(
                raise_after(Err::<(), _>("no display"), || raised.set(true)),
                Err("no display"),
            );
            assert!(!raised.get());
            assert_eq!(raise_after(Ok::<(), &str>(()), || raised.set(true)), Ok(()));
            assert!(raised.get());

            let help = HelpWindow::new().expect("the help window is built");
            keyboard_home::watch(&help);
            assert!(show_in_front(&help).is_ok());
            assert!(show_in_front(&help).is_ok());
            pump(0);
            assert!(help.window().is_visible());
            assert!(help.global::<KeyboardModel>().get_shown());

            let ui = MainWindow::new().expect("the main window is built");
            messages::install(&ui);
            messages::install(&help);
            assert!(ui.show().is_ok());
            assert!(seams::work_in("HelpWindow"));
            bring_main_forward(&ui);
            messages::tell(&ui, "x", MessageKind::Info);
            pump(0);
            assert!(ui.window().is_visible());
            assert_eq!(ui.get_toast_message(), "x");

            assert!(help.hide().is_ok());
            assert!(ui.hide().is_ok());
        });
    }

    #[test]
    fn a_kept_window_is_hidden_and_stops_watching() {
        on_ui_thread(|| {
            let window = LocateWindow::new().expect("the locate window is built");
            keyboard_home::watch(&window);
            let state = || {
                pump(0);
                (
                    window.window().is_visible(),
                    window.global::<KeyboardModel>().get_shown(),
                )
            };
            assert!(show_in_front(&window).is_ok());
            assert_eq!(state(), (true, true));
            for round in 0..2 {
                hide_kept(&window);
                assert_eq!(state(), (false, false), "round {round}");
            }
            assert!(show_in_front(&window).is_ok());
            assert_eq!(state(), (true, true));
            hide_kept(&window);
        });
    }
}
