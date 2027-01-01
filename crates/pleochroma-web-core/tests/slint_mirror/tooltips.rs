//! A tooltip opens only where the pointer reaches it: Slint offers a move front to back, from
//! the last sibling to the first, and stops at the first element that takes it. A `Tooltip`
//! declared before a `TouchArea` of the same element is never shown.

use super::{
    TOOLTIP_TEXT,
    parser::{Tree, parse, tokens},
};
use crate::common::sources;
use std::{collections::BTreeSet, path::Path};

/// The built-in elements and standard widgets that take the pointer.
const TAKES: [&str; 12] = [
    "TouchArea",
    "TextInput",
    "Button",
    "StandardButton",
    "LineEdit",
    "CheckBox",
    "ComboBox",
    "Slider",
    "SpinBox",
    "Switch",
    "TextEdit",
    "SwipeGestureHandler",
];

/// The files of one app and the names of the components that take the pointer or hold a
/// tooltip.
struct Sources {
    trees: Vec<(String, Tree)>,
    takes: BTreeSet<String>,
    tips: BTreeSet<String>,
}

/// For each element of `tree`, whether it is one of `names` or holds one. What is in a popup
/// window lies outside the element that declares it.
fn holds(tree: &Tree, names: &BTreeSet<String>) -> Vec<bool> {
    let mut found = vec![false; tree.elements.len()];
    // A child always comes after its parent.
    for (id, element) in tree.elements.iter().enumerate().rev() {
        found[id] =
            element.kind != "PopupWindow" && (found[id] || names.contains(element.kind.as_str()));
        if found[id]
            && let Some(parent) = element.parent
        {
            found[parent] = true;
        }
    }
    found
}

/// `names`, every component of `trees` that is or holds one of them, and their other names.
fn spread(
    trees: &[(String, Tree)],
    aliases: &[(String, String)],
    names: &[&str],
) -> BTreeSet<String> {
    let mut names: BTreeSet<String> = names.iter().map(ToString::to_string).collect();
    loop {
        let before = names.len();
        for (_, tree) in trees {
            let found = holds(tree, &names);
            for (id, element) in tree.elements.iter().enumerate() {
                if let Some(component) = element.component.as_ref().filter(|_| found[id]) {
                    names.insert(component.clone());
                }
            }
        }
        for (name, alias) in aliases {
            if names.contains(name) {
                names.insert(alias.clone());
            }
        }
        if names.len() == before {
            return names;
        }
    }
}

impl Sources {
    fn new(files: Vec<(String, String)>) -> Self {
        let mut aliases = Vec::new();
        let trees: Vec<(String, Tree)> = files
            .into_iter()
            .map(|(path, text)| {
                let tokens = tokens(&text);
                for at in tokens.windows(3).filter(|at| at[1].is("as")) {
                    if let (Some(name), Some(alias)) = (at[0].word(), at[2].word()) {
                        aliases.push((name.to_owned(), alias.to_owned()));
                    }
                }
                (path, parse(&text))
            })
            .collect();
        let takes = spread(&trees, &aliases, &TAKES);
        let tips = spread(&trees, &aliases, &["Tooltip"]);
        Self { trees, takes, tips }
    }

    fn tooltips(&self) -> usize {
        self.trees
            .iter()
            .flat_map(|(_, tree)| &tree.elements)
            .filter(|element| element.kind == "Tooltip")
            .count()
    }

    /// The tooltips with a later sibling that takes the pointer over them. A sibling under an
    /// `if` (an open popover, a disabled button's shield) and one that has a tooltip of its own
    /// may lie in front.
    fn hidden_tooltips(&self) -> Vec<String> {
        let mut hidden = Vec::new();
        for (path, tree) in &self.trees {
            let takes = holds(tree, &self.takes);
            let tips = holds(tree, &self.tips);
            for (id, element) in tree.elements.iter().enumerate() {
                let Some(parent) = element.parent.filter(|_| element.kind == "Tooltip") else {
                    continue;
                };
                let front = tree
                    .children(parent)
                    .skip_while(|&child| child <= id)
                    .find(|&child| {
                        takes[child] && !tips[child] && !tree.elements[child].conditional
                    });
                if let Some(front) = front {
                    hidden.push(format!(
                        "{path}: {:?} lies under {}",
                        said(tree, id),
                        tree.elements[front].kind
                    ));
                }
            }
        }
        hidden
    }

    /// The tooltips without the kit's wrapped text. Slint makes a plain `text` one line, which
    /// runs off the window.
    fn unwrapped_tooltips(&self) -> Vec<String> {
        let mut unwrapped = Vec::new();
        for (path, tree) in &self.trees {
            for (id, element) in tree.elements.iter().enumerate() {
                let holds_text = tree
                    .children(id)
                    .any(|child| tree.elements[child].kind == TOOLTIP_TEXT);
                if element.kind == "Tooltip" && !holds_text {
                    unwrapped.push(format!("{path}: {:?}", said(tree, id)));
                }
            }
        }
        unwrapped
    }
}

/// The literals of the tooltip `id`: its own and those of its wrapped text.
fn said(tree: &Tree, id: usize) -> Vec<String> {
    std::iter::once(id)
        .chain(tree.children(id))
        .flat_map(|id| {
            tree.elements[id]
                .bindings
                .iter()
                .flat_map(move |binding| tree.literals(id, binding))
        })
        .collect()
}

fn hidden(text: &str) -> Vec<String> {
    Sources::new(vec![("a.slint".to_owned(), text.to_owned())]).hidden_tooltips()
}

/// Fails when a tooltip under a `TouchArea`, a widget or a component that holds one passes,
/// also under another name, or when a rightly placed one is reported.
#[test]
fn a_tooltip_under_a_touch_area_is_found() {
    let button = "component Press inherits Rectangle { TouchArea { } }";
    for front in ["TouchArea { }", "LineEdit { }", "Press { }", "Other { }"] {
        let covered = format!(
            "export {{ Press as Other }} {button}
             component Row inherits Rectangle {{ Tooltip {{ text: \"Tip\"; }} {front} }}"
        );
        assert_eq!(hidden(&covered).len(), 1, "{covered}");
        let clear = format!(
            "export {{ Press as Other }} {button}
             component Row inherits Rectangle {{ {front} Tooltip {{ text: \"Tip\"; }} }}"
        );
        assert_eq!(hidden(&clear), [] as [String; 0], "{clear}");
    }
    for front in [
        "Text { }",
        "if root.open: Press { }",
        "Tipped { }",
        "PopupWindow { TouchArea { } }",
    ] {
        let clear = format!(
            "{button} component Tipped inherits Press {{ Tooltip {{ text: \"Own\"; }} }}
             component Row inherits Rectangle {{ Tooltip {{ text: \"Tip\"; }} {front} }}"
        );
        assert_eq!(hidden(&clear), [] as [String; 0], "{clear}");
    }
}

/// Fails when a tooltip with a plain text passes or one with the wrapped text is reported.
#[test]
fn a_tooltip_without_the_wrapped_text_is_found() {
    let unwrapped = |text: &str| {
        let row = format!("component Row inherits Rectangle {{ {text} }}");
        Sources::new(vec![("a.slint".to_owned(), row)]).unwrapped_tooltips()
    };
    assert_eq!(
        unwrapped("Tooltip { text: \"Tip\"; }"),
        ["a.slint: [\"Tip\"]"]
    );
    let wrapped = "Tooltip { TooltipText { text: \"Tip\"; } }";
    assert_eq!(unwrapped(wrapped), [] as [String; 0]);
}

/// Every tooltip of the desktop, the browser and the worker can open and wraps. Fails when one
/// is declared before the click area of its own control or holds a plain text; the counts keep
/// the check from passing on files it no longer reads.
#[test]
fn every_tooltip_lies_in_front_of_its_controls_click_area_and_wraps() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let kit = root.join("../pleochroma-ui-kit");
    // The hand-drawn controls of the desktop and the browser share the tooltip of the kit's
    // `KitPress`, so an app declares fewer tooltips than it has controls with one.
    for (app, at_least) in [
        ("pleochroma-cut", 240),
        ("pleochroma-web", 160),
        ("pleochroma-worker", 8),
    ] {
        let folder = root.join("../../apps").join(app);
        if !folder.join("ui").is_dir() || !kit.join("ui").is_dir() {
            return;
        }
        let mut files = sources(&folder, "ui", "slint");
        files.extend(
            sources(&kit, "ui", "slint")
                .into_iter()
                .map(|(path, text)| (format!("kit {path}"), text)),
        );
        let sources = Sources::new(files);
        assert!(
            sources.tooltips() >= at_least,
            "{app}: {} tooltips",
            sources.tooltips()
        );
        let hidden = sources.hidden_tooltips();
        assert!(hidden.is_empty(), "{app}:\n  {}", hidden.join("\n  "));
        let unwrapped = sources.unwrapped_tooltips();
        assert!(
            unwrapped.is_empty(),
            "{app}, not wrapped:\n  {}",
            unwrapped.join("\n  ")
        );
    }
}
