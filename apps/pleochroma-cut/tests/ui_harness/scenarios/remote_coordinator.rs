//! Scenarios of the Remote Coordinator panel in the wired window: the open form follows a
//! coordinator that moved, a test result stands beside the address it was run for, and Simple
//! mode announces a hidden preview request size and a chosen lane count.

use super::{Scenario, dialogs::click_center, remote_tick_settings::offline_coordinator};
use crate::support::{Ctx, HarnessApp, app::pump, driving};
use pleochroma_cut::{ConnectionTest, PreferencesModel, RemoteWorkerModel, harness_routes::control::Control};
use slint::ComponentHandle;
use std::time::Duration;
use uiprobe::{AccessibleRole, ElementHandle, view::WindowView};

/// How long a refused connection may take to be answered.
const ANSWER: Duration = Duration::from_secs(30);
const ADDRESS_FIELD: &str = "Address of the Remote Coordinator";
const PENCIL: &str = "Edit this remote coordinator";
const NOTE: &str = "Some advanced settings are in use. Switch to Advanced to see them.";

/// The scenarios of this file.
pub fn scenarios() -> Vec<Scenario> {
    vec![
        Scenario {
            name: "the_open_form_follows_a_moved_address",
            seed: offline_coordinator,
            run: the_open_form_follows_a_moved_address,
        },
        Scenario {
            name: "a_test_result_stands_beside_its_own_address",
            seed: offline_coordinator,
            run: a_test_result_stands_beside_its_own_address,
        },
        Scenario {
            name: "closing_the_panel_by_any_way_gives_up_the_pairing",
            seed: offline_coordinator,
            run: closing_the_panel_by_any_way_gives_up_the_pairing,
        },
        Scenario {
            name: "the_cross_of_a_coordinator_asks_before_it_removes",
            seed: offline_coordinator,
            run: the_cross_of_a_coordinator_asks_before_it_removes,
        },
        Scenario {
            name: "a_hidden_request_size_is_announced_in_the_wired_window",
            seed: offline_coordinator,
            run: a_hidden_request_size_is_announced_in_the_wired_window,
        },
        Scenario {
            name: "a_chosen_lane_count_is_announced_in_simple_even_when_it_is_the_usual_number",
            seed: offline_coordinator,
            run: a_chosen_lane_count_is_announced_in_simple_even_when_it_is_the_usual_number,
        },
    ]
}

fn address_field(app: &HarnessApp) -> Option<ElementHandle> {
    app.main_view()
        .by_label(ADDRESS_FIELD)
        .into_iter()
        .find(|element| element.accessible_role() == Some(AccessibleRole::TextInput))
}

fn address_shown(app: &HarnessApp) -> String {
    address_field(app)
        .and_then(|element| element.accessible_value())
        .map_or_default(|value| value.to_string())
}

/// Clicks the control labelled `label`; a finding when there is none.
fn click_control(ctx: &mut Ctx<'_>, label: &str) -> bool {
    let found = ctx
        .app
        .main_view()
        .by_label(label)
        .into_iter()
        .find(|element| element.accessible_enabled().is_some());
    if let Some(element) = &found {
        click_center(ctx.app.ui(), element);
        pump(300);
    }
    ctx.expect(
        found.is_some(),
        "control-shows",
        format!("no control labelled {label:?}"),
    )
}

/// What a finished search for a moved coordinator does to the window.
fn move_to(app: &HarnessApp, address: &str) {
    let model = app.ui().global::<RemoteWorkerModel>();
    let mut endpoint = model.get_endpoint();
    endpoint.address = address.into();
    model.set_endpoint(endpoint);
    pump(300);
}

fn expect_address(ctx: &mut Ctx<'_>, wanted: &str) {
    let shown = address_shown(ctx.app);
    ctx.expect(
        shown == wanted,
        "form-address",
        format!("the form shows {shown:?}, not {wanted:?}"),
    );
}

fn the_open_form_follows_a_moved_address(ctx: &mut Ctx<'_>) {
    ctx.app
        .ui()
        .global::<RemoteWorkerModel>()
        .invoke_open_dialog();
    pump(300);
    if !click_control(ctx, PENCIL) {
        return;
    }
    expect_address(ctx, "127.0.0.1:1");
    move_to(ctx.app, "127.0.0.2:1");
    expect_address(ctx, "127.0.0.2:1");
    if let Some(field) = address_field(ctx.app) {
        field.set_accessible_value("typed.lan:7878");
        pump(200);
    }
    move_to(ctx.app, "127.0.0.3:1");
    expect_address(ctx, "typed.lan:7878");
}

/// Escape and the cross give up a pairing at every stage: the next opening shows the paste
/// field.
fn closing_the_panel_by_any_way_gives_up_the_pairing(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RemoteWorkerModel>();
    for stage in [1, 2, 3] {
        for by_cross in [false, true] {
            model.invoke_open_dialog();
            pump(300);
            model.set_pair_name("Studio PC".into());
            model.set_pair_stage(stage);
            pump(200);
            if by_cross {
                if !click_control(ctx, "Close this panel") {
                    return;
                }
            } else {
                ctx.press("Escape");
                pump(300);
            }
            model.invoke_open_dialog();
            pump(300);
            let field = !ctx.app.main_view().by_label("Pairing Link").is_empty();
            ctx.expect(
                model.get_pair_stage() == 0 && field,
                "pairing-given-up",
                format!("stage {stage}, by the cross: {by_cross}: the pairing is still there"),
            );
            model.invoke_close_dialog();
            pump(200);
        }
    }
}

/// Only the answer "Remove" removes the saved coordinator.
fn the_cross_of_a_coordinator_asks_before_it_removes(ctx: &mut Ctx<'_>) {
    const CROSS: &str = "Remove this remote coordinator. Renders stay on this computer.";
    const REMOVED: &str = "Remote coordinator removed. Renders stay local.";
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RemoteWorkerModel>();
    model.invoke_open_dialog();
    pump(300);
    for answer in ["Escape", "Cancel", "Remove"] {
        if !click_control(ctx, CROSS) {
            return;
        }
        let asked = !ctx
            .app
            .main_view()
            .by_label("Remove Remote Coordinator")
            .is_empty();
        ctx.expect(
            asked && model.get_configured(),
            "remove-question",
            format!("{answer}: the cross did not ask first"),
        );
        if answer == "Escape" {
            ctx.press("Escape");
            pump(300);
        } else if !click_control(ctx, answer) {
            return;
        }
        if answer != "Remove" {
            ctx.expect(
                model.get_configured() && model.get_dialog_open(),
                "remove-kept",
                format!("{answer}: the coordinator or the panel is gone"),
            );
        }
    }
    if ctx.wait_for("the coordinator is removed", ANSWER, || {
        !model.get_configured()
    }) {
        pump(300);
        let said = ui.get_toast_message();
        ctx.expect(said == REMOVED, "removed-message", format!("{said:?}"));
    }
}

/// The note is counted against what the window shows with the default size, because other
/// panels carry the same sentence.
fn a_hidden_request_size_is_announced_in_the_wired_window(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<PreferencesModel>().set_simple_mode(true);
    let model = ui.global::<RemoteWorkerModel>();
    model.invoke_open_dialog();
    pump(300);
    let notes = |app: &HarnessApp| app.main_view().by_label(NOTE).len();
    let before = notes(ctx.app);
    for (size, added) in [(32, 1), (10, 0)] {
        model.invoke_remote_preview_batch_size_changed(size);
        pump(300);
        let shown = notes(ctx.app);
        ctx.expect(
            shown == before + added,
            "advanced-note",
            format!("size {size}: {shown} notes, {before} with the default"),
        );
    }
}

fn a_chosen_lane_count_is_announced_in_simple_even_when_it_is_the_usual_number(
    ctx: &mut Ctx<'_>,
) {
    let ui = ctx.app.ui().clone_strong();
    ui.global::<PreferencesModel>().set_simple_mode(true);
    let model = ui.global::<RemoteWorkerModel>();
    model.invoke_open_dialog();
    pump(300);
    let notes = |app: &HarnessApp| app.main_view().by_label(NOTE).len();
    let before = notes(ctx.app);
    model.invoke_remote_batch_lanes_changed(4);
    pump(300);
    let chosen = notes(ctx.app);
    ctx.expect(
        chosen == before + 1,
        "advanced-note",
        format!("a chosen count: {chosen} notes, {before} without one"),
    );
    ui.global::<PreferencesModel>().set_simple_mode(false);
    pump(200);
    let automatic = Control::named("Automatic").inside_component("RemoteWorkerDialog");
    let credit = match driving::pointer_press(ctx.app, automatic) {
        Ok(credit) => credit.drives("RemoteWorkerModel.remote_batch_lanes_automatic"),
        Err(why) => {
            ctx.expect(false, "automatic-link", why);
            return;
        }
    };
    let reset = ctx.wait_for("Automatic clears the lane choice", ANSWER, || {
        !model.get_remote_batch_lanes_chosen()
    });
    credit.judge(reset);
    ui.global::<PreferencesModel>().set_simple_mode(true);
    pump(300);
    let automatic = notes(ctx.app);
    ctx.expect(
        automatic == before,
        "advanced-note",
        format!("an automatic count: {automatic} notes, {before} without one"),
    );
}

fn coordinator_dialog(app: &HarnessApp) -> Option<WindowView> {
    let view = app.main_view();
    let found = Control::component("RemoteWorkerDialog").find_all(&view);
    let [dialog] = found.as_slice() else { return None };
    Some(WindowView::subtree("RemoteWorkerDialog", dialog.clone(), view.size))
}

fn dialog_item(app: &HarnessApp, label: &str, role: AccessibleRole) -> Option<ElementHandle> {
    coordinator_dialog(app)?.find_role(role, label).ok()
}

fn reveal_dialog_item(
    app: &HarnessApp,
    label: &str,
    role: AccessibleRole,
    direction: f32,
) -> Option<ElementHandle> {
    for _ in 0..8 {
        let dialog = coordinator_dialog(app)?;
        let scroll = dialog.root.query_descendants().match_inherits("ScrollView").find_first()?;
        if let Ok(item) = dialog.find_role(role, label)
            && occurs_in_scroll(&item, &scroll)
        {
            return Some(item);
        }
        scroll.scroll(0.0, direction);
        pump(100);
    }
    None
}

fn occurs_in_scroll(item: &ElementHandle, scroll: &ElementHandle) -> bool {
    let top = scroll.absolute_position().y;
    let item_top = item.absolute_position().y;
    item_top >= top && item_top + item.size().height <= top + scroll.size().height
}

fn test_saved_coordinator(
    ctx: &mut Ctx<'_>,
    model: &RemoteWorkerModel<'_>,
) -> Option<ConnectionTest> {
    const TEST: &str = "Test Connection";
    let button = Control::named(TEST)
        .inside_component("RemoteWorkerDialog")
        .role(AccessibleRole::Button);
    let row = reveal_dialog_item(ctx.app, TEST, AccessibleRole::Button, -350.0);
    let buttons = button.find_all(&ctx.app.main_view());
    let unique_enabled = matches!(
        buttons.as_slice(),
        [one] if one.accessible_enabled() == Some(true)
            && one.size().width > 0.0 && one.size().height > 0.0
    );
    let endpoint = model.get_endpoint();
    let offline = endpoint.address == "127.0.0.1:1" && endpoint.cert_dir == "harness-offline-certs";
    let empty = model.get_connection_test() == ConnectionTest::default();
    if !ctx.expect(
        model.get_dialog_open() && model.get_configured() && offline && empty
            && row.is_some() && unique_enabled,
        "connection-test-ready",
        format!(
            "offline endpoint {offline}, empty test {empty}, scoped Test Connection buttons {}, visible enabled button {unique_enabled}",
            buttons.len(),
        ),
    ) {
        return None;
    }

    let credit = match driving::pointer_press(ctx.app, button) {
        Ok(credit) => credit.drives("RemoteWorkerModel.test_worker_connection"),
        Err(why) => {
            ctx.expect(false, "connection-test-press", why);
            return None;
        }
    };
    if !ctx.wait_for("the connection test is answered", ANSWER, || {
        let test = model.get_connection_test();
        !test.running && !test.text.is_empty()
    }) {
        credit.judge(false);
        return None;
    }

    let test = model.get_connection_test();
    let current = model.get_endpoint();
    let same_target = (test.address.as_str(), test.cert_dir.as_str())
        == (endpoint.address.as_str(), endpoint.cert_dir.as_str())
        && (current.address.as_str(), current.cert_dir.as_str())
            == (endpoint.address.as_str(), endpoint.cert_dir.as_str());
    // The seeded bundle does not exist. The production connection attempt refuses it
    // while loading its CA, before trying to dial the loopback address.
    let refused = test.is_error && test.text.starts_with("TLS error: ")
        && test.text.contains("harness-offline-certs") && test.text.contains("ca.pem");
    let verified = ctx.expect(
        same_target && refused,
        "connection-test",
        format!("the answer keeps the tested address and certificates: {same_target}, missing CA refusal: {refused}"),
    );
    let card_result = reveal_dialog_item(ctx.app, &test.text, AccessibleRole::Text, -350.0);
    let shown = ctx.expect(card_result.is_some(), "test-line", "the coordinator card shows no visible result");
    credit.judge(verified && shown);
    Some(test)
}

fn a_test_result_stands_beside_its_own_address(ctx: &mut Ctx<'_>) {
    let ui = ctx.app.ui().clone_strong();
    let model = ui.global::<RemoteWorkerModel>();
    model.invoke_open_dialog();
    pump(300);
    let Some(test) = test_saved_coordinator(ctx, &model) else { return };
    if !click_control(ctx, PENCIL)
        || !ctx.expect(address_field(ctx.app).is_some(), "test-form", "the form did not open")
    {
        return;
    }
    for (label, value, wanted) in [
        (ADDRESS_FIELD, test.address.as_str(), true),
        (ADDRESS_FIELD, "typed.lan:7878", false),
        (ADDRESS_FIELD, test.address.as_str(), true),
        ("Certificate Folder", "different-harness-certs", false),
        ("Certificate Folder", test.cert_dir.as_str(), true),
    ] {
        let field = reveal_dialog_item(ctx.app, label, AccessibleRole::TextInput, 350.0);
        let Some(field) = field else {
            ctx.expect(false, "test-form-field", format!("{label} did not come into view"));
            return;
        };
        field.set_accessible_value(value);
        pump(200);
        let entered = field.accessible_value().as_deref() == Some(value);
        let button = reveal_dialog_item(ctx.app, "Test Connection", AccessibleRole::Button, -350.0);
        let result_matches = if wanted {
            reveal_dialog_item(ctx.app, &test.text, AccessibleRole::Text, -350.0).is_some()
        } else {
            dialog_item(ctx.app, &test.text, AccessibleRole::Text).is_none()
        };
        ctx.expect(
            entered && button.is_some() && result_matches && model.get_connection_test() == test,
            "test-line",
            format!("the form's result should match both tested fields ({label}: {value:?}, visible: {wanted})"),
        );
    }
}
