//! Static checks over the Slint sources (`ui/**/*.slint`) and the Rust handlers of the program.
//!
//! No window is created. It runs with `cargo test`. The files are read with the reader of
//! `pleochroma-rules`.
//!
//! - `every_slint_callback_has_a_handler`: a declared `callback` that nothing handles is a silent
//!   no-op when the UI invokes it.
//! - `every_window_answers_the_callbacks_it_calls`: a handler of a global counts only for the
//!   window it is registered on.
//! - `interactive_elements_have_labels`: an element with a named `accessible-role` must name
//!   itself for assistive technology.
//!
//! Every check prints its findings and fails when there are any.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source;
use pleochroma_rules::{SlintTree, SourceText, flat};

mod callbacks;
mod handlers;
mod labels;
mod model;
mod windows;

use labels::label_findings;
use model::{Model, analyse_file};
use windows::{WIRING, window_findings};

/// Callbacks (`Owner.name`) that are deliberately unhandled, each with the reason. Add an entry
/// only after reading the code that shows the callback is not needed. Callbacks with a Slint
/// body (such as `TutorialsModel.open_browser`) need no entry: the body counts as the handler.
const CALLBACK_ALLOW_LIST: &[(&str, &str)] = &[(
    "KitInlineSlider.released",
    "the shared kit's slider row offers the let-go next to `moved`, as its `KitSlider` does; every \
     row of this app acts on `moved` alone, and an unbound let-go does nothing",
)];

/// The folder of the shared kit's Slint files, from the app's folder.
const KIT_UI: &str = "../../crates/pleochroma-ui-kit/ui";

/// Every `.slint` file of the app and of the shared kit. A kit file takes the place of the
/// re-export stub at its path below `ui/`, so the checks see the code, not the stub.
fn slint_sources() -> Vec<SourceText> {
    fn below_ui(path: &str) -> &str {
        path.split_once("ui/").map_or(path, |(_, below)| below)
    }
    let mut sources = app_source::sources("ui", "slint");
    for kit in app_source::sources(KIT_UI, "slint") {
        let below = below_ui(kit.path()).to_owned();
        match sources
            .iter_mut()
            .find(|own| below_ui(own.path()) == below)
        {
            Some(slot) => *slot = kit,
            None => sources.push(kit),
        }
    }
    sources
}

/// A source of the given text, read as the language of `path`.
fn read_text(path: &str, text: &str) -> SourceText {
    SourceText::new(path, text).unwrap_or_else(|| panic!("{path}: unsupported source"))
}

/// One `.on_name(` call. `windows` is filled only when the receiver is not known to be a global.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct RustHandler {
    global: Option<String>,
    name: String,
    windows: BTreeSet<String>,
}

/// The handler registrations of the program's Rust sources.
type RustHandlers = BTreeSet<RustHandler>;

/// A registration on `global`, or on a receiver that may be one of `windows`.
fn handler(global: Option<&str>, name: &str, windows: &[&str]) -> RustHandler {
    RustHandler {
        global: global.map(str::to_owned),
        name: name.to_owned(),
        windows: windows.iter().map(|&window| window.to_owned()).collect(),
    }
}

/// The identifiers in `code` that end in `Window`: the window types a file names.
fn window_types(code: &str) -> BTreeSet<String> {
    code.split(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .filter(|word| word.ends_with("Window"))
        .map(str::to_owned)
        .collect()
}

/// The window types a handler in `source` may belong to: those its code names, and those named
/// by the `host.rs` of its folder and, for a file in the folder of a module, of the folder above.
fn windows_near(sources: &[SourceText], source: &SourceText) -> BTreeSet<String> {
    let find = |path: &str| sources.iter().find(|other| other.path() == path);
    let mut windows = window_types(&source.code());
    let folder = source
        .path()
        .rsplit_once('/')
        .map_or("", |(folder, _)| folder);
    let above = folder
        .rsplit_once('/')
        .filter(|_| find(&format!("{folder}.rs")).is_some())
        .map(|(above, _)| above);
    for dir in [Some(folder), above].into_iter().flatten() {
        if let Some(host) = find(&format!("{dir}/host.rs")) {
            windows.extend(window_types(&host.code()));
        }
    }
    windows
}

/// Every `.on_*(` call of `sources`, read from the files the program ships; a handler of a test
/// or of the harness does not count.
fn rust_handler_names(sources: &[SourceText]) -> RustHandlers {
    let mut names = BTreeSet::new();
    for source in sources {
        let windows = windows_near(sources, source);
        for (global, name) in handlers::rust_handlers(source) {
            names.insert(RustHandler {
                windows: if global.is_none() {
                    windows.clone()
                } else {
                    BTreeSet::new()
                },
                global,
                name,
            });
        }
    }
    names
}

// ---------------------------------------------------------------------------------------------
// Check 1: callbacks
// ---------------------------------------------------------------------------------------------

/// The callback model of all of `files`.
fn model_of(files: &[SourceText]) -> Model {
    let mut model = Model::default();
    for source in files {
        analyse_file(source, &mut model);
    }
    model
}

/// Findings for callbacks with no Rust handler, Slint body or binding.
fn callback_findings(files: &[SourceText], rust: &RustHandlers) -> Vec<String> {
    let model = model_of(files);
    let mut satisfied: BTreeSet<(String, String)> = BTreeSet::new();
    for d in &model.decls {
        let rust_name = format!("on_{}", d.name.replace('-', "_"));
        let bound = model
            .bound
            .iter()
            .any(|(t, n)| *n == d.name && model.inherits(t, &d.owner));
        // A handler scoped to another global does not satisfy this owner, and one of
        // unknown receiver serves a window only where its file names that window.
        let handled = rust.iter().any(|handler| {
            handler.name == rust_name
                && handler.global.as_ref().map_or_else(
                    || {
                        !model.inherits(&d.owner, "Window") || handler.windows.contains(&d.owner)
                    },
                    |global| *global == d.owner,
                )
        });
        if bound || handled {
            satisfied.insert((d.owner.clone(), d.name.clone()));
        }
    }
    loop {
        let mut changed = false;
        for (owner, name, id, bar) in &model.aliases {
            if !satisfied.contains(&(owner.clone(), name.clone())) {
                continue;
            }
            if let Some(ty) = model.ids.get(&(owner.clone(), id.clone())) {
                changed |= satisfied.insert((ty.clone(), bar.clone()));
            }
        }
        if !changed {
            break;
        }
    }
    model
        .decls
        .iter()
        .filter(|d| !satisfied.contains(&(d.owner.clone(), d.name.clone())))
        .filter(|d| {
            let key = format!("{}.{}", d.owner, d.name);
            !CALLBACK_ALLOW_LIST.iter().any(|(k, _)| *k == key)
        })
        .map(|d| {
            format!(
                "{}:{}: callback `{}.{}` has no Rust `on_{}` handler, Slint body or binding",
                d.file,
                d.line,
                d.owner,
                d.name,
                d.name.replace('-', "_")
            )
        })
        .collect()
}

#[test]
fn every_slint_callback_has_a_handler() {
    let files = slint_sources();
    let rust = rust_handler_names(&app_source::production_sources());
    let declared = model_of(&files).decls.len();
    assert!(
        declared >= 300,
        "only {declared} callback declarations were parsed: the reader is broken"
    );
    let findings = callback_findings(&files, &rust);
    assert!(
        findings.is_empty(),
        "{} Slint callback(s) are never handled:\n{}",
        findings.len(),
        findings.join("\n")
    );
}

#[test]
fn every_window_answers_the_callbacks_it_calls() {
    let trees: Vec<SlintTree> = slint_sources().iter().map(SlintTree::new).collect();
    let findings = window_findings(&trees, &app_source::production_sources(), WIRING);
    assert_eq!(findings, [] as [String; 0]);
}

/// A file name decides nothing; the module tree and its gates do.
#[test]
fn handlers_come_from_the_shipped_files_and_from_all_of_them() {
    let shipped = app_source::production_sources();
    let paths: Vec<&str> = shipped.iter().map(SourceText::path).collect();
    for read in ["src/gui/help/viewer.rs", "src/gui/latest_worker.rs"] {
        assert!(paths.contains(&read), "{read}");
    }
    for harness in ["src/harness_support", "src/harness_kit"] {
        assert!(
            !paths.iter().any(|path| path.starts_with(harness)),
            "{harness}"
        );
    }

    let samples = [
        read_text("src/gui/latest_thing.rs", "fn f() { ui.on_real(|| {}); }"),
        read_text(
            "src/x.rs",
            "fn g() { ui.on_shipped(|| {}); }\n#[cfg(test)]\nmod tests { fn h() { ui.on_test_only(|| {}); } }",
        )
        .without_test_items(&["ui-harness"]),
    ];
    let found: Vec<_> = rust_handler_names(&samples)
        .into_iter()
        .map(|handler| (handler.global, handler.name))
        .collect();
    assert_eq!(
        found,
        [
            (None, "on_real".to_owned()),
            (None, "on_shipped".to_owned())
        ]
    );
    assert_eq!(rust_handler_names(&[]), RustHandlers::new());
}

#[test]
fn interactive_elements_have_labels() {
    let mut checked = 0;
    let mut findings = Vec::new();
    for source in slint_sources() {
        let (n, f) = label_findings(&source);
        checked += n;
        findings.extend(f);
    }
    assert!(
        checked >= 100,
        "only {checked} elements with a named role were found: the reader is broken"
    );
    assert!(
        findings.is_empty(),
        "{} of {checked} element(s) have no usable role or label:\n{}",
        findings.len(),
        findings.join("\n")
    );
}

/// A source with declarations, bodies, comments and roles.
const SAMPLE: &str = r#"
import { SideWindow, ImportSlot } from "side_window.slint";
// callback commented() ;
export global Demo {
    callback handled(string);
    callback orphan();
    callback with-body() -> int;
    with-body => { return 1; }
    callback forwarded <=> inner.value;
}
component Row inherits Rectangle {
    callback picked(int);
    callback never(); /* callback hidden(); */
    in-out property <string> text: "a { b ; c";
    inner := Leaf { }
    Button { accessible-role: button; accessible-label: "ok"; }
    Rectangle { accessible-role: AccessibleRole.checkbox; }
    Text { text: "Tone \{root.tone} here"; }
}
export component Leaf inherits Rectangle { callback value(); }
export component Page inherits Window {
    Row { picked(i) => { } }
}
"#;

#[test]
fn callback_check_follows_bodies_bindings_and_forwarding() {
    let files = [read_text("sample.slint", SAMPLE)];
    let rust: RustHandlers = [handler(None, "on_handled", &[])].into();
    let findings = callback_findings(&files, &rust).join("\n");
    assert!(findings.contains("Demo.orphan"), "{findings}");
    assert!(findings.contains("Row.never"), "{findings}");
    assert!(findings.contains("Demo.forwarded"), "{findings}");
    assert!(!findings.contains("Demo.handled"), "{findings}");
    assert!(!findings.contains("Demo.with-body"), "{findings}");
    assert!(!findings.contains("Row.picked"), "{findings}");
    assert!(!findings.contains("commented"), "{findings}");
}

/// A component used under another name (`export { Card as KitCard }`, as the shared kit exports
/// its parts): a binding on the new name counts for the component's own callbacks.
#[test]
fn callback_check_follows_renamed_exports_and_imports() {
    let kit = r"
export component Card inherits Rectangle {
    callback shown();
    callback folded(bool);
    callback unseen();
}
";
    let names = r#"export { Card as KitCard } from "card.slint";"#;
    let page = r#"
import { KitCard as Panel, Other } from "names.slint";
export component Page inherits Window {
    KitCard { shown => { } }
    Panel { folded(f) => { } }
}
"#;
    let files = [
        read_text("card.slint", kit),
        read_text("names.slint", names),
        read_text("page.slint", page),
    ];
    let findings = callback_findings(&files, &RustHandlers::new()).join("\n");
    assert!(!findings.contains("Card.shown"), "{findings}");
    assert!(!findings.contains("Card.folded"), "{findings}");
    assert!(findings.contains("Card.unseen"), "{findings}");
}

/// A Rust handler registered on one global does not satisfy the same-named callback of
/// another global; a handler whose receiver is not known to be a global still counts.
#[test]
fn callback_check_does_not_let_a_handler_of_another_global_satisfy_a_callback() {
    let source =
        "export global Alpha { callback ping(); }\nexport global Bravo { callback ping(); }\n";
    let files = [read_text("globals.slint", source)];
    let scoped: RustHandlers = [handler(Some("Alpha"), "on_ping", &[])].into();
    let findings = callback_findings(&files, &scoped).join("\n");
    assert!(findings.contains("Bravo.ping"), "{findings}");
    assert!(!findings.contains("Alpha.ping"), "{findings}");
    let unscoped: RustHandlers = [handler(None, "on_ping", &[])].into();
    assert_eq!(callback_findings(&files, &unscoped), [] as [String; 0]);
}

#[test]
fn label_check_sees_the_block_of_each_role() {
    let (checked, findings) = label_findings(&read_text("sample.slint", SAMPLE));
    assert_eq!(checked, 2);
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].contains("`checkbox`"));

    let unlabelled = |role: &str| {
        format!("element with accessible-role `{role}` has no `accessible-label` in its block")
    };
    let unreadable = |role: &str| format!("the role `{role}` cannot be read; write one role");
    let cases = [
        (
            "Rectangle { accessible-role: radio-button; }",
            1,
            Some(unlabelled("radio-button")),
        ),
        (
            "Rectangle { accessible-role: AccessibleRole.list-item; Text { accessible-label: \"x\"; } }",
            1,
            Some(unlabelled("list-item")),
        ),
        (
            "Rectangle { accessible-role: button; accessible-label: \"\"; }",
            1,
            Some("the `accessible-label` of a `button` is empty".to_owned()),
        ),
        (
            "Rectangle { accessible-role: root.a ? button : none; accessible-label: \"x\"; }",
            0,
            Some(unreadable("root.a ? button : none")),
        ),
        (
            "Rectangle { accessible-role: hologram; }",
            0,
            Some(unreadable("hologram")),
        ),
        (
            "Rectangle { accessible-role: tab; accessible-label <=> root.l; }",
            1,
            None,
        ),
        (
            "Rectangle { accessible-role: progress-indicator; }",
            0,
            None,
        ),
        ("Rectangle { accessible-label: \"x\"; }", 0, None),
        (
            "component B inherits Rectangle { accessible-role: slider; }",
            1,
            Some(unlabelled("slider")),
        ),
    ];
    for (element, named, finding) in cases {
        let (checked, findings) = label_findings(&read_text("a.slint", element));
        assert_eq!(checked, named, "{element}");
        let expected: Vec<String> = finding
            .into_iter()
            .map(|finding| format!("a.slint:1: {finding}"))
            .collect();
        assert_eq!(findings, expected, "{element}");
    }
}

// ---------------------------------------------------------------------------------------------
// The preview offer's "Picture Quality" block
// ---------------------------------------------------------------------------------------------

/// The bindings of a row and the text of its handlers.
type RowParts = (Vec<(String, String)>, Vec<String>);

/// What the `SliderRow` whose `text` is `label` binds and handles, white space folded.
fn slider_row(source: &SourceText, label: &str) -> Option<RowParts> {
    let tree = SlintTree::new(source);
    let blocks = tree.blocks();
    let quoted = format!("\"{label}\"");
    let id = (0..blocks.len()).find(|&id| {
        blocks[id].kind == "SliderRow"
            && tree
                .bindings(id)
                .iter()
                .any(|binding| binding.name == "text" && binding.value == quoted)
    })?;
    let bindings = tree
        .bindings(id)
        .into_iter()
        .map(|binding| (binding.name, flat(&binding.value)))
        .collect();
    let handlers = tree
        .descendants(id)
        .into_iter()
        .filter(|&child| blocks[child].parent == Some(id) && blocks[child].handler)
        .map(|child| format!("{} {}", blocks[child].name, flat(tree.text(child))))
        .collect();
    Some((bindings, handlers))
}

#[test]
fn the_two_preview_sliders_are_compared_row_by_row() {
    let row = |element: &str| {
        let text = format!("component A inherits Rectangle {{ {element} }}");
        slider_row(&read_text("a.slint", &text), "Preview Samples")
    };
    let first =
        row("SliderRow { text: \"Preview Samples\"; step: 1; edited(v) => { M.a(v); } }");
    let (bindings, handlers) = first.clone().unwrap_or_else(|| panic!("the row is found"));
    let names: Vec<&str> = bindings.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["text", "step"]);
    assert_eq!(handlers.len(), 1);
    assert_eq!(
        row(
            "SliderRow { text: \"Preview Samples\"; step:  1; // note\n edited(v) => { M.a(v); } }"
        ),
        first
    );
    for other in [
        "SliderRow { text: \"Preview Samples\"; step: 2; edited(v) => { M.a(v); } }",
        "SliderRow { text: \"Preview Samples\"; step: 1; edited(v) => { M.b(v); } }",
    ] {
        let found = row(other);
        assert!(found.is_some() && found != first, "{other}");
    }
    assert_eq!(row("Rectangle { text: \"Preview Samples\"; }"), None);
    assert_eq!(row(""), None);
}

/// The preview offer's two sliders must mirror the Render & Output tab's (label, hint, value
/// text, range, step, binding and callback), so a change in either persists the same way. The
/// offer also names where to change them later.
#[test]
fn the_preview_offer_sliders_mirror_the_render_output_tab() {
    let tab = app_source::source("ui/components/parameters_panel/render_output_tab.slint");
    let dialog = app_source::source("ui/components/preview_batch_dialog.slint");
    for label in ["Preview Image Size", "Preview Samples"] {
        let in_tab = slider_row(&tab, label);
        assert!(in_tab.is_some(), "the tab has no {label} slider");
        assert_eq!(
            slider_row(&dialog, label),
            in_tab,
            "the offer's {label} slider drifted from the tab's"
        );
    }
    let holds = |source: &SourceText, wanted: &str| {
        source
            .literals()
            .iter()
            .any(|literal| literal.text == wanted)
    };
    assert!(holds(&dialog, "Picture Quality"));
    assert!(holds(
        &dialog,
        "You can change these later in the Advanced interface: Render tab, card Library Preview Images."
    ));
    assert!(holds(&tab, "Library Preview Images"));
}
