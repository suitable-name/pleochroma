// No console window in a release build: Rust binaries default to the Windows CONSOLE
// subsystem, and a launch of the `.exe` (Explorer, a shortcut, the Start menu) would open
// an empty console beside the window.
//
// Debug builds keep the console so `cargo run` shows panics and `tracing` output. A release
// build has no stderr. `install_panic_logger` therefore writes to a file, and so does
// `install_tracing_subscriber` when the program was started with `--log`; without it the
// messages of a release build are lost.
//
// No effect on non-Windows targets: the attribute is Windows-specific.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod crash_log;
mod info_request;
mod startup_failure;

use std::{
    fs::{File, OpenOptions},
    path::PathBuf,
    process::ExitCode,
};

/// The first of `places` that opens, created or appended to. Opens nothing when `enabled` is
/// false.
fn log_file(enabled: bool, mut places: impl Iterator<Item = PathBuf>) -> Option<File> {
    if !enabled {
        return None;
    }
    places.find_map(|path| OpenOptions::new().create(true).append(true).open(path).ok())
}

/// Installs the `tracing` subscriber: stderr, plus a log file when the app was started with
/// `--log`.
///
/// Without a subscriber every `tracing` event is lost, the GPU backend's device-lost messages
/// included, and `RUST_LOG` has no effect. The default filter is `warn`, with `info` for
/// `pleochroma` and `pleochroma_cut`; `RUST_LOG` overrides it.
///
/// Without `--log` no file is created. The file goes beside the executable, or into the temp
/// directory when that is not writable. A failed setup never stops the app: it falls back to
/// stderr.
fn install_tracing_subscriber(log_enabled: bool) {
    use tracing_subscriber::{EnvFilter, fmt, layer::SubscriberExt, util::SubscriberInitExt as _};

    let filter = EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| EnvFilter::new("warn,pleochroma=info,pleochroma_cut=info"));

    // Only a run started with `--log` writes the log file; the panic log is separate and
    // exists only after a crash.
    let file = log_file(log_enabled, crash_log::places("pleochroma-cut.log"));

    let stderr_layer = fmt::layer().with_writer(std::io::stderr).with_target(true);
    // `with_ansi(false)`: color escape codes have no business in a plain-text log
    // file a user might open in Notepad.
    let file_layer = file.map(|file| {
        fmt::layer()
            .with_writer(file)
            .with_ansi(false)
            .with_target(true)
    });

    let _ = tracing_subscriber::registry()
        .with(filter)
        .with(stderr_layer)
        .with(file_layer)
        .try_init();
}

/// Writes panics to a file: a release build has no console for them.
///
/// A panic is not a `tracing` event, so a panic on a background thread would otherwise leave
/// no trace. Chains to the previous hook, so a debug build still prints to its console.
/// Failing to write the log is ignored: a panic handler that panics is worse than silence.
fn install_panic_logger() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let what = format!(
            "thread: {}\n{info}\nbacktrace: {}",
            thread.name().unwrap_or("<unnamed>"),
            std::backtrace::Backtrace::force_capture()
        );
        crash_log::append(&what);

        previous(info);
    }));
}

/// Points the GPU driver's pipeline cache at `<cache>/pleochroma/pipeline_cache`.
///
/// Without it every start recompiles the megakernel before the first pixel. Must run before the
/// first renderer is created; a no-op when no variable names an absolute folder.
///
/// While the RADV scheduler workaround is active (`ACO_DEBUG` names it) the folder is
/// `pipeline_cache-<value>`, so a pipeline compiled with the stock scheduler is never reused
/// with the workaround.
#[cfg(feature = "gpu")]
fn enable_gpu_pipeline_cache() {
    use pleochroma::renderer::gpu_driver::{
        pipeline_cache_folder, platform_cache_dir, workaround_active,
    };
    let Some(base) = platform_cache_dir() else {
        return;
    };
    let dir = base
        .join("pleochroma")
        .join(pipeline_cache_folder(workaround_active()));
    if pleochroma::renderer::gpu::pipeline_cache::set_pipeline_cache_dir(dir.clone()) {
        tracing::info!(dir = %dir.display(), "GPU pipeline cache directory set");
    }
}

fn main() -> ExitCode {
    // First of all, so that a panic of any later step leaves a trace.
    install_panic_logger();
    // `--help` and `--version` answer and exit before anything else: no RADV restart wait, no
    // Slint, no GPU. A release build has no console, so the answer finds its own way out.
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if let Some(shown) = info_request::answer_if_requested(args.iter().cloned()) {
        // No channel is left to say it on, so the exit code does.
        return if shown {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }
    // SAFETY: before this only the panic hook was installed, which touches the environment only
    // when a panic is written, and the information check only scans arguments. The process is
    // still single-threaded and Slint and Vulkan have yet to initialize.
    let radv_status = unsafe { pleochroma_cut::gui::radv_workaround::apply_at_startup(&args) };
    // The app's estimator is `Estimator::APP_DEFAULT`, set before any GPU work, warm-up or frame.
    pleochroma::optics::raytracer::set_default_estimator(
        pleochroma::optics::raytracer::Estimator::APP_DEFAULT,
    );
    // A `ui-harness` build started as the app: real file dialogs, clipboard, opener and
    // library (the harness itself never runs `main`). Before anything reads the library path.
    #[cfg(feature = "ui-harness")]
    pleochroma_cut::harness_support::disarm_seams();
    // SAFETY: the tracing subscriber, the pipeline cache, the window and every worker thread
    // come later (only the panic hook, which reads the environment only when a panic is written,
    // the argument check and the single-threaded RADV step ran;
    // `tests/startup_environment.rs` pins the order), so nothing else can be reading or writing
    // the process environment.
    unsafe { pleochroma_cut::gui::preferences::apply_saved_ui_scale() };
    install_tracing_subscriber(pleochroma_cut::gui::startup_file::has_log_flag(&args));
    pleochroma_cut::gui::radv_workaround::log_startup_status(&radv_status);
    #[cfg(feature = "gpu")]
    enable_gpu_pipeline_cache();
    // `pleochroma-cut <file>` (what an OS "open with" or double-click association
    // runs) opens that file once the window is up; flags such as `--log` are skipped.
    if let Some(path) = pleochroma_cut::gui::startup_file::path_from_args(args.iter().cloned()) {
        pleochroma_cut::gui::startup_file::request_open_at_startup(path);
    }
    match pleochroma_cut::gui::run_gui_with_args(&args) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            startup_failure::tell(&error);
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::log_file;

    #[test]
    fn a_log_file_exists_only_when_it_was_asked_for() {
        let dir = tempfile::tempdir().unwrap();
        let unasked = dir.path().join("a.log");
        assert!(log_file(false, [unasked.clone()].into_iter()).is_none());
        assert!(!unasked.exists());
        let bad = dir.path().join("missing").join("a.log");
        let good = dir.path().join("b.log");
        assert!(log_file(true, [bad, good.clone()].into_iter()).is_some());
        assert!(good.exists());
        assert!(log_file(true, std::iter::empty()).is_none());
    }
}
