//! The pictures of phone surfaces to look at by eye (no assets): `PLEOCHROMA_SCREENS_LOOK=1`
//! makes `ui_screens` take these instead of its shots, into `work/screens/phone`.
//!
//! Each picture is one process of this test binary. It starts the app on a fresh data directory
//! with template card 1, and after [`STAGE_AFTER`] writes the state to photograph into the
//! window's models, so that no state depends on a measurement or a gesture.

use std::{
    path::PathBuf,
    process::{Command, ExitCode},
    sync::Arc,
    time::Duration,
};

use pleochroma_editor::manipulate::{handles::HandleAvailability, text::handle_select_hint_for};
use pleochroma_mobile_android::{
    AppWindow, PleoFigure, PropsModel, Shell, ViewportModel,
    platform_desktop::DesktopPlatform,
    run::{RunOptions, run_staged},
};
use pleochroma_mobile_core::{
    diagnostics::exit::process_start,
    layout::Destination,
    platform::{AppDirs, Platform},
};
use slint::{Color, ComponentHandle as _, ModelRc, VecModel};

use super::{Config, run_with_timeout};

/// Set by the parent: the picture this process takes.
pub const ENV_SHOT: &str = "PLEOCHROMA_SCREENS_SHOT";
/// Set by the parent: the file it writes.
const ENV_FILE: &str = "PLEOCHROMA_SCREENS_FILE";
/// Set by the parent: the app's data directory.
const ENV_DATA: &str = "PLEOCHROMA_SCREENS_DATA";
/// When the state is written: the template is solved and drawn by then.
const STAGE_AFTER: Duration = Duration::from_secs(4);
/// When the window is captured.
const CAPTURE_AFTER: Duration = Duration::from_secs(6);
/// When the picture that measures first is captured: the measurement traces many rays.
const MEASURE_AFTER: Duration = Duration::from_secs(120);
/// The caption of a card scored under a map with a long file name.
const LONG_MAP: &str = "Under studio_small_two_softboxes_evening_4k.hdr, head shadow 16\u{b0}";
/// The help text of the Backdrop block, as `light_tab.slint` words it.
const BACKDROP_HELP: &str = "Backdrop: the surface the stone lies on, lit by the lighting and seen both around the stone and through its windows. Under the Grading Tray and the Contrast View it stays behind the stone in every view. As Lit: the lighting's own ground; with As Lit, the Grading Tray has no light from behind the stone, so windows look black. Black: velvet, 2% reflectance. Gray: an 18% gray card. White: paper, 90% reflectance, the default.";

/// One picture: its file stem, window size, Design tab, sheet detent, viewport mode and state.
struct Look {
    name: &'static str,
    size: (f32, f32),
    tab: i32,
    sheet: i32,
    view: i32,
    stage: fn(&AppWindow),
}

const fn look(name: &'static str, size: (f32, f32), stage: fn(&AppWindow)) -> Look {
    Look {
        name,
        size,
        tab: 0,
        sheet: 0,
        view: 0,
        stage,
    }
}

const fn on_tab(mut shot: Look, tab: i32, sheet: i32) -> Look {
    shot.tab = tab;
    shot.sheet = sheet;
    shot
}

/// Every picture. The narrow card stands in for a large system font, which a test cannot set.
const LOOKS: [Look; 8] = [
    look("phone_card_long_map", (390.0, 800.0), card_long_map),
    look("phone_card_long_map_narrow", (300.0, 800.0), card_long_map),
    look("phone_numbers_out_of_date", (390.0, 800.0), out_of_date),
    on_tab(
        look(
            "phone_numbers_out_of_date_checks",
            (390.0, 800.0),
            out_of_date,
        ),
        3,
        2,
    ),
    // Tall, so that the whole tab is in the picture; the width decides how the caption wraps.
    on_tab(look("phone_checks_caption", (390.0, 1800.0), measure), 3, 2),
    on_tab(
        look("phone_backdrop_help_narrow", (320.0, 700.0), backdrop_help),
        2,
        2,
    ),
    look("phone_hidden_handle", (390.0, 800.0), hidden_handle),
    look("phone_hidden_handle_narrow", (320.0, 700.0), hidden_handle),
];

/// Whether this run takes the pictures to look at.
pub fn wanted() -> bool {
    std::env::var_os("PLEOCHROMA_SCREENS_LOOK").is_some_and(|value| value == "1")
}

/// Takes every picture whose name matches `filters`, each in a process of its own.
pub fn take_all(filters: &[String], config: &Config) -> ExitCode {
    let mut failed = false;
    for shot in LOOKS
        .iter()
        .filter(|shot| filters.is_empty() || filters.iter().any(|f| shot.name.contains(f.as_str())))
    {
        match take(shot, config) {
            Ok(()) => println!(
                "ui-screens-mobile: wrote work/screens/phone/{}.png",
                shot.name
            ),
            Err(reason) => {
                eprintln!("ui-screens-mobile: {} FAILED: {reason}", shot.name);
                failed = true;
            }
        }
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn take(shot: &Look, config: &Config) -> Result<(), String> {
    std::fs::create_dir_all(&config.out)
        .map_err(|e| format!("cannot create {}: {e}", config.out.display()))?;
    let file = config.out.join(format!("{}.png", shot.name));
    let data = std::env::temp_dir().join(format!(
        "pleochroma-mobile-look-{}-{}",
        std::process::id(),
        shot.name
    ));
    let _ = std::fs::remove_dir_all(&data);
    let program = std::env::current_exe().map_err(|e| format!("no path of this binary: {e}"))?;
    let mut command = Command::new(program);
    command
        .env(ENV_SHOT, shot.name)
        .env(ENV_FILE, &file)
        .env(ENV_DATA, &data);
    if std::env::var_os("SLINT_SCALE_FACTOR").is_none() {
        command.env("SLINT_SCALE_FACTOR", &config.scale);
    }
    if let Some(display) = &config.display {
        command.env("DISPLAY", display);
    }
    let started = std::time::SystemTime::now();
    let outcome = run_with_timeout(&mut command, config.timeout + MEASURE_AFTER);
    let _ = std::fs::remove_dir_all(&data);
    outcome?;
    let written = std::fs::metadata(&file)
        .and_then(|meta| meta.modified())
        .map_err(|e| format!("no screenshot: {e}"))?;
    // An older file at the same place is not this run's picture.
    if written < started - Duration::from_secs(2) {
        return Err("no screenshot was written".to_owned());
    }
    Ok(())
}

/// The child process: runs the app, stages the state of the picture `name` and captures it.
pub fn child(name: &str) -> ExitCode {
    let Some(shot) = LOOKS.iter().find(|shot| shot.name == name) else {
        eprintln!("no picture called {name:?}");
        return ExitCode::FAILURE;
    };
    let (Some(file), Some(data)) = (std::env::var_os(ENV_FILE), std::env::var_os(ENV_DATA)) else {
        eprintln!("{ENV_FILE} and {ENV_DATA} must be set");
        return ExitCode::FAILURE;
    };
    let data = PathBuf::from(data);
    let platform: Arc<dyn Platform> = Arc::new(DesktopPlatform::new(AppDirs {
        files: data.join("files"),
        cache: data.join("cache"),
    }));
    let _ = process_start(&platform);
    let capture = if shot.name == "phone_checks_caption" {
        MEASURE_AFTER
    } else {
        CAPTURE_AFTER
    };
    let options = RunOptions {
        initial_size: Some(shot.size),
        destination: Some(Destination::Design),
        screenshot: Some(PathBuf::from(file)),
        screenshot_delay: Some(capture),
        template: Some(1),
        tab: Some(shot.tab),
        sheet: Some(shot.sheet),
        view: Some(shot.view),
        ..RunOptions::default()
    };
    match run_staged(&platform, &options, STAGE_AFTER, shot.stage) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("the app failed: {error}");
            ExitCode::FAILURE
        }
    }
}

fn row(name: &str, short: &str, value: &str) -> PleoFigure {
    PleoFigure {
        name: name.into(),
        short: short.into(),
        value: value.into(),
        delta: "".into(),
        part: 0.5,
        ink: Color::from_rgb_u8(0x22, 0xc5, 0x8b),
        trend: 0,
        flag: false,
    }
}

/// Six figures on the card, opened.
fn figures(window: &AppWindow) {
    let rows = vec![
        row("Brilliance", "Bril", "55 %"),
        row("Fire", "Fire", "7.3 %"),
        row("Scintillation", "Scint", "41 %"),
        row("Windowing", "Wind", "12 %"),
        row("Extinction", "Ext", "32 %"),
        row("Contrast", "Con", "47"),
    ];
    window
        .global::<PropsModel>()
        .set_picture_card_rows(ModelRc::new(VecModel::from(rows)));
    window.global::<ViewportModel>().set_figures_folded(false);
}

fn card_long_map(window: &AppWindow) {
    figures(window);
    let props = window.global::<PropsModel>();
    props.set_picture_card_notice("".into());
    props.set_picture_card_caption(LONG_MAP.into());
}

fn out_of_date(window: &AppWindow) {
    figures(window);
    let props = window.global::<PropsModel>();
    props.set_picture_card_notice("Numbers are out of date".into());
    props.set_metrics_state(3);
}

fn measure(window: &AppWindow) {
    window.global::<PropsModel>().invoke_metrics_compute();
}

fn backdrop_help(window: &AppWindow) {
    let shell = window.global::<Shell>();
    shell.set_info_title("Backdrop".into());
    shell.set_info_body(BACKDROP_HELP.into());
    shell.set_info_visible(true);
}

/// The handles A and I of a facet looked at head on, and the line that says why D is missing.
fn hidden_handle(window: &AppWindow) {
    let view = window.global::<ViewportModel>();
    let shown = HandleAvailability {
        angle: true,
        depth: false,
        index: true,
    };
    view.set_hint_text(handle_select_hint_for("T", shown).into());
    view.set_handles_visible(true);
    view.set_angle_visible(true);
    view.set_depth_visible(false);
    view.set_index_visible(true);
    view.set_anchor_x(160.0);
    view.set_anchor_y(220.0);
    view.set_angle_x(220.0);
    view.set_angle_y(160.0);
    view.set_angle_len(84.9);
    view.set_angle_deg(-45.0);
    view.set_index_x(90.0);
    view.set_index_y(180.0);
    view.set_index_len(80.6);
    view.set_index_deg(-150.3);
}
