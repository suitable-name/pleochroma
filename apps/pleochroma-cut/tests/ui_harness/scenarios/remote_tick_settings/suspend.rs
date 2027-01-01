//! Who serves the live view while the coordinator is away, hands over its picture or is
//! removed.

use super::{WAIT, control};
use crate::support::{Ctx, HarnessApp, app::pump, driving};
use pleochroma_cut::{
    MainWindow, ParametersModel, RemoteWorkerModel, SettingsModel, SolidPreviewModel,
    harness_routes::control::Control, harness_support,
};
use slint::ComponentHandle;

/// Waits until the served compute mode shows `index` with a note containing `note` (empty:
/// no note). `force` repeats the handoff, which a late failure of the offline worker ends.
fn expect_served(ctx: &mut Ctx<'_>, index: i32, note: &str, force: Option<bool>) {
    let ui = ctx.app.ui().clone_strong();
    let settings = ui.global::<SettingsModel>();
    ctx.wait_for(
        &format!("served mode {index} with note {note:?}"),
        WAIT,
        || {
            if let Some(on) = force {
                let _ = harness_support::force_final_picture_handoff(on);
                pump(150);
            }
            let shown = settings.get_live_compute_effective_note();
            settings.get_live_compute_effective_index() == index
                && if note.is_empty() {
                    shown.is_empty()
                } else {
                    shown.contains(note)
                }
        },
    );
}

fn compute_summary(app: &HarnessApp) -> String {
    control(app, "Compute")
        .and_then(|card| card.accessible_description())
        .map_or_default(|text| text.to_string())
}

/// Local + Remote picked in the window with a coordinator nobody answers for, then the
/// final-picture handoff, the failure again and the real fallback after the coordinator is
/// removed: the note, the card's words and the segments follow what serves the view.
pub(super) fn check_served_mode(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    ui.set_active_tab(0);
    ui.global::<ParametersModel>().invoke_show_panel(3);
    pump(300);
    if let Some(card) = control(ctx.app, "Compute")
        && card.accessible_expanded() != Some(true)
    {
        card.invoke_accessible_default_action();
        pump(300);
    }
    // The coordinator is only asked for the Path-Traced view.
    ui.global::<SolidPreviewModel>().set_view_mode(1);
    pump(300);
    match driving::press(ctx.app, Control::named("Local + Remote")) {
        Ok(credit) => {
            credit.judge(ui.global::<SettingsModel>().get_live_compute_target_index() == 2);
        }
        Err(why) => {
            ctx.expect(
                false,
                "compute-segment",
                format!("Local + Remote could not be picked: {why}"),
            );
        }
    }
    expect_served(ctx, 0, "cannot be reached", None);
    expect_served(ctx, 1, "the finished picture comes from", Some(true));
    let summary = compute_summary(ctx.app);
    ctx.expect(
        summary == "Remote only",
        "compute-summary",
        format!("handoff: the card says {summary:?}"),
    );
    expect_served(ctx, 0, "cannot be reached", Some(false));
    let summary = compute_summary(ctx.app);
    ctx.expect(
        summary.starts_with("This PC") && !summary.ends_with("+ remote"),
        "compute-summary",
        format!("unreachable again: the card says {summary:?}"),
    );
    ui.global::<RemoteWorkerModel>().invoke_remove_remote();
    expect_served(ctx, 0, "no coordinator is set up", None);
    let summary = compute_summary(ctx.app);
    ctx.expect(
        summary.starts_with("This PC") && !summary.ends_with("+ remote"),
        "compute-summary",
        format!("fallback: the card says {summary:?}"),
    );
    for label in ["Remote Only", "Local + Remote"] {
        let enabled = control(ctx.app, label).and_then(|segment| segment.accessible_enabled());
        ctx.expect(
            enabled == Some(false),
            "compute-segment-without-remote",
            format!("{label}: enabled {enabled:?} without a coordinator"),
        );
    }
}
