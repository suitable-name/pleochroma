//! No harness prints what the program said without the privacy filter.
//!
//! The harnesses may run on a copy of the owner's library, so a message, a panic text or a
//! file dialog failure can hold a folder with the user's name. `harness_kit::said` reads them
//! and hands out a type that cannot be printed raw.

use pleochroma_cut_test_support::app_source::{block, source, sources};
use pleochroma_rules::{Breach, SourceText, code_identifiers};

use super::hits;

const RAW_TEXT: &str = "RAW_TEXT";

/// The calls that give a raw text.
const GETTERS: [&str; 5] = [
    "get_toast_message(",
    "take_picker_failures(",
    "messages_since(",
    "shown_problem(",
    "shown_messages(",
];

/// The uiprobe function that takes the panic texts; its import counts too.
const PANICS: &str = "take_panics";

/// The folders whose files are harness code; [`ROOTS`] belong to them. `src/harness_support` is
/// left out: it is the seam that hands the raw texts over.
const FOLDERS: [&str; 7] = [
    "tests/ui_screens",
    "tests/tutorial_videos",
    "src/harness_effects",
    "src/harness_kit",
    "src/harness_lessons",
    "src/harness_privacy",
    "src/harness_routes",
];

/// The module files beside their folders.
const ROOTS: [&str; 4] = [
    "src/harness_effects.rs",
    "src/harness_lessons.rs",
    "src/harness_privacy.rs",
    "src/harness_routes.rs",
];

/// A file that may read a raw text.
struct Allowed {
    path: &'static str,
    /// The names it may use; none means every one.
    forms: &'static [&'static str],
    reason: &'static str,
}

const ALLOWED: [Allowed; 2] = [
    Allowed {
        path: "src/harness_kit/said.rs",
        forms: &[],
        reason: "the readers themselves",
    },
    Allowed {
        path: "src/harness_kit/ctx.rs",
        forms: &["shown_problem("],
        reason: "the text is part of the key that keeps one card one finding, and the finding \
                 shows it through the filter",
    },
];

fn harness_sources() -> Vec<SourceText> {
    FOLDERS
        .iter()
        .flat_map(|folder| sources(folder, "rs"))
        .chain(ROOTS.map(source))
        .collect()
}

/// The reads of raw texts in `file`, each with the name it uses in `words`.
fn raw_reads(file: &SourceText) -> Vec<Breach> {
    let mut found = Vec::new();
    for getter in GETTERS {
        found.extend(hits(RAW_TEXT, file, &[getter]).into_iter().map(|mut breach| {
            breach.words = vec![getter.to_owned()];
            breach
        }));
    }
    found.extend(
        code_identifiers(file.path(), file.text())
            .into_iter()
            .filter(|(_, word)| word == PANICS)
            .map(|(line, word)| Breach {
                path: file.path().to_owned(),
                line,
                rule: RAW_TEXT,
                text: word.clone(),
                words: vec![word],
            }),
    );
    found
}

/// The reads that no entry of `allowed` covers, and the entries that cover nothing.
fn problems(files: &[SourceText], allowed: &[Allowed]) -> Vec<String> {
    let mut used = vec![false; allowed.len()];
    let mut problems = Vec::new();
    for breach in files.iter().flat_map(raw_reads) {
        let entry = allowed.iter().position(|entry| {
            entry.path == breach.path
                && (entry.forms.is_empty()
                    || breach
                        .words
                        .iter()
                        .all(|word| entry.forms.contains(&word.as_str())))
        });
        if let Some(at) = entry {
            used[at] = true;
            continue;
        }
        problems.push(format!(
            "{}:{}: a raw read: {}",
            breach.path, breach.line, breach.text
        ));
    }
    problems.extend(
        allowed
            .iter()
            .zip(used)
            .filter(|(_, used)| !used)
            .map(|(entry, _)| {
                format!(
                    "the entry for {} ({}) covers nothing",
                    entry.path, entry.reason
                )
            }),
    );
    problems
}

/// The values read from the screen that `file` puts into an error unfiltered.
fn raw_readbacks(file: &SourceText) -> Vec<String> {
    /// The form, the openers its statement must not hold unfiltered, and whether it counts
    /// only as an argument (followed by `,` or `)`).
    const FORMS: [(&str, [&str; 2], bool); 3] = [
        ("{actual:?}", ["format!(", "Err("], false),
        ("accessible_label()", ["Err(", "ok_or_else("], true),
        ("accessible_value()", ["Err(", "ok_or_else("], true),
    ];
    const FILTERS: [&str; 3] = ["safe_text(", "private_finding(", "redact("];
    let text = file.code_and_strings();
    let mut found = Vec::new();
    for (form, openers, as_argument) in FORMS {
        for (at, _) in text.match_indices(form) {
            let next = text[at + form.len()..].trim_start().chars().next();
            if as_argument && !matches!(next, Some(',' | ')')) {
                continue;
            }
            let before = &text[..at];
            let statement = &before[before.rfind(';').map_or(0, |end| end + 1)..];
            if openers.iter().any(|opener| statement.contains(opener))
                && !FILTERS.iter().any(|filter| statement.contains(filter))
            {
                found.push(format!("{}: {form}", file.path()));
            }
        }
    }
    found
}

fn sample(text: &str) -> SourceText {
    SourceText::new("tests/ui_screens/a.rs", text).expect("a Rust sample")
}

#[test]
fn no_harness_reads_a_message_raw() {
    let cases = [
        (
            "let said = ui.get_toast_message();\nreturn Err(format!(\"{said}\"));",
            1,
        ),
        ("use uiprobe::take_panics;", 1),
        ("let p = take_panics();", 1),
        ("harness_support::take_picker_failures().join(\"; \")", 1),
        ("harness_support\n::messages_since(mark)", 1),
        ("shown_problem()", 1),
        ("shown_messages()", 1),
        ("// ui.get_toast_message()", 0),
        ("let a = \"get_toast_message(\";", 0),
        ("ui.set_toast_visible(false);", 0),
    ];
    for (text, count) in cases {
        assert_eq!(raw_reads(&sample(text)).len(), count, "{text}");
    }

    let files = harness_sources();
    assert_eq!(problems(&files, &ALLOWED), [] as [String; 0]);

    let [readers, card] = ALLOWED;
    let idle = Allowed {
        path: "src/harness_kit/part.rs",
        forms: &[],
        reason: "a sample",
    };
    assert_eq!(
        problems(&files, &[readers, card, idle]),
        ["the entry for src/harness_kit/part.rs (a sample) covers nothing"]
    );
}

#[test]
fn a_readback_in_an_error_goes_through_the_filter() {
    // `SHOWN` stands for the form that prints the value.
    let shown = concat!("{", "actual:?}");
    let cases = [
        ("Err(format!(\"SHOWN\"))", 1),
        ("Err(cfg.safe_text(&format!(\"SHOWN\"), \"x\"))", 0),
        ("println!(\"SHOWN\")", 0),
        ("ok_or_else(|| f(e.accessible_label(), 1))", 1),
        ("Err(op.redact(&f(e.accessible_value(), 1), \"x\"))", 0),
        ("let l = e.accessible_label();", 0),
        ("Err(a); g(e.accessible_label(), 1)", 0),
    ];
    for (text, count) in cases {
        let file = sample(&text.replace("SHOWN", shown));
        assert_eq!(raw_readbacks(&file).len(), count, "{text}");
    }

    // The debug log masks on its own.
    let found: Vec<String> = harness_sources()
        .iter()
        .filter(|file| {
            !file.path().ends_with("/debug_log.rs") && !file.path().contains("/debug_log/")
        })
        .flat_map(raw_readbacks)
        .collect();
    assert_eq!(found, [] as [String; 0]);
}

#[test]
fn the_scenarios_of_the_harness_use_the_readers() {
    let shot = block(
        "tests/ui_screens/explore_shots.rs",
        "fn manual_commands_at(",
    );
    for part in ["said::toast(&ui)", ".safe(&sc.cfg.private_words)"] {
        assert!(shot.contains(part), "{part}: {shot}");
    }
    assert!(!shot.contains("{said:?}"), "{shot}");

    let mut hands = 0;
    for file in [
        "src/harness_routes",
        "tests/tutorial_videos",
        "tests/ui_harness/scenarios/tutorials",
    ]
    .iter()
    .flat_map(|folder| sources(folder, "rs"))
    .chain([source("src/harness_routes.rs")])
    {
        let redacts = hits(RAW_TEXT, &file, &["fn redact("]).len();
        let shows = hits(RAW_TEXT, &file, &["fn show("]).len();
        assert_eq!(redacts, shows, "{}", file.path());
        hands += redacts;
    }
    assert!(hands > 1, "no hands were read");
}
