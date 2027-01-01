//! Where an enrollment token comes from on the command line.
//!
//! A token typed as `--token <value>` stays in the shell history and in the process list for
//! every user of the computer, so the commands that take one also accept `--token -` (the token
//! is read from standard input) and `--token-file <path>` (the first line of that file). A token
//! given as a value still works, with a warning. No message made here contains the token.

use std::{
    io::Read,
    path::{Path, PathBuf},
};

/// The two places a token can be read from, and where the warning goes; a test supplies its own.
pub(super) trait TokenInput {
    /// Everything on standard input.
    fn read_stdin(&self) -> Result<String, String>;
    /// The whole content of the file `path`.
    fn read_file(&self, path: &Path) -> Result<String, String>;
    /// Tells the operator that a token typed as a value is visible to other users.
    fn warn_literal(&self, flag: &str);
}

/// The real standard input, the real file system and the real standard error.
pub(super) struct SystemInput;

impl TokenInput for SystemInput {
    fn read_stdin(&self) -> Result<String, String> {
        let mut text = String::new();
        std::io::stdin()
            .read_to_string(&mut text)
            .map_err(|e| format!("could not read the token from standard input: {e}"))?;
        Ok(text)
    }

    fn read_file(&self, path: &Path) -> Result<String, String> {
        std::fs::read_to_string(path).map_err(|e| format!("--token-file {}: {e}", path.display()))
    }

    fn warn_literal(&self, flag: &str) {
        eprintln!(
            "warning: a token given as a value of {flag} is visible in the shell history and to \
             other users of this computer; use `{flag} -` (read from standard input) or \
             --token-file <path> instead"
        );
    }
}

/// The token of a command: the value of `--token` (`-` reads standard input), or the first line of
/// `--token-file`; `None` when neither was given.
///
/// # Errors
///
/// A message when both are given, standard input or the file cannot be read, or the text read is
/// empty. The message never contains the token.
pub(super) fn resolve(
    command: &str,
    token: Option<String>,
    token_file: Option<PathBuf>,
    input: &dyn TokenInput,
) -> Result<Option<String>, String> {
    let flag = "--token";
    let text = match (token, token_file) {
        (Some(_), Some(_)) => {
            return Err(format!(
                "\"{command}\" takes --token or --token-file, not both (see --help)"
            ));
        }
        (Some(value), None) if value == "-" => input.read_stdin()?,
        (Some(value), None) => {
            input.warn_literal(flag);
            return Ok(Some(value));
        }
        (None, Some(path)) => input.read_file(&path)?,
        (None, None) => return Ok(None),
    };
    let first_line = text.lines().next().unwrap_or("").trim();
    if first_line.is_empty() {
        return Err(format!(
            "\"{command}\": no token was found on standard input or in the --token-file (see --help)"
        ));
    }
    Ok(Some(first_line.to_string()))
}
