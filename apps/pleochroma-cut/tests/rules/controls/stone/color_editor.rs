//! The color picker and the color editor: what a picker opens on, who says which editor is open
//! and where an editor stands.

use pleochroma_cut_test_support::app_source::{parts, source, sources};
use pleochroma_rules::{SlintTree, SourceText, flat};

use super::{packed, writes_to};
use super::super::binding;

/// The elements of type `ColorPicker` in `tree` that do not bind `initial`, as their lines, and
/// how many elements of that type there are.
fn pickers_without_a_color(tree: &SlintTree) -> (usize, Vec<usize>) {
    let pickers: Vec<usize> = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].kind == "ColorPicker")
        .collect();
    let missing = pickers
        .iter()
        .filter(|&&id| binding(tree, id, "initial").is_none())
        .map(|&id| tree.blocks()[id].line)
        .collect();
    (pickers.len(), missing)
}

/// The color picker has no color of its own, so every use passes the one it opens on.
#[test]
fn every_color_picker_gets_a_color_to_open_on() {
    let sample = SourceText::new("sample.slint", "component Sample { ColorPicker { } }")
        .expect("a Slint sample");
    assert_eq!(
        pickers_without_a_color(&SlintTree::new(&sample)),
        (1, vec![1])
    );

    let mut uses = 0;
    for file in sources("ui/components/material_editor", "slint") {
        let (found, missing) = pickers_without_a_color(&SlintTree::new(&file));
        assert!(missing.is_empty(), "{}: {missing:?}", file.path());
        uses += found;
    }
    assert_eq!(uses, 2);

    let picker = source("ui/components/material_editor/color_picker.slint").code();
    assert!(flat(&picker).contains("in property <color> initial;"));
}

/// The writes of a Slint file to the owner or the target of the color editor.
fn owner_writes(file: &SourceText) -> usize {
    let code = packed(&file.code());
    writes_to(&code, "BodyColorEditorModel.target")
        + writes_to(&code, "BodyColorEditorModel.open_host")
}

/// The property the condition around the `LchEditor` of `tree` names.
fn editor_flag(tree: &SlintTree) -> Option<String> {
    let editor = (0..tree.blocks().len()).find(|&id| {
        tree.blocks()[id].component.is_none() && tree.blocks()[id].kind == "LchEditor"
    })?;
    let condition = std::iter::once(editor)
        .chain(tree.ancestors(editor))
        .find_map(|id| tree.condition(id))?;
    let (_, after) = condition.split_once("root.")?;
    Some(
        after
            .chars()
            .take_while(|&ch| ch.is_alphanumeric() || ch == '_' || ch == '-')
            .collect(),
    )
}

#[test]
fn only_rust_says_which_color_editor_is_open() {
    let writing: Vec<String> = sources("ui", "slint")
        .iter()
        .filter(|file| owner_writes(file) > 0)
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(writing, Vec::<String>::new());

    for (path, host) in [
        ("ui/components/parameters_panel/stone_tab.slint", "stone-tab"),
        (
            "ui/components/gem_viewport/render_color_picker.slint",
            "picture",
        ),
        (
            "ui/components/material_editor/color_section.slint",
            "material-dialog",
        ),
    ] {
        let files = parts(path);
        let (file, flag) = files
            .iter()
            .find_map(|file| editor_flag(&SlintTree::new(file)).map(|flag| (file, flag)))
            .unwrap_or_else(|| panic!("{path}"));
        let code = packed(&file.code());
        let bound = format!(
            "property<bool>{flag}:BodyColorEditorModel.open_host==ColorEditorHost.{host};"
        );
        assert!(code.contains(&bound), "{path}: {flag}");
        for part in &files {
            assert_eq!(
                writes_to(&packed(&part.code()), &flag),
                0,
                "{path}: {flag} is written"
            );
        }
    }

    let sample = SourceText::new(
        "sample.slint",
        "export component A { init => { BodyColorEditorModel.target = 1; } }",
    )
    .expect("a Slint source");
    assert_eq!(owner_writes(&sample), 1);
}

/// Where a color editor stands: the file and the host it passes.
const COLOR_EDITOR_HOSTS: [(&str, &str); 3] = [
    (
        "ui/components/gem_viewport/render_color_picker.slint",
        "ColorEditorHost.picture",
    ),
    (
        "ui/components/material_editor/color_section.slint",
        "ColorEditorHost.material-dialog",
    ),
    (
        "ui/components/parameters_panel/stone_tab/color_section.slint",
        "ColorEditorHost.stone-tab",
    ),
];

/// Every use of `LchEditor` in `files`, as its file and its `host` binding.
fn color_editors(files: &[SourceText]) -> Vec<(String, Option<String>)> {
    let mut found = Vec::new();
    for file in files {
        let tree = SlintTree::new(file);
        for (id, block) in tree.blocks().iter().enumerate() {
            if block.component.is_none() && block.kind == "LchEditor" {
                found.push((file.path().to_owned(), binding(&tree, id, "host")));
            }
        }
    }
    found.sort();
    found
}

/// The uses that no entry of [`COLOR_EDITOR_HOSTS`] owns.
fn unowned(found: &[(String, Option<String>)]) -> Vec<String> {
    found
        .iter()
        .filter(|(path, host)| {
            !COLOR_EDITOR_HOSTS
                .iter()
                .any(|&(file, owner)| path == file && host.as_deref() == Some(owner))
        })
        .map(|(path, host)| format!("{path}: {}", host.as_deref().unwrap_or("no host")))
        .collect()
}

#[test]
fn the_color_editor_has_three_hosts() {
    let found = color_editors(&sources("ui", "slint"));
    let expected = COLOR_EDITOR_HOSTS.map(|(path, host)| (path.to_owned(), Some(host.to_owned())));
    assert_eq!(found, expected);

    let named: Vec<String> = sources("ui", "slint")
        .iter()
        .chain(&sources("src", "rs"))
        .filter(|file| file.code().replace('-', "_").contains("pattern_pick_open"))
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(named, Vec::<String>::new());

    let fourth = SourceText::new(
        "sample.slint",
        "component A { LchEditor { host: ColorEditorHost.picture; } }",
    )
    .expect("a Slint sample");
    assert_eq!(
        unowned(&color_editors(&[fourth])),
        ["sample.slint: ColorEditorHost.picture"]
    );
    let bare = SourceText::new(COLOR_EDITOR_HOSTS[2].0, "component A { LchEditor { } }")
        .expect("a Slint sample");
    assert_eq!(
        unowned(&color_editors(&[bare])),
        ["ui/components/parameters_panel/stone_tab/color_section.slint: no host"]
    );
}
