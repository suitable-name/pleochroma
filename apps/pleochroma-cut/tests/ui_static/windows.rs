//! Which window calls which callback of a global, and the places that register them.
//!
//! A global exists once per window, so a handler on one window's instance answers no other.
//! Which window calls what is read from the Slint files; which window a Rust receiver belongs
//! to is said by [`WIRING`].

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_rules::{SlintTree, SourceText};

use super::{handlers::rust_handlers, read_text, slint_sources};

/// A row that holds for every window without a row of its own: a helper that is called once per
/// window.
pub const EVERY: &str = "*";

/// Where the callbacks of one global are registered for one window.
pub struct Wiring {
    pub global: &'static str,
    pub window: &'static str,
    /// A path prefix below `src/gui/`, or a file, `#` and the head of a function.
    pub places: &'static [&'static str],
}

const fn row(
    global: &'static str,
    window: &'static str,
    places: &'static [&'static str],
) -> Wiring {
    Wiring {
        global,
        window,
        places,
    }
}

const PATHS_PLACES: &[&str] = &[
    "editor/explore/mod.rs#fn wire_form_and_run(",
    "editor/explore/mod.rs#fn wire_cards(",
    "editor/explore/mod.rs#fn wire_detail_and_places(",
    "editor/explore/grid.rs#fn wire(",
];

/// Every pair of a global and a window that needs its own registration. A global that only
/// `MainWindow` calls needs no row: the plain callback check covers it.
pub const WIRING: &[Wiring] = &[
    row(
        "CompareModel",
        "MainWindow",
        &[
            "editor/compare/wiring.rs#fn setup_entry_callbacks(",
            "editor/compare/wiring.rs#fn register_view_callbacks(",
        ],
    ),
    row(
        "CompareModel",
        "CompareWindow",
        &[
            "editor/compare/wiring.rs#fn register_window_callbacks(",
            "editor/compare/wiring.rs#fn register_view_callbacks(",
        ],
    ),
    row("PathsModel", "MainWindow", PATHS_PLACES),
    row("PathsModel", "PathsWindow", PATHS_PLACES),
    row("RoughPlanModel", "RoughPlannerWindow", &["rough_plan/"]),
    row("Zoning", "RoughPlannerWindow", &["rough_plan/"]),
    row(
        "Zoning",
        "MainWindow",
        &[
            "color_pattern/entry.rs#fn setup_pattern_callbacks(",
            "editor/stone_pattern.rs#fn setup(",
            "optics/custom_materials.rs#fn setup_template_source_callback(",
        ],
    ),
    row(
        "ColorPatternModel",
        "ColorPatternWindow",
        &["color_pattern/"],
    ),
    row(
        "MaterialReferenceModel",
        "MaterialReferenceWindow",
        &["material_reference/"],
    ),
    row(
        "HelpModel",
        "MainWindow",
        &[
            "help/viewer.rs#fn setup_help_callbacks(",
            "help/context.rs#fn setup_context_help(",
            "help/glossary_dialog.rs#fn setup(",
        ],
    ),
    row(
        "HelpModel",
        "HelpWindow",
        &["help/viewer.rs#fn register_callbacks("],
    ),
    row(
        "HelpModel",
        EVERY,
        &["help/viewer.rs#fn wire_help_buttons_with"],
    ),
    row("MessageModel", EVERY, &["messages.rs", "messages/"]),
    row("KeyboardModel", EVERY, &["keyboard_home.rs"]),
];

/// A block of one of the trees: the tree and the block in it.
type At = (usize, usize);

/// The registrations of some Rust text, as [`rust_handlers`] gives them.
type Registrations = BTreeSet<(Option<String>, String)>;

/// Global to window to the callbacks that the window calls.
type Callers = BTreeMap<String, BTreeMap<String, BTreeSet<String>>>;

/// The components and globals of all trees, by name.
struct Components<'a> {
    trees: &'a [SlintTree],
    declared: BTreeMap<String, Vec<At>>,
    globals: BTreeMap<String, At>,
    renames: BTreeMap<String, String>,
}

impl<'a> Components<'a> {
    fn new(trees: &'a [SlintTree]) -> Self {
        let mut declared: BTreeMap<String, Vec<At>> = BTreeMap::new();
        let mut globals = BTreeMap::new();
        let mut renames = BTreeMap::new();
        for (tree_at, tree) in trees.iter().enumerate() {
            for (id, block) in tree.blocks().iter().enumerate() {
                let Some(name) = &block.component else {
                    continue;
                };
                if block.global {
                    globals.insert(name.clone(), (tree_at, id));
                } else {
                    declared.entry(name.clone()).or_default().push((tree_at, id));
                }
            }
            for (original, alias) in tree.renames() {
                renames.entry(alias).or_insert(original);
            }
        }
        Self {
            trees,
            declared,
            globals,
            renames,
        }
    }

    /// The components that `kind` names in the tree `from`: its own, else all of that name.
    fn resolve(&self, from: usize, kind: &str) -> Vec<At> {
        let mut name = kind;
        for _ in 0..32 {
            if let Some(found) = self.declared.get(name) {
                let own: Vec<At> = found.iter().copied().filter(|at| at.0 == from).collect();
                return if own.is_empty() { found.clone() } else { own };
            }
            let Some(original) = self.renames.get(name) else {
                break;
            };
            name = original;
        }
        Vec::new()
    }

    fn inherits_window(&self, at: At, depth: usize) -> bool {
        let kind = &self.trees[at.0].blocks()[at.1].kind;
        kind == "Window"
            || (depth < 32
                && self
                    .resolve(at.0, kind)
                    .into_iter()
                    .any(|base| self.inherits_window(base, depth + 1)))
    }

    fn windows(&self) -> BTreeSet<String> {
        self.declared
            .iter()
            .filter(|(_, found)| found.iter().any(|&at| self.inherits_window(at, 0)))
            .map(|(name, _)| name.clone())
            .collect()
    }

    fn called_by(&self, window: &str) -> BTreeSet<(String, String)> {
        let mut calls = BTreeSet::new();
        let mut read = BTreeSet::new();
        let mut done = BTreeSet::new();
        let mut open = self.declared.get(window).cloned().unwrap_or_default();
        while let Some(at) = open.pop() {
            if !done.insert(at) {
                continue;
            }
            let tree = &self.trees[at.0];
            for id in std::iter::once(at.1).chain(tree.descendants(at.1)) {
                let kind = &tree.blocks()[id].kind;
                if !kind.is_empty() {
                    open.extend(self.resolve(at.0, kind));
                }
            }
            for (global, word) in dotted_calls(tree.code(at.1)) {
                self.call(&global, &word, &mut read, &mut calls);
            }
        }
        calls
    }

    /// Records `global.word(..)`: a callback without a Slint body is a call, and a body or a
    /// function is read once for what it calls in turn.
    fn call(
        &self,
        global: &str,
        word: &str,
        read: &mut BTreeSet<(String, String)>,
        calls: &mut BTreeSet<(String, String)>,
    ) {
        let Some(&(tree_at, id)) = self.globals.get(global) else {
            return;
        };
        let tree = &self.trees[tree_at];
        let declared = tree
            .callbacks(id)
            .iter()
            .any(|callback| callback.name == word);
        let body = tree.blocks().iter().position(|block| {
            block.parent == Some(id)
                && block.name == word
                && block.kind.is_empty()
                && block.component.is_none()
        });
        match body {
            Some(body) if !declared || tree.blocks()[body].handler => {
                if read.insert((global.to_owned(), word.to_owned())) {
                    for (name, inner) in dotted_calls(tree.code(body)) {
                        let own = name == "root" || name == "self";
                        self.call(if own { global } else { &name }, &inner, read, calls);
                    }
                }
            }
            _ if declared => {
                calls.insert((global.to_owned(), word.to_owned()));
            }
            _ => {}
        }
    }
}

/// The name that ends `text`, and what stands before it.
fn last_name(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_end();
    let start = text
        .trim_end_matches(|ch: char| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
        .len();
    (start < text.len()).then(|| text.split_at(start))
}

/// Every `Name.word(` of `code` whose `Name` is no member of something else, written with `-`.
fn dotted_calls(code: &str) -> Vec<(String, String)> {
    code.match_indices('(')
        .filter_map(|(at, _)| {
            let (before, word) = last_name(&code[..at])?;
            let before = before.trim_end().strip_suffix('.')?;
            let (before, name) = last_name(before)?;
            (!before.trim_end().ends_with('.'))
                .then(|| (name.replace('_', "-"), word.replace('_', "-")))
        })
        .collect()
}

/// Every component that inherits `Window`.
pub fn windows(trees: &[SlintTree]) -> BTreeSet<String> {
    Components::new(trees).windows()
}

/// The callbacks (`global`, `callback`) that the elements of `window` can call.
pub fn called_by(trees: &[SlintTree], window: &str) -> BTreeSet<(String, String)> {
    Components::new(trees).called_by(window)
}

/// The globals that more than one window calls, or a window other than `MainWindow`.
fn checked_globals(trees: &[SlintTree]) -> Callers {
    let index = Components::new(trees);
    let mut found = Callers::new();
    for window in index.windows() {
        for (global, callback) in index.called_by(&window) {
            found
                .entry(global)
                .or_default()
                .entry(window.clone())
                .or_default()
                .insert(callback);
        }
    }
    found.retain(|_, by| by.len() > 1 || !by.contains_key("MainWindow"));
    found
}

fn below_gui(path: &str) -> &str {
    path.strip_prefix("src/gui/").unwrap_or(path)
}

/// What `place` registers, or `None` when its file or function does not exist.
fn registrations(rust: &[SourceText], place: &str) -> Option<Registrations> {
    if let Some((file, head)) = place.split_once('#') {
        let source = rust.iter().find(|source| below_gui(source.path()) == file)?;
        let text = source.block_after(head)?;
        return Some(rust_handlers(&read_text("place.rs", &text)));
    }
    let mut sources = rust
        .iter()
        .filter(|source| below_gui(source.path()).starts_with(place))
        .peekable();
    sources.peek()?;
    Some(sources.flat_map(rust_handlers).collect())
}

/// Checks the callbacks that `window` calls of `global` against its row. `false` when there is
/// no usable row.
fn check_window(
    (global, window): (&str, &str),
    callbacks: &BTreeSet<String>,
    rust: &[SourceText],
    wiring: &[Wiring],
    findings: &mut Vec<String>,
) -> bool {
    let named = |name: &str| -> Vec<&Wiring> {
        wiring
            .iter()
            .filter(|row| row.global == global && row.window == name)
            .collect()
    };
    let mut rows = named(window);
    if rows.is_empty() {
        rows = named(EVERY);
    }
    let [row] = rows.as_slice() else {
        findings.push(if rows.is_empty() {
            format!("`{window}` calls `{global}`, and no row of WIRING says where it is wired")
        } else {
            format!("two rows for `{global}` in `{window}`")
        });
        return false;
    };
    let mut registered = Registrations::new();
    let mut whole = true;
    for place in row.places {
        if let Some(found) = registrations(rust, place) {
            registered.extend(found);
        } else {
            findings.push(format!("the place `{place}` is gone"));
            whole = false;
        }
    }
    if !whole {
        return false;
    }
    for callback in callbacks {
        let name = callback.replace('-', "_");
        let handler = format!("on_{name}");
        let answered = registered
            .iter()
            .any(|(owner, found)| *found == handler && owner.as_deref().is_none_or(|o| o == global));
        if !answered {
            findings.push(format!(
                "`{window}` calls `{global}.{name}`, and none of its places registers it"
            ));
        }
    }
    true
}

/// The rows that no window uses.
fn unused_rows(checked: &Callers, wiring: &[Wiring]) -> Vec<String> {
    let used = |row: &Wiring| {
        checked.get(row.global).is_some_and(|by| {
            if row.window != EVERY {
                return by.contains_key(row.window);
            }
            by.keys().any(|window| {
                !wiring
                    .iter()
                    .any(|other| other.global == row.global && other.window == *window)
            })
        })
    };
    wiring
        .iter()
        .filter(|row| !used(row))
        .map(|row| format!("delete the row `{}` in `{}`", row.global, row.window))
        .collect()
}

/// The registrations on a checked global that lie in no place of any of its rows.
fn strays(
    checked: &Callers,
    broken: &BTreeSet<&String>,
    rust: &[SourceText],
    wiring: &[Wiring],
) -> Vec<String> {
    let covers = |place: &str, source: &SourceText, handler: &str| match place.split_once('#') {
        Some((file, _)) => {
            below_gui(source.path()) == file
                && registrations(rust, place)
                    .is_some_and(|found| found.iter().any(|(_, name)| name == handler))
        }
        None => below_gui(source.path()).starts_with(place),
    };
    let mut findings = Vec::new();
    for source in rust {
        for (global, handler) in rust_handlers(source) {
            let Some(global) =
                global.filter(|name| checked.contains_key(name) && !broken.contains(name))
            else {
                continue;
            };
            let covered = wiring
                .iter()
                .filter(|row| row.global == global)
                .flat_map(|row| row.places)
                .any(|place| covers(place, source, &handler));
            if !covered {
                let callback = handler.strip_prefix("on_").unwrap_or(&handler);
                findings.push(format!(
                    "`{}` registers `{global}.{callback}`: name the window it belongs to in WIRING",
                    source.path()
                ));
            }
        }
    }
    findings
}

/// What is wrong between what the windows call, the table and the registrations of `rust`.
pub fn window_findings(
    trees: &[SlintTree],
    rust: &[SourceText],
    wiring: &[Wiring],
) -> Vec<String> {
    let checked = checked_globals(trees);
    let mut findings = Vec::new();
    let mut broken = BTreeSet::new();
    for (global, by) in &checked {
        for (window, callbacks) in by {
            if !check_window((global, window), callbacks, rust, wiring, &mut findings) {
                broken.insert(global);
            }
        }
    }
    findings.extend(unused_rows(&checked, wiring));
    findings.extend(strays(&checked, &broken, rust, wiring));
    // A row for every window is read once per window.
    let mut seen = BTreeSet::new();
    findings.retain(|finding| seen.insert(finding.clone()));
    findings
}

const SHARED: &str = r"
export global Shared { callback ping(); callback own(); own => { } callback deep(); function go() { root.deep(); } }
component Ping inherits Button { clicked => { Shared.ping(); Shared.own(); } }
export { Ping as KitPing }
export component A inherits Window { Ping { } }
export component B inherits Window { if true: KitPing { } TouchArea { clicked => { Shared.go(); Math.max(1, 2); } } }
";

const WIRE_A: (&str, &str) = ("a.rs", "fn wire_a(m: &Shared<'_>) { m.on_ping(|| {}); }");
const WIRE_B: (&str, &str) = (
    "b.rs",
    "fn wire_b(w: &B) { w.global::<Shared>().on_deep(|| {}); }",
);
const WIRE_B_BOTH: (&str, &str) = (
    "b.rs",
    "fn wire_b(w: &B) { w.global::<Shared>().on_deep(|| {}); w.global::<Shared>().on_ping(|| {}); }",
);

const A_ROW: Wiring = row("Shared", "A", &["a.rs#fn wire_a("]);
const B_ROW: Wiring = row("Shared", "B", &["b.rs"]);
const EVERY_ROW: Wiring = row("Shared", EVERY, &["b.rs"]);

fn pairs(found: &[(&str, &str)]) -> BTreeSet<(String, String)> {
    found
        .iter()
        .map(|&(global, callback)| (global.to_owned(), callback.to_owned()))
        .collect()
}

fn read_all(files: &[(&str, &str)]) -> Vec<SourceText> {
    files
        .iter()
        .map(|&(path, text)| read_text(path, text))
        .collect()
}

#[test]
fn a_handler_on_one_window_does_not_answer_another() {
    let trees = [SlintTree::new(&read_text("a.slint", SHARED))];
    assert_eq!(windows(&trees).into_iter().collect::<Vec<_>>(), ["A", "B"]);
    assert_eq!(called_by(&trees, "A"), pairs(&[("Shared", "ping")]));
    assert_eq!(
        called_by(&trees, "B"),
        pairs(&[("Shared", "deep"), ("Shared", "ping")])
    );
    let table = [A_ROW, B_ROW];
    assert_eq!(
        window_findings(&trees, &read_all(&[WIRE_A, WIRE_B]), &table),
        ["`B` calls `Shared.ping`, and none of its places registers it"]
    );
    assert_eq!(
        window_findings(&trees, &read_all(&[WIRE_A, WIRE_B_BOTH]), &table),
        [] as [String; 0]
    );
}

#[test]
fn the_windows_and_their_globals_are_read() {
    let trees: Vec<_> = slint_sources().iter().map(SlintTree::new).collect();
    let found = windows(&trees);
    assert!(found.len() >= 10, "{found:?}");
    for name in ["MainWindow", "HelpWindow", "RoughPlannerWindow"] {
        assert!(found.contains(name), "{name}: {found:?}");
    }
    let planner = called_by(&trees, "RoughPlannerWindow");
    let main = called_by(&trees, "MainWindow");
    let has = |calls: &BTreeSet<(String, String)>, global: &str, callback: &str| {
        calls.contains(&(global.to_owned(), callback.to_owned()))
    };
    assert!(has(&planner, "HelpModel", "open-topic"), "{planner:?}");
    assert!(has(&main, "CompareModel", "mode-changed"), "{main:?}");
    assert!(has(&planner, "RoughPlanModel", "plan"), "{planner:?}");
    assert!(!has(&main, "RoughPlanModel", "plan"), "{main:?}");
}

/// One table, the Rust files and what is said about them.
struct TableCase {
    wiring: &'static [Wiring],
    rust: &'static [(&'static str, &'static str)],
    expected: &'static [&'static str],
}

#[test]
fn a_table_that_does_not_fit_is_named() {
    const BOTH: &[(&str, &str)] = &[WIRE_A, WIRE_B_BOTH];
    const CASES: &[TableCase] = &[
        TableCase {
            wiring: &[A_ROW],
            rust: BOTH,
            expected: &["`B` calls `Shared`, and no row of WIRING says where it is wired"],
        },
        TableCase {
            wiring: &[A_ROW, B_ROW, B_ROW],
            rust: BOTH,
            expected: &["two rows for `Shared` in `B`"],
        },
        TableCase {
            wiring: &[A_ROW, row("Shared", "B", &["gone.rs"])],
            rust: BOTH,
            expected: &["the place `gone.rs` is gone"],
        },
        TableCase {
            wiring: &[A_ROW, row("Shared", "B", &["a.rs#fn gone("])],
            rust: BOTH,
            expected: &["the place `a.rs#fn gone(` is gone"],
        },
        TableCase {
            wiring: &[A_ROW, B_ROW, row("Shared", "C", &["b.rs"])],
            rust: BOTH,
            expected: &["delete the row `Shared` in `C`"],
        },
        TableCase {
            wiring: &[A_ROW, EVERY_ROW],
            rust: BOTH,
            expected: &[],
        },
        TableCase {
            wiring: &[row("Shared", "A", &["empty.rs"]), EVERY_ROW],
            rust: &[WIRE_B_BOTH, ("empty.rs", "")],
            expected: &["`A` calls `Shared.ping`, and none of its places registers it"],
        },
        TableCase {
            wiring: &[A_ROW, B_ROW],
            rust: &[
                WIRE_A,
                WIRE_B_BOTH,
                (
                    "c.rs",
                    "fn c(x: &B) { x.global::<Shared>().on_ping(|| {}); }",
                ),
            ],
            expected: &[
                "`c.rs` registers `Shared.ping`: name the window it belongs to in WIRING",
            ],
        },
        TableCase {
            wiring: &[A_ROW, B_ROW],
            rust: &[
                WIRE_A,
                WIRE_B_BOTH,
                ("c.rs", "fn c(m: &B) { m.on_ping(|| {}); }"),
            ],
            expected: &[],
        },
    ];
    let trees = [SlintTree::new(&read_text("a.slint", SHARED))];
    for case in CASES {
        assert_eq!(
            window_findings(&trees, &read_all(case.rust), case.wiring),
            case.expected,
            "{:?}",
            case.expected
        );
    }
    let main_only = "export global Solo { callback x(); }\n\
        export component MainWindow inherits Window { TouchArea { clicked => { Solo.x(); } } }";
    let trees = [SlintTree::new(&read_text("m.slint", main_only))];
    assert_eq!(window_findings(&trees, &[], &[]), [] as [String; 0]);
}
