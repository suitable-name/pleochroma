//! The gear segments of the wired Design sheet around a cancelled pick.

use pleochroma_cut::{EditorModel, MainWindow, harness_routes::control::Control};
use slint::{ComponentHandle, SharedString};
use uiprobe::AccessibleRole;

use super::{close_design_sheet, open_design_sheet, pick_radio, press_for};
use crate::support::{Ctx, app::pump};

/// The labels of the gear segments that are checked in the open sheet.
fn checked_gears(ctx: &Ctx<'_>) -> Vec<&'static str> {
    ["64", "72", "77", "80", "96", "120"]
        .into_iter()
        .filter(|label| {
            ctx.app.main_view().by_label(label).into_iter().any(|e| {
                e.accessible_role() == Some(AccessibleRole::RadioButton)
                    && e.accessible_checked() == Some(true)
            })
        })
        .collect()
}

/// Picks another gear and cancels its dialog: the model and the picked segment keep the
/// design's gear at every reading.
pub(super) fn a_cancelled_pick_leaves_the_segments(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    let gear = (editor.get_gear_teeth(), editor.get_gear_custom_text());
    if let Err(why) = open_design_sheet(ctx) {
        ctx.expect(false, "design-sheet-opens-again", why);
        return;
    }
    let picked = checked_gears(ctx);
    let other = if gear.0 == 80 { "96" } else { "80" };
    if !ctx.expect(
        pick_radio(ctx, other, 0) && editor.get_gear_remap_open(),
        "gear-pick-asks",
        format!("picking {other} teeth opened no dialog"),
    ) {
        return;
    }
    ctx.expect(
        (editor.get_gear_teeth(), editor.get_gear_custom_text()) == gear,
        "gear-pick-writes-nothing",
        format!(
            "with the dialog open the model reads gear {:?} {:?} (was {gear:?})",
            editor.get_gear_teeth(),
            editor.get_gear_custom_text()
        ),
    );
    let cancel = Control::named("Cancel").inside_component("GearRemapDialog");
    let cancelled = press_for(ctx, cancel, 200, || !editor.get_gear_remap_open());
    ctx.expect(
        cancelled.is_ok() && (editor.get_gear_teeth(), editor.get_gear_custom_text()) == gear,
        "gear-cancel-writes-nothing",
        format!(
            "after Cancel (press {cancelled:?}) the model reads gear {:?} {:?} (was {gear:?})",
            editor.get_gear_teeth(),
            editor.get_gear_custom_text()
        ),
    );
    let reopened = open_design_sheet(ctx);
    let after = checked_gears(ctx);
    ctx.expect(
        reopened.is_ok() && picked.len() == 1 && after == picked,
        "gear-segment-stays",
        format!(
            "the picked segment reads {after:?} after Cancel (was {picked:?}), reopened {reopened:?}"
        ),
    );
    let closed = close_design_sheet(ctx);
    ctx.expect(
        closed.is_ok(),
        "design-sheet-closes-again",
        format!("the Design sheet did not close: {closed:?}"),
    );
    ctx.check_health("cancelled gear pick");
    the_sheet_and_the_dials_show_the_design_gear(ctx, ui);
}

/// Every gear, confirmed, reaches the dial's model, the one-line summary and the picked segment.
fn the_sheet_and_the_dials_show_the_design_gear(ctx: &mut Ctx<'_>, ui: &MainWindow) {
    let editor = ui.global::<EditorModel>();
    for teeth in [96, 80, 77, 72, 64, 120, 100] {
        if editor.get_gear_teeth() != teeth {
            let asked = editor.invoke_gear_apply(SharedString::from(teeth.to_string()));
            ctx.expect(asked, "gear-asked", format!("no dialog for {teeth} teeth"));
            editor.invoke_gear_remap_confirm();
            pump(400);
        }
        // The line reads itself out under the panel's name.
        let summary = format!("Design settings: {teeth} gear");
        let summarised = ctx.app.main_view().elements().into_iter().any(|e| {
            e.accessible_label()
                .is_some_and(|label| label.starts_with(&summary))
        });
        ctx.expect(
            editor.get_gear_teeth() == teeth && summarised,
            "gear-reaches-the-summary",
            format!(
                "{teeth} teeth: the model reads {}, summary found = {summarised}",
                editor.get_gear_teeth()
            ),
        );
        if let Err(why) = open_design_sheet(ctx) {
            ctx.expect(false, "design-sheet-opens-for-gear", why);
            return;
        }
        let label = if teeth == 100 {
            "Other".to_owned()
        } else {
            teeth.to_string()
        };
        // The first "Other" is the gear's; the symmetry has its own.
        let checked = ctx
            .app
            .main_view()
            .by_label(&label)
            .into_iter()
            .find(|e| e.accessible_role() == Some(AccessibleRole::RadioButton))
            .and_then(|e| e.accessible_checked());
        ctx.expect(
            checked == Some(true),
            "gear-segment-picked",
            format!("{teeth} teeth: the segment {label} reads checked = {checked:?}"),
        );
        if let Err(why) = close_design_sheet(ctx) {
            ctx.expect(false, "design-sheet-closes-for-gear", why);
        }
        pump(150);
    }
    ctx.check_health("every gear in the sheet and the dials");
}
