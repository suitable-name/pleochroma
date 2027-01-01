//! `serve --config <file>`: the start values come from the settings file, the way the window
//! starts the coordinator, and the flags given on the line win over the file. Without
//! `--config` nothing is read and the flags lay over the command-line defaults.

use super::{
    args::ServeArgs,
    serve_flags::{ServeFlag, default_serve_args, parse_serve_flags, serve_args_over},
    start::settings_beside,
};
use crate::settings::LoadOutcome;
use std::path::Path;

/// What a `serve` starts with.
#[derive(Debug, Clone, PartialEq)]
pub struct ServeStart {
    /// The arguments to run with.
    pub args: ServeArgs,
    /// A sentence to show the operator (a settings file that was missing, was reset or could not
    /// be read), as the window shows it in its banner.
    pub notice: Option<String>,
}

/// The start of `serve <args_after_serve>` with the settings file `config` names, if any.
///
/// `config` is the global `--config`. With a file this also makes it the live settings of the process, so the
/// runtime settings (name, discovery, pairing, remote administration, accept any certificate and
/// the rest) are those of the window.
///
/// # Errors
///
/// A message in plain words for a bad flag, or for settings that cannot start a coordinator.
pub fn serve_start(
    args_after_serve: &[String],
    config: Option<&Path>,
) -> Result<ServeStart, String> {
    let flags = parse_serve_flags(args_after_serve)?;
    let Some((file, beside)) = settings_beside(config) else {
        return Ok(ServeStart {
            args: serve_args_over(default_serve_args(), &flags)?,
            notice: None,
        });
    };
    let outcome = crate::settings::init(file.clone());
    serve_start_from(&outcome, &file, &beside, &flags)
}

/// [`serve_start`] with the settings already loaded: `outcome` is what loading `file` gave, and
/// `beside` is the folder the settings use as their data folder when they choose none.
///
/// A file that is missing, reset or unreadable gives the defaults of the settings and a notice
/// saying so.
///
/// # Errors
///
/// A message in plain words for settings that cannot start a coordinator, or flags that cannot
/// be laid over them.
pub fn serve_start_from(
    outcome: &LoadOutcome,
    file: &Path,
    beside: &Path,
    flags: &[ServeFlag],
) -> Result<ServeStart, String> {
    let notice = outcome.notice.clone().or_else(|| {
        (!file.exists()).then(|| {
            format!(
                "the settings file {} does not exist; serving with the default settings",
                file.display()
            )
        })
    });
    let base = outcome.settings.serve_args(beside)?;
    Ok(ServeStart {
        args: serve_args_over(base, flags)?,
        notice,
    })
}
