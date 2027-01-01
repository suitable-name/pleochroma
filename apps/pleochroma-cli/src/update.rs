//! The new-version notice a command prints when it ends.
//!
//! `main.rs` starts the check of `pleochroma-update` before the command runs: at most once a day
//! one GitHub request runs on a thread of its own, and the command never waits for it. When the
//! command ends, `main.rs` prints one `info:` line to standard error if a newer release is known
//! (the answer of this run if it has arrived, else the remembered one). Standard output stays
//! deterministic and never gets it. The check is skipped with [`NO_UPDATE_CHECK_FLAG`] (removed
//! from the arguments before parsing) or when [`NO_UPDATE_CHECK_ENV`] is set; an up-to-date
//! result or any failure prints nothing. The rules live in `pleochroma-update` and are tested
//! there; [`run`](crate::run) and the tests never make a network call.

pub use pleochroma_update::{NO_UPDATE_CHECK_ENV, NO_UPDATE_CHECK_FLAG, take_update_check};

#[cfg(test)]
mod tests {
    use super::*;

    const MAIN_RS: &str = include_str!("main.rs");
    const README: &str = include_str!("../README.md");
    const UPDATE_RS: &str = include_str!("update.rs");

    /// White space runs collapsed to one space.
    fn flat(text: &str) -> String {
        text.split_whitespace().collect::<Vec<_>>().join(" ")
    }

    /// The text from the first `start` to the next `\n}\n` after it.
    fn item<'a>(text: &'a str, start: &str) -> &'a str {
        let (_, rest) = text
            .split_once(start)
            .unwrap_or_else(|| panic!("no {start:?} in the text"));
        rest.split_once("\n}\n").map_or(rest, |(body, _)| body)
    }

    /// Every path that follows `pleochroma_update::` in `text`.
    fn update_paths(text: &str) -> Vec<String> {
        let mut found: Vec<String> = text
            .match_indices("pleochroma_update::")
            .map(|(at, marker)| {
                text[at + marker.len()..]
                    .chars()
                    .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
                    .collect()
            })
            .collect();
        found.sort();
        found.dedup();
        found
    }

    #[test]
    fn the_root_help_names_the_flag_and_the_variable() {
        let page = crate::help::text(crate::args::Topic::Root);
        assert!(page.contains(NO_UPDATE_CHECK_FLAG), "{page}");
        assert!(page.contains(NO_UPDATE_CHECK_ENV), "{page}");
    }

    /// `main.rs` starts the update check with `start_cli_check` and ends it with
    /// `CliCheck::finish` (neither waits on the network), and the README, the help page and this
    /// module's doc describe that.
    #[test]
    fn main_starts_the_non_blocking_check_and_the_texts_say_so() {
        // 1. The only functions of the update crate that `main.rs` names.
        assert_eq!(
            update_paths(MAIN_RS),
            [
                "CliCheck",
                "CliCheck::finish",
                "default_state_path",
                "start_cli_check"
            ]
        );
        // 2. The check starts before the command, the notice is printed after it.
        let main = item(MAIN_RS, "fn main()");
        let at = |needle: &str| {
            main.find(needle)
                .unwrap_or_else(|| panic!("fn main has no {needle:?}"))
        };
        assert!(at("start_cli_check(") < at("pleochroma_cli::run(&args)"));
        assert!(at("pleochroma_cli::run(&args)") < at("print_update_notice(check)"));
        assert!(at("print_update_notice(check)") < at("std::process::exit("));
        // 3. The notice goes to standard error through `finish`.
        let printer = item(MAIN_RS, "fn print_update_notice(");
        assert!(printer.contains("CliCheck::finish"), "{printer}");
        assert!(printer.contains("eprintln!(\"info: {line}\")"), "{printer}");
        // 4. The README.
        let readme = flat(README);
        assert!(readme.contains("At most once every 24 hours a command asks GitHub"));
        assert!(readme.contains("that the command never waits for"));
        assert!(readme.contains("when it ends"));
        assert!(!readme.contains("Before a command runs, the tool asks GitHub"));
        // 5. The help page.
        let page = flat(&crate::help::text(crate::args::Topic::Root));
        assert!(
            page.contains("Do not ask GitHub for a newer release."),
            "{page}"
        );
        assert!(!page.contains("newer release first"), "{page}");
        // 6. The module doc of this file.
        let doc = flat(
            &UPDATE_RS
                .lines()
                .take_while(|line| line.starts_with("//!"))
                .map(|line| line.trim_start_matches("//!"))
                .collect::<Vec<_>>()
                .join(" "),
        );
        assert!(doc.contains("the command never waits for it"), "{doc}");
        assert!(doc.contains("When the command ends"), "{doc}");
        assert!(!doc.contains("printed before a command runs"), "{doc}");
        // 7. The numbers of the texts are the code's.
        assert_eq!(pleochroma_update::CHECK_INTERVAL_SECS, 24 * 60 * 60);
        assert!(readme.contains("24 hours"));
        assert_eq!(
            pleochroma_update::CLI_TIMEOUT,
            std::time::Duration::from_secs(2)
        );
        assert!(readme.contains("(at most 2 s)"));
    }
}
