//! The rows of the menu bar's menus that a route chooses from, and how often Down is pressed.
//!
//! The tables copy `ui/app.slint`; the tests below compare them with the file.

/// The rows of the Help menu, in the order of `app.slint`.
pub const HELP_MENU: &[&str] = &[
    "User Manual",
    "Help for This Screen (F1)",
    "Glossary",
    "Material Reference...",
    "Keyboard Shortcuts",
    "Guide: New Design Walkthrough",
    "Tutorials...",
];

/// The rows of the Library menu, in the order of `app.slint`; the Simple interface leaves out
/// the whole-library batches.
pub const LIBRARY_MENU: &[&str] = &[
    "Regenerate Preview Images...",
    "Regenerate Tilt Curves...",
    "Compute RI Ranges...",
    "Regenerate Both...",
    "Plan Rough...",
    "Reload Library",
    "Selected Design",
    "Show the Running Library Batch",
];

/// How often Down is pressed in the open menu `menu` ("Help" or "Library") to rest on `item`;
/// `shown` says whether the popup shows a row.
///
/// Down stops on every shown row, enabled or not, and starts from no highlight at all. A row the
/// Simple interface leaves out is not shown and not counted.
///
/// # Errors
///
/// The menu is not known, has no such row, or does not show it.
pub fn downs_to(
    menu: &str,
    item: &str,
    shown: &mut dyn FnMut(&str) -> bool,
) -> Result<usize, String> {
    let rows = match menu {
        "Help" => HELP_MENU,
        "Library" => LIBRARY_MENU,
        other => return Err(format!("no menu route for {other} > {item}")),
    };
    let at = rows
        .iter()
        .position(|row| *row == item)
        .ok_or_else(|| format!("{menu} has no row {item:?}"))?;
    if !shown(item) {
        return Err(format!("the {menu} menu does not show {item:?}"));
    }
    Ok(1 + rows[..at].iter().filter(|row| shown(row)).count())
}

#[cfg(test)]
mod tests {
    use pleochroma_rules::{SlintTree, SourceText};

    use super::{HELP_MENU, LIBRARY_MENU, downs_to};

    /// The titles of the rows of the menu `menu`, in file order; a separator is no row.
    fn rows(tree: &SlintTree, menu: &str) -> Vec<String> {
        let title = |id: usize| {
            tree.bindings(id)
                .into_iter()
                .find(|binding| binding.name == "title")
                .map(|binding| binding.value.trim_matches('"').to_owned())
        };
        let blocks = tree.blocks();
        let Some(found) = (0..blocks.len())
            .find(|&id| blocks[id].kind == "Menu" && title(id).as_deref() == Some(menu))
        else {
            return Vec::new();
        };
        (0..blocks.len())
            .filter(|&id| {
                blocks[id].parent == Some(found)
                    && matches!(blocks[id].kind.as_str(), "MenuItem" | "Menu")
            })
            .filter_map(title)
            .collect()
    }

    #[test]
    fn the_menu_tables_are_the_menus_of_the_window() {
        let window = SourceText::new("ui/app.slint", include_str!("../../ui/app.slint"))
            .expect("a Slint file");
        let tree = SlintTree::new(&window);
        assert_eq!(rows(&tree, "Help"), HELP_MENU);
        assert_eq!(rows(&tree, "Library"), LIBRARY_MENU);

        let sample = SourceText::new(
            "ui/sample.slint",
            r#"component Sample {
                Menu {
                    title: "Help";
                    MenuItem { title: "A"; }
                    if x: MenuItem { title: "B"; }
                    MenuSeparator {}
                    Menu { title: "C"; MenuItem { title: "D"; } }
                }
            }"#,
        )
        .expect("a Slint sample");
        assert_eq!(rows(&SlintTree::new(&sample), "Help"), ["A", "B", "C"]);
    }

    #[test]
    fn down_counts_every_shown_row() {
        let downs = |menu: &str, item: &str| downs_to(menu, item, &mut |_| true);
        assert_eq!(downs("Library", "Plan Rough..."), Ok(5));
        let mut simple = |row: &str| matches!(row, "Plan Rough..." | "Selected Design");
        assert_eq!(downs_to("Library", "Plan Rough...", &mut simple), Ok(1));
        assert_eq!(downs("Library", "Regenerate Preview Images..."), Ok(1));
        assert_eq!(downs("Help", "Glossary"), Ok(3));
        assert_eq!(
            downs_to("Library", "Plan Rough...", &mut |_| false),
            Err("the Library menu does not show \"Plan Rough...\"".to_owned())
        );
        assert_eq!(
            downs("Library", "Glossary"),
            Err("Library has no row \"Glossary\"".to_owned())
        );
        assert_eq!(
            downs("Edit", "Undo"),
            Err("no menu route for Edit > Undo".to_owned())
        );
    }
}
