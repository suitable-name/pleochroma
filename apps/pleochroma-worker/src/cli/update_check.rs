//! The new-version check as the start of the worker uses it: whether the settings allow it, and
//! the start itself, for the window and for a command line alike.
//!
//! The clock, the state file, the request and the window's report are parameters
//! ([`UpdateSources`]); the program passes [`system_update_sources`].

use super::{GlobalFlags, UpdateCheck, settings_location};
use crate::settings::CoordinatorSettings;
use pleochroma_update::{CheckError, CliCheck, Release};
use std::path::PathBuf;

/// Whether the settings allow the update check.
///
/// The `update_check` setting is on unless the file says otherwise. Read without touching the
/// file; a missing or invalid file, or no settings file at all (a command line without
/// `--config`), allows it. The command-line switch and the environment variable still win over
/// a setting that allows it.
#[must_use]
pub fn settings_allow_update_check(globals: &GlobalFlags, window: bool) -> bool {
    settings_location(globals, window)
        .and_then(|(file, _)| CoordinatorSettings::peek(&file))
        .is_none_or(|settings| settings.general.update_check)
}

/// What the update check takes from outside the program.
pub struct UpdateSources<C, F, R> {
    /// The record shared by the tools (`pleochroma_update::default_state_path`).
    pub state_path: Option<PathBuf>,
    /// The time, Unix seconds, read again while the request is claimed.
    pub clock: C,
    /// The request, given the `User-Agent` text.
    pub fetch: F,
    /// Where the window says the notice, once.
    pub report: R,
}

/// The sources of the program itself.
pub type SystemSources =
    UpdateSources<fn() -> u64, fn(&str) -> Result<Release, CheckError>, fn(String)>;

/// The program's sources: the shared state file, the clock, GitHub and the log.
#[must_use]
pub fn system_update_sources() -> SystemSources {
    UpdateSources {
        state_path: pleochroma_update::default_state_path(),
        clock: pleochroma_update::now_unix,
        fetch: |agent: &str| pleochroma_update::fetch_latest(agent, pleochroma_update::CLI_TIMEOUT),
        report: |line: String| tracing::info!("{line}"),
    }
}

/// Starts the update check when `wanted`.
///
/// It is wanted when the switch and the environment allow it and the `update_check` setting is
/// not off. A newer release is named in one info line, if there is one. Only a command that
/// runs asks for it: help, the version and usage errors never do.
///
/// Both modes use the daily rule and the state file of
/// `pleochroma_update::start_cli_check_clocked`, and neither waits on the network. The window
/// reports the notice when it is known (a thread of its own does) and returns nothing; a
/// command-line run gets the check back and finishes it when the command ends.
#[must_use]
pub fn start_update_check<C, F, R>(
    wanted: bool,
    window: bool,
    sources: UpdateSources<C, F, R>,
) -> Option<Box<dyn UpdateCheck>>
where
    C: Fn() -> u64,
    F: FnOnce(&str) -> Result<Release, CheckError> + Send + 'static,
    R: FnOnce(String) + Send + 'static,
{
    if !wanted {
        return None;
    }
    let check = pleochroma_update::start_cli_check_clocked(
        "pleochroma-worker",
        env!("CARGO_PKG_VERSION"),
        sources.state_path.as_deref(),
        sources.clock,
        sources.fetch,
    );
    if window {
        check.report_when_known(sources.report);
        return None;
    }
    Some(Box::new(check))
}

impl UpdateCheck for CliCheck {
    fn remembered_notice(&self) -> Option<&str> {
        Self::remembered_notice(self)
    }

    fn finish(self: Box<Self>) -> Option<String> {
        Self::finish(*self)
    }
}
