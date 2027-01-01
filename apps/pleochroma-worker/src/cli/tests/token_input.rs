// A token from standard input or a file, and a warning for a token typed as a value.

use crate::cli::{parse::parse_cert_claim_with, token_input::TokenInput};
use std::{
    cell::RefCell,
    path::{Path, PathBuf},
};

const TOKEN: &str = "GW1-SECRET-TOKEN-TEXT";

/// Standard input and one file, both in memory; the warnings are kept.
struct Fake {
    stdin: String,
    file: (PathBuf, String),
    warnings: RefCell<Vec<String>>,
}

impl Fake {
    fn with(stdin: &str, file_text: &str) -> Self {
        Self {
            stdin: stdin.to_owned(),
            file: (PathBuf::from("token.txt"), file_text.to_owned()),
            warnings: RefCell::new(Vec::new()),
        }
    }
}

impl TokenInput for Fake {
    fn read_stdin(&self) -> Result<String, String> {
        Ok(self.stdin.clone())
    }

    fn read_file(&self, path: &Path) -> Result<String, String> {
        if path == self.file.0 {
            Ok(self.file.1.clone())
        } else {
            Err(format!("--token-file {}: no such file", path.display()))
        }
    }

    fn warn_literal(&self, flag: &str) {
        self.warnings
            .borrow_mut()
            .push(format!("warned about {flag}"));
    }
}

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|w| (*w).to_owned()).collect()
}

fn claim_words(token_words: &[&str]) -> Vec<String> {
    let mut all = words(token_words);
    all.extend(words(&["--addr", "host:7879", "--out", "bundle"]));
    all
}

// Would fail if `-` were taken as the token itself instead of reading standard input.
#[test]
fn a_dash_token_is_read_from_standard_input() {
    let input = Fake::with(&format!("  {TOKEN}\nsecond line\n"), "");
    let argv = claim_words(&["--token", "-"]);

    let parsed = parse_cert_claim_with(&argv, &input).unwrap();

    assert_eq!(parsed.token, TOKEN);
    assert!(input.warnings.borrow().is_empty(), "stdin is the safe way");
    assert!(!argv.join(" ").contains(TOKEN), "the token is not in argv");
}

// Would fail if `--token-file` were not read, or read past the first line.
#[test]
fn a_token_file_gives_the_first_line_of_the_file() {
    let input = Fake::with("", &format!("{TOKEN}\r\nnot the token\n"));
    let argv = claim_words(&["--token-file", "token.txt"]);

    let parsed = parse_cert_claim_with(&argv, &input).unwrap();

    assert_eq!(parsed.token, TOKEN);
    assert!(input.warnings.borrow().is_empty());
    assert!(!argv.join(" ").contains(TOKEN));
}

// Would fail if a token typed as a value stopped working or stopped warning, or if the warning
// printed the token.
#[test]
fn a_token_typed_as_a_value_still_works_and_warns_without_naming_it() {
    let input = Fake::with("", "");

    let parsed = parse_cert_claim_with(&claim_words(&["--token", TOKEN]), &input).unwrap();

    assert_eq!(parsed.token, TOKEN);
    let warnings = input.warnings.borrow();
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(!warnings[0].contains(TOKEN));
}

#[test]
fn both_token_forms_together_and_empty_sources_are_refused_without_the_token() {
    let input = Fake::with("\n", "   \n");

    let both = parse_cert_claim_with(
        &claim_words(&["--token", "-", "--token-file", "token.txt"]),
        &input,
    )
    .unwrap_err();
    assert!(both.contains("not both"), "{both}");

    let empty_stdin = parse_cert_claim_with(&claim_words(&["--token", "-"]), &input).unwrap_err();
    assert!(empty_stdin.contains("no token was found"), "{empty_stdin}");
    let empty_file =
        parse_cert_claim_with(&claim_words(&["--token-file", "token.txt"]), &input).unwrap_err();
    assert!(empty_file.contains("no token was found"), "{empty_file}");
    let missing =
        parse_cert_claim_with(&claim_words(&["--token-file", "absent.txt"]), &input).unwrap_err();
    assert!(missing.contains("absent.txt"), "{missing}");

    let none = parse_cert_claim_with(&words(&["--addr", "h:1", "--out", "o"]), &input).unwrap_err();
    assert!(none.contains("requires --token"), "{none}");
}

#[cfg(feature = "worker")]
#[test]
fn join_reads_its_token_from_standard_input_or_a_file() {
    use crate::cli::parse::parse_join_with;

    let from_stdin = Fake::with(&format!("{TOKEN}\n"), "");
    let argv = words(&["--coordinator", "host:7880", "--token", "-"]);
    let parsed = parse_join_with(&argv, &from_stdin).unwrap();
    assert_eq!(parsed.token.as_deref(), Some(TOKEN));
    assert!(from_stdin.warnings.borrow().is_empty());

    let from_file = Fake::with("", &format!("{TOKEN}\n"));
    let argv = words(&["--coordinator", "host:7880", "--token-file", "token.txt"]);
    let parsed = parse_join_with(&argv, &from_file).unwrap();
    assert_eq!(parsed.token.as_deref(), Some(TOKEN));

    let literal = Fake::with("", "");
    let argv = words(&["--coordinator", "host:7880", "--token", TOKEN]);
    assert_eq!(
        parse_join_with(&argv, &literal).unwrap().token.as_deref(),
        Some(TOKEN)
    );
    assert_eq!(literal.warnings.borrow().len(), 1);

    let none = parse_join_with(&words(&["--coordinator", "host:7880"]), &literal).unwrap();
    assert_eq!(none.token, None);
}
