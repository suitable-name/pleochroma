//! Every control the browser's Simple interface parks is drawn behind its own guard.
//!
//! The Slint files are read as a tree of elements: a parked caption counts as parked when
//! the element that draws it, or one around it, is shown only while
//! `GuideModel.shows-advanced()` holds. A guard on a neighbor, or the words in a comment, do
//! not count. A component that draws a parked caption unguarded must be used guarded
//! everywhere.

use super::common::{sources, web_app};
use pleochroma_editor::guide::PARKED_FILES;
use std::{collections::BTreeMap, iter::Peekable, str::Chars};

/// The guard that parks a control in Simple.
const PARK: &str = "GuideModel.shows-advanced()";

/// The other side of a guard `PARK || ...` that keeps a setting already in use reachable.
const IN_USE: &[&str] = &["root.mode == 1", "PerAxisCurvesModel.mode == 1"];

/// The properties whose text a control shows as its caption.
const CAPTIONS: &[&str] = &["text", "label", "title", "placeholder-text", "labels"];

/// One block of a Slint file.
#[derive(Default)]
struct Element {
    parent: usize,
    header: String,
    visible: Option<String>,
    /// The `bool` properties declared in it, with their bindings.
    flags: BTreeMap<String, String>,
}

/// One Slint file: its blocks (the first is the file) and the captions they draw.
struct Tree {
    elements: Vec<Element>,
    captions: Vec<(usize, String)>,
}

/// The rest of a string literal whose opening quote was read.
fn literal(chars: &mut Peekable<Chars<'_>>) -> String {
    let mut text = String::new();
    while let Some(c) = chars.next() {
        match c {
            '"' => break,
            '\\' => {
                text.push(c);
                text.extend(chars.next());
            }
            _ => text.push(c),
        }
    }
    text
}

/// Skips a comment whose first `/` was read; `false` when it was no comment.
fn skip_comment(chars: &mut Peekable<Chars<'_>>) -> bool {
    match chars.peek() {
        Some('/') => {
            let _ = chars.find(|&c| c == '\n');
            true
        }
        Some('*') => {
            chars.next();
            let mut before = ' ';
            for c in chars.by_ref() {
                if before == '*' && c == '/' {
                    break;
                }
                before = c;
            }
            true
        }
        _ => false,
    }
}

/// Notes a finished statement on its element: a `visible` binding or a `bool` property.
fn note(element: &mut Element, statement: &str) {
    let statement = statement.trim();
    if let Some(expr) = statement.strip_prefix("visible:") {
        element.visible = Some(expr.trim().to_owned());
    } else if let Some((_, declared)) = statement.split_once("property <bool> ")
        && let Some((name, expr)) = declared.split_once(':')
    {
        element
            .flags
            .insert(name.trim().to_owned(), expr.trim().to_owned());
    }
}

/// Reads `source` as a [`Tree`].
fn parse(source: &str) -> Tree {
    let mut tree = Tree {
        elements: vec![Element::default()],
        captions: Vec::new(),
    };
    let mut at = 0;
    let mut statement = String::new();
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '/' if skip_comment(&mut chars) => {}
            '"' => {
                let text = literal(&mut chars);
                let property = statement.split(':').next().unwrap_or_default().trim();
                if CAPTIONS.contains(&property) {
                    tree.captions.push((at, text.clone()));
                }
                statement.push('"');
                statement.push_str(&text);
                statement.push('"');
            }
            '{' => {
                tree.elements.push(Element {
                    parent: at,
                    header: statement.trim().to_owned(),
                    ..Element::default()
                });
                at = tree.elements.len() - 1;
                statement.clear();
            }
            '}' | ';' => {
                note(&mut tree.elements[at], &statement);
                statement.clear();
                if c == '}' {
                    at = tree.elements[at].parent;
                }
            }
            _ => statement.push(c),
        }
    }
    tree
}

/// The condition of an `if ...: Element` header.
fn condition(header: &str) -> Option<&str> {
    let rest = header.strip_prefix("if ")?;
    let before = rest.rsplit_once(":=").map_or(rest, |(before, _)| before);
    before
        .rsplit_once(':')
        .map(|(condition, _)| condition.trim())
}

/// The component a header declares.
fn declared(header: &str) -> Option<&str> {
    let mut words = header.split_whitespace();
    words.find(|word| *word == "component")?;
    words.next()
}

/// `expr` cut at every `separator` outside parentheses.
fn split_top<'a>(expr: &'a str, separator: &str) -> Vec<&'a str> {
    let mut parts = Vec::new();
    let (mut depth, mut from) = (0_i32, 0);
    for (at, c) in expr.char_indices() {
        match c {
            '(' => depth += 1,
            ')' => depth -= 1,
            _ => {}
        }
        if depth == 0 && at >= from && expr[at..].starts_with(separator) {
            parts.push(expr[from..at].trim());
            from = at + separator.len();
        }
    }
    parts.push(expr[from..].trim());
    parts
}

/// `expr` without one pair of parentheses around all of it.
fn unwrapped(expr: &str) -> Option<&str> {
    let inner = expr.strip_prefix('(')?.strip_suffix(')')?;
    let mut depth = 0_i32;
    for c in inner.chars() {
        depth += i32::from(c == '(') - i32::from(c == ')');
        if depth < 0 {
            return None;
        }
    }
    Some(inner)
}

/// Whether `expr` is false in Simple without a lesson, apart from a setting already in use.
fn parks(expr: &str, flags: &BTreeMap<String, String>, depth: u8) -> bool {
    let expr = expr.split_whitespace().collect::<Vec<_>>().join(" ");
    let expr = expr.replace("shows_advanced", "shows-advanced");
    let either = split_top(&expr, "||");
    if either.len() > 1 {
        let parked = |part: &&str| parks(part, flags, depth);
        return either.iter().any(parked)
            && either
                .iter()
                .all(|part| parked(part) || IN_USE.contains(part));
    }
    split_top(&expr, "&&").into_iter().any(|part| {
        let named = || {
            depth < 4
                && part
                    .strip_prefix("root.")
                    .and_then(|name| flags.get(name))
                    .is_some_and(|binding| parks(binding, flags, depth + 1))
        };
        unwrapped(part).map_or_else(
            || part == PARK || named(),
            |inner| parks(inner, flags, depth),
        )
    })
}

/// Whether element `at` of `trees[file]` is drawn only while its parking guard holds.
fn is_parked(trees: &[Tree], file: usize, at: usize, depth: u8) -> bool {
    let elements = &trees[file].elements;
    // The component around the element, whose properties `root.` names.
    let mut component = at;
    while component != 0 && declared(&elements[component].header).is_none() {
        component = elements[component].parent;
    }
    let flags = &elements[component].flags;
    let mut inner = at;
    while inner != 0 {
        let element = &elements[inner];
        let guards = [condition(&element.header), element.visible.as_deref()];
        if guards.into_iter().flatten().any(|g| parks(g, flags, 0)) {
            return true;
        }
        if inner == component {
            break;
        }
        inner = element.parent;
    }
    let Some(name) = declared(&elements[component].header) else {
        return false;
    };
    let uses: Vec<(usize, usize)> = trees
        .iter()
        .enumerate()
        .flat_map(|(file, tree)| {
            tree.elements
                .iter()
                .enumerate()
                .filter(|(_, element)| {
                    declared(&element.header).is_none()
                        && element.header.split_whitespace().last() == Some(name)
                })
                .map(move |(at, _)| (file, at))
        })
        .collect();
    depth < 4
        && !uses.is_empty()
        && uses
            .into_iter()
            .all(|(file, at)| is_parked(trees, file, at, depth + 1))
}

/// Whether the caption `text` is the control `label`, alone or with more words after it.
fn names(text: &str, label: &str) -> bool {
    text.strip_prefix(label)
        .is_some_and(|rest| rest.is_empty() || rest.starts_with([':', ' ', '(', '*']))
}

/// For each caption of `label` in `trees[file]`, whether it is parked.
fn parked_captions(trees: &[Tree], file: usize, label: &str) -> Vec<bool> {
    trees[file]
        .captions
        .iter()
        .filter(|(_, text)| names(text, label))
        .map(|&(at, _)| is_parked(trees, file, at, 0))
        .collect()
}

/// Fails when the element drawing a parked control, and every element around it,
/// can be shown in Simple.
#[test]
fn every_parked_control_is_behind_shows_advanced() {
    let Some(app) = web_app() else {
        return;
    };
    let files = sources(&app, "ui", "slint");
    let trees: Vec<Tree> = files.iter().map(|(_, text)| parse(text)).collect();
    let mut open = Vec::new();
    for (label, file) in PARKED_FILES {
        let at = files
            .iter()
            .position(|(path, _)| path == file)
            .unwrap_or_else(|| panic!("the web app has no {file}"));
        let found = parked_captions(&trees, at, label);
        assert!(
            !found.is_empty(),
            "{file} no longer draws the parked control {label:?}"
        );
        if found.contains(&false) {
            open.push(format!("{label:?} in {file}"));
        }
    }
    assert_eq!(open, [] as [String; 0], "drawn in Simple");
}

/// Fails when a neighbor's guard, a comment or an unguarded use of a component
/// counts as parking a control.
#[test]
fn a_guard_parks_only_what_it_encloses() {
    let trees = [parse(
        r#"
        component Inner { Button { text: "Deep"; } }
        export component Page {
            property <bool> advanced: GuideModel.shows-advanced();
            if GuideModel.shows-advanced(): Row { Text { text: "One"; } }
            // if GuideModel.shows-advanced():
            Row { Text { text: "Two"; } }
            if root.advanced && root.wide: Text { text: "Three"; }
            if !GuideModel.shows-advanced(): Text { text: "Four"; }
            if GuideModel.shows-advanced() || root.mode == 1: Text { text: "Five"; }
            if GuideModel.shows-advanced() || root.wide: Text { text: "Six"; }
            Text { visible: GuideModel.shows-advanced(); text: "Seven"; }
            if GuideModel.shows-advanced(): Inner {}
        }
        "#,
    )];
    for (label, parked) in [
        ("One", true),
        ("Two", false),
        ("Three", true),
        ("Four", false),
        ("Five", true),
        ("Six", false),
        ("Seven", true),
        ("Deep", true),
    ] {
        assert_eq!(parked_captions(&trees, 0, label), [parked], "{label}");
    }
    let unguarded = [parse(
        r#"component Inner { Button { text: "Deep"; } }
           export component Page { if GuideModel.shows-advanced(): Inner {} Inner {} }"#,
    )];
    assert_eq!(parked_captions(&unguarded, 0, "Deep"), [false]);
}
