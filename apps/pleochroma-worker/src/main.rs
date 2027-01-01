//! `pleochroma-worker` CLI entry point. See `lib.rs` for the crate-level design notes and
//! `cli::HelpTopic`/its `USAGE_*` constants for full command-line help.
//!
//! On Windows, a build with the `gui` feature is a Windows-subsystem program (no console of
//! its own); `pleochroma-worker-console` (packaged as `pleochroma-worker.com`) is the
//! console twin that hands a command line to it. See `build.rs`. Without `gui` the binary
//! keeps its console, exactly as before.
//!
//! A Windows-subsystem program is not attached to the console of its parent, and console
//! control events (Ctrl-C, Ctrl-Break, closing the window) reach only attached processes. So a
//! headless run attaches to the console of its parent (`cli::run_after_attach`, which calls
//! `AttachConsole(ATTACH_PARENT_PROCESS)`) before any Ctrl-C handler is installed; a window run
//! does not. Attaching changes no standard handle: the twin passes its own on at start, and
//! nothing here frees, allocates or redirects a console. An attach that fails because the
//! process already has a console, or because the parent has none, is not an error.
//!
//! With `gui`, a bare command line opens the coordinator window (`gui::app::run_with_instance`);
//! every command runs headless, and gives `--headless` to say so (a command without it still
//! runs, with a deprecation warning).
//!
//! Startup parses the flags and command before it changes the GPU environment. The window and
//! commands that can render (`render`, `serve`, `join`) apply the workaround before starting
//! logging or update checks. Help, the version, the licenses and headless usage errors start
//! none of these. An invalid workaround switch for a window start is reported to its log.
#![cfg_attr(all(windows, feature = "gui"), windows_subsystem = "windows")]

use pleochroma_worker::cli::{self, Command, ConsoleStep, StartSteps, UpdateCheck, WindowEnd};
use tracing_subscriber::{EnvFilter, prelude::*};

/// The folder the log file goes in, or `None` for no file.
///
/// The window logs to `logs/` in its data folder. A headless run has no data folder of its own:
/// it writes a file only when `--config <file>` names one and the parsed command is `serve` or
/// `join` (`long`: [`cli::Command::runs_long`]), the commands that run for a long time. Any
/// other command (`cert issue-token --config`), a help page and a usage error are answered
/// before this is asked and create no folder and no file. In both cases the data folder is the
/// one the settings file chooses, when it chooses one (read without touching the file), and the
/// folder of the settings file otherwise.
fn log_directory(
    globals: &cli::GlobalFlags,
    window: bool,
    long: bool,
) -> Option<std::path::PathBuf> {
    use pleochroma_worker::settings::{CoordinatorSettings, log::log_dir};
    if !cli::wants_log_file(window, long) {
        return None;
    }
    let (file, default_dir) = cli::settings_location(globals, window)?;
    let chosen = CoordinatorSettings::peek(&file)
        .map_or_else(|| default_dir.clone(), |s| s.data_dir(&default_dir));
    Some(log_dir(&chosen))
}

/// Installs the tracing subscriber, in every build: the console lines (scrubbed of tokens,
/// pairing links and private keys) on `stream`, the ring buffer the Log page and a remote
/// administrator read, and a daily log file in `log_dir` (when there is one and it can be
/// written). `stream` comes from [`cli::Command::log_stream`]: a one-shot command keeps standard output
/// for its result.
fn install_tracing(log_dir: Option<&std::path::Path>, stream: cli::LogStream) {
    use pleochroma_worker::settings::log::{file_layer, ring_layer};
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    // The file writer is optional; when it cannot start, the reason is logged once below, with the
    // subscriber up, so the console and the Log page say that the file log is off.
    // One layer builds and scrubs the line once and hands it to the console, the ring and the file.
    let mut ring = ring_layer().with_console(stream);
    let mut file_error = None;
    if let Some(dir) = log_dir {
        match file_layer(dir) {
            Ok(sink) => ring = ring.with_file(sink),
            Err(error) => file_error = Some(error),
        }
    }
    let registry = tracing_subscriber::registry().with(filter).with(ring);
    if registry.try_init().is_ok()
        && let Some(error) = file_error
    {
        tracing::warn!("the log file is off: {error}");
    }
}

/// Points the GPU driver's pipeline cache at `<cache>/pleochroma/pipeline_cache`, so the
/// megakernel is not recompiled on every start. Must run before the first renderer is
/// created; a no-op without a cache folder.
///
/// While the RADV scheduler workaround is in force the folder is `pipeline_cache-<value>`,
/// so a pipeline compiled with the stock scheduler is never served to a run with the
/// workaround.
///
/// The cache folder is the platform's per-user one (`%LOCALAPPDATA%`, `~/Library/Caches`,
/// `$XDG_CACHE_HOME` or `~/.cache`), the same rule as the CLI's; an empty `XDG_CACHE_HOME`
/// counts as unset, so the cache never lands relative to the folder the worker started in.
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

/// Takes the RADV workaround switch out of `argv` (pure: nothing is applied yet). An error is
/// the message of a bad flag value, or of a bad variable where the switch acts.
fn take_radv_setting(argv: &mut Vec<String>) -> Result<Option<bool>, String> {
    pleochroma_worker::radv_workaround::take_setting(
        argv,
        std::env::var_os(pleochroma_worker::radv_workaround::ENV).as_deref(),
    )
}

/// Runs `serve` headless until Ctrl-C or SIGTERM, then shuts it down (see
/// `pleochroma_worker::serve::run_until`) and returns, so the process exits with status 0.
///
/// If the signal handler cannot be installed, a warning is logged and `serve` runs until it
/// is killed, as before.
fn run_serve_until_signal(args: &pleochroma_worker::cli::ServeArgs) -> Result<(), String> {
    let (stop_tx, stop_rx) = std::sync::mpsc::channel::<()>();
    if let Err(e) = ctrlc::set_handler(move || {
        let _ = stop_tx.send(());
    }) {
        tracing::warn!("could not install the Ctrl-C / SIGTERM handler ({e}); stop with kill");
    }
    pleochroma_worker::serve::run_until(args, move || {
        if stop_rx.recv().is_ok() {
            return;
        }
        // No handler: wait for the process to be killed.
        loop {
            std::thread::park();
        }
    })
}

/// Runs `serve`. With `--config <file>` it starts from the settings in the file, the way the
/// window does, with the flags of the line laid over them, and the settings are the live ones of
/// the process (name, discovery, pairing, remote administration and the rest); a file that is
/// missing, reset or unreadable is reported in the log and the defaults of the settings are used.
/// Without `--config` the arguments parsed from the line (`parsed`) run as they are.
/// `after_serve` is the line after the word `serve`.
fn run_serve(
    parsed: pleochroma_worker::cli::ServeArgs,
    config: Option<&std::path::Path>,
    after_serve: &[String],
) -> Result<(), String> {
    let args = if config.is_some() {
        let start = cli::serve_start(after_serve, config)?;
        if let Some(notice) = &start.notice {
            tracing::warn!("{notice}");
        }
        start.args
    } else {
        parsed
    };
    run_serve_until_signal(&args)
}

/// Where a start failure goes: standard error for a headless run, the log and a native message
/// box for a window run (see [`cli::report_start_failure`]).
struct SystemSink;

impl cli::FailureSink for SystemSink {
    fn stderr(&self, text: &str) {
        eprint!("{text}");
    }

    fn log_error(&self, text: &str) {
        tracing::error!("{text}");
    }

    fn dialog(&self, text: &str) {
        #[cfg(feature = "gui")]
        {
            // The window failed to start, so no window can show this: the platform's own
            // message box, through the dialog crate the folder pickers already use.
            let _ = rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Pleochroma")
                .set_description(text)
                .set_buttons(rfd::MessageButtons::Ok)
                .show();
        }
        #[cfg(not(feature = "gui"))]
        let _ = text;
    }
}

/// Opens the coordinator window and says how it ended (the exit status follows from it, see
/// [`cli::window_exit_code`]).
///
/// Headless output (the other commands) writes to the standard handles the process was
/// started with. On Windows the console twin passes its own handles to this Windows-subsystem
/// program, and nothing here frees, allocates or redirects a console, so they stay valid.
#[cfg(feature = "gui")]
fn run_window(globals: &cli::GlobalFlags) -> WindowEnd {
    use pleochroma_worker::gui::{
        app::{
            self, GuiError, GuiOptions,
            session_end::{self, Startup},
        },
        local::CoordinatorFolder,
    };
    // One window per data folder: a second start brings the first window forward and
    // exits (an auto-start with `--minimized` only asks, so a login never pops a window up).
    // A first window that is quitting is waited for instead.
    let guard = if let Some(folder) = CoordinatorFolder::locate(globals.config.as_deref()) {
        match session_end::claim_window(
            folder.data_dir(),
            !globals.minimized,
            session_end::CLOSING_HOLDER_LIMIT,
        ) {
            Ok(Startup::Open(guard)) => guard,
            Ok(Startup::Leave) => return WindowEnd::Closed,
            Err(message) => return WindowEnd::Failed(message.to_owned()),
        }
    } else {
        None
    };
    // A failed window run is reported by `cli::window_exit_code` (the log and a message box,
    // not standard error: a window run may have none).
    match app::run_with_instance(&GuiOptions::from(globals), guard) {
        Ok(()) => WindowEnd::Closed,
        Err(GuiError::NoDisplay(detail)) => WindowEnd::NoDisplay(detail),
        Err(GuiError::Failed(message)) => WindowEnd::Failed(message),
    }
}

/// Prints `error: <message>` and exits with status 1.
fn fail(error: &dyn std::fmt::Display) -> ! {
    eprintln!("error: {error}");
    std::process::exit(1)
}

/// Exits with status 1 and the error when `result` is one.
fn finish<E: std::fmt::Display>(result: Result<(), E>) {
    if let Err(e) = result {
        fail(&e);
    }
}

/// Takes `--no-update-check` out of `argv` (before parsing) and says whether the update check
/// may start: not when the switch or `PLEOCHROMA_NO_UPDATE_CHECK` skips it. Pure.
fn take_update_flag(argv: &mut Vec<String>) -> bool {
    let skip = std::env::var_os(pleochroma_update::NO_UPDATE_CHECK_ENV);
    pleochroma_update::take_update_check(argv, skip.as_deref())
}

/// Keeps the names `cert issue-server` listed in the settings file `--config` names, so the
/// certificate that the coordinator builds from its settings lists them too. Without `--config`
/// the names stay in the certificate only: a coordinator that has a settings file takes them over
/// once, at its first start with it.
fn remember_issued_names(
    config: Option<&std::path::Path>,
    hosts: &[String],
    ips: &[std::net::IpAddr],
) {
    let Some(file) = config else {
        tracing::info!(
            "the names are in the certificate only; give --config <settings file> to keep them in the coordinator's settings"
        );
        return;
    };
    if let Err(message) = pleochroma_worker::certs::remember_issued_names(file, hosts, ips) {
        tracing::warn!("{message}");
    }
}

/// Runs a command that [`cli::plan`] decided to run (help, the version, the licenses and
/// usage errors were answered before). `config` is the `--config` file, if the line had one, and
/// `argv` the line the command was parsed from (its first word is the command).
fn run_command(command: Command, config: Option<&std::path::Path>, argv: &[String]) {
    match command {
        // Unreachable: `cli::plan` answers these three before anything starts.
        Command::Help(topic) => print!("{}", topic.usage()),
        Command::Version => println!("{}", cli::version_line()),
        Command::Licenses => print!("{}", cli::licenses_text()),
        #[cfg(feature = "worker")]
        Command::Render(render_args) => {
            finish(pleochroma_worker::render_cmd::run(&render_args));
        }
        // Unreachable in practice: `cli::parse` already refuses `render` on this build.
        #[cfg(not(feature = "worker"))]
        Command::Render(_) => fail(
            &"this build has no render capacity -- rebuild with `--features worker` (see --help)",
        ),
        Command::Serve(serve_args) => finish(run_serve(*serve_args, config, &argv[1..])),
        #[cfg(feature = "worker")]
        Command::Join(join_args) => finish(pleochroma_worker::join::run(&join_args)),
        // Unreachable in practice: `cli::parse` already refuses `join` on this build.
        #[cfg(not(feature = "worker"))]
        Command::Join(_) => fail(
            &"this build has no render capacity to contribute -- rebuild with `--features worker` (see --help)",
        ),
        Command::CertInit(init_args) => finish(pleochroma_worker::pki::init(&init_args.dir)),
        Command::CertIssueServer(server_args) => {
            let issued = pleochroma_worker::pki::issue_server(
                &server_args.dir,
                &server_args.hosts,
                &server_args.ips,
            );
            if issued.is_ok() {
                remember_issued_names(config, &server_args.hosts, &server_args.ips);
            }
            finish(issued);
        }
        Command::CertIssueClient(client_args) => {
            finish(pleochroma_worker::pki::issue_client_with_role(
                &client_args.dir,
                &client_args.name,
                &client_args.out,
                client_args.role,
            ));
        }
        Command::CertIssueToken(token_args) => {
            // `--config` names the coordinator's settings: the pairing link then carries its
            // name and its real ports instead of guesses.
            if let Some(file) = config
                && !pleochroma_worker::settings::init_read_only(file.to_path_buf())
            {
                tracing::debug!("the --config file holds no valid settings; using the defaults");
            }
            finish(pleochroma_worker::enroll_client::run_issue_token(
                &token_args,
            ));
        }
        Command::CertClaim(claim_args) => {
            finish(pleochroma_worker::enroll_client::claim(&claim_args));
        }
    }
}

/// The real effects of a start: each step of [`cli::run_process`] is one of the functions
/// above.
struct SystemSteps;

impl StartSteps for SystemSteps {
    fn stdout(&self, text: &str) {
        print!("{text}");
    }

    fn take_radv_setting(&self, argv: &mut Vec<String>) -> Result<Option<bool>, String> {
        take_radv_setting(argv)
    }

    fn take_update_flag(&self, argv: &mut Vec<String>) -> bool {
        take_update_flag(argv)
    }

    fn settings_allow_update_check(&self, globals: &cli::GlobalFlags, window: bool) -> bool {
        cli::settings_allow_update_check(globals, window)
    }

    fn install_tracing(
        &self,
        globals: &cli::GlobalFlags,
        window: bool,
        long: bool,
        stream: cli::LogStream,
    ) {
        install_tracing(log_directory(globals, window, long).as_deref(), stream);
    }

    fn log_console(&self, step: ConsoleStep) {
        log_console_step(step);
    }

    fn start_update_check(&self, wanted: bool, window: bool) -> Option<Box<dyn UpdateCheck>> {
        cli::start_update_check(wanted, window, cli::system_update_sources())
    }

    fn warn(&self, text: &str) {
        eprintln!("{text}");
    }

    fn log_info(&self, line: &str) {
        tracing::info!("{line}");
    }

    fn run_window(&self, globals: &cli::GlobalFlags) -> WindowEnd {
        #[cfg(feature = "gui")]
        {
            run_window(globals)
        }
        // Without the `gui` feature there is no window and the plan never asks for one.
        #[cfg(not(feature = "gui"))]
        {
            let _ = globals;
            WindowEnd::Closed
        }
    }

    fn run_command(&self, command: Command, config: Option<&std::path::Path>, argv: &[String]) {
        run_command(command, config, argv);
    }
}

fn main() {
    #[cfg(feature = "gpu")]
    let prepare_gpu = |setting: Option<bool>| {
        use pleochroma::renderer::gpu_driver;

        let detected_amd = setting.is_none().then(gpu_driver::amd_gpu_present);
        let wanted = setting.or(detected_amd).unwrap_or_default();
        #[cfg(target_os = "linux")]
        let status = {
            let cache_root =
                gpu_driver::platform_cache_dir().map(|dir| dir.join("pleochroma-worker"));
            // SAFETY: this callback is consumed once during process startup. On Linux the
            // console step is inert and the preceding switch parsing and command planning use
            // only synchronous operations. File logging, the update check, other threads and
            // Vulkan/wgpu all come later. This thread has exclusive process-wide access to the
            // environment throughout the call, including against native readers and writers.
            unsafe { gpu_driver::apply(wanted, cache_root.as_deref()) }
        };
        #[cfg(not(target_os = "linux"))]
        let status = gpu_driver::plan(wanted, false, None, None);
        move || {
            if let Some(amd) = detected_amd {
                tracing::info!(
                    amd_gpu = amd,
                    "RADV workaround not set: on only with an AMD GPU on the amdgpu driver"
                );
            }
            tracing::info!("{}", status.log_line());
            enable_gpu_pipeline_cache();
        }
    };
    #[cfg(not(feature = "gpu"))]
    let prepare_gpu = |_| || {};

    let argv: Vec<String> = std::env::args().skip(1).collect();
    let code = cli::run_process(
        argv,
        cfg!(feature = "gui"),
        &SystemSteps,
        &SystemSink,
        &cli::SystemConsole,
        prepare_gpu,
    );
    std::process::exit(code);
}

/// Logs what the console step did: a warning when the attach really failed.
fn log_console_step(step: cli::ConsoleStep) {
    if let Some(warning) = step.warning() {
        tracing::warn!("{warning}");
    } else {
        tracing::debug!(?step, "console");
    }
}
