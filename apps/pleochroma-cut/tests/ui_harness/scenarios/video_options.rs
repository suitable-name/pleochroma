//! Drives the real video options in the export and queued-job dialogs.

use crate::support::{Ctx, driving};
use pleochroma_cut::harness_routes::control::Control;

pub(super) fn press(
    ctx: &mut Ctx<'_>,
    dialog: &str,
    control: Control<'_>,
    expected: bool,
    read: impl FnOnce() -> bool,
    linked: impl FnOnce() -> bool,
) -> bool {
    if let Err(why) = driving::scroll_to(ctx.app, dialog, control) {
        return ctx.expect(false, "video-option-visible", why);
    }
    let credit = match driving::pointer_press(ctx.app, control) {
        Ok(credit) => credit,
        Err(why) => return ctx.expect(false, "video-option-pressed", why),
    };
    let actual = read();
    let linked = linked();
    let accepted = actual == expected && linked;
    credit.judge(accepted);
    ctx.expect(
        accepted,
        "video-option-readback",
        format!(
            "{} is {actual}, expected {expected}; dependent state updated: {linked}",
            control.label(),
        ),
    )
}

/// Changes a field through its visible control, then restores its original value.
pub(super) fn round_trip(
    ctx: &mut Ctx<'_>,
    dialog: &str,
    control: Control<'_>,
    read: impl Fn() -> bool,
    linked: impl Fn(bool) -> bool,
) -> bool {
    let before = read();
    let changed = press(ctx, dialog, control, !before, &read, || linked(true));
    let restored = read() != before && press(ctx, dialog, control, before, read, || linked(false));
    changed && restored
}
