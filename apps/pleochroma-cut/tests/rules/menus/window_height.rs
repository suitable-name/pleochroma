//! Every window that places a popup feeds its height to the placement rule, and only those.

use std::collections::{BTreeMap, BTreeSet};

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{SlintTree, SourceText, flat};

/// The file of the placement rule: it declares the calls, so it makes none.
const PLACE_RULE: &str = "ui/models/popup_place.slint";
const PLACE_CALLS: [&str; 2] = ["PopupPlace.offset_y(", "PopupPlace.fit_height("];
const FEEDS: &str = "PopupPlace.window_height =";

fn is_window(file: &SourceText) -> bool {
    flat(&file.code()).contains("inherits Window {")
}

/// The path an `import` in the file `from` names.
fn imported(from: &str, import: &str) -> String {
    let mut parts: Vec<&str> = from.split('/').collect();
    parts.pop();
    for part in import.split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            name => parts.push(name),
        }
    }
    parts.join("/")
}

/// The window's own file and every file its imports reach, without any other window.
fn reached<'a>(files: &'a BTreeMap<String, SourceText>, window: &str) -> Vec<&'a SourceText> {
    let mut seen = BTreeSet::from([window.to_owned()]);
    let mut open = vec![window.to_owned()];
    let mut found = Vec::new();
    while let Some(path) = open.pop() {
        let Some(file) = files.get(&path) else {
            continue;
        };
        if path != window && is_window(file) {
            continue;
        }
        found.push(file);
        for literal in file.literals() {
            if literal.import && !literal.text.starts_with('@') {
                let next = imported(&path, &literal.text);
                if seen.insert(next.clone()) {
                    open.push(next);
                }
            }
        }
    }
    found
}

/// How many of `init` and a `changed` handler of the window's file set the height.
fn feeds(window: &SourceText) -> usize {
    let tree = SlintTree::new(window);
    let sets = |wanted: fn(&str) -> bool| {
        tree.blocks().iter().enumerate().any(|(id, block)| {
            block.handler && wanted(&block.name) && tree.text(id).contains(FEEDS)
        })
    };
    usize::from(sets(|name| name == "init")) + usize::from(sets(|name| name.starts_with("changed ")))
}

/// The windows that place a popup, and each window that feeds its height wrongly.
fn popup_findings(files: &BTreeMap<String, SourceText>) -> (Vec<String>, Vec<String>) {
    let mut needing = Vec::new();
    let mut findings = Vec::new();
    for (path, window) in files.iter().filter(|(_, file)| is_window(file)) {
        let used = reached(files, path)
            .into_iter()
            .filter(|file| file.path() != PLACE_RULE)
            .any(|file| {
                let code = file.code();
                PLACE_CALLS.iter().any(|call| code.contains(call))
            });
        let problem = if used {
            needing.push(path.clone());
            match feeds(window) {
                2 => None,
                1 => Some("sets the height once"),
                _ => Some("places a popup and does not feed its height"),
            }
        } else {
            window
                .code()
                .contains("PopupPlace")
                .then_some("feeds a height nobody reads")
        };
        findings.extend(problem.map(|problem| format!("{path}: {problem}")));
    }
    (needing, findings)
}

#[test]
fn every_window_feeds_the_popup_rule_exactly_when_it_uses_it() {
    let app: BTreeMap<String, SourceText> = sources("ui", "slint")
        .into_iter()
        .map(|file| (file.path().to_owned(), file))
        .collect();
    let (needing, findings) = popup_findings(&app);
    for window in ["ui/app.slint", "ui/paths_window.slint"] {
        assert!(needing.iter().any(|name| name == window), "{window}: {needing:?}");
    }
    assert_eq!(findings, Vec::<String>::new());
    the_popup_reader_tells_the_cases_apart();
}

/// Samples of [`popup_findings`]: fed or not, and what the walk over the imports reaches.
fn the_popup_reader_tells_the_cases_apart() {
    let read = |list: &[(&str, &str)]| {
        let rule = (PLACE_RULE, "export global PopupPlace { }");
        let files: BTreeMap<String, SourceText> = list
            .iter()
            .chain(std::iter::once(&rule))
            .map(|&(path, text)| {
                let file = SourceText::new(path, text).expect("a Slint sample");
                (path.to_owned(), file)
            })
            .collect();
        popup_findings(&files)
    };
    let window = |import: &str, lines: &str| {
        format!("import {{ A }} from \"{import}\"; export component W inherits Window {{ {lines} A {{ }} }}")
    };
    let init = "init => { PopupPlace.window_height = root.height; }";
    let both = format!("changed h => {{ PopupPlace.window_height = root.h; }} {init}");
    let a = (
        "ui/a.slint",
        "import { B } from \"b.slint\"; component A inherits Rectangle { B { } }",
    );
    let b = (
        "ui/b.slint",
        "component B inherits Rectangle { PopupWindow { y: PopupPlace.offset_y(a, b, c, d); } }",
    );
    let w = "ui/w.slint";
    for (lines, finding) in [
        (both.as_str(), None),
        (init, Some("sets the height once")),
        ("", Some("places a popup and does not feed its height")),
    ] {
        let expected: Vec<String> = finding.iter().map(|text| format!("{w}: {text}")).collect();
        let found = read(&[(w, &window("a.slint", lines)), a, b]);
        assert_eq!(found, (vec![w.to_owned()], expected), "{lines}");
    }

    let none: Vec<String> = Vec::new();
    let plain = ("ui/a.slint", "component A inherits Rectangle { }");
    assert_eq!(
        read(&[(w, &window("a.slint", &both)), plain]),
        (none.clone(), vec![format!("{w}: feeds a height nobody reads")])
    );
    let circle = (
        "ui/a.slint",
        "import { A } from \"a.slint\"; component A inherits Rectangle { }",
    );
    assert_eq!(
        read(&[(w, &window("a.slint", "")), circle]),
        (none.clone(), none.clone())
    );
    assert_eq!(
        read(&[(w, &window("@pleochroma-kit/x.slint", ""))]),
        (none.clone(), none.clone())
    );
    let other = format!(
        "import {{ B }} from \"b.slint\"; export component A inherits Window {{ {both} B {{ }} }}"
    );
    assert_eq!(
        read(&[(w, &window("a.slint", "")), ("ui/a.slint", &other), b]),
        (vec!["ui/a.slint".to_owned()], none)
    );
}
