//! Screenshot harness for the coordinator window (custom `main`, `harness = false`).
//!
//! It writes one PNG for every page and dialog, in the normal colors and in high contrast, at
//! 1180 x 760 and at the smallest window, 640 x 480, and the layout-sensitive screens also just
//! above the breakpoints (821 px shell, 704 px dialog width), wide and short (900 x 480), narrow
//! and tall (640 x 760) and at a scale of 1.5.
//!
//! It opens the real `AppWindow` on Slint's testing backend with the software renderer and fills
//! the exported globals (`ShellState`, the page states, `PairState`, `WizardState`, ...)
//! directly, through the same Rust formatters the app uses where a text has one. No coordinator,
//! no backend and no settings file are involved: nothing is wired, so no button does anything
//! and the pictures show the state this file sets.
//!
//! Every screen is also checked through the window: after the screen is set up (and its popup
//! opened by a click on the control, found by its accessible name) the labels the screen is
//! about must be on screen, or the scenario fails. The pictures are for looking at; no pixel is
//! compared.
//!
//! Run (the owner runs it; it needs no library and no network):
//!
//! ```text
//! cargo test -p pleochroma-worker --test gui_screens
//! cargo test -p pleochroma-worker --test gui_screens -- overview pair   (only these screens)
//! cargo test -p pleochroma-worker --test gui_screens -- parts_ overlay_ (only the window checks)
//! ```
//!
//! Arguments that do not start with `-` select screens and checks by name substring. The
//! pictures are written to `<target>/gui-screens/<screen>_<normal|high-contrast>_<w>x<h>.png`
//! (`@<scale>x` is added at a scale other than 1) and every file is announced on standard
//! output.
//!
//! The screens live in `tests/gui_screens/`: `pages.rs` (the pages), `dialogs.rs` (the dialogs
//! and menus), `monitor.rs` (monitor-only access to a remote coordinator). The window checks of
//! the shared parts are in `tests/gui_screens/gui_parts`, those of the overlays in `checks.rs`, those of the
//! dialogs' layout, keyboard and wording in `dialog_checks.rs`, those of the texts, names and
//! sources of the dialogs in `text_checks.rs`, and the list of what every screen must show in
//! `expected.rs`.
//!
//! The dialogs that live inside one page (Rename and Remove access on Devices, Cancel and Delete
//! on Jobs) keep their open state in the page; a screen opens one by clicking the control that
//! opens it, like the two popups below. Their window checks wire the page itself
//! (`tests/gui_screens/gui_pages`).

use pleochroma_net::{messages::PeerRole, pairing::PairingLink};
use pleochroma_worker::{
    control::backend::Capabilities,
    gui::{
        app::{AppWindow, ShaderCardState, ShellState, Theme},
        shell::badge,
        util::mask_link,
    },
};
use slint::{
    ComponentHandle, Image, LogicalPosition, ModelRc, Rgba8Pixel, SharedPixelBuffer, SharedString,
    VecModel,
    platform::{PointerEventButton, WindowEvent},
};
use std::{cell::OnceCell, path::Path, rc::Rc, time::Duration};
use uiprobe::{prelude::*, screenshot};

mod gui_pages;
mod gui_pages_b;
mod gui_pages_cards;
mod gui_pages_library;
mod gui_pages_slp;
mod gui_parts;
mod gui_quit;

mod add_reveal;
mod checks;
mod coordinator_switch;
mod dialog_behavior;
mod dialog_checks;
mod dialogs;
mod expected;
mod join_preparation;
mod monitor;
mod pages;
mod saved_values;
mod settings_writes;
mod shell_checks;
mod shell_wiring;
mod text_checks;

/// A window size in logical pixels and the scale: physical pixels per logical pixel.
type Size = (u32, u32, f32);

/// The two window sizes of every screen: the usual one and the smallest the window allows.
const SIZES: [Size; 2] = [(1180, 760, 1.0), (640, 480, 1.0)];

/// The sizes the layout-sensitive screens also get: just above the shell's breakpoint (820 px),
/// just above the dialogs' (704 px), wide and short, narrow and tall, and a scale of 1.5.
const BREAKPOINTS: [Size; 5] = [
    (821, 640, 1.0),
    (704, 640, 1.0),
    (900, 480, 1.0),
    (640, 760, 1.0),
    (1180, 760, 1.5),
];

/// Physical pixels per logical pixel of the window checks.
const SCALE: f32 = 1.0;

/// How a screen fills the globals: a plain function, or one that takes the numbers that tell
/// the screens of one dialog apart (a settings section, a wizard step and mode, ...).
#[derive(Clone, Copy)]
enum Setup {
    Plain(fn(&AppWindow)),
    One(fn(&AppWindow, i32), i32),
    Two(fn(&AppWindow, i32, i32), i32, i32),
}

impl Setup {
    fn run(self, window: &AppWindow) {
        match self {
            Self::Plain(setup) => setup(window),
            Self::One(setup, a) => setup(window, a),
            Self::Two(setup, a, b) => setup(window, a, b),
        }
    }
}

/// What a screen does after the window has its size (a click that opens a popup). A control that
/// cannot be found is a finding: the picture would show no popup.
type Act = fn(&AppWindow, (u32, u32)) -> Result<(), Finding>;

/// One screen: its file name stem, the state it needs, what it does after the window has its
/// size, and the sizes it is shot at besides the two usual ones.
#[derive(Clone, Copy)]
struct Screen {
    /// The file name stem.
    name: &'static str,
    /// Fills the globals.
    setup: Setup,
    /// Runs once the window has its size, before the picture is taken.
    act: Act,
    /// More sizes than [`SIZES`].
    extra: &'static [Size],
}

/// A screen with nothing to do after the window has its size.
const fn screen(name: &'static str, setup: Setup) -> Screen {
    Screen {
        name,
        setup,
        act: NOTHING,
        extra: &[],
    }
}

/// A screen that is also shot at the sizes around the breakpoints.
const fn sized(name: &'static str, setup: Setup) -> Screen {
    Screen {
        name,
        setup,
        act: NOTHING,
        extra: &BREAKPOINTS,
    }
}

/// A screen whose popup opens by a click on a named control.
const fn popup(name: &'static str, setup: Setup, act: Act) -> Screen {
    Screen {
        name,
        setup,
        act,
        extra: &[],
    }
}

/// The empty `act` of most screens. A closure, not a function: an `Act` must return a result,
/// and a function that always returns `Ok` reads as a needless wrap.
const NOTHING: Act = |_window, _size| Ok(());

/// Every screen, in the order it is taken.
const SCREENS: &[Screen] = &[
    sized("overview", Setup::Plain(pages::overview)),
    screen("devices", Setup::Plain(pages::devices)),
    screen("render_computers", Setup::Plain(pages::render_computers)),
    screen("render_add_dialog", Setup::Plain(pages::render_add_dialog)),
    screen("jobs", Setup::Plain(pages::jobs)),
    screen("library", Setup::Plain(pages::library)),
    screen(
        "library_rendering_only",
        Setup::Plain(pages::library_rendering_only),
    ),
    screen("log", Setup::Plain(pages::log)),
    screen("settings_general", Setup::One(pages::settings_at, 0)),
    screen("settings_network", Setup::One(pages::settings_at, 1)),
    screen(
        "settings_security_remote_admin",
        Setup::Plain(pages::settings_security),
    ),
    screen("settings_performance", Setup::One(pages::settings_at, 3)),
    screen("settings_storage", Setup::One(pages::settings_at, 4)),
    screen("settings_advanced", Setup::One(pages::settings_at, 5)),
    screen(
        "settings_backup_dialog",
        Setup::One(pages::settings_dialog, 1),
    ),
    screen(
        "settings_restore_dialog",
        Setup::One(pages::settings_dialog, 2),
    ),
    screen(
        "settings_confirm_dialog",
        Setup::One(pages::settings_dialog, 3),
    ),
    screen(
        "settings_code_dialog",
        Setup::Plain(pages::settings_code_dialog),
    ),
    screen(
        "help_another_coordinator",
        Setup::Plain(pages::help_another),
    ),
    screen("tools", Setup::Plain(pages::tools)),
    screen("wizard_start", Setup::Two(dialogs::wizard_at, 0, 0)),
    screen("wizard_name", Setup::Two(dialogs::wizard_at, 1, 0)),
    sized("wizard_library", Setup::Two(dialogs::wizard_at, 2, 0)),
    screen(
        "wizard_library_folder",
        Setup::Plain(dialogs::wizard_library_folder),
    ),
    screen(
        "wizard_library_error",
        Setup::Plain(dialogs::wizard_library_error),
    ),
    screen("wizard_network", Setup::Two(dialogs::wizard_at, 3, 0)),
    screen("wizard_rendering", Setup::Two(dialogs::wizard_at, 4, 0)),
    screen("wizard_done", Setup::Two(dialogs::wizard_at, 5, 0)),
    screen(
        "wizard_done_error",
        Setup::Plain(dialogs::wizard_done_error),
    ),
    screen("wizard_monitor_done", Setup::Two(dialogs::wizard_at, 5, 1)),
    sized("pair_phone", Setup::Two(dialogs::pair_at, 0, 1)),
    sized("pair_computer", Setup::Two(dialogs::pair_at, 1, 1)),
    sized("pair_paired", Setup::Two(dialogs::pair_at, 0, 2)),
    screen("pair_expired", Setup::Two(dialogs::pair_at, 0, 3)),
    sized("pair_computer_expired", Setup::Two(dialogs::pair_at, 1, 3)),
    screen("pair_making", Setup::Two(dialogs::pair_at, 0, 0)),
    screen("pair_paused", Setup::Two(dialogs::pair_at, 0, 4)),
    screen("pair_problem", Setup::Two(dialogs::pair_at, 0, 5)),
    screen("pair_removed", Setup::Plain(dialogs::pair_removed)),
    screen("pair_notice", Setup::Plain(dialogs::pair_notice)),
    screen("pair_copied", Setup::Plain(dialogs::pair_copied)),
    sized(
        "add_coordinator_link",
        Setup::Plain(dialogs::add_coordinator_link),
    ),
    screen(
        "add_coordinator_code",
        Setup::Plain(dialogs::add_coordinator_code),
    ),
    screen(
        "add_coordinator_refused",
        Setup::Plain(dialogs::add_coordinator_refused),
    ),
    screen(
        "add_coordinator_error",
        Setup::Plain(dialogs::add_coordinator_error),
    ),
    screen(
        "add_coordinator_busy",
        Setup::Plain(dialogs::add_coordinator_busy),
    ),
    popup(
        "switcher",
        Setup::Plain(dialogs::switcher),
        dialogs::open_switcher,
    ),
    popup(
        "switcher_many",
        Setup::Plain(dialogs::switcher_many),
        dialogs::open_switcher,
    ),
    screen("forget_dialog", Setup::Plain(dialogs::forget_dialog)),
    popup(
        "devices_rename_dialog",
        Setup::Plain(pages::devices),
        dialogs::open_rename,
    ),
    popup(
        "devices_remove_dialog",
        Setup::Plain(pages::devices),
        dialogs::open_remove_access,
    ),
    screen(
        "jobs_cancel_dialog",
        Setup::Plain(dialogs::jobs_cancel_question),
    ),
    popup(
        "jobs_delete_dialog",
        Setup::Plain(dialogs::jobs_deletable),
        dialogs::open_delete_job,
    ),
    popup(
        "more_menu",
        Setup::Plain(pages::overview),
        dialogs::open_more_menu,
    ),
    popup(
        "more_menu_remote",
        Setup::Plain(monitor::monitor_overview),
        dialogs::open_more_menu,
    ),
    screen("shell_starting", Setup::Plain(shell_starting)),
    screen("shell_stopped", Setup::Plain(shell_stopped)),
    screen("shell_problem", Setup::Plain(shell_problem)),
    screen("banner_warning_long", Setup::Plain(banner_warning_long)),
    screen("banner_problem_long", Setup::Plain(banner_problem_long)),
    screen("shader_cache_building", Setup::Plain(shader_cache_building)),
    screen("monitor_overview", Setup::Plain(monitor::monitor_overview)),
    screen("monitor_devices", Setup::Plain(monitor::monitor_devices)),
    screen(
        "monitor_render_computers",
        Setup::Plain(monitor::monitor_render),
    ),
    screen("monitor_jobs", Setup::Plain(monitor::monitor_jobs)),
    screen("monitor_library", Setup::Plain(monitor::monitor_library)),
    screen("monitor_settings", Setup::Plain(monitor::monitor_settings)),
];

/// True when no name was asked for, or one of `wanted` is a part of `name`.
fn selected(wanted: &[String], name: &str) -> bool {
    wanted.is_empty() || wanted.iter().any(|word| name.contains(word.as_str()))
}

/// Resolve these after the profile redirects the environment, just as the real window does.
fn coordinator_paths() -> Vec<std::path::PathBuf> {
    let folder = pleochroma_worker::gui::local::CoordinatorFolder::locate(None)
        .expect("the isolated profile supplies the coordinator folders");
    vec![
        folder.settings_file().to_owned(),
        folder.data_dir().to_owned(),
        folder.pki_dir(),
    ]
}

/// Stops the real shared services of a check before hiding its windows.
fn shutdown_pages() -> Result<(), Finding> {
    use pleochroma_worker::gui::{
        pages::{pair, render_add, settings_remote_admin, worker_mode},
        util::{clipboard_thread, timer, window_worker},
    };
    pair::shutdown();
    render_add::shutdown();
    settings_remote_admin::shutdown();
    worker_mode::shutdown();
    window_worker::shutdown_all();
    timer::shutdown();
    let clipboard_ended = clipboard_thread::shutdown(Duration::from_secs(2));
    gui_parts::hide_windows()?;
    gui_parts::expect(clipboard_ended, "the clipboard helper survived cleanup")
}

/// Closes the check's windows and services even if the scenario panics.
#[derive(Default)]
struct CheckCleanup {
    finished: bool,
}

impl CheckCleanup {
    fn finish(mut self) -> Result<(), Finding> {
        self.finished = true;
        shutdown_pages()
    }
}

impl Drop for CheckCleanup {
    fn drop(&mut self) {
        if !self.finished {
            let _ = shutdown_pages();
        }
    }
}

/// One explicit-quit loop per harness process, initialized after uiprobe installs its backend.
#[derive(Clone, Default)]
struct ScenarioLoop(Rc<OnceCell<Result<(), String>>>);

impl ScenarioLoop {
    fn scenario(
        &self,
        harness: Harness,
        name: &'static str,
        mut run: impl FnMut(&mut Ctx<'_>) -> Result<(), Finding> + 'static,
    ) -> Harness {
        let started = self.clone();
        harness.scenario(name, move |ctx| {
            started.0.get_or_init(start_explicit_quit_loop).as_ref()
                .map_err(|detail| Finding::simple("event loop", detail.clone()))?;
            let cleanup = CheckCleanup::default();
            let result = run(ctx);
            match (result, cleanup.finish()) {
                (Err(mut scenario), Err(closing)) => {
                    scenario.detail = format!(
                        "{}\nCleanup ({}) failed with {}",
                        scenario.detail, closing.check, closing.detail
                    );
                    Err(scenario)
                }
                (Err(finding), Ok(())) | (Ok(()), Err(finding)) => Err(finding),
                (Ok(()), Ok(())) => Ok(()),
            }
        })
    }
}

/// Drains the startup signal and leaves last-window close independent of the event loop.
fn start_explicit_quit_loop() -> Result<(), String> {
    // uiprobe::pump enqueues its own Quit. Auto-quit on hide would add more, making a pump
    // return before callbacks already in the queue. Set the mode once, before any window opens.
    slint::quit_event_loop().map_err(|error| format!("cannot queue the startup quit: {error}"))?;
    slint::run_event_loop_until_quit()
        .map_err(|error| format!("cannot start the explicit-quit event loop: {error}"))
}

fn main() -> ExitCode {
    let harness = Harness::new();
    let guarded = std::rc::Rc::new(std::cell::OnceCell::new());
    let paths = std::rc::Rc::clone(&guarded);
    let mut harness = harness
        .profile(
            Profile::isolated().guard_paths(move || paths.get_or_init(coordinator_paths).clone()),
        )
        .renderer(Renderer::Software)
        .teardown(|| {
            if let Err(finding) = shutdown_pages() {
                eprintln!("gui-screens: cleanup: {}", finding.detail);
            }
        });
    let event_loop = ScenarioLoop::default();
    let out = uiprobe::target_dir!().join("gui-screens");
    // Names given on the command line (without a leading dash) pick screens by substring.
    let wanted: Vec<String> = std::env::args()
        .skip(1)
        .filter(|argument| !argument.starts_with('-'))
        .collect();
    let isolation = "harness_profile_contains_the_coordinator_and_fixture_paths";
    if selected(&wanted, isolation) {
        harness = event_loop.scenario(harness, isolation, move |ctx| {
            let paths = guarded.get().ok_or_else(|| {
                Finding::simple("profile", "the coordinator path guard did not run")
            })?;
            let folder = pleochroma_worker::gui::local::CoordinatorFolder::locate(None)
                .ok_or_else(|| Finding::simple("profile", "the coordinator folder is missing"))?;
            let fixture = pleochroma_worker::test_support::TempDir::new("profile");
            for path in [folder.settings_file(), folder.data_dir(), &folder.pki_dir()] {
                if !paths.iter().any(|guarded| guarded == path) {
                    return Err(Finding::simple(
                        "profile",
                        format!("{} was not guarded", path.display()),
                    ));
                }
            }
            for path in [folder.settings_file(), folder.data_dir(), fixture.path()] {
                if !ctx.profile().contains(path) {
                    return Err(Finding::simple(
                        "profile",
                        format!("{} is outside the isolated profile", path.display()),
                    ));
                }
            }
            Ok(())
        });
    }
    for screen in SCREENS {
        if selected(&wanted, screen.name) {
            let out = out.clone();
            let screen = *screen;
            harness = event_loop.scenario(harness, screen.name, move |_ctx| shoot(&screen, &out));
        }
    }
    // The window checks of the shared Slint parts (`tests/gui_screens/gui_parts`), of the overlays and of the
    // dialogs.
    for &(name, check) in gui_parts::CHECKS
        .iter()
        .chain(gui_pages::CHECKS.iter())
        .chain(gui_pages_cards::CHECKS.iter())
        .chain(gui_pages_b::CHECKS.iter())
        .chain(gui_pages_b::worker_flow::CHECKS.iter())
        .chain(gui_pages_library::CHECKS.iter())
        .chain(gui_pages_slp::CHECKS.iter())
        .chain(gui_quit::CHECKS.iter())
        .chain(add_reveal::CHECKS.iter())
        .chain(checks::CHECKS.iter())
        .chain(dialog_checks::CHECKS.iter())
        .chain(shell_checks::CHECKS.iter())
        .chain(text_checks::CHECKS.iter())
        .chain(shell_wiring::CHECKS.iter())
        .chain(coordinator_switch::CHECKS.iter())
        .chain(saved_values::CHECKS.iter())
        .chain(dialog_behavior::CHECKS.iter())
        .chain(settings_writes::CHECKS.iter())
        .chain(join_preparation::CHECKS.iter())
    {
        if selected(&wanted, name) {
            harness = event_loop.scenario(harness, name, move |_ctx| check());
        }
    }
    harness.run()
}

/// Takes the pictures of one screen (two contrasts, every size), each in a fresh window, and
/// fails when the labels the screen is about are not on screen.
fn shoot(screen: &Screen, out: &Path) -> Result<(), Finding> {
    for high_contrast in [false, true] {
        for &(width, height, scale) in SIZES.iter().chain(screen.extra) {
            let window = AppWindow::new().map_err(|e| {
                Finding::simple("launch", format!("{}: cannot start: {e}", screen.name))
            })?;
            gui_parts::show_window(&window).map_err(|e| {
                Finding::simple("launch", format!("{}: cannot show: {e}", screen.name))
            })?;
            window.global::<Theme>().set_high_contrast(high_contrast);
            screen.setup.run(&window);
            screenshot::set_window_size(window.window(), (width, height), scale);
            pump(300);
            (screen.act)(&window, (width, height))?;
            pump(300);
            expected::check(screen.name, &window, (width, height))?;
            let picture = screenshot::capture(window.window())
                .map_err(|e| Finding::simple("shot", format!("{}: {e}", screen.name)))?;
            let contrast = if high_contrast {
                "high-contrast"
            } else {
                "normal"
            };
            let at_scale = if (scale - 1.0).abs() < f32::EPSILON {
                String::new()
            } else {
                format!("@{scale}x")
            };
            let file = out.join(format!(
                "{}_{contrast}_{width}x{height}{at_scale}.png",
                screen.name
            ));
            picture
                .save_png(&file)
                .map_err(|e| Finding::simple("shot", format!("{}: {e}", screen.name)))?;
            println!(
                "gui-screens: wrote {} ({} x {})",
                file.display(),
                picture.width(),
                picture.height()
            );
            gui_parts::hide_windows()?;
            pump(50);
        }
    }
    Ok(())
}

/// A string for a Slint property.
fn s(text: &str) -> SharedString {
    SharedString::from(text)
}

/// A model for a Slint array property.
fn model<T: Clone + 'static>(items: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(items))
}

/// A stand-in pairing code picture: a 33 x 33 pattern with the three finder squares, black on
/// white (the window draws the white card itself).
fn qr_image() -> Image {
    const N: u32 = 33;
    let mut buffer = SharedPixelBuffer::<Rgba8Pixel>::new(N, N);
    let pixels = buffer.make_mut_slice();
    for y in 0..N {
        for x in 0..N {
            let finder = |cx: u32, cy: u32| {
                let dx = x.abs_diff(cx);
                let dy = y.abs_diff(cy);
                let ring = dx.max(dy);
                (x < cx + 4 && y < cy + 4 && x + 4 > cx && y + 4 > cy) && (ring == 3 || ring <= 1)
            };
            let on = finder(3, 3)
                || finder(N - 4, 3)
                || finder(3, N - 4)
                || (x * 7 + y * 13 + x * y) % 5 < 2;
            let value = if on { 0 } else { 255 };
            if let Some(pixel) = pixels.get_mut((y * N + x) as usize) {
                *pixel = Rgba8Pixel {
                    r: value,
                    g: value,
                    b: value,
                    a: 255,
                };
            }
        }
    }
    Image::from_rgba8(buffer)
}

/// Presses and releases the left button at `(x, y)`.
fn click(window: &AppWindow, x: f32, y: f32) {
    let position = LogicalPosition::new(x, y);
    window
        .window()
        .dispatch_event(WindowEvent::PointerMoved { position });
    window.window().dispatch_event(WindowEvent::PointerPressed {
        position,
        button: PointerEventButton::Left,
    });
    window
        .window()
        .dispatch_event(WindowEvent::PointerReleased {
            position,
            button: PointerEventButton::Left,
        });
    pump(150);
}

/// Clicks the middle of the control whose accessible name is `label`: a popup is opened by what
/// opens it, not by a pixel that a layout change would move. A window with no such control is a
/// finding.
fn click_label(window: &AppWindow, label: &str) -> Result<(), Finding> {
    let found = gui_parts::labelled(window, label);
    let Some(control) = found.first() else {
        return Err(Finding::simple(
            "click",
            format!("the window has no control named {label}"),
        ));
    };
    let at = control.absolute_position();
    let size = control.size();
    click(window, at.x + size.width / 2.0, at.y + size.height / 2.0);
    Ok(())
}

/// A pairing link of `role` for `host`, as the app builds one, with its code masked the way the
/// windows show it (`&t=` and dots): the real format, not a text made up for a picture.
fn masked_link(role: PeerRole, host: &str) -> String {
    let link = PairingLink::new(
        role,
        "Studio coordinator",
        vec![format!("{host}:7878").parse().expect("an address")],
        7879,
        "GW1-abcDEF0123456789",
    )
    .build()
    .expect("a link");
    mask_link(&link)
}

/// The running shell of a local coordinator, showing page `page`. The sidebar counters are made
/// the way the shell makes them (`badge`): 2 devices online, 1 job running and 2 queued.
fn shell(window: &AppWindow, page: i32) {
    let shell = window.global::<ShellState>();
    shell.set_page(page);
    shell.set_status_text(s("Running"));
    shell.set_status_level(0);
    shell.set_running(true);
    shell.set_busy(false);
    shell.set_can_pair(true);
    shell.set_coordinator_name(s("Studio coordinator"));
    shell.set_coordinator_place(s("This computer"));
    shell.set_devices_badge(s(&badge(2)));
    shell.set_jobs_badge(s(&badge(1 + 2)));
}

/// The shell of a remote coordinator opened with monitor access, showing page `page`. The place
/// reads "Remote · <host>" like the app's.
fn shell_remote(window: &AppWindow, page: i32) {
    shell(window, page);
    let shell = window.global::<ShellState>();
    shell.set_remote(true);
    shell.set_status_text(s("Running · remote"));
    shell.set_coordinator_name(s("Garage coordinator"));
    shell.set_coordinator_place(s("Remote \u{b7} 192.168.178.41"));
    shell.set_can_pair(false);
    shell.set_denied_reason(s(Capabilities::monitor().denied_reason()));
    shell.set_banner_text(s("Managing Garage coordinator remotely · Monitor"));
    shell.set_banner_tone(0);
}

/// The Overview page while the coordinator starts.
fn shell_starting(window: &AppWindow) {
    pages::overview(window);
    let shell = window.global::<ShellState>();
    shell.set_status_text(s("Starting\u{2026}"));
    shell.set_status_level(1);
    shell.set_running(false);
    shell.set_busy(true);
}

/// The Overview page while the coordinator is stopped.
fn shell_stopped(window: &AppWindow) {
    pages::overview(window);
    let shell = window.global::<ShellState>();
    shell.set_status_text(s("Stopped"));
    shell.set_status_level(3);
    shell.set_running(false);
    shell.set_can_pair(false);
}

/// The Overview page with a coordinator that has a problem.
fn shell_problem(window: &AppWindow) {
    pages::overview(window);
    let shell = window.global::<ShellState>();
    shell.set_status_text(s("Problem"));
    shell.set_status_level(2);
    shell.set_running(false);
    shell.set_can_pair(false);
}

/// A banner text long enough to wrap on two lines at the smallest window.
pub(crate) const LONG_BANNER: &str = "The library file cannot be read right now, so phones cannot browse designs. Check that the drive it lives on is connected, then open Library and pick the file again.";

/// The Overview page with a long warning banner.
fn banner_warning_long(window: &AppWindow) {
    pages::overview(window);
    let shell = window.global::<ShellState>();
    shell.set_banner_text(s(LONG_BANNER));
    shell.set_banner_tone(1);
}

/// The Overview page with a long problem banner.
fn banner_problem_long(window: &AppWindow) {
    pages::overview(window);
    let shell = window.global::<ShellState>();
    shell.set_banner_text(s(LONG_BANNER));
    shell.set_banner_tone(2);
}

/// The Overview page with the shader-cache card up: 12 of 40 shaders built.
fn shader_cache_building(window: &AppWindow) {
    pages::overview(window);
    let card = window.global::<ShaderCardState>();
    card.set_visible(true);
    card.set_running(true);
    card.set_problem(false);
    card.set_title(s("Building shader cache"));
    card.set_note(s(
        "The graphics card compiles its kernels once. Renders are slower until this ends.",
    ));
    card.set_progress_text(s("12 of 40"));
    card.set_fraction(0.3);
}
