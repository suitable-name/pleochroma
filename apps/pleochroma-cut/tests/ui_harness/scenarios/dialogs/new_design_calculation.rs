//! Scenario: a size of New Design's Empty form typed as a calculation is taken and built.

use super::press_last_or_report;
use crate::{
    scenarios::editor::open_new_design_dialog,
    support::{
        Ctx,
        app::{pump, wait_until},
    },
};
use pleochroma_cut::{EditorModel, harness_support};
use slint::ComponentHandle;
use std::time::Duration;

pub(super) fn new_design_accepts_what_its_reader_accepts(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_new_template_index(0);
    if let Err(why) = open_new_design_dialog(ctx.app) {
        ctx.expect(false, "new-design-opens", why);
        return;
    }
    editor.set_new_preform_half_width("3/2".into());
    pump(300);
    let Some(create) = press_last_or_report(ctx, &["Create"], "a-calculated-size-is-taken") else {
        return;
    };
    pump(300);
    if editor.get_unsaved_dialog_open() {
        editor.invoke_unsaved_dialog_discard();
    }
    let half_width = || harness_support::editor_design().map(|design| design.preform.half_width);
    let made = wait_until(Duration::from_secs(15), || {
        !editor.get_new_dialog_open() && half_width() == Some(1.5)
    });
    create.judge(ctx.expect(
        made,
        "a-calculated-size-is-taken",
        format!("half-width {:?}", half_width()),
    ));
}
