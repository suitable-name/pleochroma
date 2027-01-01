//! The saved UI scale reaches the scale factor of a real window.
//!
//! Slint's testing backend (the UI harness) never reads `SLINT_SCALE_FACTOR`; only the winit
//! backend does, when it creates a window. So this target starts itself again as a child with
//! its own settings folder; the child runs the start-up step of `main`
//! (`apply_saved_ui_scale`), shows a main window on winit with the software renderer and
//! prints the window's scale factor. Without a display it reports a skip.
//!
//! `harness = false`: winit wants the process's main thread.

use std::{
    path::{Path, PathBuf},
    process::{Command, ExitCode},
    time::Duration,
};

use pleochroma_cut::MainWindow;
use pleochroma_cut_test_support::{
    libtest_args::{Outcome, TestArgs, result_text},
    skip,
};
use slint::{ComponentHandle, winit_030::WinitWindowAccessor};

/// Set in the child process.
const CHILD: &str = "PLEOCHROMA_STARTUP_SCALE_CHILD";
const NAME: &str = "the_saved_ui_scale_is_the_scale_of_the_window";
/// Timer turns (20 ms each) the child gives winit to create the window before it gives up.
const MAX_TURNS: u32 = 1500;

/// Shows one window after the start-up step and prints its scale factor.
fn child() -> ExitCode {
    // SAFETY: the first thing this process does; no other thread exists yet.
    unsafe { pleochroma_cut::gui::preferences::apply_saved_ui_scale() };
    let ui = match MainWindow::new() {
        Ok(ui) => ui,
        Err(error) => {
            eprintln!("no window: {error}");
            return ExitCode::FAILURE;
        }
    };
    let weak = ui.as_weak();
    let mut turns = 0;
    let timer = slint::Timer::default();
    timer.start(
        slint::TimerMode::Repeated,
        Duration::from_millis(20),
        move || {
            turns += 1;
            let Some(ui) = weak.upgrade() else { return };
            let created = ui.window().has_winit_window();
            if created {
                println!("scale={}", ui.window().scale_factor());
            }
            if (created || turns >= MAX_TURNS)
                && let Err(error) = slint::quit_event_loop()
            {
                eprintln!("cannot quit: {error}");
            }
        },
    );
    match ui.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("the window did not run: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The settings file the app reads when its configuration variables point at `root`.
fn settings_file(root: &Path) -> PathBuf {
    let config = if cfg!(target_os = "macos") {
        root.join("Library").join("Application Support")
    } else {
        root.to_path_buf()
    };
    config.join("pleochroma-cut").join("settings.toml")
}

/// The scale factor of the child's window with `saved_percent` in the settings file and
/// `explicit` as the user's own `SLINT_SCALE_FACTOR`.
fn window_scale(saved_percent: u16, explicit: Option<&str>) -> String {
    let profile = tempfile::tempdir().expect("a scratch profile");
    let settings = settings_file(profile.path());
    std::fs::create_dir_all(settings.parent().expect("the file has a folder"))
        .expect("the settings folder");
    std::fs::write(
        &settings,
        format!("[settings]\nui_scale_percent = {saved_percent}\n"),
    )
    .expect("the settings file");
    let mut command = Command::new(std::env::current_exe().expect("this test's own path"));
    // X11 looks for its cookie under `HOME`, which the child gets a scratch one of.
    if std::env::var_os("XAUTHORITY").is_none()
        && let Some(home) = std::env::var_os("HOME")
    {
        command.env("XAUTHORITY", PathBuf::from(home).join(".Xauthority"));
    }
    command
        .env(CHILD, "1")
        .env("APPDATA", profile.path())
        .env("XDG_CONFIG_HOME", profile.path())
        .env("HOME", profile.path())
        .env("SLINT_BACKEND", "winit-software")
        .env_remove("SLINT_SCALE_FACTOR");
    if let Some(factor) = explicit {
        command.env("SLINT_SCALE_FACTOR", factor);
    }
    let output = command.output().expect("the child starts");
    let text = String::from_utf8_lossy(&output.stdout);
    text.lines()
        .find_map(|line| line.strip_prefix("scale="))
        .unwrap_or_else(|| {
            panic!(
                "the child showed no window ({}): {}",
                output.status,
                String::from_utf8_lossy(&output.stderr)
            )
        })
        .to_owned()
}

/// Whether a window can be opened here.
fn has_display() -> bool {
    cfg!(any(target_os = "windows", target_os = "macos"))
        || ["DISPLAY", "WAYLAND_DISPLAY"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
}

fn main() -> ExitCode {
    if std::env::var_os(CHILD).is_some() {
        return child();
    }
    let args = match TestArgs::parse(std::env::args().skip(1)) {
        Ok(args) => args,
        Err(error) => {
            eprintln!("{error}");
            return ExitCode::FAILURE;
        }
    };
    if args.list() {
        if args.runs(NAME) {
            println!("{NAME}: test");
        }
        return ExitCode::SUCCESS;
    }
    if !args.runs(NAME) {
        println!("{}", result_text(NAME, Outcome::FilteredOut));
        return ExitCode::SUCCESS;
    }
    let outcome = if has_display() {
        // The panic hook has printed the message of a failed check.
        if std::panic::catch_unwind(check).is_ok() {
            Outcome::Passed
        } else {
            Outcome::Failed
        }
    } else {
        skip::report(NAME, "there is no display to open a window on");
        Outcome::Passed
    };
    println!("{}", result_text(NAME, outcome));
    if outcome == Outcome::Failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// The test itself.
fn check() {
    // Two saved values, so that a system scale equal to one of them cannot pass both.
    assert_eq!(window_scale(150, None), "1.5", "the saved 150 %");
    assert_eq!(window_scale(175, None), "1.75", "the saved 175 %");
    assert_eq!(
        window_scale(150, Some("1.25")),
        "1.25",
        "the user's own variable wins over the saved scale"
    );
}
