//! The command-line checks: the docs, the help pages and the examples against the program's
//! own flag table (`pleochroma_worker::cli::flag_table`) and parser.

use super::tree::{Block, Doc, code_spans, flag_tokens, split_markdown};
use pleochroma_worker::{
    cli::{self, HelpTopic, flag_table},
    radv_workaround,
};
use std::{collections::BTreeSet, net::Ipv6Addr, path::PathBuf};

/// Flags of other programs that the docs name (cargo, the benchmark example, and `systemctl`
/// and `checkpath` of the service notes).
const FOREIGN_FLAGS: [&str; 23] = [
    "--profile",
    "--lib",
    "--exact",
    "--nocapture",
    "--test-threads",
    "--now",
    "--directory",
    "--owner",
    "--mode",
    "--release",
    "--no-default-features",
    "--features",
    "--all-features",
    "--all-targets",
    "--ignored",
    "--workspace",
    "--cfg",
    "--example",
    "--bin",
    "--large",
    "--emit-matrix",
    "--matrix-out",
    "--simulate",
];

/// Every flag of the program, from the table.
pub fn known_flags() -> BTreeSet<&'static str> {
    flag_table()
        .iter()
        .flat_map(|command| command.flags.iter().map(|flag| flag.name))
        .collect()
}

/// The words that select a command: `render`, `serve`, `join`, `cert`, and the five `cert` words.
fn known_words() -> (BTreeSet<&'static str>, BTreeSet<&'static str>) {
    let mut top = BTreeSet::new();
    let mut cert = BTreeSet::new();
    for command in flag_table() {
        let mut words = command.name.split(' ');
        match (words.next(), words.next()) {
            (Some("") | None, _) => {}
            (Some(first), Some(second)) => {
                top.insert(first);
                cert.insert(second);
            }
            (Some(first), None) => {
                top.insert(first);
            }
        }
    }
    (top, cert)
}

/// Whether a flag a document names exists: a flag of the program or of another program the docs
/// name, or a family pattern (`--only-*`) that at least one flag of the program matches.
fn names_a_real_flag(flag: &str, known: &BTreeSet<&str>) -> bool {
    flag.strip_suffix('*').map_or_else(
        || known.contains(flag) || FOREIGN_FLAGS.contains(&flag),
        |prefix| known.iter().any(|name| name.starts_with(prefix)),
    )
}

/// Check 1, document to code: every flag a document names is a flag of the program.
pub fn unknown_flags(docs: &[Doc]) -> Vec<String> {
    let known = known_flags();
    let mut problems = Vec::new();
    for doc in docs {
        for (line, flag) in flag_tokens(&doc.text) {
            if !names_a_real_flag(&flag, &known) {
                problems.push(format!(
                    "{}:{line}: names {flag}, which is not a flag of the command line",
                    doc.rel
                ));
            }
        }
    }
    problems
}

/// Check 1, code to document: every flag of the program is named in the README.
pub fn flags_missing_from_readme(readme: &Doc) -> Vec<String> {
    let named: BTreeSet<String> = flag_tokens(&readme.text)
        .into_iter()
        .map(|(_, flag)| flag)
        .collect();
    let mut problems = Vec::new();
    for command in flag_table() {
        for flag in command.flags {
            if !named.contains(flag.name) {
                problems.push(format!(
                    "README.md never names {} (a flag of \"{}\")",
                    flag.name, command.name
                ));
            }
        }
    }
    problems
}

/// Check 1, help text: the page of each command names every flag the command takes.
pub fn flags_missing_from_help() -> Vec<String> {
    let mut problems = Vec::new();
    for command in flag_table().iter().filter(|c| !c.name.is_empty()) {
        let words: Vec<String> = command.name.split(' ').map(str::to_owned).collect();
        let page = HelpTopic::from_argv(&words).usage();
        let named: BTreeSet<String> = flag_tokens(page).into_iter().map(|(_, f)| f).collect();
        for flag in command.flags {
            if !named.contains(flag.name) {
                problems.push(format!(
                    "the help page of \"{}\" never names {}",
                    command.name, flag.name
                ));
            }
        }
    }
    problems
}

/// The table and the parser agree: a flag of the table is never refused as unknown, and a flag
/// that is not in the table is.
pub fn table_vs_parser() -> Vec<String> {
    let mut problems = Vec::new();
    for command in flag_table().iter().filter(|c| !c.name.is_empty()) {
        let words: Vec<String> = command.name.split(' ').map(str::to_owned).collect();
        if command.flags.is_empty() {
            continue;
        }
        for flag in command.flags {
            let mut argv = words.clone();
            argv.push(flag.name.to_owned());
            if flag.takes_value {
                argv.push("1".to_owned());
            }
            if let Err(message) = cli::parse(&argv)
                && message.starts_with("unknown flag")
            {
                problems.push(format!(
                    "the table lists {} for \"{}\" but the parser refuses it: {message}",
                    flag.name, command.name
                ));
            }
        }
        let mut argv = words;
        argv.push("--no-such-flag".to_owned());
        match cli::parse(&argv) {
            Err(message) if message.starts_with("unknown flag") => {}
            other => problems.push(format!(
                "\"{}\" --no-such-flag was not refused as an unknown flag: {other:?}",
                command.name
            )),
        }
    }
    problems
}

/// One command line of a document: where it stands and its words after the program name.
pub struct Example {
    pub line: usize,
    pub words: Vec<String>,
    /// A usage template (brackets, placeholders, alternatives) rather than a literal command.
    pub synopsis: bool,
}

/// The words after `pleochroma-worker` in a line, up to a `#` comment; `None` if the line is not
/// a command of the program. Leading `NAME=value` words are skipped.
fn program_words(line: &str) -> Option<Vec<String>> {
    let mut words = line
        .split_whitespace()
        .skip_while(|word| word.contains('=') && !word.starts_with('-'));
    if words.next() != Some("pleochroma-worker") {
        return None;
    }
    Some(
        words
            .take_while(|word| !word.starts_with('#'))
            .map(str::to_owned)
            .collect(),
    )
}

/// Whether `word` is an IPv6 address in brackets, with or without a port. Those brackets are
/// part of the address, not the mark of an optional part.
fn is_bracketed_address(word: &str) -> bool {
    word.strip_prefix('[')
        .and_then(|rest| rest.split_once(']'))
        .is_some_and(|(address, port)| {
            address.parse::<Ipv6Addr>().is_ok()
                && (port.is_empty()
                    || port
                        .strip_prefix(':')
                        .is_some_and(|digits| digits.parse::<u16>().is_ok()))
        })
}

/// Whether the words are a usage template: an optional part, a placeholder or alternatives.
fn is_synopsis(words: &[String]) -> bool {
    words
        .iter()
        .any(|word| !is_bracketed_address(word) && word.contains(['[', '<', '|']))
}

/// The command lines of one fenced block; indented lines continue the line above.
fn block_examples(block: &Block) -> Vec<Example> {
    let mut found: Vec<(usize, String)> = Vec::new();
    for (index, line) in block.lines.iter().enumerate() {
        let continues = line.starts_with(char::is_whitespace)
            && !line.trim().is_empty()
            && !line.trim_start().starts_with('#');
        match found.last_mut() {
            Some(last) if continues => {
                last.1.push(' ');
                last.1.push_str(line.trim());
            }
            _ if program_words(line.trim_start()).is_some() => {
                found.push((block.first_line + index, line.trim().to_owned()));
            }
            _ => {}
        }
    }
    found
        .into_iter()
        .filter_map(|(line, text)| {
            let words = program_words(&text)?;
            let synopsis = is_synopsis(&words);
            Some(Example {
                line,
                words,
                synopsis,
            })
        })
        .collect()
}

/// Every command example of a Markdown document: fenced blocks only (not `mermaid`, `rust`,
/// `toml`).
pub fn examples(doc: &Doc) -> Vec<Example> {
    let (blocks, _) = split_markdown(&doc.text);
    blocks
        .iter()
        .filter(|block| !["mermaid", "rust", "toml"].contains(&block.info.as_str()))
        .flat_map(block_examples)
        .collect()
}

/// Takes the global flags (and their values) out of a command line, as `main` does before it
/// parses.
pub fn without_global_flags(words: &[String]) -> Vec<String> {
    let mut argv: Vec<String> = words.to_vec();
    cli::take_global_flags(&mut argv).expect("a global flag has its value");
    let mut out = Vec::new();
    let mut rest = argv.into_iter();
    while let Some(word) = rest.next() {
        if word == "--no-update-check" {
            continue;
        }
        if word == radv_workaround::FLAG {
            let _ = rest.next();
            continue;
        }
        out.push(word);
    }
    out
}

/// The command words of a line: its first word that is not a flag or a flag's value.
fn command_word(argv: &[String]) -> Option<&str> {
    argv.first()
        .map(String::as_str)
        .filter(|word| !word.starts_with(['-', '<']))
}

/// The features a build of the program has, as far as its parser refuses a line without them.
#[derive(Clone, Copy)]
struct Build {
    worker: bool,
    gpu: bool,
}

const THIS_BUILD: Build = Build {
    worker: cfg!(feature = "worker"),
    gpu: cfg!(feature = "gpu"),
};

/// Whether the parser refused `argv` only because `build` lacks a feature the line asks for:
/// the feature is off, the line asks for it and the message is the parser's refusal for it.
/// Any other message stands, whatever words it echoes.
fn refused_for_a_missing_feature(argv: &[String], message: &str, build: Build) -> bool {
    let command = argv.first().map(String::as_str);
    let has = |flag: &str| argv.iter().any(|word| word == flag);
    let lane = has("--render") || has("--only-gpu") || has("--only-cpu");
    let without_worker = !build.worker
        && match command {
            Some("render") => {
                message.starts_with("\"render\" needs a binary built with the `worker` feature")
            }
            Some("join") => {
                message.starts_with("\"join\" needs a binary built with the `worker` feature")
            }
            Some("serve") => lane && message.starts_with("--render (and --only-gpu/--only-cpu"),
            _ => false,
        };
    let without_gpu = !build.gpu
        && has("--only-gpu")
        && message
            .starts_with("--only-gpu requires this binary to be built with the `gpu` feature");
    without_worker || without_gpu
}

/// Check 2, and the subcommand names: each literal example parses with the real parser; each
/// usage template names a command and, for `cert`, a command word that exist.
pub fn example_problems(docs: &[Doc]) -> Vec<String> {
    let (top, cert) = known_words();
    let mut problems = Vec::new();
    for doc in docs.iter().filter(|doc| doc.is_markdown()) {
        for example in examples(doc) {
            let argv = without_global_flags(&example.words);
            let place = format!("{}:{}", doc.rel, example.line);
            if example.synopsis {
                if let Some(word) = command_word(&argv).filter(|w| !top.contains(w)) {
                    problems.push(format!(
                        "{place}: names the command {word:?}, which does not exist"
                    ));
                }
                if argv.first().map(String::as_str) == Some("cert")
                    && let Some(word) = argv.get(1).filter(|w| !cert.contains(w.as_str()))
                {
                    problems.push(format!(
                        "{place}: names \"cert {word}\", which does not exist"
                    ));
                }
            } else if let Err(message) = cli::parse(&argv) {
                // A build without the `worker` or `gpu` feature refuses some commands by design.
                if !refused_for_a_missing_feature(&argv, &message, THIS_BUILD) {
                    problems.push(format!(
                        "{place}: {:?} does not parse: {message}",
                        argv.join(" ")
                    ));
                }
            }
        }
    }
    problems
}

/// A README whose only fenced block holds `command`, on line 4.
fn fenced(command: &str) -> Doc {
    Doc {
        rel: "README.md".to_owned(),
        path: PathBuf::new(),
        text: format!("Intro\n\n```\n{command}\n```\n"),
    }
}

/// A literal command with a bad value is reported with its document and line, although the
/// value reads `feature` or the line holds a bracketed address. Exempting every message that
/// says `feature`, or reading every `[` as a template, fails this.
#[test]
fn a_bad_value_is_reported_beside_the_word_feature_and_an_ipv6_address() {
    for (command, error) in [
        (
            "pleochroma-worker --headless serve --insecure-no-tls --max-connections feature",
            "--max-connections expects a non-negative integer, got \"feature\"",
        ),
        (
            "pleochroma-worker --headless serve --insecure-no-tls\n    --bind [::1]:7878 \
             --max-connections 0",
            "--max-connections must be positive",
        ),
    ] {
        let found = example_problems(&[fenced(command)]);
        assert_eq!(found.len(), 1, "{command}: {found:?}");
        assert!(found[0].starts_with("README.md:4: "), "{found:?}");
        assert!(found[0].contains(error), "{found:?}");
    }
}

/// The controls of the test above: a valid limit, a valid IPv6 address, a usage template and a
/// command this build may lack the feature for are no problem; only the template is one.
#[test]
fn valid_commands_and_templates_pass_the_example_check() {
    for (command, synopsis) in [
        (
            "pleochroma-worker --headless serve --insecure-no-tls --max-connections 4",
            false,
        ),
        (
            "pleochroma-worker --headless serve --insecure-no-tls --bind [::1]:7878",
            false,
        ),
        (
            "pleochroma-worker --headless serve [--bind <ip:port>] --insecure-no-tls",
            true,
        ),
        (
            "pleochroma-worker --headless join coordinator.example:7880",
            false,
        ),
    ] {
        let doc = fenced(command);
        let kinds: Vec<bool> = examples(&doc).iter().map(|e| e.synopsis).collect();
        assert_eq!(kinds, [synopsis], "{command}");
        assert_eq!(example_problems(&[doc]), [] as [String; 0], "{command}");
    }
}

/// Only the parser's refusal for a feature the build lacks and the line asks for is exempt.
#[test]
fn only_a_missing_build_feature_excuses_a_refused_command() {
    let words = |line: &str| -> Vec<String> { line.split(' ').map(str::to_owned).collect() };
    let bare = Build {
        worker: false,
        gpu: false,
    };
    let full = Build {
        worker: true,
        gpu: true,
    };
    let join = "\"join\" needs a binary built with the `worker` feature -- no capacity";
    let argv = words("join coordinator.example:7880");
    assert!(refused_for_a_missing_feature(&argv, join, bare));
    assert!(!refused_for_a_missing_feature(&argv, join, full));
    let number = "--max-connections expects a non-negative integer, got \"feature\"";
    let argv = words("serve --max-connections feature");
    assert!(!refused_for_a_missing_feature(&argv, number, bare));
    let gpu = "--only-gpu requires this binary to be built with the `gpu` feature";
    assert!(refused_for_a_missing_feature(
        &words("serve --only-gpu"),
        gpu,
        bare
    ));
    assert!(!refused_for_a_missing_feature(&words("serve"), gpu, bare));
}

/// The flag scanner reads a link anchor as no flag, a `--name-*` as a family of flags that
/// passes only when a flag of the program starts with it, and another program's flag as known.
#[test]
fn a_link_anchor_is_no_flag_and_a_wildcard_names_a_flag_family() {
    let text = "see [the list](#--headless-the-command-line) and `--only-*`\n\
                run `systemctl enable --now x` with --threads 4";
    let tokens: Vec<String> = flag_tokens(text).into_iter().map(|(_, f)| f).collect();
    assert_eq!(tokens, ["--only-*", "--now", "--threads"]);
    let known = known_flags();
    assert!(
        tokens.iter().all(|flag| names_a_real_flag(flag, &known)),
        "{tokens:?}"
    );
    assert!(!names_a_real_flag("--no-such-family-*", &known));
    assert!(!names_a_real_flag("--no-such-flag", &known));
}

/// Check 1, subcommand names in running text: a code span that starts with the program name or
/// with `cert` names commands that exist.
pub fn span_command_problems(docs: &[Doc]) -> Vec<String> {
    let (top, cert) = known_words();
    let mut problems = Vec::new();
    for doc in docs.iter().filter(|doc| doc.is_markdown()) {
        let (_, prose) = split_markdown(&doc.text);
        for (line, text) in prose {
            for span in code_spans(&text) {
                let words: Vec<String> = span.split_whitespace().map(str::to_owned).collect();
                let argv = match words.first().map(String::as_str) {
                    Some("pleochroma-worker") => without_global_flags(&words[1..]),
                    Some("cert") => words.clone(),
                    _ => continue,
                };
                if argv.first().map(String::as_str) == Some("cert") {
                    if let Some(word) = argv
                        .get(1)
                        .filter(|w| !w.starts_with(['<', '-']) && !cert.contains(w.as_str()))
                    {
                        problems.push(format!(
                            "{}:{line}: names \"cert {word}\", which does not exist",
                            doc.rel
                        ));
                    }
                } else if let Some(word) = command_word(&argv).filter(|w| !top.contains(w)) {
                    problems.push(format!(
                        "{}:{line}: names the command {word:?}, which does not exist",
                        doc.rel
                    ));
                }
            }
        }
    }
    problems
}
