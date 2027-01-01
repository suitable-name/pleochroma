//! Window checks of the message strips of the four pages that have one besides Jobs, and of the
//! loading notes of the pages that have no other check.

use crate::{
    gui_parts::{expect, labelled, window},
    model, s,
};
use pleochroma_worker::gui::app::{
    AppWindow, DeviceRowData, DevicesState, JobRowData, JobsState, LibraryState, LogState,
    RcAllowedRow, RenderState, SettingsState, ToolsState, WorkerModeState,
};
use slint::{ComponentHandle, LogicalPosition, platform::WindowEvent};
use uiprobe::{prelude::*, screenshot};

/// The strip with `error` lies above `reference`, a control of the page's scrolling content.
fn strip_is_above(window: &AppWindow, error: &str, reference: &str) -> Result<(), Finding> {
    pump(200);
    let strip = labelled(window, error);
    let content = labelled(window, reference);
    let (Some(strip), Some(content)) = (strip.first(), content.first()) else {
        return Err(Finding::simple(
            "pages",
            format!("the failure text or {reference} is not drawn"),
        ));
    };
    expect(
        strip.absolute_position().y + strip.size().height <= content.absolute_position().y,
        "the failure text is not above the scrolling content",
    )
}

/// The failure text of Devices, Library, Render computers and Settings is pinned above
/// the scrolling content, like the one of Jobs.
pub(super) fn error_strips_of_the_other_pages_are_pinned() -> Result<(), Finding> {
    let error = "The action failed.";
    let devices = window(1)?;
    devices.global::<DevicesState>().set_error(error.into());
    strip_is_above(&devices, error, "Connect a device")?;

    let render = window(2)?;
    render.global::<RenderState>().set_error(error.into());
    strip_is_above(&render, error, "Add a render computer")?;

    let library = window(4)?;
    let state = library.global::<LibraryState>();
    state.set_loaded(true);
    state.set_has_library(false);
    state.set_running(true);
    state.set_error(error.into());
    strip_is_above(
        &library,
        error,
        "This coordinator has no design library. Rendering still works.",
    )?;

    let settings = window(5)?;
    settings.global::<SettingsState>().set_error(error.into());
    strip_is_above(&settings, error, "General")
}

/// The window's minimum height: the content of a page is taller than its view.
const SHORT: (u32, u32) = (640, 480);

/// The right edge of the page, between its table and its scroll bar: a wheel turn there scrolls
/// the page, not a list inside it.
const WHEEL_AT: (f32, f32) = (622.0, 300.0);

/// The strip with `error` stays where it is while the page's content scrolls up: its position
/// does not change, it stays inside the window, and the control `reference` of the content moves.
fn strip_stays_while_scrolling(
    window: &AppWindow,
    error: &str,
    reference: &str,
) -> Result<(), Finding> {
    screenshot::set_window_size(window.window(), SHORT, crate::SCALE);
    pump(300);
    // Slint searches only visible elements. Keep the actual content handle so we can
    // measure it even when it scrolls completely outside the clip.
    let strip = labelled(window, error);
    let content = labelled(window, reference);
    let (Some(strip), Some(content)) = (strip.first(), content.first()) else {
        return Err(Finding::simple(
            "pages",
            format!("the failure text or {reference} is not drawn"),
        ));
    };
    let strip_y = strip.absolute_position().y;
    let content_y = content.absolute_position().y;
    let at = LogicalPosition::new(WHEEL_AT.0, WHEEL_AT.1);
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position: at });
    for _ in 0..3 {
        window
            .window()
            .dispatch_event(WindowEvent::PointerScrolled {
                position: at,
                delta_x: 0.0,
                delta_y: -300.0,
            });
        pump(200);
    }
    let visible = labelled(window, error);
    let Some(after) = visible.first() else {
        return Err(Finding::simple(
            "pages",
            format!("the failure text disappeared while scrolling {reference}"),
        ));
    };
    let strip_after = after.absolute_position().y;
    let strip_height = after.size().height;
    expect(content.is_valid(), &format!("{reference} was removed"))?;
    let content_after = content.absolute_position().y;
    expect(
        content_after < content_y - 1.0,
        &format!("{reference} did not move: the page does not scroll, so the check cannot tell"),
    )?;
    expect(
        (strip_after - strip_y).abs() < 0.5,
        "the failure text moved with the scrolling content",
    )?;
    expect(
        strip_height > 0.0 && strip_after >= 0.0 && strip_after + strip_height <= SHORT.1 as f32,
        "the failure text is not inside the window",
    )
}

/// The failure text of Jobs, Devices, Render computers, Library and Settings stays where it is
/// when the page scrolls: it is outside the scrolling content, not at the top of it.
pub(super) fn error_strips_stay_while_the_pages_scroll() -> Result<(), Finding> {
    let error = "The action failed.";
    let jobs = window(3)?;
    let rows: Vec<JobRowData> = (0..40)
        .map(|n| JobRowData {
            id: s(&format!("{n:032x}")),
            label: s(&format!("Job {n}")),
            owner: s("Pixel"),
            state: 2,
            ..JobRowData::default()
        })
        .collect();
    jobs.global::<JobsState>().set_count_all(40);
    jobs.global::<JobsState>().set_jobs(model(rows));
    jobs.global::<JobsState>().set_error(error.into());
    pump(300);
    strip_stays_while_scrolling(&jobs, error, "All, 40 jobs")?;

    let devices = window(1)?;
    let rows: Vec<DeviceRowData> = (0..40)
        .map(|n| DeviceRowData {
            name: s(&format!("Device {n}")),
            fingerprint: s(&format!("{n:064x}")),
            ..DeviceRowData::default()
        })
        .collect();
    devices.global::<DevicesState>().set_devices(model(rows));
    devices.global::<DevicesState>().set_error(error.into());
    pump(300);
    strip_stays_while_scrolling(&devices, error, "Connect a device")?;

    let render = window(2)?;
    let state = render.global::<RenderState>();
    let allowed: Vec<RcAllowedRow> = (0..40)
        .map(|n| RcAllowedRow {
            name: s(&format!("Allowed {n}")),
            fingerprint: s(&format!("{n:064x}")),
            ..RcAllowedRow::default()
        })
        .collect();
    state.set_allowed(model(allowed));
    state.set_error(error.into());
    pump(300);
    strip_stays_while_scrolling(&render, error, "Add a render computer")?;

    let library = window(4)?;
    let state = library.global::<LibraryState>();
    state.set_loaded(true);
    state.set_has_library(false);
    state.set_running(true);
    state.set_restart_pending(true);
    state.set_pending_text("a library".into());
    // Ensure the no-library page overflows even with compact test fonts.
    state.set_denied_reason("This operation is unavailable.\n".repeat(24).into());
    state.set_error(error.into());
    pump(300);
    strip_stays_while_scrolling(
        &library,
        error,
        "This coordinator has no design library. Rendering still works.",
    )?;

    let settings = window(5)?;
    settings.global::<SettingsState>().set_error(error.into());
    pump(300);
    strip_stays_while_scrolling(&settings, error, "General")
}

/// The page shows "Loading…" while `set(false)` and not after `set(true)`.
fn says_loading(window: &AppWindow, page: &str, set: impl Fn(bool)) -> Result<(), Finding> {
    set(false);
    pump(200);
    expect(
        !labelled(window, "Loading\u{2026}").is_empty(),
        &format!("{page} does not say it is loading"),
    )?;
    set(true);
    pump(200);
    expect(
        labelled(window, "Loading\u{2026}").is_empty(),
        &format!("{page} still says it is loading"),
    )
}

/// Render computers, Settings, the Log, Help another coordinator and Tools say they are
/// loading until Rust has filled them (Overview and Library have their own check).
pub(super) fn the_other_pages_say_they_are_loading() -> Result<(), Finding> {
    let render = window(2)?;
    let state = render.global::<RenderState>();
    says_loading(&render, "Render computers", |on| state.set_loaded(on))?;
    let settings = window(5)?;
    let state = settings.global::<SettingsState>();
    says_loading(&settings, "Settings", |on| state.set_loaded(on))?;
    let log = window(6)?;
    let state = log.global::<LogState>();
    says_loading(&log, "The Log", |on| state.set_loaded(on))?;
    let worker = window(7)?;
    let state = worker.global::<WorkerModeState>();
    says_loading(&worker, "Help another coordinator", |on| {
        state.set_loaded(on);
    })?;
    let tools = window(8)?;
    let state = tools.global::<ToolsState>();
    says_loading(&tools, "Tools", |on| state.set_loaded(on))
}
