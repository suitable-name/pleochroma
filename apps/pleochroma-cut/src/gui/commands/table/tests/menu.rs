//! The menu bar against the table: every item is a command of the same name, or has a reason.

use std::collections::HashSet;

use pleochroma_cut_test_support::app_source::sources;
use pleochroma_rules::{SlintTree, SourceText};

use super::super::COMMANDS;

/// Menu titles that differ from their command's on purpose, with the reason.
const TITLE_DIFFERS: &[(&str, &str)] = &[
    ("edit.undo", "the title carries the label of the edit"),
    ("edit.redo", "the title carries the label of the edit"),
    ("view.fold_panel", "the title says which way it goes"),
    ("tools.regenerate_both", "the menu names it beside the two batches"),
    ("help.build_library_design", "the menu stands under Selected Design"),
];

/// Menu items that are no command: the entries of "Open Recent" are files, not commands, and
/// "Command Palette..." opens the list of commands itself.
const MENU_WITHOUT_COMMAND: &[&str] = &["Open Recent", "Command Palette..."];

/// Whether the menu item titled `menu` names the command titled `command`. Inside the submenu
/// "Selected Design" the command also says which design it means.
fn title_agrees(menu: &str, in_selected_design: bool, command: &str) -> bool {
    let menu = plain_title(menu);
    let named = if in_selected_design {
        format!("Selected Library Design: {menu}")
    } else {
        menu
    };
    named.starts_with(&plain_title(command))
}

/// Whether the element `id` of `tree` stands in the menu titled `title`.
fn in_menu(tree: &SlintTree, id: usize, title: &str) -> bool {
    tree.ancestors(id).into_iter().any(|outer| {
        tree.blocks()[outer].kind == "Menu"
            && tree
                .bindings(outer)
                .into_iter()
                .any(|binding| binding.name == "title" && plain_title(&binding.value) == title)
    })
}

/// A title without its quotes, its dots and its key in brackets.
fn plain_title(title: &str) -> String {
    let mut plain = title.trim_matches('"').replace("...", "");
    for key in [" (Ctrl+", " (F1"] {
        if let Some(start) = plain.find(key)
            && let Some(end) = plain[start..].find(')')
        {
            plain.replace_range(start..=start + end, "");
        }
    }
    plain
}

/// The first string literal of a title, or the whole title when it has none.
fn first_literal(value: &str) -> &str {
    value
        .split_once('"')
        .and_then(|(_, rest)| rest.split('"').next())
        .unwrap_or(value)
}

/// The text of the first literal that follows `before` in `text`.
fn literals_after<'a>(text: &'a str, before: &'a str) -> impl Iterator<Item = &'a str> {
    text.match_indices(before)
        .filter_map(move |(at, _)| text[at + before.len()..].split('"').next())
}

/// What is wrong with the menu items of `text`, and the list entries they used.
fn menu_faults(text: &str) -> (Vec<String>, HashSet<String>) {
    let source = SourceText::new("ui/app.slint", text).expect("a Slint file");
    let tree = SlintTree::new(&source);
    let mut faults = Vec::new();
    let mut used = HashSet::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        if block.kind != "MenuItem" {
            continue;
        }
        let title = tree
            .bindings(id)
            .into_iter()
            .find(|binding| binding.name == "title")
            .map_or_else(String::new, |binding| {
                plain_title(first_literal(&binding.value))
            });
        let run = literals_after(tree.text(id), "CommandModel.run(\"").next();
        if let Some(id_run) = run {
            match COMMANDS.iter().find(|command| command.id == id_run) {
                None => faults.push(format!("{title}: there is no command {id_run}")),
                Some(_) if TITLE_DIFFERS.iter().any(|(differs, _)| *differs == id_run) => {
                    used.insert(id_run.to_owned());
                }
                Some(command)
                    if !title_agrees(
                        &title,
                        in_menu(&tree, id, "Selected Design"),
                        command.title,
                    ) =>
                {
                    faults.push(format!("{title}: the command is called {}", command.title));
                }
                Some(_) => {}
            }
        } else {
                // The entries of the recent files have a path as their title.
                let name = if in_menu(&tree, id, "Open Recent") {
                    "Open Recent"
                } else {
                    title.as_str()
                };
                match MENU_WITHOUT_COMMAND
                    .iter()
                    .find(|entry| plain_title(entry) == name)
                {
                    Some(&entry) => {
                        used.insert(entry.to_owned());
                    }
                    None => faults.push(format!("{title}: a menu item without a command")),
                }
        }
    }
    (faults, used)
}

#[test]
fn every_menu_item_is_a_command_or_has_a_reason() {
    assert_eq!(MENU_WITHOUT_COMMAND, ["Open Recent", "Command Palette..."]);
    let (faults, used) = menu_faults(include_str!("../../../../../ui/app.slint"));
    assert!(faults.is_empty(), "{}", faults.join("\n"));
    for entry in TITLE_DIFFERS
        .iter()
        .map(|(id, _)| *id)
        .chain(MENU_WITHOUT_COMMAND.iter().copied())
    {
        assert!(used.contains(entry), "no menu item uses {entry}");
    }

    for source in sources("ui", "slint") {
        let text = source.code_and_strings();
        for before in [
            "CommandModel.can(\"",
            "CommandModel.why_not(\"",
            "CommandModel.run(\"",
        ] {
            for id in literals_after(&text, before) {
                assert!(
                    COMMANDS.iter().any(|command| command.id == id),
                    "{}: there is no command {id}",
                    source.path()
                );
            }
        }
    }

    let item = |body: &str| format!("component A {{ MenuItem {{ {body} }} }}");
    for (body, count) in [
        ("title: \"Save\"; activated => { CommandModel.run(\"file.nope\"); }", 1),
        ("title: \"Store\"; activated => { CommandModel.run(\"file.save\"); }", 1),
        ("title: \"Store\";", 1),
        (
            "title: MenuText.title(\"Save (Ctrl+S)\"); activated => { CommandModel.run(\"file.save\"); }",
            0,
        ),
        (
            "title: \"Save (Ctrl+S)\"; activated => { CommandModel.run(\"file.save\"); }",
            0,
        ),
    ] {
        assert_eq!(menu_faults(&item(body)).0.len(), count, "{body}");
    }

    let long = "Selected Library Design: Delete...";
    for (menu, in_submenu, command, agrees) in [
        ("Delete...", true, long, true),
        ("Delete...", false, long, false),
        ("Glossary", false, "Glossary", true),
        (
            "Copy Cutting Schedule",
            false,
            "Copy Cutting Instructions",
            false,
        ),
    ] {
        assert_eq!(title_agrees(menu, in_submenu, command), agrees, "{menu}");
    }
    assert!(
        TITLE_DIFFERS
            .iter()
            .all(|(id, _)| *id != "edit.edit_as_text")
    );
}
