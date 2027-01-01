//! Source rules of the window's `.slint` pages that no window check can see:
//!
//! - `SLINT_RETIRED`: a component that was a copy of a kit or shared part is defined nowhere
//!   again (`PortChip` is the kit's `KitChip`, `ToolRow` is the shared `FormRow`, `NumStep` and
//!   `StepButton` are the one `Stepper` of `ui/parts.slint`);
//! - `SLINT_STEPPER_WIDTH`: a `Stepper` with a `zero-text` or `max-text` sets no `w` (its width
//!   follows the longer of the two texts);
//! - `SLINT_LOADED`: every `loaded` flag of a page state is read by some page (a flag that nothing
//!   reads makes a page claim it is filled when it is not);
//! - `SLINT_MODE_WORDS`: the words of the render mode are written once, in
//!   `ui/pages/page_parts.slint`, and read from there;
//! - `SLINT_ROW_ICON`: the row of a live render (`OvLiveRow`) draws no phone: its owner may be a
//!   computer;
//! - `SLINT_GLOBAL_READ`: every `in` and `in-out` property of an `export global` is read in
//!   some `.slint` file (`Global.name`, or inside a binding of the global itself); a pure
//!   assignment is no read;
//! - `SLINT_GLOBAL_INOUT`: every `in-out` property of an `export global` is written by Slint
//!   somewhere (an assignment or a `<=>`); otherwise it is `in` (only Rust writes it) or `out`
//!   (only the global's own functions and bindings write it); an `in` property Slint writes is
//!   refused by the compiler and must be `in-out`.
//!
//! `slint_strips.rs` holds the rule of the `MessageStrip`. Each rule has samples (text that must be reported, text that must not).

use pleochroma_rules::Breach;

use super::{Sample, assert_samples, breach, defined_names, slint_views, walked};

const SLINT_RETIRED: &str = "SLINT_RETIRED";
const SLINT_STEPPER_WIDTH: &str = "SLINT_STEPPER_WIDTH";
const SLINT_LOADED: &str = "SLINT_LOADED";
const SLINT_MODE_WORDS: &str = "SLINT_MODE_WORDS";
const SLINT_ROW_ICON: &str = "SLINT_ROW_ICON";
const SLINT_GLOBAL_READ: &str = "SLINT_GLOBAL_READ";
const SLINT_GLOBAL_INOUT: &str = "SLINT_GLOBAL_INOUT";

/// Components that were copies of shared parts.
const RETIRED: &[&str] = &["PortChip", "ToolRow", "NumStep", "StepButton"];

/// The words of the render mode.
const MODE_WORDS: &[&str] = &["GPU + CPU", "GPU only", "CPU only"];

/// The one file that holds the words of the render mode.
const MODE_FILE: &str = "ui/pages/page_parts.slint";

/// The line (from 1) of the byte `at` of `text`.
pub fn line_of(text: &str, at: usize) -> usize {
    text[..at].matches('\n').count() + 1
}

/// The text of line `line` (from 1) of `text`.
pub fn raw_line(text: &str, line: usize) -> &str {
    text.lines().nth(line - 1).unwrap_or("")
}

/// The byte of the brace that closes the one at `open` in `code`.
fn closing_brace(code: &str, open: usize) -> Option<usize> {
    let mut depth = 0_usize;
    for (at, c) in code[open..].char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth -= 1;
                if depth == 0 {
                    return Some(open + at);
                }
            }
            _ => {}
        }
    }
    None
}

/// The text between two braces without what is nested deeper: the properties of the element
/// itself, not those of its children and callbacks.
fn own_text(inner: &str) -> String {
    let mut depth = 0_usize;
    inner
        .chars()
        .map(|c| match c {
            '{' => {
                depth += 1;
                ' '
            }
            '}' => {
                depth = depth.saturating_sub(1);
                ' '
            }
            _ if depth > 0 => ' ',
            _ => c,
        })
        .collect()
}

/// Whether `own` sets the property `name` (`name:` at a word start).
fn sets_property(own: &str, name: &str) -> bool {
    own.match_indices(name).any(|(at, _)| {
        let before = own[..at].chars().next_back();
        let glued = before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-');
        !glued && own[at + name.len()..].trim_start().starts_with(':')
    })
}

/// The blocks `keyword Name ... { ... }` of a `.slint` code view: the line of the keyword, the
/// name and the text between the braces.
fn blocks<'a>(code: &'a str, keyword: &str) -> Vec<(usize, &'a str, &'a str)> {
    let mut out = Vec::new();
    for (at, _) in code.match_indices(keyword) {
        let before = code[..at].chars().next_back();
        let after = &code[at + keyword.len()..];
        if before.is_some_and(|c| !c.is_whitespace()) || !after.starts_with(char::is_whitespace) {
            continue;
        }
        let rest = after.trim_start();
        let name_end = rest
            .find(|c: char| !(c.is_alphanumeric() || c == '_' || c == '-'))
            .unwrap_or(rest.len());
        let Some(open) = code[at..].find('{').map(|found| at + found) else {
            continue;
        };
        if let Some(close) = closing_brace(code, open) {
            out.push((line_of(code, at), &rest[..name_end], &code[open + 1..close]));
        }
    }
    out
}

/// A component that was a copy of a shared part, defined again.
fn retired_breaches(path: &str, text: &str) -> Vec<Breach> {
    defined_names(text)
        .into_iter()
        .filter(|(_, name)| RETIRED.contains(&name.as_str()))
        .map(|(line, _)| breach(path, line, SLINT_RETIRED, raw_line(text, line)))
        .collect()
}

/// A `Stepper` that sets `w` and also a `zero-text` or `max-text`.
fn stepper_width_breaches(path: &str, text: &str) -> Vec<Breach> {
    let code = slint_views(text).code;
    let mut out = Vec::new();
    for (at, _) in code.match_indices("Stepper") {
        let before = code[..at].chars().next_back();
        if before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '-') {
            continue;
        }
        let rest = &code[at + "Stepper".len()..];
        if !rest.trim_start().starts_with('{') {
            continue;
        }
        let open = at + "Stepper".len() + (rest.len() - rest.trim_start().len());
        let Some(close) = closing_brace(&code, open) else {
            continue;
        };
        let own = own_text(&code[open + 1..close]);
        if sets_property(&own, "w")
            && (sets_property(&own, "zero-text") || sets_property(&own, "max-text"))
        {
            let line = line_of(&code, at);
            out.push(breach(
                path,
                line,
                SLINT_STEPPER_WIDTH,
                raw_line(text, line),
            ));
        }
    }
    out
}

/// A global with a `loaded` flag that no `.slint` file reads (`Name.loaded`).
fn loaded_breaches(files: &[(String, String)]) -> Vec<Breach> {
    let codes: Vec<String> = files
        .iter()
        .map(|(_, text)| slint_views(text).code)
        .collect();
    let mut out = Vec::new();
    for ((path, text), code) in files.iter().zip(&codes) {
        for (line, name, inner) in blocks(code, "global") {
            if !own_text(inner).contains("<bool> loaded") {
                continue;
            }
            let read = format!("{name}.loaded");
            if !codes.iter().any(|other| other.contains(&read)) {
                out.push(breach(path, line, SLINT_LOADED, raw_line(text, line)));
            }
        }
    }
    out
}

/// A string with a word of the render mode outside the one file that holds them.
fn mode_word_breaches(path: &str, text: &str) -> Vec<Breach> {
    if path == MODE_FILE {
        return Vec::new();
    }
    let strings = slint_views(text).strings;
    strings
        .lines()
        .enumerate()
        .filter(|(_, line)| MODE_WORDS.iter().any(|word| line.contains(word)))
        .map(|(index, _)| breach(path, index + 1, SLINT_MODE_WORDS, raw_line(text, index + 1)))
        .collect()
}

/// The component of a live render row (it holds an `OvLiveRow`) that draws a phone icon.
fn row_icon_breaches(path: &str, text: &str) -> Vec<Breach> {
    let code = slint_views(text).code;
    blocks(&code, "component")
        .into_iter()
        .filter(|(_, _, inner)| inner.contains("<OvLiveRow>") && inner.contains("CIcons.phone"))
        .map(|(line, _, _)| breach(path, line, SLINT_ROW_ICON, raw_line(text, line)))
        .collect()
}

/// Whether `c` can be part of a `.slint` or Rust name.
pub fn name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

/// Whether `text` uses `name` as a value: a whole word that is bare or reached through `root.` or
/// `self.` (`other.name` is another element's property).
fn mentions(text: &str, name: &str) -> bool {
    text.match_indices(name).any(|(at, _)| {
        let before = &text[..at];
        if before.chars().next_back().is_some_and(name_char)
            || text[at + name.len()..]
                .chars()
                .next()
                .is_some_and(name_char)
        {
            return false;
        }
        before.strip_suffix('.').is_none_or(|owner| {
            matches!(
                owner.rsplit(|c: char| !name_char(c)).next(),
                Some("root" | "self")
            )
        })
    })
}

/// The top-level items of the text of a global: a declaration up to its `;`, a function or
/// handler up to its closing brace.
fn global_items(inner: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let (mut start, mut depth) = (0, 0_usize);
    for (at, c) in inner.char_indices() {
        match c {
            '{' => depth += 1,
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 && !inner[at + 1..].trim_start().starts_with(';') {
                    out.push(&inner[start..=at]);
                    start = at + 1;
                }
            }
            ';' if depth == 0 => {
                out.push(&inner[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    out.push(&inner[start..]);
    out
}

/// The item without its leading modifiers (`pure`, `public`, `in`, `out`, `in-out` ...).
fn without_modifiers(item: &str) -> &str {
    let mut rest = item.trim();
    while let Some((word, tail)) = rest.split_once(char::is_whitespace) {
        if !matches!(
            word,
            "pure" | "public" | "protected" | "private" | "in" | "out" | "in-out" | "export"
        ) {
            break;
        }
        rest = tail.trim_start();
    }
    rest
}

/// Whether the item of a global uses `name` as a value: in the binding of a property or in a
/// function body (unless a parameter of the function has that name). Declarations (the name of
/// a property, the signature and parameters of a callback or function) are no uses.
fn item_uses(item: &str, name: &str) -> bool {
    let rest = without_modifiers(item);
    let first: String = rest.chars().take_while(|c| name_char(*c)).collect();
    match first.as_str() {
        "callback" => false,
        "function" => {
            let Some(open) = rest.find('{') else {
                return false;
            };
            let params = rest[..open]
                .split_once('(')
                .and_then(|(_, tail)| tail.split_once(')'))
                .map_or("", |(params, _)| params);
            let shadowed = params
                .split(',')
                .any(|param| param.split(':').next().is_some_and(|p| p.trim() == name));
            !shadowed && mentions(&rest[open..], name)
        }
        "property" => {
            let tail = rest["property".len()..].trim_start();
            let mut depth = 0_usize;
            let mut type_end = None;
            for (at, c) in tail.char_indices() {
                match c {
                    '<' => depth += 1,
                    '>' if depth > 0 => {
                        depth -= 1;
                        if depth == 0 {
                            type_end = Some(at + 1);
                            break;
                        }
                    }
                    _ => {}
                }
            }
            let Some(type_end) = type_end else {
                return false;
            };
            let after = tail[type_end..].trim_start();
            let after = after.trim_start_matches(name_char).trim_start();
            after
                .strip_prefix(':')
                .or_else(|| after.strip_prefix("<=>"))
                .is_some_and(|binding| mentions(binding, name))
        }
        _ => mentions(rest, name),
    }
}

/// Whether the text of a global (comments and strings already blanked) uses its own property
/// `name` in a binding or a function body.
fn global_uses(inner: &str, name: &str) -> bool {
    global_items(inner)
        .into_iter()
        .any(|item| item_uses(item, name))
}

/// An `in` or `in-out` property of an `export global`.
struct GlobalProp {
    line: usize,
    global: String,
    name: String,
    in_out: bool,
    /// Read by a binding of the global itself.
    bound: bool,
}

/// The `in` and `in-out` properties of the `export global` blocks of `text`.
fn global_props(text: &str) -> Vec<GlobalProp> {
    let code = slint_views(text).code;
    let mut out = Vec::new();
    for (line, global, inner) in blocks(&code, "global") {
        if !raw_line(text, line).contains("export global") {
            continue;
        }
        let base = code.find(inner).unwrap_or(0);
        let own = own_text(inner);
        for (at, _) in own.match_indices("property") {
            let kind = own[..at].trim_end().rsplit(char::is_whitespace).next();
            let spaced = own[..at].ends_with(char::is_whitespace);
            let after = &own[at + "property".len()..];
            let Some(gt) = after.find('>') else {
                continue;
            };
            if !spaced
                || !after.starts_with(char::is_whitespace)
                || !matches!(kind, Some("in" | "in-out"))
            {
                continue;
            }
            let name: String = after[gt + 1..]
                .trim_start()
                .chars()
                .take_while(|c| name_char(*c))
                .collect();
            out.push(GlobalProp {
                line: line_of(&code, base + at),
                global: global.to_owned(),
                bound: global_uses(inner, &name),
                in_out: kind == Some("in-out"),
                name,
            });
        }
    }
    out
}

/// Whether `code` reads `global.prop`: the name stands whole and is not only assigned to.
fn reads_property(code: &str, global: &str, prop: &str) -> bool {
    let needle = format!("{global}.{prop}");
    code.match_indices(&needle).any(|(at, _)| {
        let rest = code[at + needle.len()..].trim_start();
        let assigned = rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>");
        !code[..at].chars().next_back().is_some_and(name_char)
            && !code[at + needle.len()..]
                .chars()
                .next()
                .is_some_and(name_char)
            && !assigned
    })
}

/// An `in` or `in-out` property of an `export global` that no `.slint` file reads.
fn global_read_breaches(files: &[(String, String)]) -> Vec<Breach> {
    let codes: Vec<String> = files
        .iter()
        .map(|(_, text)| slint_views(text).code)
        .collect();
    let mut out = Vec::new();
    for (path, text) in files {
        for prop in global_props(text) {
            let read = prop.bound
                || codes
                    .iter()
                    .any(|code| reads_property(code, &prop.global, &prop.name));
            if !read {
                out.push(breach(
                    path,
                    prop.line,
                    SLINT_GLOBAL_READ,
                    raw_line(text, prop.line),
                ));
            }
        }
    }
    out
}

/// Whether `code` writes `global.prop`: an assignment (`=`, `+=`, `-=`, `*=`, `/=`) or a
/// two-way binding `<=>` on either side.
fn writes_property(code: &str, global: &str, prop: &str) -> bool {
    let needle = format!("{global}.{prop}");
    code.match_indices(&needle).any(|(at, _)| {
        let after = &code[at + needle.len()..];
        let rest = after.trim_start();
        let assigns = (rest.starts_with('=') && !rest.starts_with("==") && !rest.starts_with("=>"))
            || ["+=", "-=", "*=", "/=", "<=>"]
                .iter()
                .any(|op| rest.starts_with(op));
        !code[..at].chars().next_back().is_some_and(name_char)
            && !after.chars().next().is_some_and(name_char)
            && (assigns || code[..at].trim_end().ends_with("<=>"))
    })
}

/// A property of an `export global` whose kind does not match Slint's writes: `in-out` that no
/// `.slint` file writes (it is `in` when only Rust writes it, `out` when only the global itself
/// does), or `in` that a `.slint` file writes (Slint refuses to assign an `in` property).
fn global_in_out_breaches(files: &[(String, String)]) -> Vec<Breach> {
    let codes: Vec<String> = files
        .iter()
        .map(|(_, text)| slint_views(text).code)
        .collect();
    let mut out = Vec::new();
    for (path, text) in files {
        for prop in global_props(text) {
            let written = codes
                .iter()
                .any(|code| writes_property(code, &prop.global, &prop.name));
            if written != prop.in_out {
                out.push(breach(
                    path,
                    prop.line,
                    SLINT_GLOBAL_INOUT,
                    raw_line(text, prop.line),
                ));
            }
        }
    }
    out
}

/// The `.slint` files of the window with their text.
pub fn slint_files() -> Vec<(String, String)> {
    walked()
        .iter()
        .filter(|file| {
            std::path::Path::new(&file.path)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("slint"))
        })
        .filter_map(|file| Some((file.path.clone(), file.text()?.to_owned())))
        .collect()
}

#[test]
fn the_pages_keep_to_the_shared_parts_and_words() {
    let files = slint_files();
    assert!(
        files.len() > 10,
        "the walk found only {} window files",
        files.len()
    );
    let mut breaches = loaded_breaches(&files);
    breaches.extend(global_read_breaches(&files));
    breaches.extend(global_in_out_breaches(&files));
    for (path, text) in &files {
        breaches.extend(retired_breaches(path, text));
        breaches.extend(stepper_width_breaches(path, text));
        breaches.extend(mode_word_breaches(path, text));
        breaches.extend(row_icon_breaches(path, text));
    }
    assert!(breaches.is_empty(), "{breaches:#?}");
}

#[test]
fn retired_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        ("ui/a.slint", "component PortChip inherits Rectangle {}"),
        (
            "ui/a.slint",
            "export component ToolRow inherits Rectangle {\n}",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        ("ui/a.slint", "KitChip { text: \"7879\"; }"),
        ("ui/a.slint", "// component ToolRow inherits Rectangle"),
        ("ui/a.slint", "PortChipCount { }"),
    ];
    assert_samples("retired rule", retired_breaches, positives, negatives);
}

#[test]
fn stepper_width_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        (
            "ui/a.slint",
            "Stepper { label: \"a\"; w: 210px; zero-text: \"Nobody at all\"; }",
        ),
        (
            "ui/a.slint",
            "Stepper {\n    max-text: \"All\";\n    w: 120px;\n    stepped(v) => { A.set(v); }\n}",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        ("ui/a.slint", "Stepper { w: 160px; unit: \" MiB\"; }"),
        ("ui/a.slint", "Stepper { zero-text: \"Automatic\"; }"),
        (
            "ui/a.slint",
            "Stepper { zero-text: \"Auto\"; stepped(v) => { w: 3px; } }",
        ),
        (
            "ui/a.slint",
            "export component Stepper inherits Rectangle {\n    in property <length> w: 136px;\n    in property <string> zero-text;\n}",
        ),
        ("ui/a.slint", "import { Stepper } from \"b.slint\";"),
    ];
    assert_samples(
        "stepper width rule",
        stepper_width_breaches,
        positives,
        negatives,
    );
}

#[test]
fn loaded_rule_reports_its_samples() {
    let rule = |path: &str, text: &str| loaded_breaches(&[(path.to_owned(), text.to_owned())]);
    let positives: &[Sample<'_>] = &[
        (
            "ui/a.slint",
            "export global AState {\n    in property <bool> loaded: false;\n}",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <bool> loaded: false;\n}\nText { text: BState.loaded ? \"a\" : \"b\"; }",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "ui/a.slint",
            "export global AState {\n    in property <bool> loaded: false;\n}\nText { text: AState.loaded ? \"a\" : \"b\"; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> count: 0;\n}",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    callback go();\n    in property <string> loaded-text;\n}",
        ),
    ];
    assert_samples("loaded rule", rule, positives, negatives);
}

#[test]
fn mode_words_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        ("ui/pages/x.slint", "labels: [\"GPU + CPU\", \"GPU only\"];"),
        ("ui/wizard.slint", "Text { text: \"CPU only\"; }"),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "ui/pages/page_parts.slint",
            "out property <[string]> three: [\"GPU + CPU\", \"GPU only\", \"CPU only\"];",
        ),
        ("ui/pages/x.slint", "// 0 GPU + CPU, 1 GPU only, 2 CPU only"),
        ("ui/pages/x.slint", "labels: ModeLabels.three;"),
    ];
    assert_samples("mode words rule", mode_word_breaches, positives, negatives);
}

#[test]
fn row_icon_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[(
        "ui/pages/o.slint",
        "component LiveRow inherits Rectangle {\n    in property <OvLiveRow> data;\n    KitIcon { d: CIcons.phone; }\n}",
    )];
    let negatives: &[Sample<'_>] = &[
        (
            "ui/pages/o.slint",
            "component LiveRow inherits Rectangle {\n    in property <OvLiveRow> data;\n    KitIcon { d: CIcons.chip; }\n}",
        ),
        (
            "ui/pages/o.slint",
            "component CountCard inherits Rectangle {\n    KitIcon { d: CIcons.phone; }\n}",
        ),
    ];
    assert_samples("row icon rule", row_icon_breaches, positives, negatives);
}

#[test]
fn global_read_rule_reports_its_samples() {
    let rule = |path: &str, text: &str| global_read_breaches(&[(path.to_owned(), text.to_owned())]);
    let positives: &[Sample<'_>] = &[
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> dead;\n}",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in-out property <[Row]> jobs;\n}\nclicked => { AState.jobs = []; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> dead;\n}\nText { text: BState.dead; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> dead;\n}\nText { text: AState.dead-more; }",
        ),
        // A callback parameter with the name of the property is no read.
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> dead;\n    callback pick(dead: int);\n}",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> dead;\n    callback pick(int, dead: string) -> bool;\n}",
        ),
        // A function parameter hides the property inside the function.
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> dead;\n    function twice(dead: int) -> int { return dead * 2; }\n}",
        ),
        // A comment or a string with the name is no read.
        (
            "ui/a.slint",
            "export global AState {\n    // dead is not used\n    in property <int> dead;\n}",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> dead;\n    out property <string> label: \"dead\";\n}",
        ),
        // A property of another element is no read.
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> dead;\n    out property <int> other: Other.dead;\n}",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> seen;\n}\nText { text: \"\" + AState.seen; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in-out property <string> typed;\n}\nTextInput { text <=> AState.typed; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> base;\n    out property <int> twice: base * 2;\n}",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    out property <int> counted;\n}",
        ),
        (
            "ui/a.slint",
            "global AState {\n    in property <int> dead;\n}",
        ),
        // Used in the body of a function of the global.
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> n;\n    pure function twice() -> int { return n * 2; }\n}",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> n;\n    function twice() -> int { return root.n * 2; }\n}",
        ),
        // The parameter has another name than the property.
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> n;\n    function add(k: int) -> int { return n + k; }\n}",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> n;\n    out property <int> twice: self.n * 2;\n}",
        ),
    ];
    assert_samples("global read rule", rule, positives, negatives);
}

#[test]
fn global_in_out_rule_reports_its_samples() {
    let rule =
        |path: &str, text: &str| global_in_out_breaches(&[(path.to_owned(), text.to_owned())]);
    let jobs = "export global AState {\n    in-out property <[Row]> jobs;\n}";
    let positives: &[Sample<'_>] = &[
        // Nothing in Slint writes it: it is `in`.
        ("ui/a.slint", jobs),
        (
            "ui/a.slint",
            "export global AState {\n    in-out property <[Row]> jobs;\n}\nText { text: AState.jobs.length == 0 ? \"a\" : \"b\"; }",
        ),
        // Written by Slint but declared `in`: it must be `in-out`.
        (
            "ui/a.slint",
            "export global AState {\n    in property <string> error;\n}\nclicked => { AState.error = \"\"; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <string> typed;\n}\nTextInput { text <=> AState.typed; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> n;\n}\nclicked => { AState.n += 1; }",
        ),
        // A comment or a string with an assignment is no write: it stays `in-out` without one.
        (
            "ui/a.slint",
            "export global AState {\n    in-out property <string> error;\n}\n// clicked => { AState.error = \"\"; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in-out property <string> error;\n}\n/* AState.error = 1; */",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in-out property <string> error;\n}\nText { text: \"AState.error = 1\"; }",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        // An `in` property whose only "write" is in a comment or a string is correct.
        (
            "ui/a.slint",
            "export global AState {\n    in property <string> error;\n}\n// clicked => { AState.error = \"\"; }\nText { text: AState.error + \"AState.error = 1\"; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in-out property <string> error;\n}\nclicked => { AState.error = \"\"; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in-out property <string> typed;\n}\nTextInput { text <=> AState.typed; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in-out property <string> typed;\n}\nTextInput { AState.typed <=> self.text; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <[Row]> jobs;\n    out property <int> other;\n}\nText { text: AState.jobs.length == 0 ? \"a\" : \"b\"; }",
        ),
        (
            "ui/a.slint",
            "export global AState {\n    in property <int> n;\n}\nText { visible: AState.n == 1; }",
        ),
    ];
    assert_samples("in-out rule", rule, positives, negatives);
}
