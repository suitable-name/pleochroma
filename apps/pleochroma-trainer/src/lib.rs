//! Shared entry points and implementation for the trainer binaries.

#[cfg(test)]
mod build_drift_tests;
mod cli_args;
mod cli_console;
mod cli_dataset;
mod cli_entry;
mod cli_live_progress;
mod cli_report;
mod cli_resume;
mod cli_run;
mod cli_run_reporting;
mod dataset;
mod dataset_fixture;
mod hash;
mod pgo_workload;
mod provenance;
mod runner;
mod sampling;
mod stats;
mod throughput_args;
mod throughput_driver;
mod throughput_output;

#[cfg(feature = "gui")]
mod gui;
#[cfg(feature = "gui")]
mod trainer_worker;
#[cfg(feature = "gui")]
mod ui_state;

#[cfg(feature = "gui")]
mod slint_ui {
    slint::include_modules!();
}

#[cfg(feature = "gui")]
use slint_ui::{
    AppWindow, ChartData, DesignItem, LogEntry, MaterialItem, StoneMetrics, TierItem,
    TrainingController,
};
use std::process::ExitCode;

/// Runs the desktop trainer.
///
/// # Errors
///
/// Returns an error if Slint cannot create the window or run the event loop.
#[cfg(feature = "gui")]
pub fn run_gui() -> Result<(), slint::PlatformError> {
    use slint::ComponentHandle;

    let window = AppWindow::new()?;
    let gui = gui::Gui::install(&window);
    // The timer must outlive the event loop.
    let _timer = gui.start_timer();
    window.run()
}

/// Runs the command-line trainer using the process arguments.
pub fn run_cli() -> ExitCode {
    cli_entry::main()
}

/// Runs the bounded throughput probe using the process arguments.
pub fn run_throughput_probe() -> ExitCode {
    let args: Vec<_> = std::env::args().skip(1).collect();
    match throughput_args::parse(&args) {
        Ok(None) => {
            print!("{}", throughput_args::HELP);
            ExitCode::SUCCESS
        }
        Ok(Some(args)) => match throughput_driver::run(&args) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("throughput probe failed: {error}");
                ExitCode::FAILURE
            }
        },
        Err(error) => {
            eprintln!("{error}\n\n{}", throughput_args::HELP);
            ExitCode::from(2)
        }
    }
}
