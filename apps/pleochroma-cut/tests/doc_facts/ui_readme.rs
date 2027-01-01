//! What `ui/README.md` says about its globals, windows, names, keyboard, dialogs and shared kit,
//! against the code.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_cut_test_support::{
    app_source::{read, source, sources},
    markdown::Page,
};
use pleochroma_rules::{Fact, Rel, SlintTree, check_facts, flat};

const KIT_UI: &str = "../../crates/pleochroma-ui-kit/ui";
const KIT: &str = "../../crates/pleochroma-ui-kit/ui/components/kit";

/// The shared controls section names the kit's pieces, their properties and the rules, and all
/// of them exist.
#[test]
fn the_readme_says_nothing_the_controls_contradict() {
    let page = Page::open("ui/README.md");
    let reach = page.section("Tooltips, keyboard reach and screen readers");
    let kit = flat(&source(&format!("{KIT}/kit.slint")).code_and_strings());
    for (name, file) in [("KitPress", "press.slint"), ("InlineEdit", "inline_edit.slint")] {
        assert!(reach.contains(name), "the section does not name {name}");
        assert!(
            kit.contains(&format!("export {{ {name} }} from \"{file}\"")),
            "the kit does not export {name}"
        );
    }
    let press = flat(&source(&format!("{KIT}/press.slint")).code());
    for name in ["reason", "takes_click"] {
        assert!(reach.contains(name), "the section does not name {name}");
        assert!(
            press.contains(&format!("in property <string> {name};"))
                || press.contains(&format!("in property <bool> {name}:")),
            "KitPress has no {name}"
        );
    }
    let rules = source("tests/rules/controls.rs").code_and_strings();
    for name in [
        "CHECKED_WITHOUT_CHECKABLE",
        "CONTROL_WITHOUT_HINT",
        "WIDGET_WITHOUT_HINT",
        "WIDGET_WITHOUT_NAME",
        "MOUSE_ONLY",
        "NO_RING",
        "RING_COLOR",
    ] {
        assert!(reach.contains(name), "the section does not name {name}");
        assert!(
            rules.contains(&format!("const {name}: &str = \"{name}\";")),
            "there is no rule {name}"
        );
    }
    assert!(!reach.contains("A layout cannot carry"));
    assert!(reach.contains("accessible-role: none"));
}

/// A layout that carries a name, as the material row does, keeps its texts silent.
#[test]
fn the_readme_says_what_a_layout_may_carry() {
    let reach = Page::open("ui/README.md").section("Tooltips, keyboard reach and screen readers");
    let reach = flat(&reach);
    assert!(!reach.contains(&flat("A layout cannot carry")));
    assert!(reach.contains(&flat("accessible-role: none")));

    let tree = SlintTree::new(&source("ui/components/material_chip.slint"));
    let line = tree
        .blocks()
        .iter()
        .position(|block| block.component.as_deref() == Some("MaterialLine"))
        .expect("the material row");
    let texts: Vec<usize> = tree
        .descendants(line)
        .into_iter()
        .filter(|&id| tree.blocks()[id].kind == "Text")
        .collect();
    assert_eq!(texts.len(), 3);
    for id in texts {
        assert!(
            tree.bindings(id).iter().any(|binding| {
                binding.name == "accessible-role"
                    && binding.value.trim().trim_end_matches(';') == "AccessibleRole.none"
            }),
            "line {}",
            tree.blocks()[id].line
        );
    }
    assert!(
        tree.bindings(line)
            .iter()
            .any(|binding| binding.name == "accessible-label")
    );
}

/// The shared kit section lists no `shared/` file as a stub and says how to import one.
#[test]
fn the_readme_lists_the_stubs_that_exist() {
    let kit = Page::open("ui/README.md").section("The shared kit");
    assert!(
        kit.contains("import them as `@pleochroma-kit/shared/<name>.slint`"),
        "{kit}"
    );
    for stub in [
        "shared/*.slint",
        "shared/figures.slint",
        "shared/glass.slint",
        "shared/palette.slint",
        "shared/rig_thumb.slint",
    ] {
        assert!(!kit.contains(stub), "the section names {stub}");
    }
}

/// The row of the cutting table's global says all that the global does.
#[test]
fn the_readme_names_what_the_cutting_table_model_does() {
    let rows: Vec<Vec<String>> = Page::open("ui/README.md")
        .table("UI structure")
        .into_iter()
        .filter(|row| row.first().is_some_and(|cell| cell == "`CuttingTableModel`"))
        .collect();
    assert_eq!(rows.len(), 1, "{rows:?}");
    let owns = rows[0].get(2).map_or("", String::as_str);
    assert!(
        owns.starts_with(
            "The Cutting Instructions list: the keyboard cursor, the counts behind the filter, \
             the index chips, copying the table or one step, and opening a step's tier."
        ),
        "{owns}"
    );
}

/// The keyboard contract names the kit's components and functions, and they exist.
#[test]
fn the_readme_states_the_dialog_contract() {
    let page = Page::open("ui/README.md");
    let keyboard = flat(&source(&format!("{KIT}/keyboard.slint")).code());
    let modal = flat(&source(&format!("{KIT}/modal.slint")).code());

    let reach = page.section("Tooltips, keyboard reach and screen readers");
    for (name, file) in [
        ("KeyboardSurface", &keyboard),
        ("KeyboardWatch", &keyboard),
        ("ModalScope", &modal),
        ("Shield", &modal),
    ] {
        assert!(reach.contains(name), "the section does not name {name}");
        assert!(
            file.contains(&flat(&format!("export component {name}"))),
            "the kit does not export {name}"
        );
    }
    for name in ["chord", "typing", "take_enter"] {
        assert!(reach.contains(name), "the section does not name {name}");
        assert!(
            keyboard.contains(&flat(&format!("function {name}("))),
            "KeyboardModel has no {name}"
        );
    }

    let adding = page.section("Adding a dialog or panel");
    for name in ["ModalScope", "layer", "WindowState.open_dialog"] {
        assert!(adding.contains(name), "the steps do not name {name}");
    }
    let window_state = flat(&source("ui/components/app/window_state.slint").code());
    assert!(window_state.contains(&flat("out property <string> open_dialog")));

    assert!(!page.flat().contains("Keys reach only an ancestor"));
}

/// The backquoted spans of `text`.
fn quoted(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

fn part_of_a_name(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '_' | '-')
}

fn words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|ch: char| !part_of_a_name(ch))
        .filter(|word| !word.is_empty())
}

fn name_at_start(text: &str) -> &str {
    text.split(|ch: char| !part_of_a_name(ch))
        .next()
        .unwrap_or_default()
}

/// The globals the Slint files declare with `export global`, by name, with the file of each.
fn declared_globals() -> BTreeMap<String, String> {
    let mut globals = BTreeMap::new();
    for slint in sources("ui", "slint").iter().chain(&sources(KIT_UI, "slint")) {
        let path = slint.path();
        let file = path
            .strip_prefix("ui/")
            .or_else(|| path.strip_prefix("../../"))
            .unwrap_or(path);
        for line in slint.code().lines() {
            if let Some(rest) = line.trim_start().strip_prefix("export global ") {
                globals.insert(name_at_start(rest).to_owned(), file.to_owned());
            }
        }
    }
    globals
}

/// The names in the `export { .. }` blocks of `code`.
fn exported_names(code: &str) -> BTreeSet<String> {
    code.split("export {")
        .skip(1)
        .filter_map(|rest| rest.split_once('}'))
        .flat_map(|(list, _)| list.split(','))
        .map(|entry| name_at_start(entry.trim()).to_owned())
        .filter(|name| !name.is_empty())
        .collect()
}

/// What the table of globals and the source disagree on; the first row is the header.
fn table_findings(
    table: &[Vec<String>],
    globals: &BTreeMap<String, String>,
    exported: &BTreeSet<String>,
) -> Vec<String> {
    let mut findings = Vec::new();
    let mut listed = BTreeSet::new();
    for row in table.iter().skip(1) {
        let Some(file) = row.get(1).and_then(|cell| quoted(cell).next()) else {
            findings.push(format!("a row names no file: {row:?}"));
            continue;
        };
        let exists = globals.values().any(|own| own == file);
        if !exists {
            findings.push(format!("{file} does not exist"));
        }
        for name in row.first().into_iter().flat_map(|cell| quoted(cell)) {
            if !listed.insert(name) {
                findings.push(format!("{name} has two rows"));
            } else if exists && globals.get(name).map(String::as_str) != Some(file) {
                findings.push(format!("{name} is not declared in {file}"));
            }
        }
    }
    for (name, file) in globals {
        let shared = file.starts_with("models/") || exported.contains(name);
        if shared && !listed.contains(name.as_str()) {
            findings.push(format!("{name} ({file}) has no row"));
        }
    }
    findings
}

#[test]
fn every_shared_global_has_its_row_and_every_row_its_global() {
    let table = Page::open("ui/README.md").table("UI structure");
    let globals = declared_globals();
    let exported = exported_names(&source("ui/exports.slint").code());
    assert!(exported.len() > 100, "only {} names were read", exported.len());
    assert!(exported.contains("ProblemBannerState"), "{exported:?}");
    let compared = globals
        .iter()
        .filter(|(name, file)| file.starts_with("models/") || exported.contains(*name))
        .count();
    assert!(compared >= 60, "only {compared} globals were compared");
    let findings = table_findings(&table, &globals, &exported);
    assert_eq!(findings, [] as [String; 0], "{}", findings.join("\n"));
}

#[test]
fn the_table_check_reports_each_kind_of_mistake() {
    let globals: BTreeMap<String, String> = [
        ("AModel", "models/a.slint"),
        ("BModel", "models/a.slint"),
        ("CState", "components/c.slint"),
        ("Own", "components/own.slint"),
    ]
    .into_iter()
    .map(|(name, file)| (name.to_owned(), file.to_owned()))
    .collect();
    let exported: BTreeSet<String> = ["AModel", "CState", "Row"].map(str::to_owned).into();
    let found = |rows: &[(&str, &str)]| {
        let header = [("Global", "File")];
        let table: Vec<Vec<String>> = header
            .iter()
            .chain(rows)
            .map(|&(name, file)| vec![name.to_owned(), file.to_owned(), "text".to_owned()])
            .collect();
        table_findings(&table, &globals, &exported)
    };
    let both = ("`AModel`, `BModel`", "`models/a.slint`");
    let state = (
        "`CState`",
        "`components/c.slint` (re-exported by `c.slint`)",
    );
    assert_eq!(found(&[both, state]), [] as [String; 0]);
    assert_eq!(found(&[both]), ["CState (components/c.slint) has no row"]);
    assert_eq!(
        found(&[("`AModel`", "`models/a.slint`"), state]),
        ["BModel (models/a.slint) has no row"]
    );
    assert_eq!(
        found(&[both, state, ("`Gone`", "`models/a.slint`")]),
        ["Gone is not declared in models/a.slint"]
    );
    assert_eq!(
        found(&[
            ("`AModel`", "`models/x.slint`"),
            ("`BModel`", "`models/a.slint`"),
            state
        ]),
        ["models/x.slint does not exist"]
    );
    assert_eq!(
        found(&[both, state, ("`AModel`", "`models/a.slint`")]),
        ["AModel has two rows"]
    );
    assert_eq!(
        found(&[]),
        [
            "AModel (models/a.slint) has no row",
            "BModel (models/a.slint) has no row",
            "CState (components/c.slint) has no row",
        ]
    );
}

#[test]
fn the_windows_named_in_the_ui_readme_are_the_windows_of_the_app() {
    let page = Page::open("ui/README.md");
    let list = page
        .flat()
        .split_once("The windows are:")
        .and_then(|(_, rest)| rest.split_once('.'))
        .map_or_default(|(list, _)| list);
    let mut stated: Vec<String> = quoted(list).map(str::to_owned).collect();
    stated.sort();
    let mut code = Vec::new();
    for slint in sources("ui", "slint") {
        let tree = SlintTree::new(&slint);
        code.extend(
            tree.blocks()
                .iter()
                .filter(|block| block.kind == "Window")
                .filter_map(|block| block.component.clone()),
        );
    }
    code.sort();
    assert!(code.len() >= 10, "{code:?}");
    check_facts(&[Fact {
        row: "the top-level windows",
        file: "ui/README.md",
        stated,
        rel: Rel::Equal,
        code,
    }]);
}

/// What the README may name: the modules of `gui` and the items of each, the Slint files, the
/// files that declare a component or global, and the `changed` blocks of each file.
#[derive(Default)]
struct Names {
    rust_modules: BTreeMap<String, BTreeSet<String>>,
    slint_files: BTreeSet<String>,
    components: BTreeMap<String, BTreeSet<String>>,
    changed: BTreeMap<String, BTreeSet<String>>,
}

/// The names a Rust file declares or passes on.
fn items_of(code: &str) -> BTreeSet<String> {
    let mut items = BTreeSet::new();
    let tokens: Vec<&str> = words(code).collect();
    for pair in tokens.windows(2) {
        if matches!(
            pair[0],
            "fn" | "struct" | "enum" | "trait" | "type" | "const" | "static" | "mod"
        ) {
            items.insert(pair[1].to_owned());
        }
    }
    for statement in code.split(';') {
        let passed = statement
            .split_once("pub use ")
            .or_else(|| statement.split_once("pub(crate) use "));
        if let Some((_, names)) = passed {
            items.extend(words(names).map(str::to_owned));
        }
    }
    items
}

impl Names {
    fn of_app() -> Self {
        let mut names = Self::default();
        for rust in sources("src/gui", "rs") {
            names.add_rust(rust.path(), &rust.code());
        }
        for folder in ["ui", KIT_UI, "test-support/ui-units/ui"] {
            for slint in sources(folder, "slint") {
                names.add_slint(slint.path(), &slint.code());
            }
        }
        names
    }

    fn add_rust(&mut self, path: &str, code: &str) {
        let Some(inner) = path
            .strip_prefix("src/")
            .and_then(|rest| rest.strip_suffix(".rs"))
        else {
            return;
        };
        let module = inner.strip_suffix("/mod").unwrap_or(inner).replace('/', "::");
        let mut parent = module.as_str();
        while let Some((above, _)) = parent.rsplit_once("::") {
            self.rust_modules.entry(above.to_owned()).or_default();
            parent = above;
        }
        self.rust_modules
            .entry(module)
            .or_default()
            .extend(items_of(code));
    }

    fn add_slint(&mut self, file: &str, code: &str) {
        self.slint_files.insert(file.to_owned());
        let tokens: Vec<&str> = words(code).collect();
        for pair in tokens.windows(2) {
            if matches!(pair[0], "component" | "global") {
                self.components
                    .entry(pair[1].to_owned())
                    .or_default()
                    .insert(file.to_owned());
            }
        }
        for rest in code.split("changed ").skip(1) {
            let name = name_at_start(rest);
            if rest[name.len()..].trim_start().starts_with("=>") {
                self.changed
                    .entry(file.to_owned())
                    .or_default()
                    .insert(name.replace('_', "-"));
            }
        }
    }

    /// Whether `path` is a module, or an item of one.
    fn has_path(&self, path: &str) -> bool {
        self.rust_modules.contains_key(path)
            || path.rsplit_once("::").is_some_and(|(module, item)| {
                self.rust_modules
                    .get(module)
                    .is_some_and(|items| items.contains(item))
            })
    }

    /// The Slint files that `span` can mean.
    fn files_named(&self, span: &str) -> Vec<&str> {
        let candidates = span.strip_prefix("@pleochroma-kit/").map_or_else(
            || {
                vec![
                    format!("ui/{span}"),
                    format!("ui/components/{span}"),
                    format!("ui/models/{span}"),
                    format!("{KIT_UI}/{span}"),
                    span.to_owned(),
                    format!("../../{span}"),
                ]
            },
            |rest| vec![format!("{KIT_UI}/{rest}")],
        );
        candidates
            .iter()
            .filter_map(|candidate| self.slint_files.get(candidate).map(String::as_str))
            .collect()
    }

    /// The controls listed before the file at `at` that the file does not declare.
    fn undeclared(&self, pieces: &[&str], at: usize) -> Vec<String> {
        let files = self.files_named(pieces[at]);
        let mut missing = Vec::new();
        let mut next = at.checked_sub(2).filter(|_| !files.is_empty());
        while let Some(index) = next {
            let name = pieces[index];
            if !is_control_name(name) {
                break;
            }
            let declared = self
                .components
                .get(name)
                .is_some_and(|own| files.iter().any(|file| own.contains(*file)));
            if !declared {
                missing.push(name.to_owned());
            }
            next = index
                .checked_sub(2)
                .filter(|_| matches!(pieces[index - 1], ", " | " and " | ", and "));
        }
        missing
    }
}

fn is_control_name(span: &str) -> bool {
    span.starts_with(|ch: char| ch.is_ascii_uppercase())
        && span.chars().all(|ch| ch.is_ascii_alphanumeric())
        && span.chars().any(|ch| ch.is_ascii_lowercase())
}

/// The `gui::` path that `span` starts with.
fn gui_path(span: &str) -> Option<&str> {
    if !span.starts_with("gui::") {
        return None;
    }
    span.split(|ch: char| !(ch.is_alphanumeric() || matches!(ch, '_' | ':')))
        .next()
        .map(|path| path.trim_end_matches(':'))
}

/// Whether `span` is nothing but the path of a `.slint` file.
fn is_slint_path(span: &str) -> bool {
    span.strip_suffix(".slint").is_some_and(|stem| {
        !stem.is_empty() && stem.chars().all(|ch| part_of_a_name(ch) || ch == '/')
    })
}

/// A page without its code fences, white space collapsed.
fn prose(page: &str) -> String {
    let mut fenced = false;
    let mut kept = String::new();
    for line in page.lines() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        } else if !fenced {
            kept.push_str(line);
            kept.push('\n');
        }
    }
    flat(&kept)
}

/// The modules, files, controls and `changed` blocks of `text` that the code does not have.
fn dead_names(text: &str, tree: &Names) -> Vec<String> {
    let pieces: Vec<&str> = text.split('`').collect();
    let mut dead = Vec::new();
    for at in (1..pieces.len()).step_by(2) {
        let span = pieces[at];
        let after = pieces.get(at + 1).copied().unwrap_or_default();
        if let Some(path) = gui_path(span)
            && !tree.has_path(path)
        {
            dead.push(path.to_owned());
        }
        if is_slint_path(span) && tree.files_named(span).is_empty() {
            dead.push(span.to_owned());
        }
        if span
            .strip_suffix("slint")
            .is_some_and(|name| name.ends_with('.'))
            && pieces[at - 1] == " ("
            && after.starts_with([')', ',', ';'])
        {
            dead.extend(tree.undeclared(&pieces, at));
        }
        if let Some(name) = span.strip_prefix("changed ")
            && matches!(after, " block in " | " in ")
            && let Some(&file) = pieces.get(at + 2)
        {
            let wanted = name.replace('_', "-");
            let stands = tree.files_named(file).iter().any(|own| {
                tree.changed
                    .get(*own)
                    .is_some_and(|names| names.contains(&wanted))
            });
            if !stands {
                dead.push(span.to_owned());
            }
        }
    }
    dead
}

#[test]
fn every_name_the_ui_readme_states_exists() {
    let text = prose(&read("ui/README.md"));
    let tree = Names::of_app();
    assert_eq!(dead_names(&text, &tree), [] as [String; 0]);
    let modules: BTreeSet<&str> = quoted(&text).filter_map(gui_path).collect();
    assert!(modules.len() >= 20, "only {modules:?} were checked");
    let files: BTreeSet<&str> = quoted(&text).filter(|span| is_slint_path(span)).collect();
    assert!(files.len() >= 10, "only {files:?} were checked");

    let wrong = "Rust: `gui::nowhere`. Open `none.slint`. `IconButton` (`chip_toggle.slint`). \
                 The `changed high-contrast` block in `theme.slint`.";
    assert_eq!(
        dead_names(wrong, &tree),
        [
            "gui::nowhere",
            "none.slint",
            "IconButton",
            "changed high-contrast"
        ]
    );
    let right = "Rust: `gui::model_sync`, `gui::show_toast(ui)`. Open `app.slint`. `IconButton` \
                 (`icon_button.slint`). The `changed high-contrast-watch` block in `theme.slint`.";
    assert_eq!(dead_names(right, &tree), [] as [String; 0]);
}

/// The paths that a path with one `{a,b}` group stands for.
fn expanded(path: &str) -> Vec<String> {
    let group = path.split_once('{').and_then(|(head, rest)| {
        rest.split_once('}')
            .map(|(names, tail)| (head, names, tail))
    });
    group.map_or_else(
        || vec![path.to_owned()],
        |(head, names, tail)| {
            names
                .split(',')
                .map(|name| format!("{head}{name}{tail}"))
                .collect()
        },
    )
}

#[test]
fn the_ui_readme_states_the_facts_it_corrects() {
    let page = Page::open("ui/README.md");
    for sentence in [
        "The declarations at the top of `MainWindow` are the list.",
        "forwards to `PleoPalette` in `crates/pleochroma-ui-kit/ui/shared/palette.slint`",
        "because a fold for lack of width must not be saved",
    ] {
        assert!(page.flat().contains(sentence), "the text lacks: {sentence}");
    }
    assert!(
        !page
            .flat()
            .contains("One pure callback for the library cutting table")
    );
    let zoning: Vec<Vec<String>> = page
        .table("UI structure")
        .into_iter()
        .filter(|row| row.first().is_some_and(|cell| cell == "`Zoning`"))
        .collect();
    assert_eq!(zoning.len(), 1, "{zoning:?}");
    let owns = zoning[0].get(2).map_or_default(String::as_str);
    assert!(owns.contains("the typical patterns of its species"), "{owns}");
    assert!(!owns.contains("zone list"), "{owns}");

    let theme = format!("{KIT_UI}/theme.slint");
    let code = source(&theme).code();
    let values: Vec<&str> = code
        .lines()
        .filter(|line| line.contains("property <color>"))
        .filter_map(|line| line.split_once(':').map(|(_, value)| value.trim()))
        .collect();
    assert!(values.len() >= 40, "only {} tokens were read", values.len());
    for value in values {
        assert!(value.starts_with("PleoPalette."), "{value}");
    }
    let header: Vec<String> = read(&theme)
        .lines()
        .take_while(|line| line.starts_with("//"))
        .map(|line| line.trim_start_matches('/').to_owned())
        .collect();
    assert!(flat(&header.join("\n")).contains("`changed high-contrast-watch`"));

    let kit = page.section("The shared kit");
    let listed = kit.split_once("live in").map_or_default(|(listed, _)| listed);
    let stubs: Vec<String> = quoted(listed).flat_map(expanded).collect();
    assert!(stubs.len() >= 3, "only {stubs:?} were read");
    for stub in stubs {
        let code = source(&format!("ui/{stub}")).code();
        let statement = code.trim();
        assert!(
            statement.starts_with("export {")
                && statement.contains(" from ")
                && statement.ends_with(';')
                && statement.matches(';').count() == 1,
            "{stub} is no stub: {statement}"
        );
    }
}
