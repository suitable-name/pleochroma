//! Walks the visible part of a scroll area with wheel events.

use super::{Target, locate, missing};
use crate::{
    harness_effects::judges::scrolling::{Scrolled, walk_to},
    harness_kit::{HarnessApp, WindowView, pump},
    harness_routes::control::Control,
};
use slint::{LogicalPosition, Window, platform::WindowEvent};
use uiprobe::{
    ElementHandle,
    targeting::{Spot, scroll_into_view_plan},
};

/// Scrolls a component until the wanted control is visible.
///
/// # Errors
///
/// The window, the scroll area or the control could not be reached.
pub fn scroll_to(app: &HarnessApp, component: &str, control: Control<'_>) -> Result<(), String> {
    let target = Target::new(app, control.window())?;
    let mut list = ScrollTarget { app, target, component, control, failure: None };
    if walk_to(&mut list) {
        Ok(())
    } else {
        Err(list.failure.unwrap_or_else(|| missing(control)))
    }
}

/// Turns the wheel over a component on the main window.
///
/// # Errors
///
/// The main window or component is not shown.
pub fn wheel_in(app: &HarnessApp, component: &str, delta: f32) -> Result<(), String> {
    turn(app, &Target::new(app, None)?, component, delta)
}

fn turn(app: &HarnessApp, target: &Target, component: &str, delta: f32) -> Result<(), String> {
    let root = target.view.root.query_descendants().match_inherits(component).find_first()
        .ok_or_else(|| format!("the component {component:?} is not shown"))?;
    let scroll = root.query_descendants().match_inherits("ScrollView").find_first().unwrap_or(root);
    let origin = scroll.absolute_position();
    let size = scroll.size();
    if size.width <= 0.0 || size.height <= 0.0 {
        return Err(format!("the component {component:?} has no visible scroll area"));
    }
    // Use the right edge so a slider or combo box in the content cannot capture the wheel.
    let position = LogicalPosition::new(
        origin.x + size.width - 5.0_f32.min(size.width / 2.0),
        origin.y + size.height / 2.0,
    );
    let window = target.window(app);
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerScrolled { position, delta_x: 0.0, delta_y: delta });
    pump(60);
    Ok(())
}

/// Reveals the field itself, following the scroll viewports that actually clip it.
pub(super) fn field_point(
    view: &WindowView,
    window: &Window,
    field: &dyn Fn() -> Result<ElementHandle, String>,
) -> Result<(ElementHandle, (f32, f32)), String> {
    for _ in 0..24 {
        let handle = field()?;
        let spot = view.spot(&handle);
        if let Some(at) = spot.click_point() {
            let at = translate_popup(window, &handle, spot.center(), at);
            if (0.0..view.size.0).contains(&at.0) && (0.0..view.size.1).contains(&at.1) {
                return Ok((handle, at));
            }
        }
        let (position, delta_y) = field_wheel(window, spot)
            .ok_or("no visible enclosing scroll area can reveal it")?;
        window.dispatch_event(WindowEvent::PointerMoved { position });
        window.dispatch_event(WindowEvent::PointerScrolled {
            position,
            delta_x: 0.0,
            delta_y,
        });
        pump(60);
    }
    Err("it stayed clipped after scrolling its enclosing viewports".to_owned())
}

/// If the innermost viewport is hidden, reveal that viewport from its outer one first.
fn field_wheel(window: &Window, mut target: Spot) -> Option<(LogicalPosition, f32)> {
    while let Some((holder, delta)) = scroll_into_view_plan(&target) {
        if let (Some(visible), Some(handle)) = (holder.visible_rect(), holder.handle.as_ref()) {
            let edge = (visible.right() - 6.0_f32.min(visible.w / 2.0), visible.center().1);
            let (x, y) = translate_popup(window, handle, holder.center(), edge);
            return Some((LogicalPosition::new(x, y), delta.clamp(-120.0, 120.0)));
        }
        target = holder;
    }
    None
}

fn translate_popup(
    window: &Window,
    handle: &ElementHandle,
    center: (f32, f32),
    at: (f32, f32),
) -> (f32, f32) {
    let kind = handle.type_name().unwrap_or_default();
    let id = handle.id().unwrap_or_default();
    let (dx, dy) = crate::harness_support::popups::popup_offset(window, &kind, &id, center);
    (at.0 + dx, at.1 + dy)
}

struct ScrollTarget<'a> {
    app: &'a HarnessApp,
    target: Target,
    component: &'a str,
    control: Control<'a>,
    failure: Option<String>,
}

impl Scrolled for ScrollTarget<'_> {
    fn shows(&self) -> bool {
        locate(self.app, self.control).is_ok()
    }

    fn turn(&mut self, delta: f32) -> bool {
        match turn(self.app, &self.target, self.component, delta) {
            Ok(()) => true,
            Err(error) => {
                self.failure = Some(error);
                false
            }
        }
    }
}
