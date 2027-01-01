//! List watchers and row state follow the list model contract.

use std::collections::HashSet;

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{Allow, Breach, SlintTree, SourceText, uncovered};

use super::known::assert_known;

mod cutting_table;
mod rule_editor;
mod single_writers;

pub const WATCHED_LIST: &str = "watched_list";
pub const ROW_STATE_BY_POSITION: &str = "row_state_by_position";
pub const ROW_CALLBACK: &str = "row_callback";

const ALLOWED: &[Allow] = &[];

fn watched_lists(source: &SourceText) -> Vec<Breach> {
    let code = folded_code(source);
    let (tokens, lines) = tokens_and_lines(&code);
    let changed = changed_handlers(&tokens);
    let counts = watched_counts(&tokens, &changed);
    let lists = watched_candidates(&tokens);
    changed.into_iter().filter(|&(_, name)| lists.contains(name) && !counts.contains(name))
        .map(|(index, name)| breach(source, lines[index], WATCHED_LIST, name))
        .collect()
}

fn watched_candidates<'a>(tokens: &[&'a str]) -> HashSet<&'a str> {
    tokens.windows(3).enumerate().filter_map(|(index, window)| {
        if window != ["property", "<", "["] {
            return None;
        }
        let element_type = &tokens[index + 2..];
        let end = closing_bracket(element_type)?;
        let [">", name, binding @ ..] = &element_type[end + 1..] else {
            return None;
        };
        let direction = index.checked_sub(1).map(|previous| tokens[previous]);
        let has_direction = matches!(direction, Some("in" | "out" | "in-out"));
        (has_direction || !array_literal(binding)).then_some(*name)
    }).collect()
}

fn changed_handlers<'a>(tokens: &[&'a str]) -> Vec<(usize, &'a str)> {
    tokens.windows(4).enumerate().filter_map(|(index, window)| {
        if let ["changed", name, "=", ">"] = *window {
            Some((index, name))
        } else {
            None
        }
    }).collect()
}

fn watched_counts<'a>(tokens: &[&'a str], changed: &[(usize, &str)]) -> HashSet<&'a str> {
    tokens.windows(6).enumerate().filter_map(|(index, window)| {
        let ["property", "<", "int", ">", count, ":"] = *window else {
            return None;
        };
        if !changed.iter().any(|&(_, name)| name == count) {
            return None;
        }
        let expression = &tokens[index + window.len()..];
        let end = expression.iter().position(|&token| token == ";")?;
        let [prefix @ .., list, ".", "length"] = &expression[..end] else {
            return None;
        };
        let (pairs, rest) = prefix.as_chunks::<2>();
        (rest.is_empty() && pairs.iter().all(|&[name, dot]| name_token(name) && dot == "."))
            .then_some(*list)
    }).collect()
}

fn array_literal(binding: &[&str]) -> bool {
    let [":", list @ ..] = binding else {
        return false;
    };
    closing_bracket(list).is_some_and(|end| end > 1 && list.get(end + 1) == Some(&";"))
}

fn closing_bracket(list: &[&str]) -> Option<usize> {
    let ["[", rest @ ..] = list else {
        return None;
    };
    let mut depth = 1;
    for (index, &token) in rest.iter().enumerate() {
        match token {
            "[" => depth += 1,
            "]" => {
                depth -= 1;
                if depth == 0 {
                    return Some(index + 1);
                }
            }
            _ => {}
        }
    }
    None
}

fn row_state_by_position(source: &SourceText) -> Vec<Breach> {
    let code = folded_code(source);
    let (tokens, lines) = tokens_and_lines(&code);
    tokens.windows(5).enumerate().filter_map(|(index, window)| {
        let ["property", "<", "int", ">", name] = *window else {
            return None;
        };
        matches!(name, "menu-row" | "rename-row" | "delete-row" | "menu-index" | "renaming-index" | "delete-index")
            .then(|| breach(source, lines[index], ROW_STATE_BY_POSITION, name))
    }).collect()
}

fn breach(source: &SourceText, line: usize, rule: &'static str, text: &str) -> Breach {
    Breach {
        path: source.path().to_owned(),
        line,
        rule,
        text: text.to_owned(),
        words: Vec::new(),
    }
}

fn folded_code(source: &SourceText) -> String {
    let folded = source.folded();
    let literals = source.literals();
    let mut literals = literals.iter().peekable();
    let mut inside_until = 0;
    source.text().char_indices().zip(folded.chars()).map(|((offset, _), folded)| {
        let mut starts_literal = false;
        while let Some(literal) = literals.next_if(|literal| literal.span.start == offset) {
            starts_literal |= offset >= inside_until;
            inside_until = inside_until.max(literal.span.end);
        }
        match (folded, starts_literal, offset < inside_until) {
            (_, true, _) => '"',
            ('\n', _, _) => '\n',
            (_, _, true) => ' ',
            _ => folded,
        }
    }).collect()
}

fn name_character(character: char) -> bool {
    character.is_alphanumeric() || character == '-'
}

fn name_token(token: &str) -> bool {
    token.starts_with(char::is_alphabetic)
}

fn tokens_and_lines(code: &str) -> (Vec<&str>, Vec<usize>) {
    let mut tokens = Vec::new();
    let mut lines = Vec::new();
    for (index, mut line) in code.lines().enumerate() {
        line = line.trim_start();
        while let Some(first) = line.chars().next() {
            let rest = line.trim_start_matches(name_character);
            let length = (line.len() - rest.len()).max(first.len_utf8());
            let (token, rest) = line.split_at(length);
            tokens.push(token);
            lines.push(index + 1);
            line = rest.trim_start();
        }
    }
    (tokens, lines)
}

#[test]
fn no_slint_file_watches_a_list_or_keeps_open_state_by_position() {
    const WATCH: &str = "in property <[Row]> rows; changed rows => { root.x = 1; }";
    let count = "property <int> n: root.rows.length;";
    let count_handler = "changed n => { }";
    for (text, expected) in [
        (WATCH.to_owned(), 1),
        ("in-out property <[int]> my_rows; changed my-rows => { }".to_owned(), 1),
        (format!("{WATCH} {count} {count_handler}"), 0),
        (format!("{WATCH} {count}"), 1),
        (format!("{count} {count_handler}"), 0),
        ("property <[int]> v: [root.a, root.b]; changed v => { }".to_owned(), 0),
        ("in property <[int]> v: [1, 2]; changed v => { }".to_owned(), 1),
        ("property <[int]> v: []; changed v => { }".to_owned(), 1),
        ("changed rows => { }".to_owned(), 0),
        ("in property <[Row]> rows;\n// changed rows => { }".to_owned(), 0),
        ("property <[{ name: string, values: [int] }]> rows; changed rows => { }".to_owned(), 1),
        ("property <[[int]]> rows; changed rows => { }".to_owned(), 1),
        ("property <[[int]]> rows: [[1], [2]]; changed rows => { }".to_owned(), 0),
        (r#"property <[string]> rows: ["]"]; changed rows => { }"#.to_owned(), 0),
        (r#"/* 石 */ property <[Row]> rows; property <string> label: "changed rows => { }";"#.to_owned(), 0),
        (r#"/* 石 */ property <[Row]> rows; property <string> label: "changed rows => { }"; changed rows => { }"#.to_owned(), 1),
    ] {
        let source = SourceText::new("ui/sample.slint", &text).expect("a Slint sample");
        assert_eq!(watched_lists(&source).len(), expected, "{text}");
    }

    for (text, expected) in [
        ("in-out property <int> menu_row: -1;", Some("menu-row")),
        ("property <int> delete-index;", Some("delete-index")),
        ("in property <int> renaming_index: -1;", Some("renaming-index")),
        ("property <int> rename_row;", Some("rename-row")),
        ("property <int> delete_row;", Some("delete-row")),
        ("property <string> menu_row;", None),
        ("property <int> menu_id: -1;", None),
        ("// property <int> menu_row", None),
    ] {
        let source = SourceText::new("ui/sample.slint", text).expect("a Slint sample");
        let breaches = row_state_by_position(&source);
        assert!(breaches.iter().map(|hit| hit.text.as_str()).eq(expected), "{text}: {breaches:?}");
    }

    let source = SourceText::new("ui/sample.slint", "property <int> menu_index: -1;")
        .expect("a Slint sample");
    let breaches = row_state_by_position(&source);
    assert_eq!(breaches.len(), 1);
    assert_eq!(breaches[0].text, "menu-index");
    // An entry that matches nothing is a problem and lets nothing through.
    let stale = [Allow {
        path: "ui/other.slint",
        rule: ROW_STATE_BY_POSITION,
        text: "menu-index",
        reason: "sample",
    }];
    let (open, problems) = uncovered(&breaches, &stale, &[]);
    assert_eq!(open.len(), 1);
    assert_eq!(problems.len(), 1);
}

/// Every handler of a `pure callback` that takes a list and does not read it with
/// `tracked_rows`, and every such callback without a handler. Both arguments are (path, text).
fn untracked(slint: &[(&str, &str)], rust: &[(&str, &str)]) -> Vec<Breach> {
    let rust = read_code(rust);
    let mut breaches = Vec::new();
    for (slint_source, code) in read_code(slint) {
        for (global, start, body) in globals(&code) {
            let callbacks = list_callbacks(body);
            if callbacks.is_empty() {
                continue;
            }
            let users: Vec<_> = rust.iter().filter(|(_, code)| has_word(code, global)).collect();
            for (at, callback) in callbacks {
                let mut handled = false;
                for (file, text) in &users {
                    for (found, handler) in handlers(text, &callback) {
                        handled = true;
                        if !handler.contains("tracked_rows(") {
                            let line = line_of(text, found);
                            breaches.push(breach(file, line, ROW_CALLBACK, &callback));
                        }
                    }
                }
                if !handled {
                    let line = line_of(&code, start + at);
                    breaches.push(breach(&slint_source, line, ROW_CALLBACK, &callback));
                }
            }
        }
    }
    breaches
}

/// Each file with its code, comments and literals blanked.
fn read_code(files: &[(&str, &str)]) -> Vec<(SourceText, String)> {
    files
        .iter()
        .map(|&(path, text)| {
            let source = SourceText::new(path, text)
                .unwrap_or_else(|| panic!("{path}: unsupported source"));
            let code = source.code();
            (source, code)
        })
        .collect()
}

/// The name of each `export global` of `code`, where its body starts, and the body.
fn globals(code: &str) -> Vec<(&str, usize, &str)> {
    code.match_indices("export global ")
        .filter_map(|(at, marker)| {
            let from = at + marker.len();
            let (name, body) = code[from..].split_once('{')?;
            let end = closing(body, '{', '}')?;
            Some((name.trim(), from + name.len() + 1, &body[..end]))
        })
        .collect()
}

/// The `pure callback`s of a global's body that take a list: where each stands, and its name
/// as Rust writes it.
fn list_callbacks(body: &str) -> Vec<(usize, String)> {
    body.match_indices("pure callback ")
        .filter_map(|(at, marker)| {
            let (name, rest) = body[at + marker.len()..].split_once('(')?;
            let parameters = &rest[..closing(rest, '(', ')')?];
            (!name.contains(';') && parameters.contains('['))
                .then(|| (at, name.trim().replace('-', "_")))
        })
        .collect()
}

/// Each `.on_<callback>(` of `code`: where it stands, and the text up to its closing bracket.
fn handlers<'a>(code: &'a str, callback: &str) -> Vec<(usize, &'a str)> {
    let call = format!(".on_{callback}(");
    code.match_indices(&call)
        .map(|(at, _)| {
            let rest = &code[at + call.len()..];
            (at, &rest[..closing(rest, '(', ')').unwrap_or(rest.len())])
        })
        .collect()
}

/// Where the bracket that was opened before `text` closes.
fn closing(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0_usize;
    text.char_indices().find_map(|(at, character)| {
        if character == open {
            depth += 1;
        } else if character == close {
            if depth == 0 {
                return Some(at);
            }
            depth -= 1;
        }
        None
    })
}

fn has_word(code: &str, word: &str) -> bool {
    code.split(|character: char| !(character.is_alphanumeric() || character == '_'))
        .any(|found| found == word)
}

fn line_of(code: &str, at: usize) -> usize {
    code[..at].matches('\n').count() + 1
}

#[test]
fn every_callback_over_rows_reads_them_tracked() {
    const LIST: &str = "pure callback a([Row]) -> int;";
    const TRACKED: &str = "ui.global::<G>().on_a(|rows| count(&tracked_rows(&rows)));";
    let in_g = |text| vec![("src/g.rs", text)];
    for (callback, rust, expected) in [
        (LIST, in_g(TRACKED), None),
        (LIST, in_g("ui.global::<G>().on_a(|rows| rows.iter().count());"), Some("src/g.rs")),
        (
            LIST,
            in_g("ui.global::<G>().on_a(|rows| { /* tracked_rows( */ rows.iter().count() });"),
            Some("src/g.rs"),
        ),
        (LIST, in_g("ui.global::<G>().on_other(|rows| rows);"), Some("ui/g.slint")),
        (
            LIST,
            vec![("src/g.rs", TRACKED), ("src/h.rs", "ui.global::<H>().on_a(|x| x);")],
            None,
        ),
        (
            "pure callback b(int) -> [string];",
            in_g("ui.global::<G>().on_b(|n| texts(n));"),
            None,
        ),
        ("callback c([Row]);", in_g("ui.global::<G>().on_c(|rows| copy(&rows));"), None),
        (
            "pure callback my-d([Row], int) -> int;",
            in_g("ui.global::<G>().on_my_d(|rows, n| pick(&tracked_rows(&rows), n));"),
            None,
        ),
    ] {
        let slint = format!("export global G {{ {callback} }}");
        let breaches = untracked(&[("ui/g.slint", slint.as_str())], &rust);
        let paths: Vec<_> = breaches.iter().map(|hit| hit.path.as_str()).collect();
        assert_eq!(paths, Vec::from_iter(expected), "{callback}: {rust:?}");
    }

    let slint = sources("ui", "slint");
    let rust = production_sources();
    let slint: Vec<_> = slint.iter().map(|file| (file.path(), file.text())).collect();
    let rust: Vec<_> = rust.iter().map(|file| (file.path(), file.text())).collect();
    assert_known(ROW_CALLBACK, &untracked(&slint, &rust));
}

/// Whether `code` reads the field `name` (hyphenated) of some value.
fn reads_field(code: &str, name: &str) -> bool {
    let read = format!(".{name}");
    code.match_indices(&read).any(|(at, _)| {
        !code[at + read.len()..].starts_with(|next: char| name_character(next))
    })
}

#[test]
fn every_field_of_the_job_row_is_read() {
    let model = source("ui/models/render_jobs.slint").code();
    let body = model
        .split_once("struct RenderJobRow {")
        .and_then(|(_, rest)| rest.split_once('}'))
        .map(|(body, _)| body)
        .expect("the job row");
    let components: Vec<String> = sources("ui/components/render_jobs", "slint")
        .iter()
        .map(|file| file.code().replace('_', "-"))
        .collect();
    let unread: Vec<String> = body
        .split(',')
        .filter_map(|field| field.split_once(':'))
        .map(|(name, _)| name.trim().replace('_', "-"))
        .filter(|name| !components.iter().any(|code| reads_field(code, name)))
        .collect();
    assert!(unread.is_empty(), "{unread:?}");

    let copy = source("ui/models/job_copy.slint").code().replace('_', "-");
    assert!(!copy.contains("is-video"));
}

/// The stone rows of the planner are brought up to date by the shared helper alone.
#[test]
fn no_row_is_compared_by_hand() {
    let code = source("src/gui/rough_plan/axis/rows.rs")
        .without_test_items(&[])
        .code();
    assert!(!code.contains("fn same_row"), "{code}");
    assert!(!code.contains("fn sync_rows"), "{code}");
    assert_eq!(code.matches("model_sync::sync_rows(").count(), 1);
}

/// The line struct of the Crystal Axis overlays is built in one place.
#[test]
fn one_place_builds_a_silk_line() {
    let found: Vec<Breach> = sources("src/gui/editor/manipulate", "rs")
        .iter()
        .flat_map(|file| {
            crate::hits("silk_line", &file.without_test_items(&[]), &["SilkLine { x0"])
        })
        .collect();
    assert_eq!(found.len(), 1, "{found:?}");
    assert!(
        found[0].path.ends_with("crystal_axis_overlay.rs"),
        "{found:?}"
    );
}

/// The menu and the cards of the saved plans name a plan by its id, never by its position.
#[test]
fn no_control_of_the_saved_plans_sends_a_position() {
    let calls: Vec<Breach> = sources("ui", "slint")
        .iter()
        .flat_map(|file| crate::hits("POSITION_CALL", file, &["RoughPlanModel.saved_menu("]))
        .collect();
    assert_eq!(calls.len(), 0, "{calls:?}");
}

/// The saved plans have no callback with a position, and each one that takes a plan's id has a
/// caller in the window.
#[test]
fn the_planner_model_has_no_callback_with_a_position() {
    let model = source("ui/models/rough_plan.slint").code();
    assert_eq!(model.matches("callback saved_menu(").count(), 0);
    let components: Vec<String> = sources("ui/components/rough_planner", "slint")
        .iter()
        .map(SourceText::code)
        .collect();
    for name in ["open_saved", "export_saved", "delete_saved"] {
        let call = format!("RoughPlanModel.{name}(");
        let callers: usize = components
            .iter()
            .map(|code| code.matches(&call).count())
            .sum();
        assert!(callers >= 1, "{name} has no caller");
    }
}

/// The Design place is created and removed by its tab alone: a placeholder covers it while a
/// library design is on its way.
#[test]
fn the_design_place_is_mounted_by_its_tab_alone() {
    let tree = SlintTree::new(&source("ui/components/app/workspace_pane.slint"));
    let blocks = tree.blocks();
    let block = |kind: &str| {
        (0..blocks.len())
            .find(|&id| blocks[id].kind == kind)
            .unwrap_or_else(|| panic!("no {kind}"))
    };
    let place = block("Tab3dContent");
    let cover = block("PreviewCover");
    assert_eq!(blocks[place].parent, Some(cover));
    let conditions: Vec<String> = std::iter::once(place)
        .chain(tree.ancestors(place))
        .filter_map(|id| tree.condition(id))
        .collect();
    assert_eq!(conditions, ["root.active_tab == 0"]);
    let message: Vec<String> = tree
        .bindings(cover)
        .into_iter()
        .filter(|binding| binding.name == "message")
        .map(|binding| binding.value)
        .collect();
    assert_eq!(message, ["LibraryModel.detail_placeholder"]);
}

#[test]
fn the_app_watches_no_list_and_keeps_no_row_by_position() {
    let files = sources("ui", "slint");
    let list_breaches: Vec<_> = files.iter().flat_map(watched_lists).collect();
    assert_known(WATCHED_LIST, &list_breaches);

    let state_breaches: Vec<_> = files.iter().flat_map(row_state_by_position).collect();
    let (open, problems) = uncovered(&state_breaches, ALLOWED, &[]);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    assert_known(ROW_STATE_BY_POSITION, &open);
}
