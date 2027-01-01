//! Chapter 20: the facts of the step card, the counted lists and the ways into Cutting Mode.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_editor::help::markdown::BlockKind;
use pleochroma_rules::{SlintTree, flat};

use super::literals_of;

/// The labels of the facts on the step card of Cutting Mode, in the order of the file.
fn step_card_facts() -> Vec<String> {
    let tree = SlintTree::new(&source(
        "ui/components/cutting_mode/cutting_mode_screen.slint",
    ));
    let panel = (0..tree.blocks().len())
        .find(|&id| tree.blocks()[id].component.as_deref() == Some("CmStepPanel"))
        .expect("the step panel");
    tree.descendants(panel)
        .into_iter()
        .filter(|&id| tree.blocks()[id].kind == "CmFact")
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name == "label")
        .flat_map(|binding| literals_of(&binding.value))
        .collect()
}

/// Fails when the chapter names a fact the step card does not draw, or leaves one out, or gives
/// them in another order.
#[test]
fn the_cutting_mode_chapter_names_the_facts_of_the_step_card() {
    let labels = step_card_facts();
    let section = Page::topic("20-cutting-mode#reading-a-step");

    assert_eq!(
        labels,
        [
            "Cut To",
            "Depth",
            "Mast",
            "Tool",
            "Cheater",
            "Your Note",
            "Orientation",
        ]
    );
    let places: Vec<usize> = labels
        .iter()
        .map(|label| {
            section
                .find(&format!("**{label}**"))
                .unwrap_or_else(|| panic!("the chapter does not name {label}"))
        })
        .collect();
    assert!(places.is_sorted(), "{labels:?} at {places:?}");

    for said in [
        "stacked in one column that scrolls: the step, the stone and the index wheel.",
        "a line headed **Next** shows",
    ] {
        assert!(section.contains(said), "{said}");
    }
    for old in [
        "**Instruction**",
        "**schedule**",
        "**Next preview**",
        "**Your note**",
        "The facts are set in two columns",
    ] {
        assert!(!section.contains(old), "{old}");
    }
    assert!(!Page::topic("20-cutting-mode#when-the-design-changes").contains("schedule"));
}

/// A paragraph that announces a counted list: the count it says and the points that follow.
#[derive(Debug)]
struct CountedList {
    said: usize,
    points: Vec<String>,
}

/// The counted lists of the chapter `stem`: a paragraph that ends with ":" and says a number of
/// ways or effects, with the list items directly after it.
fn counted_lists(stem: &str) -> Vec<CountedList> {
    const NUMBERS: [(&str, usize); 5] = [
        ("two", 2),
        ("three", 3),
        ("four", 4),
        ("five", 5),
        ("six", 6),
    ];
    let chapter = manual::chapters()
        .iter()
        .find(|chapter| chapter.stem == stem)
        .expect("a chapter of the manual");
    let blocks = &chapter.parsed.blocks;
    let mut lists = Vec::new();
    for (at, paragraph) in blocks.iter().enumerate() {
        if paragraph.kind != BlockKind::Paragraph || !paragraph.text.ends_with(':') {
            continue;
        }
        let text = flat(&paragraph.text);
        let words: Vec<&str> = text
            .split(|ch: char| !ch.is_alphanumeric())
            .filter(|word| !word.is_empty())
            .collect();
        let said = words.windows(2).find_map(|pair| {
            NUMBERS
                .iter()
                .find(|(word, _)| *word == pair[0] && ["ways", "effects"].contains(&pair[1]))
                .map(|&(_, count)| count)
        });
        if let Some(said) = said {
            let points = blocks[at + 1..]
                .iter()
                .take_while(|block| block.kind == BlockKind::ListItem)
                .map(|block| flat(&block.text))
                .collect();
            lists.push(CountedList { said, points });
        }
    }
    lists
}

/// Fails when a number word before a list is not the number of its points.
#[test]
fn chapter_twenty_counts_its_lists_right() {
    let lists = counted_lists("20-cutting-mode");

    let said: Vec<usize> = lists.iter().map(|list| list.said).collect();
    assert_eq!(said, [4, 2]);
    for list in &lists {
        assert_eq!(list.points.len(), list.said, "{:?}", list.points);
    }
    for (point, name) in lists[0].points.iter().zip([
        "**Cut Mode**",
        "**Edit > Cutting Mode...**",
        "**Start Cut Mode**",
        "**Cutting Mode...**",
    ]) {
        assert!(point.contains(name), "{name}: {point}");
    }
}

/// Fails when the button of the Cutting Instructions place is gone or no longer works for a
/// library design, or the chapter says it does not.
#[test]
fn the_ways_into_cutting_mode_are_drawn_and_say_when_they_are_dim() {
    let table = source("ui/components/cutting_table.slint");
    assert!(
        table
            .literals()
            .iter()
            .any(|literal| literal.text == "Start Cut Mode")
    );
    let tree = SlintTree::new(&table);
    let can_cut = (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].component.as_deref() == Some("CuttingTableView"))
        .flat_map(|id| tree.bindings(id))
        .find(|binding| binding.name.replace('_', "-") == "can-cut")
        .expect("the binding can_cut");
    assert!(
        can_cut.value.replace('_', "-").contains("library-shown"),
        "{}",
        can_cut.value
    );

    let section = Page::topic("20-cutting-mode#opening-cutting-mode");
    assert!(section.contains(
        "Only **Start Cut Mode** also works without an open design, when its list shows a \
         library design."
    ));
    assert!(!section.contains("opens the screen with the same reason"));
}
