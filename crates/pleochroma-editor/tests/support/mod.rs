//! Shared guard implementations and their synthetic controls.

mod baseline;
mod contract;
pub mod fixtures;
mod guard_tests;
mod production;

use std::{path::Path, sync::OnceLock};

use pleochroma_rules::{Breach, assert_breaches_allowed};

pub const STRICT_LINT_FILES: &[&str] = &[
    "src/manipulate/target.rs",
    "src/manipulate/meet_pick.rs",
    "src/manipulate/frame.rs",
    "src/manipulate/drag.rs",
    "src/manipulate/diagram2d.rs",
    "src/cut_sheet/diagram.rs",
    "src/index_offset.rs",
    "src/manipulate/frame_tests.rs",
    "src/manipulate/meet_pick_tests.rs",
];

type Sources = [(String, String)];

const VALIDITY: &str = "src/retarget/validity.rs";
const LAYOUT: &str = "src/cut_sheet/layout.rs";
const VERDICT: &str = "src/verdict.rs";
const MODEL: &str = "src/view_model/mod.rs";
const SNAP: &str = "src/verdict/snap.rs";

fn editor() -> &'static Sources {
    static SOURCES: OnceLock<Vec<(String, String)>> = OnceLock::new();
    SOURCES.get_or_init(|| production::sources(Path::new(env!("CARGO_MANIFEST_DIR"))))
}

fn required<'a>(sources: &'a Sources, path: &str) -> &'a str {
    let (_, text) = sources
        .iter()
        .find(|(candidate, text)| candidate == path && !text.trim().is_empty())
        .unwrap_or_else(|| panic!("missing production code in {path}"));
    text
}

pub fn contract() {
    let sources = editor();
    required(sources, "src/lib.rs");
    let breaches: Vec<_> = sources
        .iter()
        .flat_map(|(path, code)| contract::findings(path, code))
        .collect();
    baseline::check(&breaches, baseline::PERMITTED);
}

/// Identifiers, path separators and single punctuation tokens. The reader has
/// already masked comments and literals. Production checks also hide test items.
struct Tokens<'a> {
    words: Vec<&'a str>,
    lines: Vec<usize>,
}

impl<'a> Tokens<'a> {
    fn new(code: &'a str) -> Self {
        let mut words = Vec::new();
        let mut lines = Vec::new();
        for (index, line) in code.lines().enumerate() {
            let mut rest = line.trim_start();
            while !rest.is_empty() {
                let first = rest.chars().next().expect("nonempty token");
                let ident = rest.strip_prefix("r#").unwrap_or(rest);
                let len = if first.is_alphanumeric() || first == '_' {
                    rest.len() - ident.len()
                        + ident
                            .find(|c: char| !c.is_alphanumeric() && c != '_')
                            .unwrap_or(ident.len())
                } else if rest.starts_with("::") {
                    2
                } else {
                    first.len_utf8()
                };
                let (word, tail) = rest.split_at(len);
                words.push(word.strip_prefix("r#").unwrap_or(word));
                lines.push(index + 1);
                rest = tail.trim_start();
            }
        }
        Self { words, lines }
    }

    fn word(&self, index: usize) -> &'a str {
        self.words.get(index).copied().unwrap_or_default()
    }

    fn previous(&self, index: usize) -> &'a str {
        self.word(index.wrapping_sub(1))
    }

    fn called(&self, index: usize) -> bool {
        self.word(index + 1) == "(" && self.previous(index) != "fn"
    }

    /// The innermost function owns a use, even inside a closure. A nested
    /// function takes its own name until its closing brace.
    fn visit(&self, mut inspect: impl FnMut(usize, Function<'a>)) {
        let mut stack = Vec::new();
        let mut current = Function::default();
        let mut pending = None;
        let mut item_start = 0;
        for (i, &word) in self.words.iter().enumerate() {
            match word {
                "fn" if self.word(i + 1) != "(" => {
                    let native = self.words[item_start..i].windows(12).any(|w| {
                        w == [
                            "#",
                            "[",
                            "cfg",
                            "(",
                            "not",
                            "(",
                            "target_arch",
                            "=",
                            "wasm32",
                            ")",
                            ")",
                            "]",
                        ]
                    });
                    pending = Some(Function {
                        name: self.word(i + 1),
                        native,
                        module_root: stack.is_empty(),
                    });
                }
                "{" => {
                    stack.push(current);
                    current = pending.take().unwrap_or(current);
                    item_start = i + 1;
                }
                "}" => {
                    current = stack.pop().expect("balanced Rust braces");
                    item_start = i + 1;
                }
                ";" => {
                    inspect(i, current);
                    pending = None;
                    item_start = i + 1;
                }
                _ => inspect(i, current),
            }
        }
    }

    fn breach(&self, path: &str, index: usize, rule: &'static str, text: String) -> Breach {
        Breach {
            path: path.to_owned(),
            line: self.lines[index],
            rule,
            text,
            words: Vec::new(),
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Function<'a> {
    name: &'a str,
    native: bool,
    module_root: bool,
}

pub fn validity() {
    check_validity(editor());
}

fn check_validity(sources: &Sources) {
    required(sources, VALIDITY);
    let mut reached = 0;
    let mut called = false;
    for (path, code) in sources {
        if path == VALIDITY || path.starts_with("src/retarget/validity/") {
            reached += 1;
            let tokens = Tokens::new(code);
            for (i, &word) in tokens.words.iter().enumerate() {
                assert_ne!(word, "GIRDLE_COS_EPS", "{path}:{}", tokens.lines[i]);
                called |= word == "is_girdle_angle" && tokens.called(i);
            }
        }
    }
    assert!(reached > 1, "the scan reaches the validity submodules");
    assert!(called, "validity no longer calls is_girdle_angle");
}

pub fn sheet() {
    check_layout(required(editor(), LAYOUT));
}

fn check_layout(code: &str) {
    let tokens = Tokens::new(code);
    let mut called = false;
    for (i, &word) in tokens.words.iter().enumerate() {
        if tokens.called(i) {
            assert!(
                !matches!(word, "yield_report" | "yield_report_with"),
                "{LAYOUT}:{} calls {word}",
                tokens.lines[i]
            );
            called |= word == "prepare_cutting_sheet" && tokens.previous(i) == ".";
        }
    }
    assert!(called, "{LAYOUT} no longer calls prepare_cutting_sheet");
}

pub fn refresh() {
    check_refresh(editor());
}

fn check_refresh(sources: &Sources) {
    for root in [VERDICT, MODEL, SNAP] {
        required(sources, root);
    }
    let breaches = refresh_tree(sources);
    assert_breaches_allowed(&breaches, &[]);
}

fn refresh_tree(sources: &Sources) -> Vec<Breach> {
    let mut breaches = Vec::new();
    let mut reached = 0;
    for (path, code) in sources {
        if path == VERDICT
            || path.starts_with("src/verdict/")
            || path.starts_with("src/view_model/")
        {
            reached += 1;
            breaches.extend(refresh_calls(path, code));
        }
    }
    assert!(reached > 6, "the scan reaches both refresh trees");
    breaches
}

fn refresh_calls(path: &str, code: &str) -> Vec<Breach> {
    let tokens = Tokens::new(code);
    let mut breaches = Vec::new();
    let mut snap_call_seen = false;
    tokens.visit(|i, function| {
        let word = tokens.word(i);
        if !matches!(word, "cut_meets" | "meet_pick_states") {
            return;
        }
        let nonempty_call = tokens.called(i) && tokens.word(i + 2) != ")";
        let method_value = !tokens.called(i)
            && tokens.previous(i) == "::"
            && tokens.word(i.wrapping_sub(2)) != "StoneWalk";
        if !nonempty_call && !method_value {
            return;
        }
        // The explicit action gets one call on the masts it just solved. Every
        // other call with arguments builds a separate walk in a refresh path.
        let snap = path == SNAP
            && function.module_root
            && function.name == "snap_to_meets"
            && tokens
                .words
                .get(i.saturating_sub(5)..i + 5)
                .is_some_and(|words| {
                    words
                        == [
                            "let",
                            "meets",
                            "=",
                            "design",
                            ".",
                            "cut_meets",
                            "(",
                            "&",
                            "solved",
                            ")",
                        ]
                });
        if snap && !snap_call_seen {
            snap_call_seen = true;
        } else {
            breaches.push(tokens.breach(
                path,
                i,
                "extra walk",
                format!("{}: {word}", function.name),
            ));
        }
    });
    breaches
}
