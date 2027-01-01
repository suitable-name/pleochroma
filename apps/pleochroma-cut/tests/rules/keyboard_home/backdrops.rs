//! Only something as large as the window draws the dark backdrop.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SlintTree, SourceText};

const BACKDROP: &str = "Theme.overlay-backdrop";

/// The files whose backdrops cover the window without being mounted as a dialog: the command
/// palette and the gutters around the guide.
const WINDOW_WIDE: [&str; 2] = ["ui/components/command_palette.slint", "ui/app.slint"];

/// The backdrops that lie over their own dialog, with the reason.
const INSIDE_A_DIALOG: &[(&str, &str)] = &[(
    "ui/components/raw_text_dialog.slint",
    "the comparison lies over its own dialog",
)];

/// The backdrops of `trees` (each with its path) that cover less than the window, and the rows
/// of `inside` that no longer name one.
fn stray_backdrops(
    trees: &[(String, SlintTree)],
    mounted: &BTreeSet<String>,
    inside: &[(&str, &str)],
) -> Vec<String> {
    let mut found = Vec::new();
    let mut used = BTreeSet::new();
    for (path, tree) in trees {
        for (id, block) in tree.blocks().iter().enumerate() {
            if block.kind.is_empty() && block.component.is_none() {
                continue;
            }
            let dims = tree.bindings(id).into_iter().any(|binding| {
                binding.name == "background" && binding.value.contains(BACKDROP)
            });
            if !dims {
                continue;
            }
            let dialog = block
                .component
                .as_ref()
                .is_some_and(|name| mounted.contains(name));
            if inside.iter().any(|&(file, _)| file == path.as_str()) {
                used.insert(path.as_str());
            } else if !dialog && !WINDOW_WIDE.contains(&path.as_str()) {
                found.push(format!("{path}:{} dims less than the window", block.line));
            }
        }
    }
    found.extend(
        inside
            .iter()
            .filter(|&&(file, _)| !used.contains(file))
            .map(|&(file, _)| format!("{file} no longer holds a backdrop: delete its row")),
    );
    found
}

#[test]
fn a_backdrop_covers_the_whole_window() {
    let sample = |path: &str, text: &str| {
        let text = SourceText::new(path, text).expect("a Slint sample");
        [(path.to_owned(), SlintTree::new(&text))]
    };
    let mounted = BTreeSet::from(["ADialog".to_owned()]);
    let listed = [("ui/listed.slint", "it lies over its own dialog")];
    let inner = "export component Bar inherits Rectangle { \
                 Rectangle { background: Theme.overlay-backdrop; } }";
    let root = "export component ADialog inherits Rectangle { \
                background: Theme.overlay-backdrop; }";

    let strip = stray_backdrops(&sample("ui/bar.slint", inner), &mounted, &[]);
    assert_eq!(strip.len(), 1, "{strip:?}");
    let dialog = stray_backdrops(&sample("ui/dialog.slint", root), &mounted, &[]);
    assert!(dialog.is_empty(), "{dialog:?}");
    let own = stray_backdrops(&sample("ui/listed.slint", inner), &mounted, &listed);
    assert!(own.is_empty(), "{own:?}");
    let bare = sample("ui/listed.slint", "export component Bar inherits Rectangle { }");
    assert_eq!(
        stray_backdrops(&bare, &mounted, &listed),
        ["ui/listed.slint no longer holds a backdrop: delete its row"]
    );

    let mounted: BTreeSet<String> = [
        "ui/components/app/global_dialogs.slint",
        "ui/components/app/window_dialogs.slint",
    ]
    .into_iter()
    .flat_map(|path| {
        SlintTree::new(&source(path))
            .blocks()
            .iter()
            .map(|block| block.kind.clone())
            .filter(|kind| !kind.is_empty())
            .collect::<Vec<_>>()
    })
    .collect();
    let trees: Vec<(String, SlintTree)> = sources("ui", "slint")
        .iter()
        .map(|file| (file.path().to_owned(), SlintTree::new(file)))
        .collect();
    let found = stray_backdrops(&trees, &mounted, INSIDE_A_DIALOG);
    assert!(found.is_empty(), "{}", found.join("\n"));
}
