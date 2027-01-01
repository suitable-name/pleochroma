//! Scenario: the path cache disk limit field of Preferences applies a number only when it is
//! entered.

use super::{overlays::scroll_dialog_until_visible, press_last_or_report};
use crate::support::{
    Ctx,
    app::{pump, wait_until},
};
use pleochroma_cut::{PreferencesModel, harness_support};
use slint::{
    ComponentHandle, LogicalPosition,
    platform::{PointerEventButton, WindowEvent},
};
use std::time::Duration;
use uiprobe::AccessibleRole;

/// The label of the path cache disk limit field.
const LIMIT_FIELD: &str = "Path Cache Disk Limit in Gigabytes";

/// The disk limit the settings file holds, `None` while it has not been written.
fn saved_limit() -> Option<u32> {
    let text = std::fs::read_to_string(harness_support::settings_path()).ok()?;
    text.lines()
        .find_map(|line| line.strip_prefix("path_cache_disk_limit_gb = "))
        .and_then(|value| value.trim().parse().ok())
}

/// Clicks the disk limit field with the pointer, so it holds the keyboard.
fn click_limit_field(ctx: &Ctx<'_>) -> bool {
    let view = ctx.app.main_view();
    let Some(field) = view.controls().into_iter().find(|control| {
        control.label == LIMIT_FIELD && matches!(control.role, AccessibleRole::TextInput)
    }) else {
        return false;
    };
    let origin = field.handle.absolute_position();
    let size = field.handle.size();
    let position =
        LogicalPosition::new(origin.x + size.width / 2.0, origin.y + size.height / 2.0);
    let window = ctx.app.ui().window();
    let button = PointerEventButton::Left;
    window.dispatch_event(WindowEvent::PointerMoved { position });
    window.dispatch_event(WindowEvent::PointerPressed { position, button });
    window.dispatch_event(WindowEvent::PointerReleased { position, button });
    pump(200);
    true
}

/// A longer disk limit is typed over the old one: nothing is saved or deleted until it is
/// entered. The caches under the profile's real folder total more than the first digits allow.
pub(super) fn typing_a_longer_limit_never_applies_its_first_digits(ctx: &mut Ctx<'_>) {
    let Some(root) = harness_support::settings_path()
        .parent()
        .map(|dir| dir.join("render_cache"))
    else {
        return;
    };
    let caches: Vec<_> = ['a', 'b', 'c', 'd']
        .into_iter()
        .map(|digit| root.join(digit.to_string().repeat(32)))
        .collect();
    for dir in &caches {
        let made = std::fs::create_dir_all(dir)
            .and_then(|()| std::fs::File::create(dir.join("chunk.bin")))
            .and_then(|file| file.set_len(400_000_000));
        if !ctx.expect(made.is_ok(), "limit-caches", "the caches could not be made") {
            return;
        }
    }
    let all_there = || caches.iter().all(|dir| dir.is_dir());
    let ui = ctx.app.ui().clone_strong();
    let prefs = ui.global::<PreferencesModel>();
    prefs.set_dialog_open(true);
    pump(300);
    prefs.set_path_cache_available(true);
    pump(300);
    scroll_dialog_until_visible(ctx.app, "PreferencesDialog", LIMIT_FIELD);
    if !ctx.expect(click_limit_field(ctx), "limit-field", "the limit field is not showing") {
        return;
    }
    ctx.press("Ctrl+A");
    for digit in ["1", "2", "0"] {
        ctx.press(digit);
    }
    pump(1500);
    ctx.expect(
        saved_limit().is_none_or(|gb| gb == 50) && all_there(),
        "limit-while-typing",
        format!("saved {:?}, all caches there: {}", saved_limit(), all_there()),
    );
    ctx.press("Return");
    ctx.expect(
        wait_until(Duration::from_secs(10), || saved_limit() == Some(120)) && all_there(),
        "limit-after-enter",
        format!("saved {:?} after Enter", saved_limit()),
    );
    ctx.press("Ctrl+A");
    ctx.press("7");
    if let Some(done) = press_last_or_report(ctx, &["Done"], "limit-after-close") {
        let saved = wait_until(Duration::from_secs(10), || saved_limit() == Some(7)) && all_there();
        done.judge(ctx.expect(
            saved,
            "limit-after-close",
            format!("saved {:?} after closing", saved_limit()),
        ));
    }
    for dir in &caches {
        let _ = std::fs::remove_dir_all(dir);
    }
    ctx.check_health("path cache disk limit");
}
