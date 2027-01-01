//! Long texts at the window's minimum size (640 x 480). A text that can be long wraps (or
//! is read whole elsewhere) instead of being cut off: its box grows with the text, stays inside
//! the window, and the whole text is what the accessibility tree holds.

use crate::{
    click_label,
    gui_parts::{expect, labelled, window},
    model, s,
};
use pleochroma_worker::gui::app::{
    AppWindow, LibraryState, LogRow, LogState, OverviewState, WorkerModeState,
};
use slint::ComponentHandle;
use uiprobe::{prelude::*, screenshot};

/// The window width at the minimum size.
const WIDTH: f32 = 640.0;

/// A sentence much longer than a line of the narrow page.
fn long_sentence() -> String {
    "the file could not be opened because it is kept on a drive that is not there ".repeat(6)
}

/// A path much longer than a line of the narrow page, its file name last.
fn long_path() -> String {
    format!(
        "{}final-library.sqlite",
        "D:/Design Archive/Studio Work/Commissions/2026/".repeat(4)
    )
}

/// Brings `window` to the minimum size.
fn at_minimum(window: &AppWindow) {
    screenshot::set_window_size(window.window(), (640, 480), crate::SCALE);
    pump(300);
}

/// The right edge and the height of the control labelled `label`.
fn extent(window: &AppWindow, label: &str) -> Result<(f32, f32), Finding> {
    let found = labelled(window, label);
    let Some(element) = found.first() else {
        return Err(Finding::simple(
            "narrow",
            format!("the window has no control named {label}"),
        ));
    };
    let at = element.absolute_position();
    let size = element.size();
    Ok((at.x + size.width, size.height))
}

/// The hero of the Overview grows with a long problem text instead of cutting it, and stays
/// inside the window.
pub(super) fn overview_hero_wraps() -> Result<(), Finding> {
    let window = window(0)?;
    at_minimum(&window);
    let state = window.global::<OverviewState>();
    state.set_loaded(true);
    let label = |title: &str| format!("{title}. Waiting. Address . Uptime ");
    state.set_address("".into());
    state.set_uptime("".into());
    state.set_hero_sub("Waiting".into());
    state.set_hero_title("Running".into());
    pump(200);
    let (_, short) = extent(&window, &label("Running"))?;
    let title = format!("Problem: {}", long_sentence());
    state.set_hero_title(title.as_str().into());
    pump(300);
    let (right, long) = extent(&window, &label(&title))?;
    expect(
        long > short + 20.0,
        "the hero did not grow with its long text",
    )?;
    expect(right <= WIDTH, "the hero reaches past the minimum window")
}

/// The Library path wraps whole, so its end (the file name) is not the part that disappears.
pub(super) fn library_path_wraps() -> Result<(), Finding> {
    let window = window(4)?;
    at_minimum(&window);
    let state = window.global::<LibraryState>();
    state.set_loaded(true);
    state.set_has_library(true);
    state.set_path("D:/Designs/library.sqlite".into());
    pump(200);
    let (_, short) = extent(&window, "Library file: D:/Designs/library.sqlite")?;
    let path = long_path();
    state.set_path(path.as_str().into());
    pump(300);
    let (right, long) = extent(&window, &format!("Library file: {path}"))?;
    expect(
        long > short + 12.0,
        "the library path was cut instead of wrapped",
    )?;
    expect(
        right <= WIDTH,
        "the library path reaches past the minimum window",
    )
}

/// The certificate folder of "Help another coordinator" wraps whole too. The window has the
/// minimum width and the narrow-and-tall height of the screenshots (640 x 760): at 480 px the
/// row lies below the fold of the page's scroll view, where the window check does not find it.
pub(super) fn certificate_folder_wraps() -> Result<(), Finding> {
    let window = window(7)?;
    screenshot::set_window_size(window.window(), (640, 760), crate::SCALE);
    pump(300);
    let state = window.global::<WorkerModeState>();
    state.set_cert_folder("C:/certs".into());
    pump(200);
    let (_, short) = extent(&window, "Certificate folder: C:/certs")?;
    let folder = long_path();
    state.set_cert_folder(folder.as_str().into());
    pump(300);
    let (right, long) = extent(&window, &format!("Certificate folder: {folder}"))?;
    expect(
        long > short + 12.0,
        "the certificate folder was cut instead of wrapped",
    )?;
    expect(
        right <= WIDTH,
        "the certificate folder reaches past the minimum window",
    )
}

/// A long Log message is cut to one line in the list; a click on the line shows the whole text
/// under the list, inside the window, and a second click hides it again.
pub(super) fn log_line_opens_in_full() -> Result<(), Finding> {
    let window = window(6)?;
    at_minimum(&window);
    let message = long_sentence();
    let state = window.global::<LogState>();
    state.set_loaded(true);
    state.set_rows(model(vec![LogRow {
        time: s("14:00:00"),
        level: 2,
        message: s(&message),
    }]));
    pump(300);
    let whole = format!("Whole line: {message}");
    expect(
        labelled(&window, &whole).is_empty(),
        "the whole line showed before it was asked for",
    )?;
    click_label(&window, &format!("14:00:00 info {message}"))?;
    pump(300);
    let (right, height) = extent(&window, &whole)?;
    expect(
        right <= WIDTH,
        "the whole line reaches past the minimum window",
    )?;
    expect(
        height > 28.0,
        "the whole line is no taller than the cut row",
    )?;
    click_label(&window, &format!("14:00:00 info {message}"))?;
    pump(300);
    expect(
        labelled(&window, &whole).is_empty(),
        "a second click did not hide the whole line",
    )
}
