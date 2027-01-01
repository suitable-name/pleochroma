//! Drives controls through accessibility actions or Slint input events.

mod fields;
mod keys;
mod pointer;
mod press;
mod scroll;

pub use fields::{
    field_text, focus_field, top_menu_scope, touch, touch_combo, touch_scoped_fields, type_into,
};
pub use keys::{KEY_SETTLE_MS, stroke, stroke_for, stroke_held, type_text};
pub use pointer::{center, click_at, send_held, send_modifiers, send_pointer};
pub use press::{pointer_press, press};
pub use scroll::{scroll_to, wheel_in};

use super::{HarnessApp, WindowView};
use crate::{
    harness_effects::judges::presses::first_pressable,
    harness_routes::control::Control,
    harness_support::{SecondaryWindow, ShownWindow},
};
use slint::ComponentHandle;
use uiprobe::ElementHandle;

struct Target {
    view: WindowView,
    secondary: Option<ShownWindow>,
}

impl Target {
    fn new(app: &HarnessApp, which: Option<SecondaryWindow>) -> Result<Self, String> {
        if let Some(which) = which {
            let secondary = which.shown_window()
                .ok_or_else(|| format!("the {} window is not shown", which.label()))?;
            Ok(Self { view: secondary.view.clone(), secondary: Some(secondary) })
        } else if app.is_open() {
            Ok(Self { view: app.main_view(), secondary: None })
        } else {
            Err("the main window is not shown".into())
        }
    }

    fn window<'a>(&'a self, app: &'a HarnessApp) -> &'a slint::Window {
        self.secondary.as_ref().map_or_else(|| app.ui().window(), ShownWindow::window)
    }
}

struct Hit {
    target: Target,
    element: ElementHandle,
    at: (f32, f32),
}

fn locate(app: &HarnessApp, control: Control<'_>) -> Result<Hit, String> {
    locate_where(app, control, |_| true)
}

fn locate_where(
    app: &HarnessApp,
    control: Control<'_>,
    include: impl Fn(&ElementHandle) -> bool,
) -> Result<Hit, String> {
    let target = Target::new(app, control.window())?;
    let window = target.window(app);
    let (element, at) = first_pressable(
        control.find_all(&target.view),
        ElementHandle::accessible_enabled,
        include,
        |element| center(window, element, target.view.size),
    )
    .ok_or_else(|| missing(control))?;
    Ok(Hit { target, element, at })
}

fn missing(control: Control<'_>) -> String {
    format!("no visible, enabled control {:?}", control.label())
}
