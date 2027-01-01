//! The `pleochroma-cli` program: runs the command line given to it and exits with its code.
//!
//! Everything else is in the library (`pleochroma_cli`): this only collects the arguments,
//! starts the update check (`pleochroma_cli::take_update_check`), prints the text a command
//! returned, names a newer release on standard error and turns its exit code into the process's. Before anything else
//! it takes `--radv-workaround` out of the arguments and sets up the GPU environment (the RADV
//! workaround and the pipeline cache folder).

use std::io::Write;

/// Points the GPU driver's pipeline cache at a folder under `<cache>/pleochroma`, so a GPU
/// render does not compile its shaders cold. Must run before the first renderer exists; does
/// nothing without a cache folder.
///
/// The folder name depends on the RADV workaround (`ACO_DEBUG` names it), so a pipeline compiled
/// one way is never served to a run the other way. An unwritable folder only costs start-up time.
#[cfg(feature = "gpu")]
fn enable_gpu_pipeline_cache() {
    use pleochroma::renderer::gpu_driver::{
        pipeline_cache_folder, platform_cache_dir, workaround_active,
    };
    if let Some(base) = platform_cache_dir() {
        let dir = base
            .join("pleochroma")
            .join(pipeline_cache_folder(workaround_active()));
        pleochroma::renderer::gpu::pipeline_cache::set_pipeline_cache_dir(dir);
    }
}

/// Takes the RADV workaround switch out of `args`. Exits with the usage code on a bad value.
fn take_radv_setting(args: &mut Vec<String>) -> Option<bool> {
    match pleochroma_cli::radv_workaround::take_setting(
        args,
        std::env::var_os(pleochroma_cli::radv_workaround::ENV).as_deref(),
    ) {
        Ok(setting) => setting,
        Err(message) => {
            eprintln!("error: {message}\ntry: pleochroma-cli --help");
            std::process::exit(pleochroma_cli::EXIT_USAGE);
        }
    }
}

fn main() {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let setting = take_radv_setting(&mut args);
    #[cfg(feature = "gpu")]
    {
        use pleochroma::renderer::gpu_driver::{amd_gpu_present, apply, platform_cache_dir};

        let wanted = setting.unwrap_or_else(amd_gpu_present);
        let cache_root = platform_cache_dir().map(|dir| dir.join("pleochroma-cli"));
        // SAFETY: startup has only parsed arguments and read the environment and sysfs.
        // No other thread or GPU initialization can access the environment yet.
        let _status = unsafe { apply(wanted, cache_root.as_deref()) };
        enable_gpu_pipeline_cache();
    }
    #[cfg(not(feature = "gpu"))]
    let _ = setting;
    let skip = std::env::var_os(pleochroma_cli::NO_UPDATE_CHECK_ENV);
    let check = pleochroma_cli::take_update_check(&mut args, skip.as_deref()).then(|| {
        pleochroma_update::start_cli_check(
            "pleochroma-cli",
            env!("CARGO_PKG_VERSION"),
            pleochroma_update::default_state_path().as_deref(),
        )
    });
    let outcome = pleochroma_cli::run(&args);
    // A closed pipe (`pleochroma-cli ... | head`) is not an error worth a message.
    let mut stdout = std::io::stdout().lock();
    let _ = stdout.write_all(outcome.stdout.as_bytes());
    let _ = stdout.flush();
    let _ = std::io::stderr().write_all(outcome.stderr.as_bytes());
    print_update_notice(check);
    std::process::exit(outcome.exit);
}

/// Names a newer Pleochroma release in one `info:` line on standard error; prints nothing when
/// no check was started, when this is the latest release or when no answer is known without
/// waiting.
fn print_update_notice(check: Option<pleochroma_update::CliCheck>) {
    if let Some(line) = check.and_then(pleochroma_update::CliCheck::finish) {
        eprintln!("info: {line}");
    }
}
