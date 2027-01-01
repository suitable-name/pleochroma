//! The command that runs this coordinator without the window, shown on the Tools page.
//!
//! `serve --config <file>` starts from the settings in the file, the way the window does
//! ([`crate::cli::serve_start`]), so the command carries only what the file does not hold. It
//! holds file paths and addresses only, never a token or a key.

use crate::{
    cli::{ServeArgs, ServeFlag, flags_to_reach, parse_serve_flags, serve_args_over},
    settings::CoordinatorSettings,
};
use std::path::{Path, PathBuf};

/// The program name the command starts.
const PROGRAM: &str = "pleochroma-worker";

/// The command that runs this coordinator without the window, for `settings`.
///
/// # Errors
///
/// A message in plain words when the settings cannot start a coordinator.
pub(super) fn headless_command(settings: &CoordinatorSettings) -> Result<String, String> {
    let config = crate::settings::settings_file();
    let data_dir = match crate::cli::settings_beside(config.as_deref()) {
        Some((_, beside)) => beside,
        None => crate::settings::default_data_dir().unwrap_or_else(|| PathBuf::from(".")),
    };
    let args = settings.serve_args(&data_dir)?;
    let base = serve_base(config.as_deref(), &data_dir)?;
    let program = std::env::current_exe().map_or_else(
        |_| PROGRAM.to_owned(),
        |exe| exe.to_string_lossy().into_owned(),
    );
    serve_command(&args, &base, &program, config.as_deref(), cfg!(windows))
}

/// What `serve` starts from before any flag is laid over it: the settings in the `--config` file
/// (the defaults of the settings when it holds none), else the command-line defaults.
fn serve_base(config: Option<&Path>, data_dir: &Path) -> Result<ServeArgs, String> {
    if crate::cli::settings_beside(config).is_some() {
        let file = config.and_then(CoordinatorSettings::peek);
        return file.unwrap_or_default().serve_args(data_dir);
    }
    match crate::cli::parse(&["serve".to_owned()]) {
        Ok(crate::cli::Command::Serve(defaults)) => Ok(*defaults),
        Ok(_) => Err("internal error: `serve` did not parse to the serve command".to_owned()),
        Err(e) => Err(format!("internal error: {e}")),
    }
}

/// `<program> --headless [--config <file>] serve ...` for `args`: the program is the path of this
/// executable (it is not on the PATH of a normal install). With `config`, `serve` reads the
/// settings file and `base` is what the file means, so only the flags that take `base` to `args`
/// follow; without it `base` is `serve`'s own defaults and the bind address is always named.
/// `windows` picks the quoting (double quotes) over the shell's (single quotes).
///
/// # Errors
///
/// A message when the line cannot say `args` (a flag cannot turn on what the file turns off), or
/// when a value cannot be written safely for the Windows command prompt.
fn serve_command(
    args: &ServeArgs,
    base: &ServeArgs,
    program: &str,
    config: Option<&Path>,
    windows: bool,
) -> Result<String, String> {
    let flags = flags_to_reach(base, args, config.is_none());
    let mut words: Vec<String> = vec![program.to_owned(), crate::cli::HEADLESS_FLAG.to_owned()];
    if let Some(config) = config {
        words.push(crate::cli::CONFIG_FLAG.to_owned());
        words.push(config.to_string_lossy().into_owned());
    }
    words.push("serve".to_owned());
    words.extend(flags.iter().flat_map(ServeFlag::words));
    check_says_args(args, base, &words)?;
    let quoted: Result<Vec<String>, String> =
        words.iter().map(|word| quote(word, windows)).collect();
    Ok(quoted?.join(" "))
}

/// Reads the flags of `words` back over `base` and checks they give `args`: the printed command
/// must start the coordinator this window runs.
fn check_says_args(args: &ServeArgs, base: &ServeArgs, words: &[String]) -> Result<(), String> {
    let after = words
        .iter()
        .position(|word| word == "serve")
        .map_or(0, |at| at + 1);
    let flags = parse_serve_flags(&words[after..])?;
    if serve_args_over(base.clone(), &flags)? == *args {
        return Ok(());
    }
    Err(
        "this coordinator's settings cannot be written as a command line: the settings file \
         turns something off that a flag cannot turn on again"
            .to_owned(),
    )
}

/// `arg` as one shell word: bare when it has only safe characters, otherwise in double quotes
/// (`windows`) or single quotes.
///
/// # Errors
///
/// For `windows`, a word with `%`: the command prompt expands `%name%` even inside double quotes,
/// so no quoting can carry it.
fn quote(arg: &str, windows: bool) -> Result<String, String> {
    let safe =
        |c: char| c.is_ascii_alphanumeric() || "-_./:=@,+".contains(c) || (windows && c == '\\');
    if !arg.is_empty() && arg.chars().all(safe) {
        Ok(arg.to_owned())
    } else if windows {
        windows_quote(arg)
    } else {
        Ok(format!("'{}'", arg.replace('\'', "'\\''")))
    }
}

/// `arg` in double quotes for the Windows argument rules: a run of backslashes before a quote
/// (also the closing one) is doubled, and each inner quote gets one more backslash, so a value
/// ending in a backslash does not swallow the closing quote.
fn windows_quote(arg: &str) -> Result<String, String> {
    if arg.contains('%') {
        return Err(format!(
            "`{arg}` has a % sign, which the Windows command prompt would expand. \
             Choose a name without it."
        ));
    }
    let mut out = String::from("\"");
    let mut slashes = 0usize;
    for c in arg.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                out.extend(std::iter::repeat_n('\\', slashes * 2 + 1));
                out.push('"');
                slashes = 0;
            }
            _ => {
                out.extend(std::iter::repeat_n('\\', slashes));
                out.push(c);
                slashes = 0;
            }
        }
    }
    out.extend(std::iter::repeat_n('\\', slashes * 2));
    out.push('"');
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cli::{Library, Start, Transport};

    /// `serve`'s own defaults, the base of a command line without `--config`.
    fn defaults() -> ServeArgs {
        serve_base(None, Path::new("data")).unwrap()
    }

    /// What the settings in a file mean, the base of a command line with `--config`.
    fn from_file(settings: &CoordinatorSettings) -> ServeArgs {
        settings.serve_args(Path::new("data")).unwrap()
    }

    #[test]
    fn plain_words_stay_bare_and_others_are_quoted() {
        let q = |arg: &str, windows: bool| quote(arg, windows).unwrap();
        assert_eq!(q("--bind", false), "--bind");
        assert_eq!(q("0.0.0.0:7878", false), "0.0.0.0:7878");
        assert_eq!(q("/data/pki/ca.pem", false), "/data/pki/ca.pem");
        assert_eq!(q("/my data/ca.pem", false), "'/my data/ca.pem'");
        assert_eq!(q("it's", false), "'it'\\''s'");
        assert_eq!(q("C:\\Users\\me\\ca.pem", true), "C:\\Users\\me\\ca.pem");
        assert_eq!(q("C:\\My Data\\ca.pem", true), "\"C:\\My Data\\ca.pem\"");
        assert_eq!(q("", false), "''");
    }

    /// A Windows value ending in a backslash would swallow its closing quote; the
    /// backslashes before the quote are doubled, and inner quotes keep their own escape.
    #[test]
    fn windows_quoting_survives_a_trailing_backslash_and_inner_quotes() {
        let q = |arg: &str| quote(arg, true).unwrap();
        assert_eq!(q("C:\\My Data\\"), "\"C:\\My Data\\\\\"");
        assert_eq!(q("a \"b\" c"), "\"a \\\"b\\\" c\"");
        assert_eq!(q("a\\\"b c"), "\"a\\\\\\\"b c\"");
        assert_eq!(q("two  spaces\\\\"), "\"two  spaces\\\\\\\\\"");
        assert!(quote("100%", true).is_err(), "a % sign is never written");
    }

    /// The shown command is this executable with `--config` and the settings file, and
    /// nothing the file already says. Fails when the command uses the bare program name, drops
    /// `--config`, or repeats a saved value as a flag.
    #[test]
    fn the_shown_command_reproduces_the_window_with_this_executable_and_its_settings_file() {
        let dir = crate::test_support::TempDir::new("tools-command");
        let file = dir.join("coordinator.toml");
        let _store = crate::settings::init_for_test(file.clone());
        crate::settings::update(|saved| saved.max_connections = 10).unwrap();
        let command = headless_command(&crate::settings::current()).unwrap();
        let exe = std::env::current_exe().unwrap();
        let word = |text: &str| quote(text, cfg!(windows)).unwrap();
        assert_eq!(
            command,
            format!(
                "{} --headless --config {} serve",
                word(&exe.to_string_lossy()),
                word(&file.to_string_lossy())
            )
        );
    }

    /// `%` is expanded by `cmd` even inside quotes, so the command is refused in words
    /// instead of printing a line that starts something else. Other shells quote it away.
    #[test]
    fn a_percent_sign_is_refused_on_windows_and_quoted_elsewhere() {
        let refused = quote("C:\\100%\\ca.pem", true).unwrap_err();
        assert!(refused.contains('%'), "{refused}");
        assert_eq!(quote("100%", false).unwrap(), "'100%'");
        let args = from_file(&CoordinatorSettings::default());
        let named = Path::new("C:\\100%\\coordinator.toml");
        assert!(serve_command(&args, &args, "x.exe", Some(named), true).is_err());
    }

    /// The command starts with the path of this executable and names the settings file
    /// with `--config`; `serve` reads that file, so a command for settings the file holds has
    /// nothing after `serve`.
    #[test]
    fn the_command_starts_with_the_executable_and_names_the_settings_file() {
        let args = from_file(&CoordinatorSettings::default());
        let config = Path::new("/home/me/coordinator.toml");
        let command = serve_command(
            &args,
            &args,
            "/opt/pleochroma/pleochroma-worker",
            Some(config),
            false,
        )
        .unwrap();
        assert_eq!(
            command,
            "/opt/pleochroma/pleochroma-worker --headless --config /home/me/coordinator.toml serve"
        );
        let without = serve_command(&args, &defaults(), "pleochroma-worker", None, false).unwrap();
        assert!(!without.contains("--config"), "{without}");
        let spaced = serve_command(&args, &defaults(), "/my apps/worker", None, false).unwrap();
        assert!(
            spaced.starts_with("'/my apps/worker' --headless serve"),
            "{spaced}"
        );
    }

    /// The sentence under the command on the Tools page says what the command
    /// does: it starts with the settings file this window uses (`--config`). Fails when the
    /// page text or the option goes without the other.
    #[test]
    fn the_page_sentence_matches_what_the_command_carries() {
        let page = include_str!("../../../ui/pages/tools.slint");
        assert!(
            page.contains("with the settings file this window uses"),
            "the sentence under the command changed"
        );
        let args = from_file(&CoordinatorSettings::default());
        let file = Path::new("/home/me/coordinator.toml");
        let command = serve_command(&args, &args, "worker", Some(file), false).unwrap();
        assert!(
            command.contains("--config /home/me/coordinator.toml"),
            "{command}"
        );
    }

    /// The printed command carries this executable's real path, not the bare name.
    #[test]
    fn the_shown_command_uses_the_real_executable_path() {
        let command = headless_command(&CoordinatorSettings::default()).unwrap();
        let exe = std::env::current_exe().unwrap();
        let name = exe.file_name().unwrap().to_string_lossy().into_owned();
        assert!(command.contains(&name), "{command}");
        assert!(command.contains(" --headless "), "{command}");
    }

    #[test]
    fn the_command_names_bind_certificates_and_no_secret() {
        let args = from_file(&CoordinatorSettings::default());
        let command = serve_command(&args, &defaults(), "pleochroma-worker", None, false).unwrap();
        assert!(
            command.starts_with("pleochroma-worker --headless serve --bind "),
            "{command}"
        );
        for flag in ["--ca ", "--cert ", "--key "] {
            assert!(command.contains(flag), "{command}");
        }
        assert!(!command.contains("--insecure-no-tls"), "{command}");
        assert!(!command.to_lowercase().contains("token"), "{command}");
    }

    /// Without `--config` only the options that differ from `serve`'s defaults appear.
    #[test]
    fn only_options_that_differ_from_the_defaults_appear() {
        let defaults = defaults();
        let plain = serve_command(&defaults, &defaults, "pleochroma-worker", None, false).unwrap();
        assert_eq!(
            plain,
            "pleochroma-worker --headless serve --bind 127.0.0.1:7878"
        );

        let mut changed = defaults.clone();
        changed.max_connections = 10;
        if let Transport::Tls(tls) = &mut changed.transport {
            tls.workers.start = Start::Off;
        }
        changed.library = Library::Db(PathBuf::from("lib.sqlite"));
        let command = serve_command(&changed, &defaults, "pleochroma-worker", None, false).unwrap();
        assert!(command.contains("--max-connections 10"), "{command}");
        assert!(command.contains("--no-workers"), "{command}");
        assert!(command.contains("--db lib.sqlite"), "{command}");
        assert!(!command.contains("--threads"), "{command}");
    }

    /// With `--config` the command carries only what the file does not hold.
    #[test]
    fn with_a_settings_file_only_what_the_file_does_not_hold_follows_serve() {
        let base = from_file(&CoordinatorSettings::default());
        let mut running = base.clone();
        running.max_connections = 10;
        let file = Path::new("/home/me/coordinator.toml");
        let command = serve_command(&running, &base, "worker", Some(file), false).unwrap();
        assert_eq!(
            command,
            "worker --headless --config /home/me/coordinator.toml serve --max-connections 10"
        );
    }

    /// The command plus the file reproduce the arguments the window starts with: reading the
    /// printed flags over the file's arguments gives the same `ServeArgs`.
    #[test]
    fn the_command_and_the_file_reproduce_the_window_start_values() {
        let file = CoordinatorSettings::default();
        let base = from_file(&file);
        let mut window = base.clone();
        window.threads = 3;
        window.allow_remote = true;
        window.library = Library::Db(PathBuf::from("/lib.sqlite"));
        window.pin_interactive_worker = Some("garage".to_owned());
        let path = Path::new("/c.toml");
        let command = serve_command(&window, &base, "w", Some(path), false).unwrap();
        let words: Vec<String> = command.split(' ').map(str::to_owned).collect();
        let after = words.iter().position(|w| w == "serve").unwrap() + 1;
        let flags = parse_serve_flags(&words[after..]).unwrap();
        assert_eq!(serve_args_over(base, &flags).unwrap(), window);
    }

    /// A flag cannot turn on what the file turns off, so such a command is refused in words, not
    /// printed as a line that would start something else.
    #[test]
    fn a_command_that_cannot_say_what_the_window_runs_is_refused() {
        let mut off = CoordinatorSettings::default();
        off.sharing.accept_render_computers = false;
        let base = from_file(&off);
        let window = from_file(&CoordinatorSettings::default());
        let file = Path::new("/c.toml");
        let error = serve_command(&window, &base, "w", Some(file), false).unwrap_err();
        assert!(
            error.contains("cannot be written as a command line"),
            "{error}"
        );
    }
}
