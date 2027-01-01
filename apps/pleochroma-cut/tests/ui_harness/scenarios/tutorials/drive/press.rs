//! The UI harness' hands: a control of `harness_routes` is found among the visible, enabled
//! elements and pressed with the pointer or typed into with the keyboard. Nothing here writes a
//! property or calls a callback.

use super::ROUTE_SETTLE;
use crate::support::{
    Ctx, app::pump,
    driving::{center, pointer_press, send_held, send_pointer, type_text},
    effects::Credit,
    wait_real,
};
pub(super) use pleochroma_cut::harness_routes::control::Control;
use pleochroma_cut::{
    MainWindow,
    harness_routes::operator::{Found as OnScreen, HeldKey, Operator, Pause},
    harness_support::{SecondaryWindow, ShownWindow},
};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::WindowEvent,
};
use std::{path::PathBuf, time::Duration};
use uiprobe::AccessibleRole;

/// How long a shared route waits for work the app does in the background.
const WORK_TIMEOUT: Duration = Duration::from_secs(30);

/// The Slint window of `secondary`, else the main window.
fn slint_window<'a>(ctx: &'a Ctx<'_>, secondary: Option<&'a ShownWindow>) -> &'a slint::Window {
    secondary.map_or_else(|| ctx.app.ui().window(), ShownWindow::window)
}

/// Presses `control` with the pointer and lets the app react. The credit owes a check of what
/// the press did.
///
/// # Errors
///
/// No visible, enabled control matches.
pub(super) fn press(ctx: &Ctx<'_>, control: Control<'_>) -> Result<Credit, String> {
    pointer_press(ctx.app, control)
}

/// [`press`], waiting for a control that takes a frame or two to appear.
pub(super) fn press_when_shown(ctx: &Ctx<'_>, control: Control<'_>) -> Option<Credit> {
    let mut credit = None;
    let _ = wait_real(ROUTE_SETTLE, || {
        credit = press(ctx, control).ok();
        credit.is_some()
    });
    credit
}

/// The operator the shared routes work with.
pub(in crate::scenarios::tutorials) struct Hands<'c, 'a> {
    ctx: &'c mut Ctx<'a>,
    lesson: String,
    credits: Vec<&'static str>,
    /// The presses made so far; whoever takes them judges them.
    presses: Vec<Credit>,
}

impl<'c, 'a> Hands<'c, 'a> {
    pub(in crate::scenarios::tutorials) fn new(ctx: &'c mut Ctx<'a>, lesson: &str) -> Self {
        Self {
            ctx,
            lesson: lesson.to_owned(),
            credits: Vec::new(),
            presses: Vec::new(),
        }
    }

    /// The presses and the callbacks of the effects seen.
    pub(in crate::scenarios::tutorials) fn take(self) -> (Vec<Credit>, Vec<&'static str>) {
        (self.presses, self.credits)
    }
}

/// An error naming the control that is not there.
fn missing(control: Control<'_>) -> String {
    format!("no visible, enabled control {:?}", control.label())
}

/// The secondary window `which` when it is named and shown; `None` for the main window.
fn shown(which: Option<SecondaryWindow>) -> Result<Option<ShownWindow>, String> {
    which.map_or(Ok(None), |which| {
        which
            .shown_window()
            .map(Some)
            .ok_or_else(|| format!("the {} window is not shown", which.label()))
    })
}

impl Operator for Hands<'_, '_> {
    fn credit(&mut self, callback: &'static str) {
        self.credits.push(callback);
    }

    fn ui(&self) -> MainWindow {
        self.ctx.app.ui().clone_strong()
    }

    fn find(&mut self, control: Control<'_>) -> Vec<OnScreen> {
        let (view, secondary) = match control.window() {
            None => (self.ctx.app.main_view(), None),
            Some(which) => match which.shown_window() {
                Some(shown) => (shown.view.clone(), Some(shown)),
                None => return Vec::new(),
            },
        };
        let window = slint_window(self.ctx, secondary.as_ref());
        control
            .find_all(&view)
            .iter()
            .filter_map(|element| {
                let at = center(window, element, view.size)?;
                let size = element.size();
                Some(OnScreen::of(
                    element,
                    (at.0 - size.width / 2.0, at.1 - size.height / 2.0),
                ))
            })
            .collect()
    }

    fn press(&mut self, control: Control<'_>) -> Result<(), String> {
        let Some(credit) = press_when_shown(self.ctx, control) else {
            return Err(missing(control));
        };
        self.presses.push(credit);
        Ok(())
    }

    fn type_into(&mut self, control: Control<'_>, text: &str) -> Result<(), String> {
        Operator::press(self, control)?;
        let which = control.window();
        self.keys_in(which, "Ctrl+A")?;
        self.keys_in(which, "Backspace")?;
        self.type_text(which, text)
    }

    fn type_text(&mut self, window: Option<SecondaryWindow>, text: &str) -> Result<(), String> {
        let secondary = shown(window)?;
        type_text(slint_window(self.ctx, secondary.as_ref()), text);
        Ok(())
    }

    fn keys_in(&mut self, window: Option<SecondaryWindow>, chord: &str) -> Result<(), String> {
        let secondary = shown(window)?;
        uiprobe::view::press(slint_window(self.ctx, secondary.as_ref()), chord)
            .map_err(|e| format!("press {chord}: {e:?}"))?;
        pump(100);
        Ok(())
    }

    fn click_at(&mut self, window: Option<SecondaryWindow>, at: (f32, f32)) -> Result<(), String> {
        let secondary = shown(window)?;
        let window = slint_window(self.ctx, secondary.as_ref());
        send_pointer(window, at, None);
        send_pointer(window, at, Some(true));
        send_pointer(window, at, Some(false));
        pump(20);
        pump(200);
        Ok(())
    }

    fn pointer_down(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String> {
        let secondary = shown(window)?;
        let window = slint_window(self.ctx, secondary.as_ref());
        send_pointer(window, at, None);
        send_pointer(window, at, Some(true));
        pump(16);
        Ok(())
    }

    fn pointer_move(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String> {
        let secondary = shown(window)?;
        send_pointer(slint_window(self.ctx, secondary.as_ref()), at, None);
        pump(20);
        Ok(())
    }

    fn pointer_up(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
    ) -> Result<(), String> {
        let secondary = shown(window)?;
        send_pointer(slint_window(self.ctx, secondary.as_ref()), at, Some(false));
        pump(50);
        Ok(())
    }

    fn hold(
        &mut self,
        window: Option<SecondaryWindow>,
        key: HeldKey,
        down: bool,
    ) -> Result<(), String> {
        let secondary = shown(window)?;
        send_held(slint_window(self.ctx, secondary.as_ref()), key, down);
        Ok(())
    }

    fn wheel_at(
        &mut self,
        window: Option<SecondaryWindow>,
        at: (f32, f32),
        delta_x: f32,
        delta_y: f32,
    ) -> Result<(), String> {
        let secondary = shown(window)?;
        slint_window(self.ctx, secondary.as_ref()).dispatch_event(WindowEvent::PointerScrolled {
            position: LogicalPosition::new(at.0, at.1),
            delta_x,
            delta_y,
        });
        pump(100);
        Ok(())
    }

    fn detach(&mut self) {}

    fn wait(&mut self, timeout: Duration, condition: &mut dyn FnMut() -> bool) -> bool {
        wait_real(timeout, condition)
    }

    fn timeout(&self) -> Duration {
        WORK_TIMEOUT
    }

    fn attach(&mut self, window: SecondaryWindow) -> Result<(), String> {
        if wait_real(ROUTE_SETTLE, || window.shown_window().is_some()) {
            Ok(())
        } else {
            Err(format!("the {} window did not open", window.label()))
        }
    }

    fn design_place(&mut self) -> Result<(), String> {
        if self.ctx.app.ui().get_active_tab() != 0 {
            Operator::press(self, Control::named("Design").role(AccessibleRole::Tab))?;
        }
        if self.ctx.app.ui().get_active_tab() == 0 {
            Ok(())
        } else {
            Err("the Design place did not show".to_owned())
        }
    }

    fn output_root(&self) -> PathBuf {
        self.ctx.profile.scratch_dir()
    }

    fn lesson(&self) -> String {
        self.lesson.clone()
    }

    fn pause(&mut self, _: Pause) -> Result<(), String> {
        pump(100);
        Ok(())
    }
}
