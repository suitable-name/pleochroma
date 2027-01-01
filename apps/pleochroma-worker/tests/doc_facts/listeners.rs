//! The four listener flags of `serve` in its help page and the README: every synopsis and
//! every declaration asks for an IP address and a port. A host name is refused at start
//! (`src/serve/addresses.rs`); addresses a command dials are not covered here.

use super::tree::read_doc;
use pleochroma_worker::cli::HelpTopic;

const HELP: &str = "the serve help";
const README: &str = "README.md";

/// Each listener flag with its default port.
const LISTENERS: [(&str, u16); 4] = [
    ("--bind", 7878),
    ("--enroll-bind", 7879),
    ("--worker-bind", 7880),
    ("--worker-enroll-bind", 7881),
];

/// The usage templates of `serve`, each joined with its indented continuation lines.
fn synopses(text: &str) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    let mut open = false;
    for line in text.lines() {
        let trimmed = line.trim_start();
        if trimmed.starts_with("pleochroma-worker ") {
            open = trimmed.starts_with("pleochroma-worker --headless serve ");
            if open {
                found.push(trimmed.to_owned());
            }
            continue;
        }
        open = open && line.starts_with(' ') && trimmed.starts_with(['[', '-']);
        if open && let Some(last) = found.last_mut() {
            last.push(' ');
            last.push_str(trimmed);
        }
    }
    // A literal command of the README has no optional part.
    found.retain(|synopsis| synopsis.contains('['));
    found
}

/// The value written after each occurrence of exactly `flag` in `synopsis`.
fn values<'a>(synopsis: &'a str, flag: &str) -> Vec<&'a str> {
    let words: Vec<&str> = synopsis.split_whitespace().collect();
    words
        .windows(2)
        .filter(|pair| pair[0].trim_start_matches('[') == flag)
        .map(|pair| pair[1].trim_end_matches(']'))
        .collect()
}

/// The two templates: the first has all four flags, the plaintext one only `--bind`.
fn synopsis_problems(source: &str, text: &str) -> Vec<String> {
    let found = synopses(text);
    let [secure, plain] = found.as_slice() else {
        return vec![format!("{source}: {} serve synopses, not 2", found.len())];
    };
    let mut problems = Vec::new();
    for (number, synopsis) in [(1, secure), (2, plain)] {
        for (flag, _) in LISTENERS {
            let wanted: &[&str] = if number == 1 || flag == "--bind" {
                &["<ip:port>"]
            } else {
                &[]
            };
            let got = values(synopsis, flag);
            if got != wanted {
                problems.push(format!(
                    "{source}: synopsis {number} writes `{flag}` as {got:?}, not {wanted:?}"
                ));
            }
        }
    }
    problems
}

/// The words of the entry that declares `flag`: the help's option block, the README's table row.
fn declaration(source: &str, text: &str, flag: &str) -> Option<String> {
    let opening = if source == HELP {
        format!("    {flag} ")
    } else {
        format!("| `{flag} ")
    };
    let words: Vec<&str> = text
        .lines()
        .skip_while(|line| !line.starts_with(&opening))
        .enumerate()
        .take_while(|(at, line)| {
            *at == 0 || (source == HELP && !line.is_empty() && !line.starts_with("    --"))
        })
        .flat_map(|(_, line)| line.split_whitespace())
        .collect();
    (!words.is_empty()).then(|| words.join(" "))
}

/// What the declaration of each flag lacks: the `<ip:port>` value, the words and an IPv6 form.
fn declaration_problems(source: &str, text: &str) -> Vec<String> {
    let mut problems = Vec::new();
    for (flag, port) in LISTENERS {
        let Some(found) = declaration(source, text, flag) else {
            problems.push(format!("{source}: `{flag}` has no declaration"));
            continue;
        };
        let opening = if source == HELP {
            format!("{flag} <ip:port> ")
        } else {
            format!("| `{flag} <ip:port>` |")
        };
        if !found.starts_with(&opening) {
            problems.push(format!("{source}: `{flag}` does not take <ip:port>"));
        }
        if !found.to_lowercase().contains("an ip address and a port") {
            problems.push(format!(
                "{source}: `{flag}` does not ask for an IP address and a port"
            ));
        }
        if !found.contains(&format!("[::1]:{port}")) {
            problems.push(format!(
                "{source}: `{flag}` shows no bracketed IPv6 address"
            ));
        }
    }
    problems
}

fn problems(source: &str, text: &str) -> Vec<String> {
    let mut found = synopsis_problems(source, text);
    found.extend(declaration_problems(source, text));
    found
}

fn texts() -> [(&'static str, String); 2] {
    [
        (HELP, HelpTopic::Serve.usage().to_owned()),
        (README, read_doc(README).text),
    ]
}

/// Every problem of the serve help and the README.
pub fn all_problems() -> Vec<String> {
    texts()
        .iter()
        .flat_map(|(source, text)| problems(source, text))
        .collect()
}

/// One wrong value in the second synopsis, or a lost declaration, is reported with its
/// flag and text. A check of the README alone, or of the first synopsis alone, would miss it.
#[test]
fn one_wrong_listener_value_is_reported_with_its_flag_and_text() {
    for (source, text) in texts() {
        assert_eq!(problems(source, &text), [] as [String; 0]);

        let good = "[--bind <ip:port>]";
        let at = text.rfind(good).expect("the second synopsis");
        let mut second = text.clone();
        second.replace_range(at..at + good.len(), "[--bind <host:port>]");
        let found = problems(source, &second);
        assert_eq!(found.len(), 1, "{found:?}");
        assert!(
            found[0].starts_with(&format!("{source}: synopsis 2 writes `--bind`")),
            "{found:?}"
        );

        let flag = "--worker-enroll-bind";
        let entry = if source == HELP {
            format!("\n    {flag} ")
        } else {
            format!("\n| `{flag} ")
        };
        let lost = text.replacen(&entry, "\n(removed) ", 1);
        assert_ne!(lost, text);
        assert_eq!(
            problems(source, &lost),
            [format!("{source}: `{flag}` has no declaration")]
        );
    }
}
