//! Presses an enabled control and leaves its effect to the scenario to check.

use super::{locate, pointer::click};
use crate::{
    harness_effects::ends::{PressAction, press_action},
    harness_kit::{Ctx, HarnessApp, effects::Credit, pump},
    harness_routes::control::Control,
};
use uiprobe::AccessibleRole;

const PRESS_SETTLE_MS: u64 = 250;

/// Activates a visible, enabled control through its accessibility action.
///
/// # Errors
///
/// The window or control is not available.
pub fn press(app: &HarnessApp, control: Control<'_>) -> Result<Credit, String> {
    let found = locate(app, control)?;
    let element = &found.element;
    let credit = Credit::pressed(&found.target.view.root, element);
    match press_action(element.accessible_role() == Some(AccessibleRole::Combobox)) {
        PressAction::Default => element.invoke_accessible_default_action(),
        PressAction::Expand => element.invoke_accessible_expand_action(),
    }
    pump(PRESS_SETTLE_MS);
    Ok(credit)
}

/// Clicks a visible, enabled control with the pointer, allowing it to take focus.
///
/// # Errors
///
/// The window or control is not available.
pub fn pointer_press(app: &HarnessApp, control: Control<'_>) -> Result<Credit, String> {
    let found = locate(app, control)?;
    let credit = Credit::pressed(&found.target.view.root, &found.element);
    click(found.target.window(app), found.at);
    pump(PRESS_SETTLE_MS);
    Ok(credit)
}

impl Ctx<'_> {
    /// Reports a missing control and runs an alternate path without assigning it coverage.
    pub fn press_or_drive(
        &mut self,
        control: Control<'_>,
        drive: impl FnOnce(&HarnessApp),
    ) -> Option<Credit> {
        match press(self.app, control) {
            Ok(credit) => Some(credit),
            Err(why) => {
                self.expect(false, "control-missing", why);
                drive(self.app);
                pump(PRESS_SETTLE_MS);
                None
            }
        }
    }
}
