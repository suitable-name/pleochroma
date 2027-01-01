use super::*;
use pleochroma_cut_test_support::{app_source, markdown::Page};
use pleochroma_rules::SlintTree;
use std::collections::BTreeSet;

/// The body of the key handler of the picture.
fn viewport_key_handler() -> String {
    let source = app_source::source("ui/components/solid_viewport.slint");
    let tree = SlintTree::new(&source);
    let scope = tree
        .blocks()
        .iter()
        .position(|block| block.name == "viewport-focus")
        .expect("the picture's key scope");
    let handler = tree
        .blocks()
        .iter()
        .position(|block| {
            block.parent == Some(scope) && block.handler && block.name == "key-pressed"
        })
        .expect("its key handler");
    tree.text(handler).to_owned()
}

/// Every `Key.` name and every one-letter string that `handler` compares a key with.
fn keys_read(handler: &str) -> Vec<String> {
    let named = handler.split("Key.").skip(1).map(|after| {
        after
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect::<String>()
    });
    let letters = ["event.text ==", "event.text.to-lowercase() =="]
        .into_iter()
        .flat_map(|comparison| handler.split(comparison).skip(1))
        .filter_map(|after| {
            let text = after.trim_start().strip_prefix('"')?.split('"').next()?;
            (text.chars().count() == 1).then(|| text.to_owned())
        });
    named.chain(letters).collect()
}

/// The name the table gives the key `token` of a Slint handler.
fn key_name(token: &str) -> &'static str {
    match token {
        "Escape" => "Esc",
        "Return" => "Enter",
        "RightArrow" => "Right",
        "LeftArrow" => "Left",
        "UpArrow" => "Up",
        "DownArrow" => "Down",
        "PageUp" => "Page Up",
        "PageDown" => "Page Down",
        "m" | "M" => "M",
        "f" | "F" => "F",
        "s" | "S" => "S",
        other => panic!("the picture reads a key with no name: {other}"),
    }
}

#[test]
fn the_picture_rows_name_every_key_its_handler_reads() {
    let handler = viewport_key_handler();
    let read: BTreeSet<&str> = keys_read(&handler)
        .iter()
        .map(|token| key_name(token))
        .collect();
    let expected = BTreeSet::from([
        "Down",
        "Enter",
        "Esc",
        "F",
        "Left",
        "M",
        "Page Down",
        "Page Up",
        "Right",
        "S",
        "Up",
    ]);
    assert_eq!(read, expected);

    let rows: Vec<&Shortcut> = SHORTCUTS
        .iter()
        .filter(|row| row.context == Context::Viewport)
        .collect();
    let words: BTreeSet<&str> = rows
        .iter()
        .flat_map(|row| row.keys.split(" / "))
        .flat_map(|part| part.split('+'))
        .flat_map(|part| part.split(" ("))
        .collect();
    for key in &read {
        assert!(words.contains(key), "no row of the picture names {key}");
    }

    let picking: String = handler
        .split("else if")
        .filter(|branch| branch.contains("root.pick_on"))
        .collect();
    for key in ["Key.RightArrow", "Key.LeftArrow", "Key.Return"] {
        assert!(picking.contains(key), "{key} belongs to pick mode");
    }
    for (keys, action) in [
        (
            "Right / Down / Left / Up (in pick mode)",
            "Step to the next or the previous corner ring",
        ),
        (
            "Enter (in pick mode)",
            "Cut the tier to the corner of the lit ring",
        ),
    ] {
        assert!(
            rows.iter()
                .any(|row| row.keys == keys && row.action == action),
            "{keys}"
        );
    }
}

#[test]
fn one_key_has_one_name() {
    for row in SHORTCUTS {
        assert!(
            !row.keys.contains("Escape") && !row.keys.contains("Return"),
            "{}",
            row.keys
        );
    }
    for (keys, context) in [
        ("Esc (list focused, nothing else open)", Context::TierList),
        ("Esc", Context::AngleField),
    ] {
        assert!(
            SHORTCUTS
                .iter()
                .any(|row| row.keys == keys && row.context == context),
            "{keys}"
        );
    }
}

#[test]
fn the_module_doc_names_every_handler() {
    let doc = include_str!("../shortcuts.rs")
        .lines()
        .take_while(|line| line.starts_with("//!"))
        .collect::<Vec<_>>()
        .join("\n");
    // (the name in the doc, the word the file's code has, the file)
    for (name, word, file) in [
        (
            "global_shortcuts",
            "ShortcutScope",
            "ui/components/app/shortcut_scope.slint",
        ),
        (
            "table_focus",
            "table_focus",
            "ui/components/editor_tier_table.slint",
        ),
        (
            "viewport_focus",
            "viewport_focus",
            "ui/components/solid_viewport.slint",
        ),
        (
            "TierAngleCell",
            "TierAngleCell",
            "ui/components/editor_tier_table/tier_angle_cell.slint",
        ),
        ("handle_key", "handle_key", "ui/models/cutting_mode.slint"),
    ] {
        assert!(doc.contains(name) && doc.contains(file), "{name} in {file}");
        assert!(
            app_source::source(file).code().contains(word),
            "{file} has no {word}"
        );
    }
    assert!(!doc.contains("ui/app.slint"));
}

/// The manual chapter with `\r\n` folded to `\n`. A CRLF checkout would otherwise miss every
/// `<!-- NAME:BEGIN -->\n` marker, so the blocks are compared without `\r`.
fn manual_text() -> String {
    include_str!("../../../../docs/manual/appendix-b-keyboard-shortcuts.md").replace("\r\n", "\n")
}

/// Extracts the text strictly between a `<!-- NAME:BEGIN -->` and
/// `<!-- NAME:END -->` marker pair, panicking with a clear message if
/// either marker (or their expected order) is missing -- a missing marker
/// means the manual's own generated block was edited by hand and needs
/// restoring, not that this test should silently pass.
fn generated_block(marker: &str) -> String {
    let begin = format!("<!-- {marker}:BEGIN -->\n");
    let end = format!("<!-- {marker}:END -->");
    let manual = manual_text();
    let start = manual
        .find(&begin)
        .unwrap_or_else(|| panic!("appendix B is missing the {marker}:BEGIN marker"))
        + begin.len();
    let stop = manual[start..]
        .find(&end)
        .unwrap_or_else(|| panic!("appendix B is missing the {marker}:END marker"));
    manual[start..start + stop].trim_end_matches('\n').to_owned()
}

/// The overlay and appendix B head each table with the same words.
#[test]
fn appendix_b_has_a_heading_for_every_group_of_the_overlay() {
    let pairs = [
        (Context::Global, "SHORTCUTS_GLOBAL"),
        (Context::TierList, "SHORTCUTS_TIER_LIST"),
        (Context::Viewport, "SHORTCUTS_VIEWPORT"),
        (Context::AngleField, "SHORTCUTS_ANGLE_FIELD"),
        (Context::CuttingMode, "SHORTCUTS_CUTTING_MODE"),
    ];
    assert_eq!(pairs.map(|(context, _)| context), Context::ALL);
    assert_eq!(
        pairs.map(|(context, _)| context.heading()),
        [
            "Global",
            "The Tier Table",
            "The Picture",
            "Angle Fields",
            "Cutting Mode"
        ]
    );
    let manual = manual_text();
    for (context, marker) in pairs {
        let begin = format!("<!-- {marker}:BEGIN -->");
        let (before, _) = manual
            .split_once(&begin)
            .unwrap_or_else(|| panic!("appendix B has no {begin}"));
        let heading = before.lines().rev().find(|line| line.starts_with("## "));
        let expected = format!("## {}", context.heading());
        assert_eq!(heading, Some(expected.as_str()), "{marker}");
    }
}

/// The palette is described as what it does: it lists the commands of the page on screen.
#[test]
fn the_palette_row_says_what_the_palette_searches() {
    let row = SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.keys == "Ctrl+K / Ctrl+Shift+P")
        .expect("the palette has a row");
    assert_eq!(
        row.action,
        "Open the command palette: type to search the commands of the page on screen, Enter \
         runs the highlighted one. Works even while a text field has focus."
    );
}

/// A trial can only be seen again in the Advanced interface, and the row says so.
#[test]
fn the_shortcut_and_the_manual_name_the_interface() {
    let row = SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.keys == "Ctrl+Shift+K")
        .expect("the trial key has a row");
    assert_eq!(
        row.action,
        "Keep the design as it is now as a trial (Advanced interface: History tab, Trials \
         view), to compare or restore later. Works even while a text field has focus."
    );
}

/// The whole point of this module: `docs/manual/appendix-b-keyboard-shortcuts.md`'s
/// generated blocks must be exactly [`render_markdown_section`]'s output
/// for their own context, so the manual and the in-app overlay cannot
/// silently drift apart. Run this after editing [`SHORTCUTS`] and paste
/// the new output back between the matching markers.
#[test]
fn appendix_b_generated_blocks_match_the_shortcut_table() {
    assert_eq!(
        generated_block("SHORTCUTS_GLOBAL"),
        render_markdown_section(Context::Global),
        "appendix B's global shortcuts block is out of date -- regenerate it from SHORTCUTS"
    );
    assert_eq!(
        generated_block("SHORTCUTS_TIER_LIST"),
        render_markdown_section(Context::TierList),
        "appendix B's tier-list shortcuts block is out of date -- regenerate it from SHORTCUTS"
    );
    assert_eq!(
        generated_block("SHORTCUTS_VIEWPORT"),
        render_markdown_section(Context::Viewport),
        "appendix B's Solid viewport shortcuts block is out of date -- regenerate it from SHORTCUTS"
    );
    assert_eq!(
        generated_block("SHORTCUTS_ANGLE_FIELD"),
        render_markdown_section(Context::AngleField),
        "appendix B's angle-field shortcuts block is out of date -- regenerate it from SHORTCUTS"
    );
    assert_eq!(
        generated_block("SHORTCUTS_CUTTING_MODE"),
        render_markdown_section(Context::CuttingMode),
        "appendix B's cutting-mode shortcuts block is out of date -- regenerate it from SHORTCUTS"
    );
}

/// The row and the sentence of appendix B say what the tier filter's key does from another place.
#[test]
fn the_shortcut_row_says_where_the_filter_key_works() {
    let row = SHORTCUTS
        .iter()
        .find(|shortcut| shortcut.keys == "Ctrl+Shift+F")
        .expect("the tier filter has a row");
    assert!(
        row.action
            .contains("From Cutting Instructions or Files & Downloads, go to Design first."),
        "{}",
        row.action
    );
    assert!(!row.action.contains("tier list"), "{}", row.action);

    let section = Page::topic("appendix-b-keyboard-shortcuts#ctrlalt1--2--3--the-side-panel");
    assert!(
        section.contains(
            "puts the cursor in the tier table's filter box (Advanced interface), from any \
             place too."
        ),
        "{section}"
    );
}

/// The guide card's key is in the global table, so the overlay and appendix B list it.
#[test]
fn the_guides_key_is_in_the_table_and_the_manual() {
    let row = SHORTCUTS
        .iter()
        .find(|row| row.keys == "F6" && row.context == Context::Global)
        .expect("a row for F6");
    assert_eq!(
        row.action,
        "Move between a dialog and the guide card, while a lesson is open"
    );
    let line = format!("| {} | {} |", row.keys, row.action);
    assert!(
        generated_block("SHORTCUTS_GLOBAL").lines().any(|found| found == line),
        "{line}"
    );
}

/// Every context has rows, so no overlay heading or manual block is empty.
#[test]
fn every_context_lists_at_least_one_shortcut() {
    for context in Context::ALL {
        assert!(
            SHORTCUTS.iter().any(|row| row.context == context),
            "{context:?} has no shortcuts"
        );
        assert_ne!(context.heading(), "");
    }
}

/// The key combinations a table row stands for: `"Up / Down"` is two, and a
/// parenthesised alternative such as `"Ctrl+Y (or Ctrl+Shift+Z)"` or a spelled-out
/// name such as `"Ctrl+, (Ctrl+Comma)"` is dropped.
fn key_combinations(keys: &str) -> Vec<String> {
    let mut plain = String::new();
    let mut depth = 0_u32;
    for c in keys.chars() {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            _ if depth == 0 => plain.push(c),
            _ => {}
        }
    }
    plain
        .split('/')
        .map(|part| part.trim().to_owned())
        .collect()
}

#[test]
fn key_combinations_split_on_slashes_and_ignore_parentheses() {
    assert_eq!(key_combinations("Up / Down"), ["Up", "Down"]);
    assert_eq!(key_combinations("Ctrl+Y (or Ctrl+Shift+Z)"), ["Ctrl+Y"]);
    assert_eq!(key_combinations("Ctrl+, (Ctrl+Comma)"), ["Ctrl+,"]);
    assert_eq!(
        key_combinations("1 / 2 / 3 / 4 / 5"),
        ["1", "2", "3", "4", "5"]
    );
    assert_eq!(key_combinations("?"), ["?"]);
}

/// Chapter 2 of the manual gives each place its key of this table.
#[test]
fn the_manual_gives_each_place_its_key_of_the_shortcut_table() {
    let row = SHORTCUTS
        .iter()
        .find(|row| row.action.starts_with("Switch to Design"))
        .expect("the row of the places");
    let keys = key_combinations(row.keys);
    assert_eq!(keys.len(), 3, "{keys:?}");
    let chapter = crate::gui::help::manual::chapters()
        .iter()
        .find(|chapter| chapter.stem == "02-catalogue-and-viewing")
        .expect("chapter 2");
    let text = chapter
        .texts
        .iter()
        .map(|section| section.plain.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    for (place, key) in ["Design", "Cutting Instructions", "Files & Downloads"]
        .into_iter()
        .zip(&keys)
    {
        let named = format!("{place} ({key})");
        assert!(text.contains(&named), "{named}");
    }
    assert!(!text.contains("press 2"));
}

/// The command palette shows each command's key combination beside it. Each one must
/// be a real row of this table, so the palette cannot advertise a shortcut that does
/// not exist (or that was renamed here).
#[test]
fn every_shortcut_shown_in_the_command_palette_is_in_the_shortcut_table() {
    let known: Vec<String> = SHORTCUTS
        .iter()
        .flat_map(|row| key_combinations(row.keys))
        .collect();
    let mut shown = 0;
    for command in crate::gui::commands::COMMANDS {
        if let Some(shortcut) = command.shortcut {
            shown += 1;
            assert!(
                known.iter().any(|keys| keys == shortcut),
                "command {} shows {shortcut:?}, which is not a row of SHORTCUTS",
                command.id
            );
        }
    }
    assert!(shown >= 15, "only {shown} palette commands show a shortcut");
}

/// Every shortcut needs a non-empty key label and action text, and no two
/// rows in the same context should share a key combination (the overlay
/// and the manual would both show two conflicting rows for the same key).
#[test]
fn every_shortcut_is_well_formed_and_unique_within_its_context() {
    // `SHORTCUTS` is a non-empty const, so an emptiness check would be trivially true
    // (clippy::const_is_empty). The per-row checks below do the work.
    for row in SHORTCUTS {
        assert_ne!(row.keys, "");
        assert_ne!(row.action, "");
    }
    for (i, a) in SHORTCUTS.iter().enumerate() {
        for b in &SHORTCUTS[i + 1..] {
            if a.context == b.context {
                assert_ne!(
                    a.keys, b.keys,
                    "duplicate key binding {:?} in context {:?}",
                    a.keys, a.context
                );
            }
        }
    }
}
