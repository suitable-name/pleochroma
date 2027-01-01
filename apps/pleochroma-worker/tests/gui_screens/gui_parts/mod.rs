//! Window checks of the shared Slint parts (`ui/parts.slint`): the modal frame, the stepper, and
//! the text each part shows. They run in the `gui_screens` harness (`cargo test -p
//! pleochroma-worker --test gui_screens -- parts_`).
//!
//! Helpers to move into the shared test support once it exists: `window` (open a sized window on
//! a page), `expect` (a finding for a failed condition), `labelled` (the elements with an
//! accessible label), plus `click`, `shell`, `s` and `model` of `gui_screens/main.rs`.

use super::{SCALE, click, model, s, shell};
use pleochroma_worker::{
    control::backend::CoordinatorState,
    gui::{
        app::{
            ActiveBackend, AppWindow, DeviceRowData, DevicesState, JobRowData, JobsState,
            SettingsState, ShellState, WorkerModeState, wire_pages,
        },
        pages::render,
        util::write_queue::WindowWrites,
    },
    test_support::gui::FakeBackend,
};
use slint::ComponentHandle;
use std::{
    path::Path,
    sync::Arc,
    thread,
    time::{Duration, Instant},
};
use uiprobe::{ElementHandle, prelude::*, screenshot};

/// The window size of every check.
const SIZE: (u32, u32) = (1180, 760);

/// One check: its scenario name and what it does.
pub type Check = (&'static str, fn() -> Result<(), Finding>);

/// Every check, in the order it runs.
pub const CHECKS: [Check; 8] = [
    (
        "parts_every_clickable_kit_control_takes_the_keyboard",
        kit_controls_take_the_keyboard,
    ),
    ("parts_modal_takes_the_whole_window", modal_blocks_window),
    ("parts_shell_closes_an_open_modal", shell_closes_modal),
    ("parts_stepper_keeps_its_bounds", stepper_bounds),
    ("parts_show_their_text", parts_show_text),
    ("parts_dialog_button_shows_its_state", dialog_button_state),
    (
        "parts_a_closed_window_leaves_no_thread_behind",
        closed_windows_leave_no_thread_behind,
    ),
    (
        "parts_a_wired_render_window_joins_its_helper_on_close",
        wired_render_window_joins_its_helper,
    ),
];

/// Every clickable control of the shared kit has a `FocusScope` beside
/// its `TouchArea`, so Tab reaches it and Space or Return acts, with the kit's focus ring. The
/// rows below are the kit files with the number of their `TouchArea`s that have no scope of
/// their own: the light ladder of the figures card hands its click to the card, which has the
/// scope, and `KitTableRow` is driven by its table, which owns the keyboard and shows the row's
/// ring (`ringed`). A new clickable kit control without a scope changes a count and fails here.
/// An empty `TouchArea { }` does nothing: it keeps a click on a disabled button from the row
/// behind it. The buttons and segments of `parts.slint` have neither area nor scope: each takes
/// both from a `KitPress` (`press.slint`).
fn kit_controls_take_the_keyboard() -> Result<(), Finding> {
    let kit = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../crates/pleochroma-ui-kit/ui");
    for (file, without_scope) in [
        ("shared/figures.slint", 1_usize),
        ("components/kit/panel.slint", 0),
        ("components/kit/press.slint", 0),
        ("components/kit/table.slint", 1),
    ] {
        let path = kit.join(file);
        let text = std::fs::read_to_string(&path).map_err(|e| {
            Finding::simple("source", format!("cannot read {}: {e}", path.display()))
        })?;
        let shields = text.matches("TouchArea { }").count();
        let touch = text.matches("TouchArea {").count() - shields;
        let scopes = text.matches("FocusScope {").count();
        expect(
            touch > 0 && touch == scopes + without_scope,
            &format!(
                "{file}: {touch} TouchArea(s) but {scopes} FocusScope(s); every clickable kit \
                 control takes focus (Tab) and acts on Space and Return"
            ),
        )?;
    }
    let path = kit.join("components/kit/parts.slint");
    let parts = std::fs::read_to_string(&path).map_err(|e| {
        Finding::simple("source", format!("cannot read {}: {e}", path.display()))
    })?;
    expect(
        !parts.contains("TouchArea {") && parts.matches("press := KitPress {").count() == 3,
        "components/kit/parts.slint: a clickable part does not take its input from KitPress",
    )?;
    Ok(())
}

/// The names of this process's threads, sorted (Linux: `/proc/self/task/*/comm`); `None` where
/// the system offers no such list. Every helper the window starts is named through
/// `blocks::thread_start`, so a leftover thread shows by its name.
pub fn thread_names() -> Option<Vec<String>> {
    let mut names = Vec::new();
    for task in std::fs::read_dir("/proc/self/task").ok()? {
        let comm = std::fs::read_to_string(task.ok()?.path().join("comm")).ok()?;
        names.push(comm.trim_end().to_owned());
    }
    names.sort();
    Some(names)
}

/// The real queues of one wired parts check.
struct WiredWrites(Option<WindowWrites>);

impl WiredWrites {
    fn new(active: &ActiveBackend) -> Self {
        Self(Some(active.writes().clone()))
    }

    fn close(&mut self) -> Result<(), Finding> {
        if let Some(writes) = self.0.take() {
            let claims_ended = writes.claims().close();
            let writes_ended = writes.local().close(None);
            writes.close_remote();
            expect(claims_ended && writes_ended, "the wired check left claims or writes running")?;
        }
        Ok(())
    }
}

impl Drop for WiredWrites {
    fn drop(&mut self) {
        let _ = self.close();
    }
}

/// Opening and closing the window on every page leaves the process
/// with exactly the threads it had before the window opened. The window is wired the way the
/// program wires it ([`wire_pages`]) on a fake coordinator, so the window's own helpers are
/// running; hiding and releasing each window must end and join them. The finding names the
/// threads that stayed or went, by name (the whole multiset is compared, not just the count).
/// Where the system offers no thread list the check reports itself skipped.
fn closed_windows_leave_no_thread_behind() -> Result<(), Finding> {
    let Some(baseline) = thread_names() else {
        return Err(Finding::simple(
            "skip",
            "this system has no /proc/self/task, so the thread check cannot run".to_owned(),
        ));
    };
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let active = ActiveBackend::new(Arc::clone(&backend) as _);
    let mut writes = WiredWrites::new(&active);
    let joined_before = render::joined_helpers_for_test();
    for page in 0..=8 {
        let opened = window(page)?;
        wire_pages(&opened, &active);
        pump(60);
        close_wired_window(opened)?;
    }
    writes.close()?;
    expect(
        render::joined_helpers_for_test() == joined_before + 9,
        "closing each wired window did not join its Render page helper thread",
    )?;
    let mut now = baseline.clone();
    until("the window's helper threads end with it", || {
        now = thread_names().unwrap_or_default();
        now == baseline
    })
    .map_err(|_| {
        let extra: Vec<&String> = now.iter().filter(|name| !baseline.contains(name)).collect();
        let missing: Vec<&String> = baseline.iter().filter(|name| !now.contains(name)).collect();
        Finding::simple(
            "threads",
            format!(
                "{} threads before, {} after; new: {extra:?}, gone: {missing:?}",
                baseline.len(),
                now.len()
            ),
        )
    })?;
    Ok(())
}

/// A closed window must release its Slint keepalive before its resources can be joined.
fn close_wired_window(opened: AppWindow) -> Result<(), Finding> {
    let weak = opened.as_weak();
    hide_windows()?;
    drop(opened);
    expect(weak.upgrade().is_none(), "the closed window still has a strong holder")
}

/// The job thread the Render computers page starts with its window
/// (`render-page`) is owned by that window. When the window closes (is hidden and released),
/// the owner sends the stop message and joins the thread before the close returns; the thread
/// does not linger or rely on a dropped sender to end. The window is wired through
/// [`wire_pages`] on a fake coordinator. Fails when the helper is detached and only ends by
/// its sender being dropped, or is never joined.
fn wired_render_window_joins_its_helper() -> Result<(), Finding> {
    let Some(before) = thread_names() else {
        return Err(Finding::simple(
            "skip",
            "this system has no /proc/self/task, so the thread check cannot run".to_owned(),
        ));
    };
    let backend = Arc::new(FakeBackend::new(CoordinatorState::Running));
    let active = ActiveBackend::new(Arc::clone(&backend) as _);
    let mut writes = WiredWrites::new(&active);
    let opened = window(2)?;
    wire_pages(&opened, &active);
    until("the Render page's helper thread runs", || {
        thread_names().is_some_and(|names| names.iter().any(|name| name.as_str() == "render-page"))
    })?;
    let joined_before = render::joined_helpers_for_test();
    close_wired_window(opened)?;
    writes.close()?;
    expect(
        render::joined_helpers_for_test() == joined_before + 1,
        "closing the wired window did not join its render-page helper thread",
    )?;
    let mut names = before.clone();
    until(
        "no render-page thread remains after the window closed",
        || {
            names = thread_names().unwrap_or_default();
            names == before
        },
    )?;
    Ok(())
}

thread_local! {
    static SHOWN: std::cell::RefCell<Vec<slint::Weak<AppWindow>>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

/// Hides the tracked windows, releasing Slint's keepalive references and their job senders.
pub fn hide_windows() -> Result<(), Finding> {
    let mut result = Ok(());
    for weak in SHOWN.with_borrow_mut(std::mem::take) {
        if let Some(window) = weak.upgrade() {
            let hidden = window.hide().map_err(|error| {
                Finding::simple("close", format!("cannot hide a check window: {error}"))
            });
            result = result.and(hidden);
        }
    }
    result
}

/// Shows a window and tracks it for cleanup even if a later check fails.
pub fn show_window(window: &AppWindow) -> Result<(), slint::PlatformError> {
    window.show()?;
    SHOWN.with_borrow_mut(|shown| shown.push(window.as_weak()));
    Ok(())
}

/// A shown window of the usual size on page `page`.
pub fn window(page: i32) -> Result<AppWindow, Finding> {
    let window = AppWindow::new()
        .map_err(|e| Finding::simple("launch", format!("cannot start the window: {e}")))?;
    show_window(&window)
        .map_err(|e| Finding::simple("launch", format!("cannot show the window: {e}")))?;
    shell(&window, page);
    screenshot::set_window_size(window.window(), SIZE, SCALE);
    pump(300);
    Ok(window)
}

/// How long, in real time, a check waits for an answer that comes back through the event loop.
pub const ANSWER_WAIT: Duration = Duration::from_secs(10);

/// Pumps the event loop until `condition` holds, for up to [`ANSWER_WAIT`] of real time; a
/// finding naming `what` when it never does.
///
/// The answers of the window's helper threads arrive through the event loop, and a helper thread
/// needs real time to produce one. A fixed number of pumps is not a wait: pumps advance mock
/// time only, sixty of them take a few milliseconds, and on a loaded machine (late in a full
/// harness run) the answer arrives after the last one. The deadline is read from the monotonic
/// clock.
pub fn until(what: &str, condition: impl FnMut() -> bool) -> Result<(), Finding> {
    let started = Instant::now();
    until_by(what, move || started.elapsed(), condition)
}

/// [`until`] against a given clock: `elapsed` is the time since the wait began. Each round pumps
/// the event loop, asks `condition`, and only then asks the clock, so an answer that is already
/// queued is seen whatever the time.
pub fn until_by(
    what: &str,
    mut elapsed: impl FnMut() -> Duration,
    mut condition: impl FnMut() -> bool,
) -> Result<(), Finding> {
    loop {
        pump(10);
        if condition() {
            return Ok(());
        }
        if elapsed() >= ANSWER_WAIT {
            return Err(Finding::simple("pages", format!("never happened: {what}")));
        }
        // Gives the helper threads time to run between two pumps.
        thread::sleep(Duration::from_millis(5));
    }
}

/// A finding when `condition` is false.
pub fn expect(condition: bool, what: &str) -> Result<(), Finding> {
    if condition {
        Ok(())
    } else {
        Err(Finding::simple("parts", what.to_owned()))
    }
}

/// The elements of `window` whose accessible label is `label`.
pub fn labelled(window: &AppWindow, label: &str) -> Vec<ElementHandle> {
    ElementHandle::find_by_accessible_label(window, label).collect()
}

/// An open Modal takes every click of the window: the sidebar entry behind it does not react.
fn modal_blocks_window() -> Result<(), Finding> {
    // The Devices entry of the sidebar, as the control behind the dialog.
    let (x, y) = (100.0, 122.0);
    let free = window(5)?;
    click(&free, x, y);
    expect(
        free.global::<ShellState>().get_page() == 1,
        "without a dialog the sidebar entry opens its page",
    )?;
    let window = window(5)?;
    let settings = window.global::<SettingsState>();
    // The backdrop beside the card, inside the page area.
    settings.set_dialog(3);
    pump(150);
    // The first click counts: the dialog's focus scope covers the backdrop and must not take the
    // press to move the focus.
    click(&window, 1100.0, 700.0);
    expect(
        settings.get_dialog() == 0,
        "the first click on the backdrop beside the card did not ask the Modal to close",
    )?;
    // The backdrop over the sidebar, outside the page that holds the Modal.
    settings.set_dialog(3);
    pump(150);
    click(&window, x, y);
    expect(
        window.global::<ShellState>().get_page() == 5,
        "the sidebar entry behind an open Modal reacted",
    )?;
    expect(
        settings.get_dialog() == 0,
        "a click on the backdrop over the sidebar did not ask the Modal to close",
    )
}

/// The shell closes an open Modal when the coordinator changes, also while the dialog is busy.
fn shell_closes_modal() -> Result<(), Finding> {
    let window = window(5)?;
    let settings = window.global::<SettingsState>();
    let shell = window.global::<ShellState>();
    settings.set_dialog(3);
    pump(150);
    expect(settings.get_dialog() == 3, "the dialog did not stay open")?;
    shell.set_coordinator_epoch(shell.get_coordinator_epoch() + 1);
    pump(300);
    expect(
        settings.get_dialog() == 0,
        "the Modal stayed open after the coordinator changed",
    )?;
    settings.set_dialog_busy(true);
    settings.set_dialog(1);
    pump(150);
    shell.set_coordinator_epoch(shell.get_coordinator_epoch() + 1);
    pump(300);
    expect(
        settings.get_dialog() == 0,
        "a busy Modal stayed open after the coordinator changed",
    )
}

/// Each stepper is 32 px high and keeps one width, whatever value it shows.
fn stepper_bounds() -> Result<(), Finding> {
    let window = window(7)?;
    let state = window.global::<WorkerModeState>();
    state.set_max_threads(16);
    let mut widths: Vec<f32> = Vec::new();
    for (slots, threads) in [(2, 0), (16, 16), (1, 4)] {
        state.set_slots(slots);
        state.set_threads(threads);
        pump(200);
        let steppers: Vec<ElementHandle> =
            ElementHandle::find_by_element_type_name(&window, "Stepper").collect();
        expect(
            steppers.len() == 2,
            "the page does not show its two steppers",
        )?;
        if widths.is_empty() {
            widths = steppers
                .iter()
                .map(|stepper| stepper.size().width)
                .collect();
        }
        for (stepper, first) in steppers.iter().zip(&widths) {
            let size = stepper.size();
            expect(
                (size.width - first).abs() < 0.5 && *first >= 136.0,
                "a stepper changed its width with its value",
            )?;
            expect(
                (size.height - 32.0).abs() < 0.5,
                "a stepper is not 32 px high",
            )?;
        }
    }
    Ok(())
}

/// `Th`, `Bar`, `Modal` and `KindChip` show what they are given.
fn parts_show_text() -> Result<(), Finding> {
    let jobs = window(3)?;
    let row = JobRowData {
        id: s("0123456789abcdef0123456789abcdef"),
        owner: s("Pixel"),
        label: s("Final render"),
        state: 1,
        progress: 0.5,
        progress_text: s("50%"),
        ..JobRowData::default()
    };
    jobs.global::<JobsState>().set_jobs(model(vec![row]));
    pump(300);
    expect(!labelled(&jobs, "OWNER").is_empty(), "Th lost its text")?;
    let bars = labelled(&jobs, "Progress");
    expect(
        bars.iter()
            .any(|bar| bar.accessible_value().as_deref() == Some("50 percent")),
        "Bar does not report the value it is given",
    )?;

    let devices = window(1)?;
    let device = DeviceRowData {
        name: s("Pixel"),
        kind: s("Phone · Android"),
        icon: 0,
        online: true,
        ..DeviceRowData::default()
    };
    devices
        .global::<DevicesState>()
        .set_devices(model(vec![device]));
    pump(300);
    expect(
        !labelled(&devices, "Phone").is_empty(),
        "KindChip lost its label",
    )?;

    let settings = window(5)?;
    settings.global::<SettingsState>().set_dialog(3);
    pump(300);
    expect(
        !labelled(&settings, "Accept any client certificate").is_empty(),
        "Modal lost its label",
    )
}

/// The dialog button shows its text and reports whether it is enabled.
fn dialog_button_state() -> Result<(), Finding> {
    let window = window(5)?;
    window.global::<SettingsState>().set_dialog(3);
    pump(300);
    for text in ["Cancel", "Accept any certificate"] {
        let found = labelled(&window, text);
        expect(
            found.iter().any(|b| b.accessible_enabled() == Some(true)),
            "a dialog button is missing or disabled",
        )?;
    }
    Ok(())
}
