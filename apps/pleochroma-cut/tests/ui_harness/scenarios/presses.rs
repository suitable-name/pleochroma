//! One press of a control with a check of its effect.

use crate::support::{self, Ctx};
use pleochroma_cut::{MainWindow, harness_routes::control::Control};

/// Presses `control` and waits until `seen` holds.
///
/// A control that is not there is the finding `control-missing`; then `instead` does what the
/// press would have done, so the rest of the scenario still runs. An effect that does not come is
/// the finding `check`. `true` only when the control was pressed and its effect came.
pub(super) fn press_and_see(
    ctx: &mut Ctx<'_>,
    control: Control<'_>,
    check: &str,
    instead: impl FnOnce(&MainWindow),
    seen: impl FnMut() -> bool,
) -> bool {
    let label = control.label().to_owned();
    let credit = ctx.press_or_drive(control, |app| instead(app.ui()));
    let came = support::reach(
        &format!("the effect of {label:?}"),
        support::waits::WORKER,
        seen,
    );
    let seen = came.is_ok();
    if let Err(why) = came {
        ctx.expect(false, check, why);
    }
    let pressed = credit.is_some();
    if let Some(credit) = credit {
        credit.judge(seen);
    }
    pressed && seen
}
