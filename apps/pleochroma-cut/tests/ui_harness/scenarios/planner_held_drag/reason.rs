//! A Reason is in no picture: typing one draws nothing again.

use super::{picture_settles, planned_with_axis};
use crate::support::Ctx;
use pleochroma_cut::{RoughPlanModel, harness_support};
use slint::ComponentHandle;
use std::time::Duration;

/// The scene on screen as the view report names it, `scene fit #7` say.
fn scene_shown() -> String {
    let report = harness_support::rough_planner_view_report();
    report
        .split(',')
        .next()
        .unwrap_or_default()
        .to_owned()
}

/// Fails when a Reason typed for a stone draws the layout or the thumbnails again.
pub(super) fn a_typed_reason_does_not_redraw_the_layout(ctx: &mut Ctx<'_>) {
    let Some(window) = planned_with_axis(ctx) else {
        return;
    };
    let model = window.global::<RoughPlanModel>();
    if !picture_settles(ctx) {
        return;
    }
    let before = scene_shown();
    model.invoke_stone_action(0, harness_support::stone_menu::REASON, "flaw".into());
    let kept = crate::support::stays("the picture stays", Duration::from_millis(300), || {
        scene_shown() == before && harness_support::rough_planner_view_unsettled().is_none()
    });
    ctx.expect(
        kept.is_ok(),
        "a-reason-draws-nothing",
        format!("{} after {before}", scene_shown()),
    );
}
