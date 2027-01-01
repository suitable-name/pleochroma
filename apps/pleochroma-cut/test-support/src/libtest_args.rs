//! The options `cargo test` hands a test program that has its own `main`, and the lines such a
//! program answers with.

/// Options that take a value, as the next word or after `=`; the value of `-Z` may also hang
/// on it.
const WITH_VALUE: [&str; 7] = [
    "--test-threads",
    "--skip",
    "--format",
    "--color",
    "--logfile",
    "--shuffle-seed",
    "-Z",
];

/// Options without a value that change nothing for a program with one test.
const WITHOUT_EFFECT: [&str; 12] = [
    "--nocapture",
    "--no-capture",
    "--show-output",
    "--quiet",
    "-q",
    "--test",
    "--bench",
    "--shuffle",
    "--report-time",
    "--ensure-time",
    "--exclude-should-panic",
    "--force-run-in-process",
];

/// Which tests run by their `#[ignore]` mark.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Ignored {
    /// Ignored tests stay out.
    #[default]
    Left,
    /// Only the ignored tests run.
    Only,
    /// Ignored tests run with the others.
    Included,
}

/// The options of one test run.
#[derive(Debug, Default)]
pub struct TestArgs {
    list: bool,
    ignored: Ignored,
    exact: bool,
    filters: Vec<String>,
    skips: Vec<String>,
}

impl TestArgs {
    /// Reads the arguments behind the program name.
    ///
    /// # Errors
    ///
    /// An option is unknown, or an option that takes a value is the last word.
    pub fn parse(args: impl IntoIterator<Item = String>) -> Result<Self, String> {
        let mut parsed = Self::default();
        let mut words = args.into_iter();
        while let Some(word) = words.next() {
            if word == "--" {
                parsed.filters.extend(words.by_ref());
                break;
            }
            if !word.starts_with('-') {
                parsed.filters.push(word);
                continue;
            }
            match word.as_str() {
                "--list" => parsed.list = true,
                "--ignored" => parsed.ignored = Ignored::Only,
                "--include-ignored" => parsed.ignored = Ignored::Included,
                "--exact" => parsed.exact = true,
                flag if WITHOUT_EFFECT.contains(&flag) => {}
                _ => parsed.take_value(&word, &mut words)?,
            }
        }
        Ok(parsed)
    }

    /// Reads the option `word` that takes a value, from the word itself or from `rest`.
    fn take_value(
        &mut self,
        word: &str,
        rest: &mut impl Iterator<Item = String>,
    ) -> Result<(), String> {
        let (name, attached) = word.strip_prefix("-Z").map_or_else(
            || {
                word.split_once('=')
                    .map_or((word, None), |(name, value)| (name, Some(value.to_owned())))
            },
            |value| ("-Z", (!value.is_empty()).then(|| value.to_owned())),
        );
        if !WITH_VALUE.contains(&name) {
            return Err(format!("unknown option {word}"));
        }
        let value = match attached {
            Some(value) => value,
            None => rest.next().ok_or_else(|| format!("{name} needs a value"))?,
        };
        if name == "--skip" {
            self.skips.push(value);
        }
        Ok(())
    }

    /// Whether the run only lists the tests.
    #[must_use]
    pub const fn list(&self) -> bool {
        self.list
    }

    /// Whether a test that is not `#[ignore]` runs under these options.
    #[must_use]
    pub fn runs(&self, name: &str) -> bool {
        let matches = |wanted: &String| {
            if self.exact {
                name == wanted.as_str()
            } else {
                name.contains(wanted.as_str())
            }
        };
        self.ignored != Ignored::Only
            && !self.skips.iter().any(matches)
            && (self.filters.is_empty() || self.filters.iter().any(matches))
    }
}

/// How the one test of a program ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It ran and passed, or returned early on a machine where it cannot run.
    Passed,
    /// It ran and failed.
    Failed,
    /// The options left it out.
    FilteredOut,
}

/// The lines the standard test runner prints for a program with the one test `name`.
#[must_use]
pub fn result_text(name: &str, outcome: Outcome) -> String {
    let (verdict, passed, failed) = match outcome {
        Outcome::Passed => ("ok", 1, 0),
        Outcome::Failed => ("FAILED", 0, 1),
        Outcome::FilteredOut => {
            return "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; 0 \
                    measured; 1 filtered out"
                .to_owned();
        }
    };
    format!(
        "running 1 test\ntest {name} ... {verdict}\n\ntest result: {verdict}. {passed} passed; \
         {failed} failed; 0 ignored; 0 measured; 0 filtered out"
    )
}

#[cfg(test)]
mod tests {
    use super::{Outcome, TestArgs, result_text};

    const NAME: &str = "the_saved_ui_scale_is_the_scale_of_the_window";

    fn parse(args: &[&str]) -> Result<TestArgs, String> {
        TestArgs::parse(args.iter().map(|&arg| String::from(arg)))
    }

    fn runs(args: &[&str]) -> bool {
        parse(args).unwrap().runs(NAME)
    }

    #[test]
    fn an_option_value_is_no_filter() {
        let cases: &[(&[&str], bool)] = &[
            (&[], true),
            (&["--test-threads", "1"], true),
            (&["--test-threads=1"], true),
            (&["--format", "terse", "--color", "never"], true),
            (&["--logfile", "x"], true),
            (&["--shuffle-seed", "7"], true),
            (&["-Z", "unstable-options"], true),
            (&["-Zunstable-options"], true),
            (&["--nocapture"], true),
            (&["-q"], true),
            (&["ui_scale"], true),
            (&["other"], false),
            (&["other", "ui_scale"], true),
            (&["--", "--odd"], false),
            (&["--", "ui_scale"], true),
        ];
        for &(args, expected) in cases {
            assert_eq!(runs(args), expected, "{args:?}");
        }
    }

    #[test]
    fn skip_exact_and_ignored_are_honored() {
        let cases: &[(&[&str], bool)] = &[
            (&["--skip", "the_saved"], false),
            (&["--skip=the_saved"], false),
            (&["--skip", "other"], true),
            (&["--exact", "the_saved"], false),
            (&["--exact", NAME], true),
            (&["--exact", "--skip", "the_saved"], true),
            (&["--exact", "--skip", NAME], false),
            (&["--ignored"], false),
            (&["--include-ignored"], true),
            (&["ui_scale", "--skip", "window"], false),
        ];
        for &(args, expected) in cases {
            assert_eq!(runs(args), expected, "{args:?}");
        }
        assert!(parse(&["--list"]).unwrap().list());
        assert!(!parse(&[]).unwrap().list());
        let errors: &[(&[&str], &str)] = &[
            (&["--wrong"], "unknown option --wrong"),
            (&["--skip"], "--skip needs a value"),
            (&["--nocapture=1"], "unknown option --nocapture=1"),
        ];
        for &(args, expected) in errors {
            assert_eq!(parse(args).err().as_deref(), Some(expected), "{args:?}");
        }
    }

    #[test]
    fn the_program_says_what_it_did() {
        let cases = [
            (
                Outcome::Passed,
                "running 1 test\ntest a_test ... ok\n\ntest result: ok. 1 passed; 0 failed; \
                 0 ignored; 0 measured; 0 filtered out",
            ),
            (
                Outcome::Failed,
                "running 1 test\ntest a_test ... FAILED\n\ntest result: FAILED. 0 passed; \
                 1 failed; 0 ignored; 0 measured; 0 filtered out",
            ),
            (
                Outcome::FilteredOut,
                "running 0 tests\n\ntest result: ok. 0 passed; 0 failed; 0 ignored; \
                 0 measured; 1 filtered out",
            ),
        ];
        for (outcome, expected) in cases {
            assert_eq!(result_text("a_test", outcome), expected, "{outcome:?}");
        }
    }
}
