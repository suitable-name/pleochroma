//! Which generated accessors Rust calls on each Slint model.

use super::{Files, Token, before, word};
use pleochroma_rules::SourceText;
use std::collections::{HashMap, HashSet};

/// Rust identifiers keep their underscores. Punctuation is read separately, including the
/// two pipes of an empty closure and the colons of a qualified model name.
fn rust_tokens(code: &str) -> Vec<Token<'_>> {
    let name = |ch: char| ch.is_alphanumeric() || ch == '_';
    let mut chars = code.char_indices().peekable();
    let mut found = Vec::new();
    let mut line = 0;
    while let Some((start, ch)) = chars.next() {
        if ch.is_whitespace() {
            line += usize::from(ch == '\n');
            continue;
        }
        let mut end = start + ch.len_utf8();
        if name(ch) {
            while let Some((at, next)) = chars.next_if(|&(_, next)| name(next)) {
                end = at + next.len_utf8();
            }
        }
        found.push(Token { text: &code[start..end], line });
    }
    found
}

type Owners<'a> = HashMap<&'a str, Option<&'a str>>;

#[derive(Default)]
struct Scope<'a> {
    owners: Owners<'a>,
    function: bool,
}

fn lookup<'a>(scopes: &[Scope<'a>], name: &str) -> Option<&'a str> {
    for scope in scopes.iter().rev() {
        if let Some(owner) = scope.owners.get(name) {
            return *owner;
        }
        if scope.function {
            return None;
        }
    }
    None
}

fn reference_prefix(tokens: &[Token<'_>]) -> usize {
    let mut at = usize::from(word(tokens, 0) == "&");
    if word(tokens, at) == "'" {
        at += 2;
    }
    at + usize::from(word(tokens, at) == "mut")
}

/// A model type, possibly qualified or behind a reference. A model named only inside
/// another type's arguments does not make that other type a model receiver.
fn type_owner<'a>(tokens: &[Token<'a>], models: &HashSet<&str>) -> Option<&'a str> {
    let mut at = reference_prefix(tokens);
    if word(tokens, at) == ":" && word(tokens, at + 1) == ":" {
        at += 2;
    }
    while word(tokens, at + 1) == ":" && word(tokens, at + 2) == ":" {
        at += 3;
    }
    let name = word(tokens, at);
    (models.contains(name) && matches!(word(tokens, at + 1), "" | "<")).then_some(name)
}

/// The end of the current expression, not a delimiter within its arguments or blocks.
fn expression_end(tokens: &[Token<'_>], start: usize, ends: &[&str]) -> usize {
    let mut groups = Vec::new();
    for at in start..tokens.len() {
        let token = word(tokens, at);
        if groups.is_empty() && ends.contains(&token) {
            return at;
        }
        match token {
            "(" => groups.push(")"),
            "[" => groups.push("]"),
            "{" => groups.push("}"),
            ")" | "]" | "}" if groups.last() == Some(&token) => {
                groups.pop();
            }
            _ => {}
        }
    }
    tokens.len()
}

/// An annotation can contain commas in generic arguments.
fn parameter_end(tokens: &[Token<'_>], start: usize) -> usize {
    let mut depth = 0usize;
    for at in start..tokens.len() {
        match word(tokens, at) {
            "<" | "(" | "[" => depth += 1,
            ">" | ")" | "]" => depth = depth.saturating_sub(1),
            "," if depth == 0 => return at,
            _ => {}
        }
    }
    tokens.len()
}

fn parameters<'a>(tokens: &[Token<'a>], models: &HashSet<&str>) -> Owners<'a> {
    let mut bindings = Owners::new();
    let mut start = 0;
    while start < tokens.len() {
        let end = parameter_end(tokens, start);
        let at = start + reference_prefix(&tokens[start..end]);
        let name = word(tokens, at);
        if !name.is_empty() && (at + 1 == end || word(tokens, at + 1) == ":") {
            let model = tokens
                .get(at + 2..end)
                .and_then(|ty| type_owner(ty, models));
            bindings.insert(name, model);
        }
        start = end + 1;
    }
    bindings
}

/// The closing parenthesis of each direct call to `global::<Model>()`.
fn global_receivers<'a>(
    tokens: &[Token<'a>],
    models: &HashSet<&str>,
) -> HashMap<usize, &'a str> {
    (0..tokens.len())
        .filter_map(|at| {
            if before(tokens, at, 1) != "."
                || word(tokens, at) != "global"
                || word(tokens, at + 1) != ":"
                || word(tokens, at + 2) != ":"
                || word(tokens, at + 3) != "<"
            {
                return None;
            }
            let start = at + 4;
            let end = start + tokens.get(start..)?.iter().position(|token| token.text == ">")?;
            let model = type_owner(&tokens[start..end], models)?;
            (word(tokens, end + 1) == "(" && word(tokens, end + 2) == ")")
                .then_some((end + 2, model))
        })
        .collect()
}

fn function_scope<'a>(
    tokens: &[Token<'a>],
    start: usize,
    models: &HashSet<&str>,
) -> Option<(usize, Scope<'a>)> {
    let name = word(tokens, start + 1);
    if !name.starts_with(|ch: char| ch.is_alphabetic() || ch == '_') {
        return None;
    }
    let open = expression_end(tokens, start + 2, &["(", ";", "{"]);
    if word(tokens, open) != "(" {
        return None;
    }
    let close = expression_end(tokens, open + 1, &[")"]);
    let body = expression_end(tokens, close + 1, &["{", ";"]);
    (word(tokens, body) == "{").then(|| {
        (
            body,
            Scope {
                owners: parameters(&tokens[open + 1..close], models),
                function: true,
            },
        )
    })
}

fn closure_scope<'a>(
    tokens: &[Token<'a>],
    at: usize,
    models: &HashSet<&str>,
    starts_expression: bool,
) -> Option<(usize, Scope<'a>)> {
    if !starts_expression
        && !matches!(
            before(tokens, at, 1),
            "(" | "=" | "," | "move" | "return" | ">"
        )
    {
        return None;
    }
    let end = expression_end(tokens, at + 1, &["|", ";", "}"]);
    if word(tokens, end) != "|" {
        return None;
    }
    Some((
        end + 1,
        Scope {
            owners: parameters(&tokens[at + 1..end], models),
            function: false,
        },
    ))
}

fn binding<'a>(
    tokens: &[Token<'a>],
    at: usize,
    models: &HashSet<&str>,
    globals: &HashMap<usize, &'a str>,
    scopes: &[Scope<'a>],
) -> Option<(usize, &'a str, Option<&'a str>)> {
    let name_at = at + 1 + reference_prefix(tokens.get(at + 1..)?);
    let name = word(tokens, name_at);
    let symbol = word(tokens, name_at + 1);
    if !matches!(symbol, "=" | ":" | ";") {
        return None;
    }
    let equal = expression_end(tokens, name_at + 1, &["=", ";"]);
    let declared = (symbol == ":")
        .then(|| type_owner(&tokens[name_at + 2..equal], models))
        .flatten();
    let end = expression_end(tokens, equal, &[";"]);
    let owner = if word(tokens, equal) == "=" {
        let start = equal + 1 + reference_prefix(&tokens[equal + 1..end]);
        let direct = globals.get(&end.saturating_sub(1)).copied();
        let alias = (start + 1 == end)
            .then(|| lookup(scopes, word(tokens, start)))
            .flatten();
        direct.or(alias).or(declared)
    } else {
        declared
    };
    Some((end, name, owner))
}

/// The accessor's receiver is a local unless its name is a field or a path segment.
fn is_local_receiver(tokens: &[Token<'_>], dot: usize) -> bool {
    let preceding = before(tokens, dot, 2);
    let earlier = before(tokens, dot, 3);
    match preceding {
        ":" => earlier != ":",
        "." => earlier == ".",
        _ => true,
    }
}

fn called<'a>(tokens: &[Token<'a>], models: &HashSet<&str>) -> HashSet<(&'a str, &'a str)> {
    let globals = global_receivers(tokens, models);
    let mut calls = HashSet::new();
    let mut scopes = vec![Scope::default()];
    let mut named_scopes = HashMap::new();
    let mut expression_scopes = Vec::new();
    let mut closing_pipes = HashSet::new();
    let mut bindings = HashMap::new();
    for at in 0..tokens.len() {
        while expression_scopes.last() == Some(&at) {
            expression_scopes.pop();
            scopes.pop();
        }
        if let Some((name, owner)) = bindings.remove(&at) {
            scopes.last_mut().expect("a root scope").owners.insert(name, owner);
        }
        let token = word(tokens, at);
        let starts_expression = if token != "{"
            && let Some(scope) = named_scopes.remove(&at)
        {
            expression_scopes.push(expression_end(tokens, at, &[")", "]", "}", ",", ";"]));
            scopes.push(scope);
            true
        } else {
            false
        };
        match token {
            "fn" => {
                named_scopes.extend(function_scope(tokens, at, models));
            }
            "|" if !closing_pipes.remove(&at) => {
                if let Some((body, scope)) = closure_scope(tokens, at, models, starts_expression) {
                    closing_pipes.insert(body - 1);
                    named_scopes.insert(body, scope);
                }
            }
            "{" => scopes.push(named_scopes.remove(&at).unwrap_or_default()),
            "}" if scopes.len() > 1 => {
                scopes.pop();
            }
            "let" => {
                if let Some((end, name, owner)) = binding(tokens, at, models, &globals, &scopes) {
                    bindings.insert(end, (name, owner));
                }
            }
            "." if word(tokens, at + 2) == "(" => {
                let accessor = word(tokens, at + 1);
                if (accessor.starts_with("get_") || accessor.starts_with("invoke_"))
                    && let Some(model) = globals.get(&at.saturating_sub(1)).copied().or_else(|| {
                        let receiver = before(tokens, at, 1);
                        is_local_receiver(tokens, at)
                            .then(|| lookup(&scopes, receiver))
                            .flatten()
                    })
                {
                    calls.insert((model, accessor));
                }
            }
            _ => {}
        }
    }
    calls
}

fn calls_in(source: &SourceText, models: &HashSet<&str>) -> HashSet<(String, String)> {
    called(&rust_tokens(&source.code()), models)
        .into_iter()
        .map(|(model, name)| (model.to_owned(), name.to_owned()))
        .collect()
}

const COMMAND_TABLE: &str = "src/gui/commands/table.rs";
const TABLE_MODULES: &[(&str, &str)] = &[
    ("table_library", "src/gui/commands/table/table_library.rs"),
    ("table_view", "src/gui/commands/table/table_view.rs"),
    ("table_help", "src/gui/commands/table/table_help.rs"),
];
const DISPATCH: &str = "
    macro_rules! call {
        ($model:ident . $method:ident) => {
            |ui: &MainWindow| { ui.global::<crate::$model>().$method(); }
        };
    }
";

fn starts_with_tokens(tokens: &[Token<'_>], head: &[&str]) -> bool {
    tokens.len() >= head.len() && tokens.iter().zip(head).all(|(token, part)| token.text == *part)
}

fn top_level(tokens: &[Token<'_>]) -> Vec<usize> {
    let mut nesting = 0_usize;
    let mut found = Vec::new();
    for (at, token) in tokens.iter().enumerate() {
        if nesting == 0 {
            found.push(at);
        }
        match token.text {
            "(" | "[" | "{" => nesting += 1,
            ")" | "]" | "}" => nesting = nesting.saturating_sub(1),
            _ => {}
        }
    }
    found
}

fn comma_items<'text, 'slice>(tokens: &'slice [Token<'text>]) -> Vec<&'slice [Token<'text>]> {
    let mut items = Vec::new();
    let mut start = 0;
    while start < tokens.len() {
        let end = expression_end(tokens, start, &[","]);
        items.push(&tokens[start..end]);
        start = end + 1;
    }
    items
}

fn defines_call(tokens: &[Token<'_>]) -> bool {
    starts_with_tokens(tokens, &["macro_rules", "!", "call"])
        || starts_with_tokens(tokens, &["macro", "call"])
}

/// An imported macro named call would make the dispatch ambiguous to this source reader.
fn imports_call(tokens: &[Token<'_>]) -> bool {
    tokens.iter().enumerate().any(|(at, token)| match token.text {
        "macro_use" => true,
        "use" => tokens[at + 1..expression_end(tokens, at + 1, &[";"])]
            .iter()
            .any(|token| token.text == "call"),
        _ => false,
    })
}

fn dispatch_end(tokens: &[Token<'_>]) -> Option<usize> {
    let definitions: Vec<_> = (0..tokens.len()).filter(|&at| defines_call(&tokens[at..])).collect();
    let &[at] = definitions.as_slice() else {
        return None;
    };
    let expected: Vec<_> = rust_tokens(DISPATCH).iter().map(|token| token.text).collect();
    (top_level(tokens).contains(&at)
        && before(tokens, at, 1) != "]"
        && !imports_call(tokens)
        && starts_with_tokens(&tokens[at..], &expected))
    .then_some(at + expected.len())
}

fn registered_commands<'text, 'slice>(
    tokens: &'slice [Token<'text>],
    after_dispatch: usize,
) -> Vec<&'slice [Token<'text>]> {
    const HEAD: &[&str] = &["pub", "static", "COMMANDS", ":", "&", "[", "Command", "<", "Run",
        ">", "]", "=", "&", "["];
    let starts: Vec<_> = top_level(tokens).into_iter()
        .filter(|&at| {
            at >= after_dispatch
                && before(tokens, at, 1) != "]"
                && starts_with_tokens(&tokens[at..], HEAD)
        })
        .collect();
    let &[at] = starts.as_slice() else {
        return Vec::new();
    };
    let start = at + HEAD.len();
    let end = expression_end(tokens, start, &["]"]);
    if word(tokens, end) != "]" || word(tokens, end + 1) != ";" {
        return Vec::new();
    }
    comma_items(&tokens[start..end])
}

/// Only the callback supplied as the run action of the registry's constructor counts.
fn command_callback<'a>(tokens: &[Token<'a>], models: &HashSet<&str>) -> Option<(&'a str, &'a str)> {
    if !starts_with_tokens(tokens, &["command", "("]) {
        return None;
    }
    let close = expression_end(tokens, 2, &[")"]);
    if word(tokens, close) != ")" || close + 1 != tokens.len() {
        return None;
    }
    let args = comma_items(&tokens[2..close]);
    let [_, _, _, _, _, _, run] = args.as_slice() else {
        return None;
    };
    let model = word(run, 3);
    let callback = word(run, 5);
    (run.len() == 7
        && starts_with_tokens(run, &["call", "!", "(", model, ".", callback, ")"])
        && models.contains(model)
        && callback.starts_with("invoke_")).then_some((model, callback))
}

fn registered_factory<'a>(entry: &[Token<'a>], module: &str) -> Option<&'a str> {
    let name = word(entry, 3);
    (entry.len() == 6 && starts_with_tokens(entry, &[module, ":", ":", name, "(", ")"]))
        .then_some(name)
}

fn factory_callback<'a>(tokens: &[Token<'a>], name: &str, models: &HashSet<&str>) -> Option<(&'a str, &'a str)> {
    let head = ["pub", "(", "super", ")", "const", "fn", name, "(", ")", "-", ">",
        "Command", "<", "Run", ">", "{"];
    let starts: Vec<_> = top_level(tokens).into_iter()
        .filter(|&at| before(tokens, at, 1) != "]" && starts_with_tokens(&tokens[at..], &head))
        .collect();
    let &[at] = starts.as_slice() else {
        return None;
    };
    let start = at + head.len();
    let end = expression_end(tokens, start, &["}"]);
    if word(tokens, end) != "}" {
        return None;
    }
    command_callback(&tokens[start..end], models)
}

fn command_file(shipped: &Files<'_>, path: &str) -> Option<String> {
    let (_, text) = shipped.iter().find(|&&(file, _)| file == path)?;
    Some(SourceText::new(path, text)?.code())
}

fn command_callbacks(shipped: &Files<'_>, models: &HashSet<&str>) -> HashMap<String, HashSet<String>> {
    let mut calls = HashMap::<String, HashSet<String>>::new();
    let Some(table) = command_file(shipped, COMMAND_TABLE) else {
        return calls;
    };
    let tokens = rust_tokens(&table);
    let Some(after_dispatch) = dispatch_end(&tokens) else {
        return calls;
    };
    let entries = registered_commands(&tokens, after_dispatch);
    let mut add = |(model, callback): (&str, &str)| {
        calls.entry(model.to_owned()).or_default().insert(callback.to_owned());
    };
    for call in entries.iter().filter_map(|entry| command_callback(entry, models)) {
        add(call);
    }
    let declarations = top_level(&tokens);
    for &(module, path) in TABLE_MODULES {
        if !declarations.iter().any(|&at| {
            at >= after_dispatch
                && before(&tokens, at, 1) != "]"
                && starts_with_tokens(&tokens[at..], &["mod", module, ";"])
        }) {
            continue;
        }
        let Some(child) = command_file(shipped, path) else {
            continue;
        };
        let tokens = rust_tokens(&child);
        if imports_call(&tokens) || (0..tokens.len()).any(|at| defines_call(&tokens[at..])) {
            continue;
        }
        for call in entries.iter().filter_map(|entry| {
            let name = registered_factory(entry, module)?;
            factory_callback(&tokens, name, models)
        }) {
            add(call);
        }
    }
    calls
}

pub(super) fn model_calls(
    shipped: &Files<'_>,
    models: &HashSet<&str>,
) -> HashMap<String, HashSet<String>> {
    let mut result = command_callbacks(shipped, models);
    for &(path, text) in shipped {
        let source = SourceText::new(path, text).unwrap_or_else(|| panic!("{path}: unsupported source"));
        for (model, name) in calls_in(&source, models) {
            result.entry(model).or_default().insert(name);
        }
    }
    result
}

#[test]
fn command_macro_credit_requires_a_registered_action_and_its_dispatch() {
    const LIBRARY: &str = "src/gui/commands/table/table_library.rs";
    let table = format!("{DISPATCH} {}", r#"
        mod table_library;
        pub static COMMANDS: &[Command<Run>] = &[
            command("one", "One", Section, "word", None, NONE, call!(A.invoke_yes)),
            command("two", "Two", Section, "word", None, NONE, call!(B.invoke_wrong_owner)),
            command("three", "Three", Section, "word", None, NONE, other!(call!(A.invoke_nested))),
            command("four", "Four", Section, "word", None, NONE, unknown!(A.invoke_unknown)),
            command("five", "Five", Section, "word", None, NONE, other::call!(A.invoke_qualified)),
            command("six", "Six", Section, "word", None, NONE, call!(A.get_unused)),
            command("seven", "Seven", Section, "call!(A.invoke_text)", None, NONE, run::none),
            table_library::registered(),
        ];
        // call!(A.invoke_comment)
        fn unrelated() { call!(A.invoke_unused); }
        macro_rules! elsewhere { () => { call!(A.invoke_in_definition) }; }
    "#);
    let library = r#"
        pub(super) const fn registered() -> Command<Run> {
            command("eight", "Eight", Section, "word", None, NONE, call!(A.invoke_child))
        }
        pub(super) const fn unused() -> Command<Run> {
            command("nine", "Nine", Section, "word", None, NONE, call!(A.invoke_unused_child))
        }
    "#;
    let unrelated = "fn unused() { call!(A.invoke_elsewhere); }";
    let calls = |table_path, table, library| model_calls(
        &[(table_path, table), (LIBRARY, library), ("src/gui/commands/elsewhere.rs", unrelated)],
        &HashSet::from(["A", "B"]),
    );
    let found = calls(COMMAND_TABLE, &table, library);
    assert_eq!(found["A"], HashSet::from(["invoke_yes".to_owned(), "invoke_child".to_owned()]));
    assert_eq!(found["B"], HashSet::from(["invoke_wrong_owner".to_owned()]));
    assert!(calls("src/gui/commands/other_table.rs", &table, library).is_empty());

    let dummy = table.replace("ui.global::<crate::$model>().$method();", "let _ = stringify!($method);");
    assert_ne!(dummy, table);
    assert!(calls(COMMAND_TABLE, &dummy, library).is_empty());
    let shadowed = format!("macro_rules! call {{ ($($input:tt)*) => {{ () }} }} {library}");
    let found = calls(COMMAND_TABLE, &table, &shadowed);
    assert_eq!(found["A"], HashSet::from(["invoke_yes".to_owned()]));
    let disabled = library.replace("pub(super) const fn registered", "#[cfg(any())] pub(super) const fn registered");
    let found = calls(COMMAND_TABLE, &table, &disabled);
    assert_eq!(found["A"], HashSet::from(["invoke_yes".to_owned()]));
}

#[test]
fn removing_the_real_command_action_leaves_its_callback_uncalled() {
    use super::{UNCALLED_CALLBACK, app_files, borrowed, raw_unused};

    let app = app_files();
    let models = borrowed(&app.models);
    let ui = borrowed(&app.ui);
    let shipped = borrowed(&app.shipped);
    let names = HashSet::from(["EditorModel", "LibraryModel", "GuideModel"]);
    let calls = command_callbacks(&shipped, &names);
    for (model, callback) in [
        ("EditorModel", "invoke_undo"),
        ("LibraryModel", "invoke_reload"),
        ("GuideModel", "invoke_start"),
    ] {
        assert!(calls.get(model).is_some_and(|calls| calls.contains(callback)), "{model}:{callback}");
    }

    let reload_is_uncalled = |shipped: &Files<'_>| {
        raw_unused(&models, &ui, shipped).iter()
            .any(|breach| breach.rule == UNCALLED_CALLBACK && breach.text == "LibraryModel.reload")
    };
    assert!(!reload_is_uncalled(&shipped));
    for (path, removed, replacement) in [
        (TABLE_MODULES[0].1, "call!(LibraryModel.invoke_reload),", "|_: &MainWindow| {},"),
        (COMMAND_TABLE, "table_library::reload(),", ""),
    ] {
        let index = shipped.iter().position(|&(file, _)| file == path).expect("a shipped command file");
        let text = shipped[index].1;
        assert_eq!(text.matches(removed).count(), 1, "{path}: {removed}");
        let changed = text.replace(removed, replacement);
        let mut files = shipped.clone();
        files[index].1 = &changed;
        assert!(reload_is_uncalled(&files), "the rule credited deleted action {removed}");
    }
}

fn called_on(source: &SourceText, model: &str, accessor: &str) -> bool {
    called(&rust_tokens(&source.code()), &HashSet::from([model]))
        .contains(&(model, accessor))
}

#[test]
fn rust_receivers_in_struct_fields_and_ranges_still_need_the_local_binding() {
    for (rust, expected) in [
        ("fn f(model: &A) { Row { n: model.get_count() }; }", true),
        ("fn f(model: &A) { (0..model.get_count()).len(); }", true),
        ("fn f(model: &A) { (..model.get_count()).contains(&1); }", true),
        ("fn f(model: &A) { (0..=model.get_count()).contains(&1); }", true),
        ("fn f(model: &A) { Row { n: area.model.get_count() }; }", false),
        ("fn f(model: &A) { Row { n: area::model.get_count() }; }", false),
        ("fn f(model: &A) { (0..area.model.get_count()).len(); }", false),
        ("fn f(model: &A) { (0..area::model.get_count()).len(); }", false),
        ("fn f(model: &A) { let model = ui.global::<B>(); Row { n: model.get_count() }; }", false),
        ("fn f(model: &A) { let _ = |model: &B| (0..model.get_count()).len(); }", false),
        ("fn f(model: &A) { Row { n: model.get_other_count() }; }", false),
    ] {
        let source = SourceText::new("sample.rs", rust).expect("a Rust file");
        assert_eq!(called_on(&source, "A", "get_count"), expected, "{rust}");
    }
}

#[test]
fn rust_accessors_count_only_for_their_receivers() {
    for (rust, expected) in [
        ("ui.global::<A>().invoke_stop();", true),
        ("let model = ui.global::<A>(); model.invoke_stop();", true),
        ("let model = ui.global::<A>(); let alias = &model; alias.invoke_stop();", true),
        ("let _ = ui.global::<A>(); let model = ui.global::<B>(); model.invoke_stop();", false),
        ("fn f(model: &crate::A<'_>) { model.invoke_stop(); }", true),
        ("fn f(model: &crate::B<'_>) { let _ = ui.global::<A>(); model.invoke_stop(); }", false),
        ("fn f(model: Option<A<'_>>) { model.invoke_stop(); }", false),
        ("fn f(model: &A<'_>) { model.get_stop(); }", false),
        ("fn f(model: &A<'_>) { row.model.invoke_stop(); }", false),
        ("fn f(model: &A<'_>) {} fn g(model: &B<'_>) { model.invoke_stop(); }", false),
        ("fn f(model: &A<'_>) { fn g() { model.invoke_stop(); } }", false),
        ("fn f(model: &A<'_>) { let model = ui.global::<B>(); model.invoke_stop(); }", false),
        ("fn f(model: &A<'_>) { { let model = ui.global::<B>(); } model.invoke_stop(); }", true),
        ("fn f(model: &A<'_>) { let _ = |model| model.invoke_stop(); }", false),
        ("fn f(model: &A<'_>) { let _ = || model.invoke_stop(); }", true),
        ("fn f() { let _ = |model: &A<'_>| model.invoke_stop(); }", true),
        (
            "fn f(model: &A<'_>) { let _ = |model| || model.invoke_stop(); model.invoke_stop(); }",
            true,
        ),
    ] {
        let source = SourceText::new("sample.rs", rust).expect("a Rust file");
        assert_eq!(called_on(&source, "A", "invoke_stop"), expected, "{rust}");
    }
}
