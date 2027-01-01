//! What the Slint side declares is used: every type of `ui/types.slint` and every file of
//! `ui/shared/`. And what it says about itself holds: a comment names a member at the global
//! that declares it, and no element of the rough color wizard is named after a line.

use pleochroma_cut_test_support::{
    app_source::{app_root, parts, source, sources},
    markdown::Page,
};
use pleochroma_rules::{SlintTree, SourceText, flat};

use crate::components::imported_path;

const TYPES: &str = "ui/types.slint";
const SHARED: &str = "ui/shared/";
const VIEWPORT: &str = "ui/models/viewport.slint";
const WIZARD: &str = "ui/rough_colour_window.slint";
const WIZARD_PARTS: &str = "ui/components/rough_colour";
/// The start of the line of a searched text that names an imported file.
const IMPORTED: &str = "@import ";

/// `code` without the braces of its `import { .. }` and `export { .. }` lists, so that a name
/// that is only passed on does not count as used.
fn without_name_lists(code: &str) -> String {
    let mut kept = String::new();
    let mut rest = code;
    while let Some(open) = rest.find('{') {
        let head = rest[..open].trim_end();
        if head.ends_with("import") || head.ends_with("export") {
            kept.push_str(head);
            rest = rest[open..].find('}').map_or("", |close| &rest[open + close + 1..]);
        } else {
            kept.push_str(&rest[..=open]);
            rest = &rest[open + 1..];
        }
    }
    kept.push_str(rest);
    kept
}

/// The path of `file` and the text in which uses are looked for: its code, then one line for
/// each file it imports by a relative path.
fn searched(file: &SourceText) -> (String, String) {
    let slint = file.path().rsplit_once('.').is_some_and(|(_, end)| end == "slint");
    let mut text = if slint {
        without_name_lists(&file.code())
    } else {
        file.code()
    };
    for literal in file.literals() {
        if literal.import && !literal.text.starts_with('@') {
            text.push('\n');
            text.push_str(IMPORTED);
            text.push_str(&imported_path(file.path(), &literal.text));
        }
    }
    (file.path().to_owned(), text)
}

/// The names in `code`.
fn words(code: &str) -> impl Iterator<Item = &str> {
    code.split(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '-'))
        .filter(|word| !word.is_empty())
}

/// The types of `types` that no other text names, and the files of `shared` that no other text
/// imports, one line each. `others` holds the pairs of [`searched`].
fn unused(types: &str, others: &[(String, String)], shared: &[String]) -> Vec<String> {
    let mut declared = Vec::new();
    let mut named = Vec::new();
    let mut previous = "";
    for word in words(types) {
        if previous == "struct" || previous == "enum" {
            declared.push(word);
        } else {
            named.push(word);
        }
        previous = word;
    }
    let mut found: Vec<String> = declared
        .into_iter()
        .filter(|name| {
            !named.contains(name)
                && !others.iter().any(|(_, text)| words(text).any(|word| word == *name))
        })
        .map(|name| format!("{TYPES}: {name} is used nowhere"))
        .collect();
    found.extend(
        shared
            .iter()
            .filter(|&path| {
                !others.iter().any(|(from, text)| {
                    from != path
                        && text
                            .lines()
                            .any(|line| line.strip_prefix(IMPORTED) == Some(path.as_str()))
                })
            })
            .map(|path| format!("{path}: no importer")),
    );
    found
}

/// The findings for the types of `types` and the shared files `shared`, among samples given as
/// path and text.
fn unused_in(types: &str, others: &[(&str, &str)], shared: &[&str]) -> Vec<String> {
    let others: Vec<_> = others
        .iter()
        .map(|&(path, text)| {
            searched(&SourceText::new(path, text).expect("a supported source extension"))
        })
        .collect();
    let shared: Vec<String> = shared.iter().map(|&path| path.to_owned()).collect();
    unused(types, &others, &shared)
}

/// The names that the global or component `code` is the body of declares at its own level as a
/// property, callback or function, with `-` written for `_`.
fn member_names(code: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    for piece in code.split_inclusive(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '-')) {
        let word = piece.trim_end_matches(|ch: char| !(ch.is_alphanumeric() || ch == '_' || ch == '-'));
        if !word.is_empty() {
            tokens.push(word);
        }
        let mark = &piece[word.len()..];
        if matches!(mark, "{" | "}" | "<" | ">") {
            tokens.push(mark);
        }
    }
    let mut names = Vec::new();
    let mut depth = 0_usize;
    let mut rest = tokens.into_iter();
    while let Some(token) = rest.next() {
        match token {
            "{" => depth += 1,
            "}" => depth = depth.saturating_sub(1),
            "property" | "callback" | "function" if depth == 0 => {
                let mut name = rest.next();
                if name == Some("<") {
                    let mut open = 1_usize;
                    for inner in rest.by_ref() {
                        match inner {
                            "<" => open += 1,
                            ">" => open -= 1,
                            _ => {}
                        }
                        if open == 0 {
                            break;
                        }
                    }
                    name = rest.next();
                }
                names.extend(name.map(|name| name.replace('_', "-")));
            }
            _ => {}
        }
    }
    names
}

/// `Owner.name` for every member that a global or component of `files` declares.
fn declared_members(files: &[SourceText]) -> Vec<String> {
    let mut declared = Vec::new();
    for file in files {
        let blank = SourceText::new(file.path(), &file.code()).expect("a Slint source");
        let tree = SlintTree::new(&blank);
        for (id, block) in tree.blocks().iter().enumerate() {
            let Some(owner) = block.component.as_deref().filter(|_| block.parent.is_none()) else {
                continue;
            };
            declared.extend(
                member_names(tree.text(id))
                    .into_iter()
                    .map(|name| format!("{owner}.{name}")),
            );
        }
    }
    declared
}

const fn is_name_char(ch: char) -> bool {
    ch.is_ascii_alphanumeric() || ch == '_'
}

/// Each `` `Owner.name` `` of `comment` whose owner is a model, `MainWindow` or `EditorView`.
fn named_members(comment: &str) -> Vec<(&str, &str)> {
    comment
        .split('`')
        .skip(1)
        .filter_map(|after| {
            let (owner, rest) = after.split_once('.')?;
            let end = rest.find(|ch| !is_name_char(ch)).unwrap_or(rest.len());
            let name = &rest[..end];
            let checked =
                owner.ends_with("Model") || owner == "MainWindow" || owner == "EditorView";
            (checked && owner.chars().all(is_name_char) && !name.is_empty())
                .then_some((owner, name))
        })
        .collect()
}

/// One line for each member that a comment of `commented` names at an owner that does not
/// declare it.
fn misplaced_names(commented: &[SourceText], declared: &[String]) -> Vec<String> {
    let mut found = Vec::new();
    for file in commented {
        for comment in file.comments() {
            for (owner, name) in named_members(&comment.text) {
                let wanted = format!("{owner}.{}", name.replace('_', "-"));
                if !declared.contains(&wanted) {
                    let (path, line) = (file.path(), comment.line);
                    found.push(format!("{path}:{line}: {owner}.{name} is not declared there"));
                }
            }
        }
    }
    found
}

#[test]
fn comments_name_the_global_that_owns_the_callback() {
    let sample = |text: &str| SourceText::new("ui/a.slint", text).expect("a Slint source");
    let globals = sample(
        "export global AModel { in property <[int]> some_list; callback do_it(int); \
         public function run_it() {} }\nexport global BModel { callback other(); }",
    );
    let comments = sample(
        "// `AModel.some_list`\n// `AModel.do_it`\n// `AModel.run_it`\n// `AModel.missing`\n\
         // `BModel.do_it`\n// a name without a dot: `AModel`\n",
    );
    assert_eq!(
        misplaced_names(&[comments], &declared_members(&[globals])),
        [
            concat!("ui/a.slint:", "4: AModel.missing is not declared there"),
            concat!("ui/a.slint:", "5: BModel.do_it is not declared there"),
        ]
    );

    let declared = declared_members(&sources("ui", "slint"));
    let found = misplaced_names(&[source(TYPES), source(VIEWPORT)], &declared);
    assert!(found.is_empty(), "{}", found.join("\n"));

    let viewport = flat(&source(VIEWPORT).code());
    for wanted in [
        "in property <string> design_material_name:",
        "in property <bool> viewport_material_linked:",
    ] {
        assert!(viewport.contains(wanted), "{VIEWPORT}: {wanted}");
    }
}

/// The element ids of `code` that end in `-l` and two to four digits.
fn line_named_ids(code: &str) -> Vec<&str> {
    let mut heads: Vec<&str> = code.split(":=").collect();
    heads.pop();
    heads
        .into_iter()
        .filter_map(|head| words(head).last())
        .filter(|id| {
            id.rsplit_once("-l").is_some_and(|(_, digits)| {
                (2..=4).contains(&digits.len()) && digits.bytes().all(|byte| byte.is_ascii_digit())
            })
        })
        .collect()
}

#[test]
fn no_element_is_named_after_a_line() {
    assert_eq!(
        line_named_ids("for a in b: rough-pill-l591 := RoughPill { }"),
        ["rough-pill-l591"]
    );
    assert_eq!(line_named_ids("rough-pill-shape := RoughPill { }"), [] as [&str; 0]);

    let mut files = sources(WIZARD_PARTS, "slint");
    files.extend(parts(WIZARD));
    let found: Vec<String> = files
        .iter()
        .flat_map(|file| {
            let code = file.code();
            line_named_ids(&code)
                .into_iter()
                .map(|id| format!("{}: {id}", file.path()))
                .collect::<Vec<_>>()
        })
        .collect();
    assert!(found.is_empty(), "{}", found.join("\n"));
}

fn crowded_property_lines(source: &SourceText) -> Vec<usize> {
    let tree = SlintTree::new(source);
    let mut counts = std::collections::BTreeMap::new();
    for index in 0..tree.blocks().len() {
        for binding in tree.bindings(index) {
            *counts.entry(binding.line).or_insert(0) += 1;
        }
    }
    // A declaration without an initializer has no binding in the tree.
    for (index, line) in source.code().lines().enumerate() {
        let declarations = line.split(';').filter(|statement| {
            !statement.contains([':', '='])
                && statement.split_whitespace().any(|word| word == "property")
        }).count();
        *counts.entry(index + 1).or_insert(0) += declarations;
    }
    counts.into_iter()
        .filter_map(|(line, count)| (count > 1).then_some(line))
        .collect()
}

#[test]
fn the_rough_color_wizard_has_one_property_per_line() {
    let sample = SourceText::new(
        "sample.slint",
        "export component Sample inherits Rectangle {\n    in property <int> a; in property <int> b;\n    Rectangle { width: 10px; height: 10px; }\n    Text { text: \"A colon: and a semicolon;\"; }\n}",
    ).expect("a Slint sample");
    assert_eq!(crowded_property_lines(&sample), [2, 3]);

    let files = parts(WIZARD);
    assert!(files.len() > 8, "read the window and every step");
    let crowded: Vec<_> = files.iter().flat_map(|file| {
        crowded_property_lines(file).into_iter().map(|line| format!("{}:{line}", file.path()))
    }).collect();
    assert!(crowded.is_empty(), "{}", crowded.join("\n"));
}

#[test]
fn every_shared_type_and_file_is_used() {
    let types = "export struct Row { a: int }";
    let nowhere = ["ui/types.slint: Row is used nowhere"];
    let none: [&str; 0] = [];
    for (path, text, used) in [
        ("ui/a.slint", "export global A { in property <Row> row; }", true),
        ("src/a.rs", "fn a(row: Row) {}", true),
        (
            "ui/exports.slint",
            "export { Row } from \"types.slint\";",
            false,
        ),
        ("ui/a.slint", "// Row\nexport global A { }", false),
        ("ui/a.slint", "export global A { }", false),
    ] {
        let found = unused_in(types, &[(path, text)], &[]);
        if used {
            assert_eq!(found, none, "{text}");
        } else {
            assert_eq!(found, nowhere, "{text}");
        }
    }
    let kind = "export enum Kind { a, b }";
    let user = ("ui/a.slint", "export global A { in property <Kind> kind; }");
    assert_eq!(unused_in(kind, &[user], &[]), none);
    assert_eq!(unused_in(kind, &[], &[]), ["ui/types.slint: Kind is used nowhere"]);

    let importer = ("ui/a.slint", "import { X } from \"shared/x.slint\";");
    assert_eq!(unused_in("", &[importer], &["ui/shared/x.slint"]), none);
    assert_eq!(
        unused_in("", &[importer], &["ui/shared/y.slint"]),
        ["ui/shared/y.slint: no importer"]
    );
    assert_eq!(unused_in("", &[importer], &[]), none);

    let files: Vec<_> = sources("ui", "slint")
        .into_iter()
        .chain(sources("src", "rs"))
        .collect();
    let shared: Vec<String> = files
        .iter()
        .filter(|file| file.path().starts_with(SHARED))
        .map(|file| file.path().to_owned())
        .collect();
    let others: Vec<_> = files
        .iter()
        .filter(|file| file.path() != TYPES)
        .map(searched)
        .collect();
    let found = unused(&source(TYPES).code(), &others, &shared);
    assert!(found.is_empty(), "{}", found.join("\n"));

    // The app's `ui/shared` folder is empty; a global of the app is listed with the models.
    assert!(shared.is_empty(), "{shared:?}");
    let folder = app_root().join(SHARED);
    assert!(
        !std::fs::read_dir(&folder).is_ok_and(|mut entries| entries.next().is_some()),
        "{} holds files",
        folder.display()
    );
    let globals = Page::open("ui/README.md").table("UI structure");
    assert!(
        globals.iter().any(|row| {
            row.first().is_some_and(|name| name == "`TiltWindows`")
                && row
                    .get(1)
                    .is_some_and(|file| file == "`models/tilt_windows.slint`")
        }),
        "the README does not list TiltWindows at its place"
    );
}
