//! Scenario: the header popups (filters, editor log, value-slider menu).

use super::sweep_shared::tier;
use crate::{
    scenarios::{design_helpers::raise_inspector, editor::{reach_tier_row, show_edit_tab, solved_template}},
    support::{Control, Ctx, WindowView, app::pump, driving, effects::Credit},
};
use pleochroma_cut::{EditorModel, MainWindow, TierDraft, harness_routes};
use slint::{ComponentHandle, Model};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The keys of the interactive controls currently in `view`.
fn control_keys(view: &WindowView) -> Vec<String> {
    view.controls().iter().map(Control::key).collect()
}

/// One user action on a popup.
enum Action {
    /// Press the enabled button whose label starts with this.
    Click(&'static str),
    /// Press Esc.
    Escape,
    /// Activate the loaded pavilion angle's Typical Values button.
    ValueMenu,
}

/// Performs `action`. A press gives the credit that owes the check of its effect.
fn perform(ctx: &mut Ctx<'_>, action: &Action) -> Result<Option<Credit>, String> {
    match action {
        Action::Click(label) => driving::press(
            ctx.app,
            harness_routes::control::Control::starting(label).role(AccessibleRole::Button),
        )
        .map(Some),
        Action::Escape => {
            ctx.press("Escape");
            Ok(None)
        }
        Action::ValueMenu => {
            let typical = harness_routes::control::Control::named("Typical Values")
                .inside_component("TierAngleRows");
            driving::scroll_to(ctx.app, "EditorInspector", typical)?;
            driving::press(ctx.app, typical).map(Some)
        }
    }
}

/// `Role|id` of a control that has an element id: the same control under a new label (a status
/// line, an elapsed-time chip) keeps it.
fn control_slot(control: &Control) -> Option<String> {
    (!control.id.is_empty()).then(|| format!("{:?}|{}", control.role, control.id))
}

/// Opens a popup with `open` (a missing opener is a finding), expects it to add controls to the
/// window's tree, and closes it with `close`; the new controls must be gone afterwards. A control
/// that was already on screen and only changed its label meanwhile (the status strip's message
/// while a solve finishes) is not one of the popup's.
fn popup_cycle(ctx: &mut Ctx<'_>, name: &str, open: &Action, close: &Action) {
    let before_view = ctx.app.main_view().controls();
    let before: Vec<String> = before_view.iter().map(Control::key).collect();
    let before_slots: Vec<String> = before_view.iter().filter_map(control_slot).collect();
    let opener = match perform(ctx, open) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "popup-opener", format!("{name}: {why}"));
            return;
        }
    };
    pump(300);
    let inside: Vec<String> = ctx
        .app
        .main_view()
        .controls()
        .iter()
        .filter(|c| {
            !before.contains(&c.key())
                && control_slot(c).is_none_or(|slot| !before_slots.contains(&slot))
        })
        .map(Control::key)
        .collect();
    ctx.expect(
        !inside.is_empty(),
        "popup-opens",
        format!("{name}: opening it added no interactive control to the window"),
    );
    if let Some(credit) = opener {
        credit.judge(!inside.is_empty());
    }
    let closer = match perform(ctx, close) {
        Ok(credit) => credit,
        Err(why) => {
            ctx.expect(false, "popup-close-route", format!("{name}: {why}"));
            return;
        }
    };
    pump(300);
    let after = control_keys(&ctx.app.main_view());
    let left: Vec<&String> = inside.iter().filter(|key| after.contains(key)).collect();
    ctx.expect(
        left.is_empty(),
        "popup-closes",
        format!(
            "{name}: {} control(s) of the popup are still there after closing it",
            left.len()
        ),
    );
    if let Some(credit) = closer {
        credit.judge(left.is_empty());
    }
    ctx.check_health(&format!("popup {name}"));
}

/// `FilterPanel`, `EditorLogPopup` and the value-slider menu: each opens by its
/// button, exposes controls and closes (Esc or its close button).
pub(super) fn popups_open_and_close(ctx: &mut Ctx<'_>) {
    // The new design's first solve relabels the status strip and adds and drops activity chips;
    // the popups are compared against a still window after it.
    let Some(ui) = solved_template(ctx) else {
        return;
    };
    pump(200);
    let esc = Action::Escape;
    popup_cycle(ctx, "FilterPanel", &Action::Click("Filters"), &esc);
    popup_cycle(
        ctx,
        "EditorLogPopup",
        &Action::Click("Details"),
        &Action::Click("Close Details"),
    );
    if let Err(why) = show_movable_angle(ctx, &ui) {
        ctx.expect(false, "popup-opener", why);
        return;
    }
    popup_cycle(ctx, "value-slider menu", &Action::ValueMenu, &esc);
}

fn show_movable_angle(ctx: &Ctx<'_>, ui: &MainWindow) -> Result<(), String> {
    show_edit_tab(ctx.app);
    raise_inspector(ctx.app);
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_tab(0);
    let (index, _) = tier("Pavilion Main").ok_or("the template has no Pavilion Main")?;
    let identity = editor.get_tier_form_identities().row_data(index)
        .filter(|identity| !identity.is_empty()).ok_or("the Pavilion Main has no tier identity")?;
    let row = reach_tier_row(ctx.app, index)?;
    let credit = Credit::pressed(&ctx.app.main_view().root, &row);
    row.invoke_accessible_default_action();
    let draft = ui.global::<TierDraft>();
    let selected = i32::try_from(index).map_err(|why| why.to_string())?;
    let loaded = crate::support::reach("the movable Pavilion Main loads in the Tier form", Duration::from_secs(5), || {
        editor.get_selected_tier_index() == selected && draft.get_loaded_tier_identity() == identity
    });
    credit.judge(loaded.is_ok());
    loaded
}
