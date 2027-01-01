//! The handler registrations of a Rust source: each `.on_name(` call and the global it is on.

use std::collections::BTreeSet;

use pleochroma_rules::SourceText;

use super::read_text;

fn in_word(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// The identifier that ends right before `end` in `chars` (skipping spaces), with its start.
fn ident_before(chars: &[char], end: usize) -> Option<(String, usize)> {
    let mut stop = end;
    while stop > 0 && chars[stop - 1].is_whitespace() {
        stop -= 1;
    }
    let mut start = stop;
    while start > 0 && in_word(chars[start - 1]) {
        start -= 1;
    }
    (start < stop).then(|| (chars[start..stop].iter().collect(), start))
}

/// `Some(X)` when the text right before `end` is `global::<X>()` (spaces allowed); a path in front
/// of the name (`crate::X`) is left out.
fn global_call_before(chars: &[char], end: usize) -> Option<String> {
    let text: String = chars[..end].iter().collect();
    let text = text.trim_end();
    let inner = text.strip_suffix("()")?.trim_end().strip_suffix('>')?;
    let (head, name) = inner.rsplit_once('<')?;
    head.trim_end()
        .ends_with("global::")
        .then(|| name.rsplit("::").next().unwrap_or(name).trim().to_string())
}

/// The global that the value of the `let` statement at the start of `rest` names.
fn let_global(rest: &str) -> Option<String> {
    let (_, value) = rest.split(';').next()?.split_once('=')?;
    let value: Vec<char> = value.chars().collect();
    global_call_before(&value, value.len())
}

/// The type of a reference parameter.
struct Parameter {
    /// The name of the type when it takes a lifetime, as a global does.
    global: Option<String>,
}

/// The parameter whose type stands behind the `&` at the start of `rest`.
fn parameter(rest: &str) -> Option<Parameter> {
    let rest = rest
        .strip_prefix('\'')
        .map_or(rest, |named| named.trim_start_matches(in_word).trim_start());
    let rest = rest.strip_prefix("mut ").unwrap_or(rest);
    let path: String = rest
        .chars()
        .take_while(|&ch| in_word(ch) || ch == ':')
        .collect();
    let name = path.rsplit("::").next()?;
    name.starts_with(char::is_uppercase).then(|| Parameter {
        global: rest[path.len()..]
            .trim_start()
            .starts_with("<'")
            .then(|| name.to_owned()),
    })
}

/// Where the parameter `name: &..` last stands in `before`, with its type.
fn last_parameter(before: &str, name: &str) -> Option<(usize, Parameter)> {
    before
        .match_indices(name)
        .filter(|&(at, _)| !before[..at].ends_with(in_word))
        .filter_map(|(at, _)| {
            let rest = before[at + name.len()..].trim_start().strip_prefix(':')?;
            let rest = rest.trim_start().strip_prefix('&')?;
            parameter(rest).map(|found| (at, found))
        })
        .last()
}

/// The global a receiver names: `global::<X>()` itself, else what the nearest earlier
/// declaration of the variable says, a `let` bound to one or a parameter of a global's type.
fn receiver_global(chars: &[char], dot: usize) -> Option<String> {
    if let Some(global) = global_call_before(chars, dot) {
        return Some(global);
    }
    let (name, at) = ident_before(chars, dot)?;
    if chars[..at].iter().rev().find(|ch| !ch.is_whitespace()) == Some(&'.') {
        return None;
    }
    let before: String = chars[..at].iter().collect();
    let bound = before
        .rfind(&format!("let {name} "))
        .into_iter()
        .chain(before.rfind(&format!("let mut {name} ")))
        .max();
    match (bound, last_parameter(&before, &name)) {
        (Some(bound), Some((declared, found))) if declared > bound => found.global,
        (Some(bound), _) => let_global(&before[bound..]),
        (None, found) => found.and_then(|(_, found)| found.global),
    }
}

/// Every handler registration `.on_name(` of a Rust source, as `(global, on_name)`, read from
/// the code without comments and literals. The global is known when the receiver is
/// `global::<X>()`, a variable bound to one or a parameter of its type.
pub fn rust_handlers(source: &SourceText) -> BTreeSet<(Option<String>, String)> {
    let chars: Vec<char> = source.code().chars().collect();
    let mut found = BTreeSet::new();
    for dot in (0..chars.len()).filter(|&at| chars[at] == '.') {
        let name: String = chars[dot + 1..]
            .iter()
            .take_while(|&&ch| in_word(ch))
            .collect();
        let after = dot + 1 + name.chars().count();
        let called = chars[after..].iter().find(|ch| !ch.is_whitespace()) == Some(&'(');
        if name.starts_with("on_") && called {
            found.insert((receiver_global(&chars, dot), name));
        }
    }
    found
}

fn handler_names(source: &str) -> Vec<(Option<String>, String)> {
    rust_handlers(&read_text("sample.rs", source))
        .into_iter()
        .collect()
}

/// The Rust scanner reads calls, not mentions: a comment, a string literal, a char
/// literal and a name without a call each register nothing.
#[test]
fn rust_handlers_ignore_comments_strings_and_prefixes() {
    let source = "// ui.on_commented(|| {});\nlet s = \"x.on_quoted(\";\nlet c = '\"'; ui.on_real(|| {}); ui.on_prefix_only;\n/* a.on_block(1) */";
    assert_eq!(handler_names(source), [(None, "on_real".to_string())]);
}

/// A handler knows its owner when the receiver is `global::<X>()` or a variable bound
/// to one, so a same-named callback of another global is not satisfied by it.
#[test]
fn rust_handlers_know_their_global_owner() {
    let source = "ui.global::<Alpha>()\n    .on_x(|| {});\nlet m = ui.global::<Bravo>();\nm.on_y(|| {});\nwindow.on_z(|| {});\nui.global::<crate::Charlie>().on_w(|| {});";
    assert_eq!(
        handler_names(source),
        [
            (None, "on_z".to_string()),
            (Some("Alpha".to_string()), "on_x".to_string()),
            (Some("Bravo".to_string()), "on_y".to_string()),
            (Some("Charlie".to_string()), "on_w".to_string()),
        ]
    );
}

/// A parameter of a global's type names the global, and the nearest declaration counts.
#[test]
fn rust_handlers_know_the_global_of_a_parameter() {
    for (source, global, name) in [
        (
            "fn a(model: &PathsModel<'_>) { model.on_x(|| {}); }",
            Some("PathsModel"),
            "on_x",
        ),
        (
            "fn b(m: &crate::Deep<'_>) { m.on_y(|| {}); }",
            Some("Deep"),
            "on_y",
        ),
        ("fn c(ui: &MainWindow) { ui.on_z(|| {}); }", None, "on_z"),
        (
            "fn d(m: &One<'_>) { let m = ui.global::<Two>(); m.on_w(|| {}); }",
            Some("Two"),
            "on_w",
        ),
        (
            "fn e(host: &Host) { host.window.on_v(|| {}); }",
            None,
            "on_v",
        ),
    ] {
        let expected = (global.map(str::to_owned), name.to_owned());
        assert_eq!(handler_names(source), [expected], "{source}");
    }
}
