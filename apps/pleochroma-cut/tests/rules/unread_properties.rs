//! The members of the models in `ui/models/`: a property is read, a callback is called, and a
//! property is writable only where a component writes it.

use std::collections::{HashMap, HashSet};

use pleochroma_cut_test_support::{
    app_source::{production_sources, read, source, sources},
    markdown::Page,
};
use pleochroma_rules::{Breach, SlintTree, SourceText};

use super::known::{LISTS, assert_known};

mod lane_checks;
mod row_fields;
mod rust_receivers;

const UNREAD_PROPERTY: &str = "unread_property";
const UNCALLED_CALLBACK: &str = "uncalled_callback";
const NEEDLESS_IN_OUT: &str = "needless_in_out";

/// Neither the tilt dialog nor its model has a camera pitch: no component draws one.
#[test]
fn no_dialog_property_is_unread() {
    for path in [
        "ui/components/performance_graph_dialog.slint",
        "ui/models/tilt.slint",
    ] {
        assert!(!source(path).code().contains("cam_pitch_deg"), "{path}");
    }
}

/// Globals that have a rule of their own.
const LEFT_OUT: &[&str] = &["HelpTopics"];

/// Members no component reads or calls on purpose, each with its reason.
const NOT_FOR_COMPONENTS: &[(&str, &str)] = &[
    (
        "PathBuilderModel.builder_updates",
        "counts the builds the tier builder asks for, so a test sees that one pause in typing makes one build",
    ),
    (
        "LibraryModel.import_running",
        "the running flag the registry of long jobs keeps for the import; the dialog shows the finer stage, a test waits for the end of a pick",
    ),
    (
        "RoughPlanModel.confirm_overwrite_name",
        "the name the replace question is about, which a test compares with the typed one; the sentence on screen is confirm_overwrite_detail",
    ),
];

type Files<'a> = [(&'a str, &'a str)];

#[derive(Clone, Copy)]
struct Token<'a> {
    text: &'a str,
    line: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Callback,
    Property { in_out: bool },
}

/// What is done with a member.
#[derive(Clone, Copy, Default)]
struct Use {
    read: bool,
    written: bool,
}

impl Use {
    const fn merge(&mut self, other: Self) {
        self.read |= other.read;
        self.written |= other.written;
    }
}

/// A member of a global, with everything the Slint sources do with it. Names are written with
/// `-` for `_`.
struct Member {
    global: String,
    name: String,
    path: String,
    line: usize,
    kind: Kind,
    used: Use,
}

impl Member {
    fn label(&self) -> String {
        format!("{}.{}", self.global, self.name.replace('-', "_"))
    }

    fn breach(&self, rule: &'static str) -> Breach {
        Breach {
            path: self.path.clone(),
            line: self.line,
            rule,
            text: self.label(),
            words: Vec::new(),
        }
    }
}

struct Global {
    name: String,
    path: String,
    line: usize,
    body: String,
}

/// The code of a Slint text, comments and literals blank, names folded.
fn slint_code(path: &str, text: &str) -> String {
    SourceText::new(path, text)
        .unwrap_or_else(|| panic!("{path}: unsupported source"))
        .code()
        .replace('_', "-")
}

fn tokens(code: &str) -> Vec<Token<'_>> {
    const LONG: [&str; 14] = [
        "<=>", "=>", "<=", ">=", "==", "!=", "+=", "-=", "*=", "/=", "&&", "||", "->", ":=",
    ];
    let mut found = Vec::new();
    let mut line = 0;
    let mut at = 0;
    while let Some(first) = code[at..].chars().next() {
        let rest = &code[at..];
        let length = if first.is_alphanumeric() {
            rest.char_indices()
                .find(|&(index, ch)| {
                    !(ch.is_alphanumeric() || ch == '-') || rest[index..].starts_with("-=")
                })
                .map_or(rest.len(), |(index, _)| index)
        } else {
            LONG.iter()
                .copied()
                .find(|long| rest.starts_with(*long))
                .map_or_else(|| first.len_utf8(), str::len)
        };
        if !first.is_whitespace() {
            found.push(Token {
                text: &rest[..length],
                line,
            });
        }
        if first == '\n' {
            line += 1;
        }
        at += length;
    }
    found
}

fn word<'a>(tokens: &[Token<'a>], index: usize) -> &'a str {
    tokens.get(index).map_or("", |token| token.text)
}

/// The token `back` places before `index`.
fn before<'a>(tokens: &[Token<'a>], index: usize, back: usize) -> &'a str {
    index.checked_sub(back).map_or("", |at| word(tokens, at))
}

/// What the occurrence does that starts at `start` and names its member at `name`.
fn classify(tokens: &[Token<'_>], start: usize, name: usize) -> Use {
    let mut after = name + 1;
    while word(tokens, after) == "." {
        after += 2;
    }
    let two_way = word(tokens, after) == "<=>" || before(tokens, start, 1) == "<=>";
    let assigned = !two_way && matches!(word(tokens, after), "=" | "+=" | "-=" | "*=" | "/=");
    Use {
        read: !assigned,
        written: assigned || two_way,
    }
}

fn globals(path: &str, text: &str) -> Vec<Global> {
    let source = SourceText::new(path, text).unwrap_or_else(|| panic!("{path}: unsupported source"));
    let tree = SlintTree::new(&source);
    tree.blocks()
        .iter()
        .enumerate()
        .filter(|(_, block)| block.parent.is_none() && block.kind.is_empty() && !block.handler)
        .filter_map(|(id, block)| {
            Some(Global {
                name: block.component.clone()?,
                path: path.to_owned(),
                line: block.line,
                body: slint_code(path, tree.text(id)),
            })
        })
        .collect()
}

/// The token after the type in angle brackets that starts at `open`.
fn after_type(tokens: &[Token<'_>], open: usize) -> usize {
    let mut depth = 0_usize;
    for (index, token) in tokens.iter().enumerate().skip(open) {
        match token.text {
            "<" => depth += 1,
            ">" => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return index + 1;
                }
            }
            _ => {}
        }
    }
    tokens.len()
}

/// The members a global declares, each with the index of its name.
fn declarations(global: &Global, tokens: &[Token<'_>]) -> Vec<(usize, Member)> {
    let mut depth = 0_usize;
    let mut found = Vec::new();
    for (index, token) in tokens.iter().enumerate() {
        let (name, kind) = match token.text {
            "{" => {
                depth += 1;
                continue;
            }
            "}" => {
                depth = depth.saturating_sub(1);
                continue;
            }
            "property" if depth == 0 => {
                let name = if word(tokens, index + 1) == "<" {
                    after_type(tokens, index + 1)
                } else {
                    index + 1
                };
                let in_out = before(tokens, index, 1) == "in-out";
                (name, Kind::Property { in_out })
            }
            "callback" if depth == 0 => (index + 1, Kind::Callback),
            _ => continue,
        };
        let member = Member {
            global: global.name.clone(),
            name: word(tokens, name).to_owned(),
            path: global.path.clone(),
            line: global.line + token.line,
            kind,
            used: Use::default(),
        };
        found.push((name, member));
    }
    found
}

/// Adds what the global's own block does with `member`, declared at `declared`.
fn own_uses(tokens: &[Token<'_>], declared: usize, member: &mut Member) {
    if word(tokens, declared + 1) == "<=>" {
        member.used.written = true;
    }
    for (index, token) in tokens.iter().enumerate() {
        let is_declaration = index == declared;
        if is_declaration || token.text != member.name {
            continue;
        }
        let start = if before(tokens, index, 1) == "." {
            let owner = before(tokens, index, 2);
            if !(owner == "root" || owner == "self" || owner == member.global) {
                continue;
            }
            index - 2
        } else {
            // A field of a struct value or the name of a binding, not the member.
            if word(tokens, index + 1) == ":"
                && matches!(before(tokens, index, 1), "" | "{" | "," | ";" | "}")
            {
                continue;
            }
            index
        };
        member.used.merge(classify(tokens, start, index));
    }
}

/// What all Slint sources do with `<Global>.<name>`.
fn qualified_uses(files: &[String], names: &HashSet<&str>) -> HashMap<(String, String), Use> {
    let mut found = HashMap::<(String, String), Use>::new();
    for code in files {
        let tokens = tokens(code);
        for (index, token) in tokens.iter().enumerate() {
            if names.contains(token.text)
                && word(&tokens, index + 1) == "."
                && before(&tokens, index, 1) != "."
            {
                let key = (token.text.to_owned(), word(&tokens, index + 2).to_owned());
                found
                    .entry(key)
                    .or_default()
                    .merge(classify(&tokens, index, index + 2));
            }
        }
    }
    found
}

/// Every member of every global in `models`, with its uses in `models` and `ui`.
fn members(models: &Files<'_>, ui: &Files<'_>) -> Vec<Member> {
    let globals: Vec<Global> = models
        .iter()
        .flat_map(|&(path, text)| globals(path, text))
        .collect();
    let names: HashSet<&str> = globals.iter().map(|global| global.name.as_str()).collect();
    let files: Vec<String> = models
        .iter()
        .chain(ui)
        .map(|&(path, text)| slint_code(path, text))
        .collect();
    let qualified = qualified_uses(&files, &names);
    let mut found = Vec::new();
    for global in &globals {
        if LEFT_OUT.iter().any(|name| *name == global.name) {
            continue;
        }
        let tokens = tokens(&global.body);
        for (declared, mut member) in declarations(global, &tokens) {
            own_uses(&tokens, declared, &mut member);
            if let Some(&used) = qualified.get(&(member.global.clone(), member.name.clone())) {
                member.used.merge(used);
            }
            found.push(member);
        }
    }
    found
}

/// The properties nothing reads and the callbacks nothing calls, the listed ones included.
fn raw_unused(models: &Files<'_>, ui: &Files<'_>, shipped: &Files<'_>) -> Vec<Breach> {
    let members = members(models, ui);
    let globals = members.iter().map(|member| member.global.as_str()).collect();
    let calls = rust_receivers::model_calls(shipped, &globals);
    members.iter()
        .filter_map(|member| {
            let (rule, used, prefix) = match member.kind {
                Kind::Property { .. } => (UNREAD_PROPERTY, member.used.read, "get_"),
                Kind::Callback => (
                    UNCALLED_CALLBACK,
                    member.used.read || member.used.written,
                    "invoke_",
                ),
            };
            let accessor = format!("{prefix}{}", member.name.replace('-', "_"));
            let by_rust = calls
                .get(&member.global)
                .is_some_and(|names| names.contains(&accessor));
            (!used && !by_rust).then(|| member.breach(rule))
        })
        .collect()
}

fn unused_members(models: &Files<'_>, ui: &Files<'_>, shipped: &Files<'_>) -> Vec<Breach> {
    let mut found = raw_unused(models, ui, shipped);
    found.retain(|hit| {
        !NOT_FOR_COMPONENTS
            .iter()
            .any(|&(member, _)| member == hit.text)
    });
    found
}

/// The `in-out` properties no Slint source writes.
fn needless_in_out(models: &Files<'_>, ui: &Files<'_>) -> Vec<Breach> {
    members(models, ui)
        .iter()
        .filter(|member| member.kind == Kind::Property { in_out: true } && !member.used.written)
        .map(|member| member.breach(NEEDLESS_IN_OUT))
        .collect()
}

/// The entries of `table` that name no member, are not needed or give no reason.
fn stale_entries(
    table: &[(&str, &str)],
    models: &Files<'_>,
    ui: &Files<'_>,
    shipped: &Files<'_>,
) -> Vec<String> {
    let declared: HashSet<String> = members(models, ui).iter().map(Member::label).collect();
    let reported = raw_unused(models, ui, shipped);
    table
        .iter()
        .filter(|&&(member, reason)| {
            !declared.contains(member)
                || !reported.iter().any(|hit| hit.text == member)
                || reason.split_whitespace().count() < 3
        })
        .map(|&(member, _)| member.to_owned())
        .collect()
}

/// The models, the other Slint files and the shipped Rust of the app, as (path, text).
struct App {
    models: Vec<(String, String)>,
    ui: Vec<(String, String)>,
    shipped: Vec<(String, String)>,
}

fn owned(source: &SourceText) -> (String, String) {
    (source.path().to_owned(), source.text().to_owned())
}

fn app_files() -> App {
    let (models, ui) = sources("ui", "slint")
        .iter()
        .map(owned)
        .partition(|(path, _)| path.starts_with("ui/models/"));
    App {
        models,
        ui,
        shipped: production_sources().iter().map(owned).collect(),
    }
}

fn borrowed(files: &[(String, String)]) -> Vec<(&str, &str)> {
    files
        .iter()
        .map(|(path, text)| (path.as_str(), text.as_str()))
        .collect()
}

const SAMPLE: &str = "export global A { in property <bool> busy; in property <int> n; \
    out property <int> twice: root.n * 2; callback go(); callback stop(); }";

/// The labels reported for one model, one component and one shipped Rust file.
fn reported(model: &str, component: &str, rust: &str) -> Vec<String> {
    unused_members(
        &[("ui/models/a.slint", model)],
        &[("ui/components/c.slint", component)],
        &[("src/a.rs", rust)],
    )
    .into_iter()
    .map(|hit| hit.text)
    .collect()
}

#[test]
fn every_model_property_is_read_and_every_callback_called() {
    let cases: &[(&str, &str, &str, bool)] = &[
        ("X { visible: A.busy; }", "", "A.busy", false),
        ("// A.busy\nX { }", "", "A.busy", true),
        ("X { y => { A.busy = true; } }", "", "A.busy", true),
        ("X { }", "", "A.n", false),
        ("X { }", "fn f(m: &B<'_>) { m.get_busy(); }", "A.busy", true),
        ("X { }", "fn f(m: &A<'_>) { m.get_busy(); }", "A.busy", false),
        ("X { }", "", "A.busy", true),
        ("X { y => { A.go(); } }", "", "A.go", false),
        ("X { y => A.go; }", "", "A.go", false),
        ("X { }", "fn f(m: &A<'_>) { m.invoke_stop(); }", "A.stop", false),
        ("X { }", "", "A.stop", true),
        ("X { x: BA.busy; y: A.busy-text; }", "", "A.busy", true),
    ];
    for &(component, rust, member, expected) in cases {
        let found = reported(SAMPLE, component, rust);
        assert_eq!(
            found.iter().any(|label| label == member),
            expected,
            "{component} / {rust} / {member}: {found:?}"
        );
    }
    let number = "export global A { in property <int> n; }";
    let flag = "export global A { in property <bool> my-flag; }";
    let watched = "export global A { in property <bool> busy; changed busy => { stop(); } \
        callback stop(); }";
    let row = "export struct Row { id: int, note: string } \
        export global A { in property <Row> row; }";
    let listed = "export global PathBuilderModel { in-out property <int> builder_updates; }";
    let whole: &[(&str, &str, &[&str])] = &[
        (flag, "X { x: A.my_flag; }", &[]),
        (number, "X { value <=> A.n; }", &[]),
        (number, r#"X { text: "\{A.n}"; }"#, &[]),
        (number, "X { y => { A.n += 1; } }", &["A.n"]),
        (watched, "X { }", &[]),
        (row, "X { x: A.row.id; }", &[]),
        (listed, "X { y => { PathBuilderModel.builder_updates += 1; } }", &[]),
    ];
    for &(model, component, expected) in whole {
        assert_eq!(reported(model, component, ""), expected, "{model} / {component}");
    }

    let app = app_files();
    let breaches = unused_members(
        &borrowed(&app.models),
        &borrowed(&app.ui),
        &borrowed(&app.shipped),
    );
    assert_known(UNREAD_PROPERTY, &breaches);
    assert_known(UNCALLED_CALLBACK, &breaches);
}

#[test]
fn putting_back_paths_mode_changed_finds_only_that_dead_callback() {
    let mut app = app_files();
    let model = app
        .models
        .iter_mut()
        .find(|(path, _)| path == "ui/models/paths.slint")
        .expect("the Paths model");
    let header = "export global PathsModel {";
    assert_eq!(model.1.matches(header).count(), 1);
    assert!(!model.1.contains("callback mode_changed("));
    model.1 = model
        .1
        .replacen(header, "export global PathsModel { callback mode_changed();", 1);

    let models: Vec<_> = borrowed(&app.models)
        .into_iter()
        .filter(|(path, _)| {
            matches!(
                *path,
                "ui/models/paths.slint" | "ui/models/tune.slint" | "ui/models/sweep.slint"
                    | "ui/models/compare.slint"
            )
        })
        .collect();
    assert_eq!(models.len(), 4, "Paths, Tune, Sweep and Compare models");
    let found: Vec<_> = raw_unused(&models, &borrowed(&app.ui), &borrowed(&app.shipped))
        .into_iter()
        .filter(|hit| hit.rule == UNCALLED_CALLBACK && hit.text.ends_with(".mode_changed"))
        .map(|hit| hit.text)
        .collect();
    assert_eq!(found, ["PathsModel.mode_changed"]);
}

/// The names of the functions in `body`, the text of a Slint block.
fn function_names(body: &str) -> Vec<String> {
    body.split("function ")
        .skip(1)
        .map(|rest| {
            rest.chars()
                .take_while(|&ch| ch.is_alphanumeric() || ch == '_' || ch == '-')
                .collect()
        })
        .collect()
}

/// The zoning model holds no list that nothing shows: the strip of swatches of the Color Pattern
/// section shows the zones, and neither a source nor the README speaks of a second list.
#[test]
fn the_zoning_model_holds_no_unused_list() {
    // Built from parts, so this file does not name them either.
    let gone = [
        concat!("Material", "ZoneRow"),
        concat!("material_zone", "_rows"),
        concat!("material_zone", "_source"),
        concat!("\"Zones", "...\" list"),
    ];
    let files = sources("ui", "slint")
        .into_iter()
        .chain(sources("src", "rs"))
        .chain(sources("tests", "rs"));
    for file in files {
        for name in gone {
            assert!(!file.text().contains(name), "{}: {name}", file.path());
        }
    }

    let readme = read("ui/README.md");
    let row = readme
        .lines()
        .find(|line| line.starts_with("| `Zoning` |"))
        .expect("the README row of Zoning");
    assert!(!row.contains("zone list"), "{row}");
}

/// `RefStyle` stands beside the components, so the rules of the models do not see it: each of
/// its functions is called, and the detail record holds no field that only a draft read.
#[test]
fn the_reference_style_has_no_function_without_a_caller() {
    let common = source("ui/components/material_reference/common.slint");
    let tree = SlintTree::new(&common);
    let style = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].component.as_deref() == Some("RefStyle"))
        .expect("the global RefStyle");
    let body = SourceText::new("block.slint", tree.text(style))
        .expect("a Slint block")
        .code();
    let functions = function_names(&body);
    assert_eq!(functions, ["ink", "is_missing"]);

    let code: Vec<String> = sources("ui", "slint").iter().map(SourceText::code).collect();
    for name in functions {
        let call = format!("RefStyle.{name}(");
        assert!(code.iter().any(|file| file.contains(&call)), "{call} is nowhere");
    }

    let types = source("ui/types.slint").code();
    let (_, rest) = types
        .split_once("export struct DiagramDetailData")
        .expect("the detail record");
    let (fields, _) = rest.split_once('}').expect("its end");
    for gone in ["symmetry_order", "mirror_symmetry"] {
        assert!(!fields.contains(gone), "{gone}");
    }
}

/// The Retarget model holds nothing that only Rust writes or a dead branch reads.
#[test]
fn no_retarget_member_is_for_rust_alone() {
    let code: Vec<String> = sources("ui", "slint").iter().map(SourceText::code).collect();
    for word in [
        "solve_error",
        "search_runs",
        "preview_enabled",
        "optimize_evaluations",
        "optimize_max_evaluations",
    ] {
        assert!(!code.iter().any(|file| file.contains(word)), "{word}");
    }
}

/// Rust calls its own functions for the HDR map, not callbacks of `SettingsModel`.
#[test]
fn rust_calls_no_callback_of_its_own_settings_model() {
    let model = source("ui/models/settings.slint");
    for word in ["env_map_path", "load_env_map", "clear_env_map"] {
        assert!(!model.code().contains(word), "{word}");
    }
    let rust: String = source("src/gui/render/env_map_callbacks.rs")
        .code()
        .split_whitespace()
        .collect();
    for form in [
        "global::<SettingsModel>().invoke_",
        ".on_load_env_map(",
        ".on_clear_env_map(",
    ] {
        assert!(!rust.contains(form), "{form}");
    }
}

#[test]
fn every_member_kept_from_the_components_has_a_reason_and_exists() {
    let table = [
        ("A.gone", "three words here"),
        ("A.n", "three words here"),
        ("A.go", "two words"),
        ("A.busy", "kept for the tests"),
    ];
    let stale = stale_entries(
        &table,
        &[("ui/models/a.slint", SAMPLE)],
        &[("ui/components/c.slint", "X { x: A.n; }")],
        &[],
    );
    assert_eq!(stale, ["A.gone", "A.n", "A.go"]);

    // Fields of row structs. A global's member of the same name does not read one.
    let rows = "export struct Row { id: int, unit: string } \
        export global A { in property <string> unit; }";
    let models = [("ui/models/a.slint", rows)];
    let good = ("Row.unit", "tests wait for it here");
    let unread = "import { Row, A } from \"../models/a.slint\";\nX { text: A.unit; }";
    let stale = row_fields::stale_fields(
        &[
            good,
            ("Row.gone", "tests wait for it here"),
            ("Row.unit", "tests"),
        ],
        &models,
        &[("ui/components/c.slint", unread)],
    );
    assert_eq!(stale, ["Row.gone", "Row.unit"]);
    let read_by_row = "import { Row } from \"../models/a.slint\";\nX { text: row.unit; }";
    let stale = row_fields::stale_fields(
        &[good],
        &models,
        &[("ui/components/c.slint", read_by_row)],
    );
    assert_eq!(stale, ["Row.unit"]);

    let app = app_files();
    let stale = row_fields::stale_fields(
        row_fields::NOT_DRAWN,
        &borrowed(&app.models),
        &borrowed(&app.ui),
    );
    assert!(stale.is_empty(), "stale fields: {stale:?}");
    let stale = stale_entries(
        NOT_FOR_COMPONENTS,
        &borrowed(&app.models),
        &borrowed(&app.ui),
        &borrowed(&app.shipped),
    );
    assert!(stale.is_empty(), "stale entries: {stale:?}");
}

/// The README of the UI and the known lists name the rules of this file.
#[test]
fn the_readme_names_the_rules_that_exist() {
    let page = Page::open("ui/README.md");
    for rule in [
        NEEDLESS_IN_OUT,
        UNREAD_PROPERTY,
        UNCALLED_CALLBACK,
        row_fields::UNREAD_ROW_FIELD,
    ] {
        assert!(page.flat().contains(&format!("`{rule}`")), "{rule}");
        assert!(LISTS.iter().any(|list| list.rule == rule), "{rule}");
    }
}

#[test]
fn a_property_is_writable_only_where_a_component_writes_it() {
    let number = "export global A { in-out property <int> n; }";
    let row = "export global A { in-out property <Row> row; }";
    let dashed = "export global A { in-out property <int> my-n; }";
    let root = "export global A { in-out property <int> n; function f() { root.n = 1; } }";
    let bare = "export global A { in-out property <int> n; function f() { n = 1; } }";
    let cases: &[(&str, &str, bool)] = &[
        (number, "X { y => { A.n = 1; } }", false),
        (number, "X { y => { A.n += 1; } }", false),
        (number, "X { y => { A.n -= 1; } }", false),
        (number, "X { y => { A.n *= 2; } }", false),
        (number, "X { y => { A.n /= 2; } }", false),
        (row, "X { y => { A.row.id = 3; } }", false),
        (number, "X { value <=> A.n; }", false),
        (number, "X { A.n <=> root.x; }", false),
        (root, "", false),
        (bare, "", false),
        (dashed, "X { y => { A.my_n = 1; } }", false),
        (number, "// A.n = 1\nX { }", true),
        (number, "X { visible: A.n == 1; }", true),
        (number, "X { visible: A.n >= 1; }", true),
        (number, "X { visible: A.n <= 1; }", true),
        (number, "X { y => { B.n = 1; } }", true),
        (number, "X { property <int> n: 1; }", true),
        (number, "", true),
    ];
    for &(model, component, expected) in cases {
        let found = needless_in_out(
            &[("ui/models/a.slint", model)],
            &[("ui/components/c.slint", component)],
        );
        assert_eq!(!found.is_empty(), expected, "{model} / {component}");
    }

    let app = app_files();
    assert_known(
        NEEDLESS_IN_OUT,
        &needless_in_out(&borrowed(&app.models), &borrowed(&app.ui)),
    );
}
