//! Checks of the hands and helpers the coverage states are built from.

use crate::{
    scenarios::{
        coverage::{common::library_view, setups::wait_click_open},
        editor::{Card, show_edit_tab, template_design},
    },
    support::{
        Ctx,
        app::{DEFAULT_SIZE, pump},
        driving,
        fixtures::template_designs,
        relaunch_on_designs,
    },
};
use pleochroma_cut::{
    EditorModel, LibraryModel, PreferencesModel, TiltModel, ViewportModel,
    harness_routes::control::Control, harness_support,
};
use slint::{ComponentHandle, Model};
use uiprobe::AccessibleRole;

const CHECK: &str = "harness-infra";

/// A template design in the editor with its Tiers tab shown; a failure is a finding.
fn template_shown(ctx: &mut Ctx<'_>) -> bool {
    if !ctx.relaunch_seeded("before the disabled control check", |_| Ok(())) {
        return false;
    }
    show_edit_tab(ctx.app);
    template_design(ctx, Card::First)
}

/// Neither hand presses a copy button while the tilt curve is not ready.
pub(super) fn a_greyed_out_control_is_not_pressed_and_not_counted(ctx: &mut Ctx<'_>) {
    const LABEL: &str = "Copy Measured Tilt Data";
    if !template_shown(ctx) {
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let tilt = ui.global::<TiltModel>();
    tilt.set_dialog_open(true);
    tilt.set_extra_axes_loading(true);
    pump(400);
    drop(harness_support::take_clipboard_writes());
    let refused = match driving::press(ctx.app, Control::named(LABEL)) {
        Ok(credit) => {
            credit.failed();
            "it was pressed".to_owned()
        }
        Err(why) => why,
    };
    ctx.expect(
        refused.contains("no visible, enabled control \"Copy Measured Tilt Data\""),
        CHECK,
        format!("press on a greyed-out button: {refused}"),
    );
    let clicked = driving::pointer_press(ctx.app, Control::named(LABEL)).is_ok_and(|credit| {
        credit.failed();
        true
    });
    let written = harness_support::take_clipboard_writes();
    ctx.expect(
        !clicked && written.is_empty(),
        CHECK,
        format!("click on a greyed-out button: {clicked}, {} copies", written.len()),
    );
    tilt.set_extra_axes_loading(false);
    tilt.set_dialog_open(false);
    pump(200);
}

/// The text the tool angle field shows.
fn tool_angle_text(ctx: &Ctx<'_>, label: &str) -> Option<String> {
    ctx.app
        .main_view()
        .by_label(label)
        .into_iter()
        .find_map(|element| element.accessible_value())
        .map(|value| value.to_string())
}

/// Typing into a disabled field is an error and leaves its text alone: a cylinder tool has no
/// included angle.
pub(super) fn a_field_that_is_greyed_out_takes_no_text(ctx: &mut Ctx<'_>) {
    const LABEL: &str = "Tool Angle, Included Angle in Degrees";
    if !template_shown(ctx) {
        return;
    }
    ctx.app.set_size(1400, 2600);
    let ui = ctx.app.ui().clone_strong();
    let editor = ui.global::<EditorModel>();
    editor.set_inspector_tab(0);
    editor.set_inspector_height(2400.0);
    editor.invoke_add_concave_tier();
    pump(300);
    let before = tool_angle_text(ctx, LABEL);
    ctx.expect(
        before.is_some(),
        CHECK,
        "the concave form shows no tool angle field",
    );
    let field = Control::named(LABEL).role(AccessibleRole::TextInput);
    let refused = !driving::type_into(ctx.app, field, "60").is_ok_and(|credit| {
        credit.failed();
        true
    });
    let after = tool_angle_text(ctx, LABEL);
    ctx.expect(
        refused && after == before,
        CHECK,
        format!("typing into a disabled field: refused {refused}, {before:?} then {after:?}"),
    );
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    pump(200);
}

/// The wheel walk of the real Preferences list reaches a row in its middle, and says so when
/// there is none.
pub(super) fn a_row_in_the_middle_of_a_long_list_is_reached(ctx: &mut Ctx<'_>) {
    if !ctx.relaunch_seeded("before the Preferences wheel check", |_| Ok(())) {
        return;
    }
    ctx.app.set_size(1200, 720);
    let ui = ctx.app.ui().clone_strong();
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_dialog_open(true);
    pump(300);
    let row = Control::named("Larger Handles")
        .role(AccessibleRole::Checkbox)
        .inside_component("PreferencesDialog");
    let visible = || {
        let view = ctx.app.main_view();
        let scroll = view
            .root
            .query_descendants()
            .match_id("PreferencesDialog::pref-scroll")
            .find_first();
        scroll.is_some_and(|scroll| {
            let at = scroll.absolute_position();
            let size = scroll.size();
            row.find_all(&view).iter().any(|element| {
                driving::center(ui.window(), element, view.size).is_some_and(|(x, y)| {
                    (at.x..at.x + size.width).contains(&x)
                        && (at.y..at.y + size.height).contains(&y)
                })
            })
        })
    };
    let before = visible();
    let found = driving::scroll_to(ctx.app, "PreferencesDialog", row);
    let after = visible();
    ctx.expect(
        !before && found.is_ok() && after,
        CHECK,
        format!("the walk to Larger Handles: {found:?}, visible before {before}, after {after}"),
    );
    let missing = driving::scroll_to(ctx.app, "PreferencesDialog", Control::named("No Such Row"));
    ctx.expect(
        missing
            .as_ref()
            .is_err_and(|why| why.contains("No Such Row")),
        CHECK,
        format!("the walk to a row that is not there: {missing:?}"),
    );
    prefs.set_dialog_open(false);
    ctx.app.set_size(DEFAULT_SIZE.0, DEFAULT_SIZE.1);
    pump(200);
}

/// The click on a library row opens its design, and the next row is then held view-only.
pub(super) fn a_library_row_is_opened_and_then_held(ctx: &mut Ctx<'_>) {
    let designs = template_designs();
    if let Err(why) = relaunch_on_designs(ctx.app, ctx.profile, &ctx.seed, &designs) {
        ctx.expect(false, CHECK, why);
        return;
    }
    let ui = ctx.app.ui().clone_strong();
    let library = ui.global::<LibraryModel>();
    let rows = library.get_diagram_list();
    let (Some(first), Some(second)) = (rows.row_data(0), rows.row_data(1)) else {
        ctx.expect(false, CHECK, "the library does not list two designs");
        return;
    };
    ctx.expect(
        first.title != second.title,
        CHECK,
        "the two rows have one title",
    );
    library.invoke_select_diagram(first.id);
    let opened = wait_click_open(&ui);
    ctx.expect(
        opened.is_ok(),
        CHECK,
        format!("the click on the first row: {opened:?}"),
    );
    let held = library_view(&ui);
    let owner = ui.global::<ViewportModel>().get_view_owner();
    ctx.expect(
        held.is_ok() && owner == 2,
        CHECK,
        format!("the second row: {held:?}, view_owner {owner}"),
    );
}
