//! Screenshot harness for the mobile UI (custom `main`, `harness = false`): rewrites the
//! mobile screenshots in the workspace's `assets/mobile` folder from the desktop preview.
//!
//! It starts the preview binary (`pleochroma-mobile-preview`) once per shot, on a fresh data
//! directory, with the flags that open the wanted page, tab, sheet and viewport mode, and with
//! `--screenshot` pointing at a scratch file. A shot that finishes and wrote a readable PNG is
//! copied into the output folder; anything else leaves the old file alone.
//!
//! ```text
//! cargo ui-screens-mobile
//! cargo ui-screens-mobile -- phone_light tablet   (only shots whose name contains one of these)
//! ```
//!
//! Arguments that do not start with `-` select shots by name substring.
//!
//! With `PLEOCHROMA_SCREENS_LOOK=1` the run takes the pictures of the `look` module instead,
//! surfaces to look at by eye, into `work/screens/phone`.
//!
//! Environment variables:
//!
//! - `PLEOCHROMA_SCREENS_OUT`: the output folder (default `<manifest>/../../assets/mobile`).
//! - `PLEOCHROMA_SCREENS_SCALE`: the Slint scale factor of the preview window (default 2, so a
//!   390 x 800 phone shot is 780 x 1600 pixels). A `SLINT_SCALE_FACTOR` you set yourself wins.
//! - `PLEOCHROMA_SCREENS_TIMEOUT`: seconds a normal shot may take (default 40); a Render shot
//!   gets 180 s more. A preview that is still running then is killed and the shot fails.
//!
//! A Render shot passes no `--wait`: the preview captures it once the picture is finished. When
//! the picture does not finish in time the preview says so in its log, and the shot fails.
//!
//! Only the PNG files named in [`SHOTS`] are written, and only when their shot succeeded. No
//! file is ever deleted or renamed. Every written file is announced as
//! `ui-screens-mobile: wrote assets/mobile/<name>.png (<w> x <h>)`; the report is in
//! `target/ui-screens-mobile/report.md`. The process exits non-zero when a shot failed.
//!
//! - `PLEOCHROMA_HARNESS_LIBRARY`: a `facet_diagrams.sqlite` to show in the library (the same
//!   variable as the desktop `cargo ui-screens`). It is copied into each shot's data directory
//!   (`files/library/`) and never opened by the harness itself. Without it every shot starts
//!   from an empty library, so `phone_library` and `tablet_library` show the empty state.
//!
//! Every shot starts from a fresh data directory. The design shots open template card 1.
//! The `_hc` shots use the high-contrast theme (`--theme high-contrast`); `phone_cutting_mode`
//! opens Cutting Mode (`--cutting`). The developer shots (`phone_developer`, `phone_log_viewer`,
//! `tablet_developer`) unlock the Developer page (`--developer`), write the preview's sample logs
//! (`--developer-sample-logs`) and open More sub-page 6 or 7 (`--more-page`); `phone_render_preparing`
//! freezes the render at "Building shaders 3 of 18" (`--hold-preparing 3/18`) and waits a fixed time.
//!
//! The preview is a real window (winit with the femtovg renderer). On Linux without a display
//! (`DISPLAY`, `WAYLAND_DISPLAY` and `WAYLAND_SOCKET` all unset, as on a server) the harness
//! starts a virtual X display of its own (`Xvfb`, on the first free number from `:99`), opens
//! every preview on it and stops it at the end. Without `Xvfb` installed the run stops at once
//! and says so (Gentoo: `x11-base/xorg-server` with the `xvfb` USE flag).

mod look;

use std::{
    fmt::Write as _,
    fs,
    path::{Path, PathBuf},
    process::{Command, ExitCode, Stdio},
    time::{Duration, Instant},
};

/// One shot: the file stem and the preview flags that produce it.
struct Shot {
    name: &'static str,
    args: &'static [&'static str],
}

/// A phone, as the preview's `phone` preset (logical px).
const PHONE: &str = "390x800";
/// Seconds a library shot waits: a large library takes a while to open and list.
const LIBRARY_WAIT: &str = "20";
/// The longest the preview waits for a render shot's picture to finish (its
/// `RENDER_SCREENSHOT_LIMIT`); a render shot gets this on top of the normal timeout.
const RENDER_LIMIT: Duration = Duration::from_secs(180);
/// What the preview logs when a render shot's picture did not finish in time.
const UNFINISHED: &str = "the render did not finish in time";
/// Seconds the Cutting Mode shot waits: the preview opens the mode after about a second and
/// the step's diagram is drawn on a background thread.
const CUTTING_WAIT: &str = "5";
/// A tablet in landscape, as the preview's `tablet-land` preset (logical px).
const TABLET: &str = "1280x800";
/// Seconds the Developer and log viewer shots wait: the sample logs are written and listed
/// before the page is drawn.
const DEVELOPER_WAIT: &str = "4";
/// Seconds the frozen "Preparing" render shot waits; the held render never finishes, so the
/// preview saves after this long instead of waiting out its 180 s limit.
const PREPARING_WAIT: &str = "6";

/// Every shot, in the order it is taken.
const SHOTS: [Shot; 23] = [
    Shot {
        name: "phone_design_ray",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--view",
            "render",
            "--engine",
            "ray",
            "--sheet",
            "peek",
        ],
    },
    Shot {
        name: "tablet_design_ray",
        args: &[
            "--size",
            TABLET,
            "--page",
            "design",
            "--template",
            "1",
            "--view",
            "render",
            "--engine",
            "ray",
        ],
    },
    Shot {
        name: "phone_library",
        args: &["--size", PHONE, "--page", "library", "--wait", LIBRARY_WAIT],
    },
    Shot {
        name: "phone_design_solid",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--view",
            "solid",
            "--sheet",
            "peek",
        ],
    },
    Shot {
        name: "phone_design_diagram",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--view",
            "diagram",
            "--sheet",
            "peek",
        ],
    },
    Shot {
        name: "phone_design_render",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--view",
            "render",
            "--engine",
            "path",
            "--sheet",
            "peek",
        ],
    },
    Shot {
        name: "phone_tiers_sheet",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--tab",
            "tiers",
            "--sheet",
            "half",
        ],
    },
    Shot {
        name: "phone_stone",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--tab",
            "stone",
            "--sheet",
            "half",
        ],
    },
    Shot {
        name: "phone_stone_hc",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--tab",
            "stone",
            "--sheet",
            "half",
            "--theme",
            "high-contrast",
        ],
    },
    Shot {
        name: "phone_light",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--tab",
            "light",
            "--sheet",
            "half",
        ],
    },
    Shot {
        name: "phone_checks",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--tab",
            "checks",
            "--sheet",
            "half",
        ],
    },
    Shot {
        name: "phone_cut",
        args: &["--size", PHONE, "--page", "cut", "--template", "1"],
    },
    Shot {
        name: "phone_cut_hc",
        args: &[
            "--size",
            PHONE,
            "--page",
            "cut",
            "--template",
            "1",
            "--theme",
            "high-contrast",
        ],
    },
    Shot {
        name: "phone_cutting_mode",
        args: &[
            "--size",
            PHONE,
            "--page",
            "cut",
            "--template",
            "1",
            "--cutting",
            "--wait",
            CUTTING_WAIT,
        ],
    },
    Shot {
        name: "phone_more",
        args: &["--size", PHONE, "--page", "more"],
    },
    Shot {
        name: "tablet_library",
        args: &[
            "--size",
            TABLET,
            "--page",
            "library",
            "--wait",
            LIBRARY_WAIT,
        ],
    },
    Shot {
        name: "tablet_design_render",
        args: &[
            "--size",
            TABLET,
            "--page",
            "design",
            "--template",
            "1",
            "--view",
            "render",
            "--engine",
            "path",
        ],
    },
    Shot {
        name: "tablet_design_diagram",
        args: &[
            "--size",
            TABLET,
            "--page",
            "design",
            "--template",
            "1",
            "--view",
            "diagram",
        ],
    },
    Shot {
        name: "tablet_cut",
        args: &["--size", TABLET, "--page", "cut", "--template", "1"],
    },
    Shot {
        name: "phone_developer",
        args: &[
            "--size",
            PHONE,
            "--developer",
            "--developer-sample-logs",
            "--more-page",
            "6",
            "--wait",
            DEVELOPER_WAIT,
        ],
    },
    Shot {
        name: "phone_log_viewer",
        args: &[
            "--size",
            PHONE,
            "--developer",
            "--developer-sample-logs",
            "--more-page",
            "7",
            "--wait",
            DEVELOPER_WAIT,
        ],
    },
    Shot {
        name: "phone_render_preparing",
        args: &[
            "--size",
            PHONE,
            "--page",
            "design",
            "--template",
            "1",
            "--view",
            "render",
            "--engine",
            "path",
            "--hold-preparing",
            "3/18",
            "--wait",
            PREPARING_WAIT,
        ],
    },
    Shot {
        name: "tablet_developer",
        args: &[
            "--size",
            TABLET,
            "--developer",
            "--developer-sample-logs",
            "--more-page",
            "6",
            "--wait",
            DEVELOPER_WAIT,
        ],
    },
];

/// The settings of one run.
struct Config {
    out: PathBuf,
    scratch: PathBuf,
    scale: String,
    timeout: Duration,
    library: Option<PathBuf>,
    /// The virtual X display the previews open on (`:99`), when the run had none of its own.
    display: Option<String>,
}

/// A virtual X display for a computer without one: the preview opens a real window.
#[cfg(target_os = "linux")]
mod virtual_display {
    use std::{
        path::Path,
        process::{Child, Command, Stdio},
        time::{Duration, Instant},
    };

    /// The screen of the virtual display, larger than the largest shot (the tablet at scale 2
    /// is 2560 x 1600 pixels).
    const SCREEN: &str = "3840x2400x24";
    /// The display numbers tried, as `xvfb-run -a` does.
    const NUMBERS: std::ops::Range<u32> = 99..120;
    /// How long `Xvfb` may take to open its socket.
    const START: Duration = Duration::from_secs(10);

    /// A running `Xvfb`, stopped when dropped.
    pub struct Xvfb {
        child: Child,
        /// The display name for `DISPLAY` (`:99`).
        pub display: String,
    }

    impl Drop for Xvfb {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
    }

    /// Whether the run has a display of its own to open windows on.
    pub fn has_display() -> bool {
        ["DISPLAY", "WAYLAND_DISPLAY", "WAYLAND_SOCKET"]
            .iter()
            .any(|name| std::env::var_os(name).is_some_and(|value| !value.is_empty()))
    }

    /// Starts `Xvfb` on the first free display number of [`NUMBERS`] and waits for its socket.
    pub fn start() -> Result<Xvfb, String> {
        for number in NUMBERS {
            let socket = format!("/tmp/.X11-unix/X{number}");
            if Path::new(&socket).exists() || Path::new(&format!("/tmp/.X{number}-lock")).exists() {
                continue;
            }
            let display = format!(":{number}");
            let mut child = Command::new("Xvfb")
                .args([display.as_str(), "-screen", "0", SCREEN, "-nolisten", "tcp"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null())
                .spawn()
                .map_err(|error| {
                    format!(
                        "Xvfb cannot be started ({error}); install it (Gentoo: \
                         x11-base/xorg-server with the xvfb USE flag) or run with a display"
                    )
                })?;
            let started = Instant::now();
            loop {
                if Path::new(&socket).exists() {
                    return Ok(Xvfb { child, display });
                }
                // Another server took the number meanwhile: the next one is tried.
                if matches!(child.try_wait(), Ok(Some(_))) {
                    break;
                }
                if started.elapsed() > START {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err(format!(
                        "Xvfb did not open the display {display} within {} s",
                        START.as_secs()
                    ));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Err(format!(
            "no free X display between :{} and :{}",
            NUMBERS.start,
            NUMBERS.end - 1
        ))
    }
}

/// The outcome of one shot, for the report.
struct Outcome {
    name: &'static str,
    result: Result<(u32, u32), String>,
}

fn main() -> ExitCode {
    if let Ok(name) = std::env::var(look::ENV_SHOT) {
        return look::child(&name);
    }
    let filters: Vec<String> = std::env::args()
        .skip(1)
        .filter(|arg| !arg.starts_with('-'))
        .collect();
    let selected: Vec<&Shot> = SHOTS
        .iter()
        .filter(|shot| filters.is_empty() || filters.iter().any(|f| shot.name.contains(f.as_str())))
        .collect();
    if selected.is_empty() && !look::wanted() {
        eprintln!("ui-screens-mobile: no shot matches {filters:?}");
        return ExitCode::FAILURE;
    }

    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let out = std::env::var_os("PLEOCHROMA_SCREENS_OUT").map_or_else(
        || {
            manifest.join(if look::wanted() {
                "../../work/screens/phone"
            } else {
                "../../assets/mobile"
            })
        },
        PathBuf::from,
    );
    let scratch = manifest.join("../../target/ui-screens-mobile");
    let seconds = std::env::var("PLEOCHROMA_SCREENS_TIMEOUT")
        .ok()
        .and_then(|text| text.parse::<u64>().ok())
        .filter(|seconds| *seconds > 0)
        .unwrap_or(40);
    // Lives to the end of `main`: dropping it stops the virtual display.
    #[cfg(target_os = "linux")]
    let xvfb = if virtual_display::has_display() {
        None
    } else {
        match virtual_display::start() {
            Ok(xvfb) => {
                println!(
                    "ui-screens-mobile: no display; the previews open on Xvfb {}",
                    xvfb.display
                );
                Some(xvfb)
            }
            Err(reason) => {
                eprintln!("ui-screens-mobile: no display to open the preview on: {reason}");
                return ExitCode::FAILURE;
            }
        }
    };
    #[cfg(target_os = "linux")]
    let display = xvfb.as_ref().map(|xvfb| xvfb.display.clone());
    #[cfg(not(target_os = "linux"))]
    let display = None;
    let config = Config {
        out,
        scratch,
        scale: std::env::var("PLEOCHROMA_SCREENS_SCALE").unwrap_or_else(|_| "2".to_owned()),
        timeout: Duration::from_secs(seconds),
        library: std::env::var_os("PLEOCHROMA_HARNESS_LIBRARY").map(PathBuf::from),
        display,
    };
    if let Err(error) = fs::create_dir_all(&config.scratch) {
        eprintln!(
            "ui-screens-mobile: cannot create {}: {error}",
            config.scratch.display()
        );
        return ExitCode::FAILURE;
    }

    if look::wanted() {
        return look::take_all(&filters, &config);
    }

    let mut outcomes = Vec::new();
    for shot in selected {
        let result = take(shot, &config);
        match &result {
            Ok((width, height)) => println!(
                "ui-screens-mobile: wrote assets/mobile/{}.png ({width} x {height})",
                shot.name
            ),
            Err(reason) => eprintln!("ui-screens-mobile: {} FAILED: {reason}", shot.name),
        }
        outcomes.push(Outcome {
            name: shot.name,
            result,
        });
    }

    write_report(&config, &outcomes);
    if outcomes.iter().any(|outcome| outcome.result.is_err()) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// Runs the preview for `shot`, checks the picture and copies it into the output folder.
/// Returns the pixel size of the written file.
fn take(shot: &Shot, config: &Config) -> Result<(u32, u32), String> {
    let data = std::env::temp_dir().join(format!(
        "pleochroma-mobile-screens-{}-{}",
        std::process::id(),
        shot.name
    ));
    // A fresh data directory per shot: no settings, no autosave, and either an empty library
    // or a copy of the one named by `PLEOCHROMA_HARNESS_LIBRARY`.
    let _ = fs::remove_dir_all(&data);
    if let Some(library) = &config.library {
        let folder = data.join("files").join("library");
        fs::create_dir_all(&folder)
            .map_err(|e| format!("cannot create {}: {e}", folder.display()))?;
        pleochroma_vault::test_designs::snapshot_library(library, &folder.join("facet_diagrams.sqlite"))
            .map_err(|e| format!("cannot copy the library {}: {e}", library.display()))?;
    }
    let raw = config.scratch.join(format!("{}.png", shot.name));
    let log = config.scratch.join(format!("{}.log", shot.name));
    let _ = fs::remove_file(&raw);

    let is_render = shot
        .args
        .windows(2)
        .any(|pair| pair == ["--view", "render"]);
    let timeout = if is_render {
        config.timeout + RENDER_LIMIT
    } else {
        config.timeout
    };
    // The preview's tracing lines go to stdout, its errors to stderr: both land in the log.
    let stderr = fs::File::create(&log).map_err(|e| format!("cannot create the log: {e}"))?;
    let stdout = stderr
        .try_clone()
        .map_err(|e| format!("cannot share the log: {e}"))?;
    let mut command = Command::new(env!("CARGO_BIN_EXE_pleochroma-mobile-preview"));
    command
        .args(shot.args)
        .arg("--data")
        .arg(&data)
        .arg("--screenshot")
        .arg(&raw)
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));
    if std::env::var_os("SLINT_SCALE_FACTOR").is_none() {
        command.env("SLINT_SCALE_FACTOR", &config.scale);
    }
    if let Some(display) = &config.display {
        command.env("DISPLAY", display);
    }
    let outcome = run_with_timeout(&mut command, timeout);
    let _ = fs::remove_dir_all(&data);
    outcome?;
    if is_render && fs::read_to_string(&log).is_ok_and(|text| text.contains(UNFINISHED)) {
        return Err(format!(
            "the picture did not finish in time (see {})",
            log.display()
        ));
    }

    let (width, height) = image::image_dimensions(&raw)
        .map_err(|e| format!("no readable screenshot (see {}): {e}", log.display()))?;
    fs::create_dir_all(&config.out)
        .map_err(|e| format!("cannot create {}: {e}", config.out.display()))?;
    let target = config.out.join(format!("{}.png", shot.name));
    fs::copy(&raw, &target).map_err(|e| format!("cannot write {}: {e}", target.display()))?;
    Ok((width, height))
}

/// Starts `command` and waits for it; kills it after `timeout`.
fn run_with_timeout(command: &mut Command, timeout: Duration) -> Result<(), String> {
    let mut child = command
        .spawn()
        .map_err(|e| format!("cannot start the preview: {e}"))?;
    let started = Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(status)) => return Err(format!("the preview exited with {status}")),
            Ok(None) if started.elapsed() > timeout => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(format!("timed out after {} s", timeout.as_secs()));
            }
            Ok(None) => std::thread::sleep(Duration::from_millis(100)),
            Err(error) => return Err(format!("cannot wait for the preview: {error}")),
        }
    }
}

/// Writes `target/ui-screens-mobile/report.md`.
fn write_report(config: &Config, outcomes: &[Outcome]) {
    let mut text = String::from("# ui-screens-mobile report\n\n");
    let failed = outcomes.iter().filter(|o| o.result.is_err()).count();
    let _ = writeln!(
        text,
        "{} shots, {} written, {failed} failed. Scale factor {}. Output: {}\n",
        outcomes.len(),
        outcomes.len() - failed,
        config.scale,
        config.out.display()
    );
    for outcome in outcomes {
        match &outcome.result {
            Ok((width, height)) => {
                let _ = writeln!(text, "- {}: ok ({width} x {height})", outcome.name);
            }
            Err(reason) => {
                let _ = writeln!(text, "- {}: FAILED, {reason}", outcome.name);
            }
        }
    }
    if let Err(error) = fs::write(config.scratch.join("report.md"), text) {
        eprintln!("ui-screens-mobile: cannot write the report: {error}");
    }
}
