//! Sentences of chapters 6 to 8, each compared with the code it describes.

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{
    app_source::{source, sources},
    markdown::{Page, section_lines},
};
use pleochroma_editor::{
    deep_solve::format_verification_targets,
    loading::{NewDesignField, new_design_field_problem},
    material_lookup::EditorMaterialLookup,
    material_reference::{
        DetailContext, material_detail,
        text::{DISPERSION_TOGGLE_TOOLTIP, SEARCH_PLACEHOLDER},
    },
    templates::MAX_NEW_GIRDLE_WIDTH_MM,
};
use pleochroma_rules::{Fact, Rel, SlintTree, SourceText, check_facts, values_after};

#[test]
fn the_chapter_says_how_custom_ri_works() {
    let section = Page::topic("06-materials-and-refractive-index#ri-override-vs-material");
    for sentence in [
        "in one undo step",
        "in both interfaces",
        "As long as nothing is typed, Escape, or picking a material, keeps the design as it was.",
    ] {
        assert!(section.contains(sentence), "{sentence}");
    }
    assert!(!section.contains("clears the name so a typed RI override"));
}

#[test]
fn the_manual_explains_the_two_critical_angles() {
    let section = Page::topic("06-materials-and-refractive-index#ri-override-vs-material");
    assert!(section.contains("arcsin(1 / effective RI)"));
    assert!(section.contains(
        "The Material Reference gives the critical angle at the lowest index of a doubly refractive gem, which can be a little larger; it names the index it used."
    ));

    let critical = |name: &str| {
        material_detail(
            name,
            &EditorMaterialLookup::new(&[]),
            &DetailContext::default(),
        )
        .unwrap_or_else(|_| panic!("no details for {name}"))
        .optics
        .rows
        .into_iter()
        .find(|row| row.label == "Critical angle")
        .unwrap_or_else(|| panic!("no critical angle for {name}"))
        .value
    };
    let tourmaline = critical("Tourmaline");
    assert!(tourmaline.ends_with("the lowest index)"), "{tourmaline}");
    assert_eq!(critical("Diamond"), "24.4\u{b0}");
}

#[test]
fn the_manual_states_the_girdle_width_limit() {
    let section = Page::topic("07-new-design-worked-example#starting-from-a-shape-instead");
    check_facts(&[Fact {
        row: "the widest girdle New Design accepts",
        file: "docs/manual/07-new-design-worked-example.md",
        stated: values_after(&section, "at most "),
        rel: Rel::AllIn,
        code: vec![format!("{MAX_NEW_GIRDLE_WIDTH_MM}")],
    }]);
    assert!(section.contains("a number or a small calculation above 0"));
    assert!(section.contains("a line under the box says why"));
}

#[test]
fn the_manual_says_a_size_can_be_a_calculation() {
    let section = Page::topic("07-new-design-worked-example#step-1-the-new-design-dialog");
    assert!(section.contains("A field also takes a small calculation such as `3/2`."));
    assert_eq!(
        new_design_field_problem(NewDesignField::HalfWidth, "3/2"),
        None
    );
}

#[test]
fn the_manual_quotes_a_line_the_log_really_prints() {
    let targets = ExternalProportions {
        vol_w3: Some(0.6013),
        ..ExternalProportions::default()
    };
    let line = format_verification_targets(&targets, None);
    let quoted = "Vol/W\u{b3} 0.6013";
    assert!(line.contains(quoted), "{line}");
    let chapter = Page::topic("08-deep-solve-optimize-adopt");
    assert!(chapter.contains(&format!("\"{quoted}\"")));
    assert!(!chapter.contains(concat!("Vol/W", "3")));
}

#[test]
fn the_manual_says_that_a_cancelled_run_brings_the_result_back() {
    let section = Page::topic("08-deep-solve-optimize-adopt#deep-solve");
    assert!(section.contains("its verdict and its table come back, and its **Pin** buttons work."));
    assert!(!section.contains("nothing is shown and nothing is kept"));
}

#[test]
fn the_manual_says_what_the_estimate_counts() {
    let section = Page::topic("08-deep-solve-optimize-adopt#run");
    assert!(section.contains(
        "It counts the tiers this run may move, so it changes with **Only Selected Tiers** and the selection."
    ));
}

/// The components the tab mounts in place of a block of its own, each with its file.
const OPTIMIZE_PARTS: [(&str, &str); 4] = [
    ("OptimizeObjective", "objective"),
    ("OptimizeRanges", "ranges"),
    ("OptimizeRunCard", "run_card"),
    ("OptimizeResults", "results"),
];

/// The section headings of the file at `path` in screen order; a mounted part stands for its own.
fn headings_in_screen_order(path: &str) -> Vec<String> {
    let file = pleochroma_cut_test_support::app_source::source(path);
    let tree = SlintTree::new(&file);
    let mut found = Vec::new();
    for (id, block) in tree.blocks().iter().enumerate() {
        if block.kind == "KitSection" {
            found.extend(
                tree.bindings(id)
                    .into_iter()
                    .filter(|binding| binding.name == "label")
                    .map(|binding| binding.value.trim_matches('"').to_owned()),
            );
        } else if let Some((_, part)) = OPTIMIZE_PARTS
            .iter()
            .find(|(component, _)| *component == block.kind)
        {
            found.extend(headings_in_screen_order(&format!(
                "ui/components/editor_inspector/optimize_tab/{part}.slint"
            )));
        }
    }
    found
}

/// The chapter prints a heading in bold only when the tab draws it.
#[test]
fn every_block_of_the_optimize_tab_has_a_drawn_heading() {
    let headings = headings_in_screen_order("ui/components/editor_inspector/optimize_tab.slint");
    assert_eq!(
        headings,
        ["AIM FOR", "WHAT MAY CHANGE", "ANGLE RANGES", "RESULTS"]
    );

    let chapter = Page::topic("08-deep-solve-optimize-adopt");
    for heading in ["**AIM FOR**", "**ANGLE RANGES**", "**RESULTS**"] {
        assert!(chapter.contains(heading), "{heading}");
    }
}

#[test]
fn the_manual_says_that_several_rows_can_be_pinned() {
    let section = Page::topic("08-deep-solve-optimize-adopt#pin-to-verified-mast");
    assert!(section.contains("You can pin several rows of one run, one after another."));
}

#[test]
fn an_adopt_solves_in_the_background() {
    let page = Page::open("docs/manual/08-deep-solve-optimize-adopt.md");
    let chapter = page.flat();
    assert!(chapter.contains("actions starts a solve right away, in the background."));
    assert!(!chapter.contains("too large to solve at once"));
}

#[test]
fn the_manual_quotes_both_waiting_previews() {
    let section = Page::topic("06-materials-and-refractive-index#the-ri-range-field");
    assert!(section.contains(
        "While the range is traced, the field's preview reads \"Pleochroma estimate (computing...)\""
    ));
    assert!(section.contains(
        "While the design is not solved, the preview reads \"Pleochroma estimate (shown once the design is solved)\"."
    ));
    assert!(!section.contains("Until the range is computed"));
    let texts: Vec<String> = source("src/gui/editor/ri_range/field.rs")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .collect();
    for text in [
        "Pleochroma estimate (shown once the design is solved)",
        "Pleochroma estimate (computing...)",
    ] {
        assert!(texts.iter().any(|literal| literal == text), "{text}");
    }
}

#[test]
fn the_manual_quotes_the_message_of_a_duplicate() {
    let chapter = Page::topic("06-materials-and-refractive-index");
    let paragraph = chapter
        .split_once("**Duplicate as Custom...** starts a new custom material from this one")
        .and_then(|(_, rest)| rest.split_once("**Preview As** (primary)"))
        .map(|(paragraph, _)| paragraph)
        .expect("the paragraph of Duplicate as Custom...");
    let message = source("src/gui/material_reference/actions.rs")
        .literals()
        .into_iter()
        .map(|literal| literal.text)
        .find(|text| text.starts_with("Started from {name}: index"))
        .expect("the message of a copy from a built-in");
    let (before, after) = message.split_once("{name}").expect("the gem's name");
    let quoted = format!("\"{before}*Name*{after}\"");
    assert!(paragraph.contains(&quoted), "{quoted}");
    assert!(paragraph.contains("with that template loaded and the gem's specific gravity filled in"));
}

#[test]
fn the_manual_quotes_the_search_field() {
    let chapter = Page::topic("06-materials-and-refractive-index");
    for text in [SEARCH_PLACEHOLDER, DISPERSION_TOGGLE_TOOLTIP] {
        assert!(chapter.contains(text), "{text}");
    }
}

#[test]
fn the_manual_names_the_keys_of_the_details_page() {
    let chapter = Page::topic("06-materials-and-refractive-index");
    assert!(chapter.contains(
        "On the details page Up, Down, Page Up, Page Down, Home and End scroll the cards."
    ));
    let page = source("ui/components/material_reference/detail_page.slint").code();
    assert!(page.contains("ScrollKeys.moves("));
    assert!(page.contains("ScrollKeys.target("));
    assert!(!page.contains("Key.PageDown"));
    let rule = source("ui/components/scroll_keys.slint").code();
    for key in [
        "Key.UpArrow",
        "Key.DownArrow",
        "Key.PageUp",
        "Key.PageDown",
        "Key.Home",
        "Key.End",
    ] {
        assert!(rule.contains(key), "{key}");
    }
}

/// The component names of the elements in each column of the layout under `if condition`, in
/// order. A layout without column layouts inside is one column.
fn cards_of(tree: &SlintTree, condition: &str) -> Vec<Vec<String>> {
    let blocks = tree.blocks();
    let children = |parent: usize| {
        (0..blocks.len())
            .filter(move |&id| blocks[id].parent == Some(parent) && !blocks[id].kind.is_empty())
    };
    let layout = (0..blocks.len())
        .find(|&id| tree.condition(id).as_deref() == Some(condition))
        .unwrap_or_else(|| panic!("no element under {condition}"));
    let mut columns: Vec<usize> = children(layout)
        .filter(|&id| blocks[id].kind == "VerticalLayout")
        .collect();
    if columns.is_empty() {
        columns.push(layout);
    }
    columns
        .into_iter()
        .map(|column| children(column).map(|id| blocks[id].kind.clone()).collect())
        .collect()
}

/// The first way in which the manual's cards differ from the page's, `None` when the names and
/// their order are the same.
fn card_mismatch(page: &[String], manual: &[String]) -> Option<String> {
    if let Some(card) = page.iter().find(|card| !manual.contains(card)) {
        return Some(format!("{card} is missing in the manual"));
    }
    if let Some(card) = manual.iter().find(|card| !page.contains(card)) {
        return Some(format!("{card} is missing on the page"));
    }
    if page.len() != manual.len() {
        return Some(format!(
            "{} cards are on the page and {} in the manual",
            page.len(),
            manual.len()
        ));
    }
    page.iter()
        .zip(manual)
        .enumerate()
        .find(|(_, (card, other))| card != other)
        .map(|(at, (card, _))| {
            let there = manual.iter().position(|other| other == card).unwrap_or(at);
            format!(
                "{card} stands at place {} on the page and {} in the manual",
                at + 1,
                there + 1
            )
        })
}

/// The titles of the card components, by component name, from the files of the page.
fn card_titles(cards: &[String]) -> Vec<String> {
    let files = sources("ui/components/material_reference", "slint");
    cards
        .iter()
        .map(|card| {
            files
                .iter()
                .find_map(|file| {
                    let tree = SlintTree::new(file);
                    let id = tree
                        .blocks()
                        .iter()
                        .position(|block| block.component.as_deref() == Some(card.as_str()))?;
                    tree.bindings(id)
                        .into_iter()
                        .find(|binding| binding.name == "title")
                        .map(|binding| binding.value.trim_matches('"').to_owned())
                })
                .unwrap_or_else(|| panic!("{card} has no title"))
        })
        .collect()
}

#[test]
fn the_manual_lists_the_cards_of_the_details_page() {
    const LEAD: &str = "Below, the page has cards in this order: ";
    let tree = SlintTree::new(&source("ui/components/material_reference/detail_page.slint"));
    let single = cards_of(&tree, "!root.two_columns");
    let double = cards_of(&tree, "root.two_columns");
    assert_eq!(single.len(), 1);
    assert_eq!(double.len(), 2);
    let titles = card_titles(&single[0]);
    assert_eq!(
        titles,
        [
            "DURABILITY AND CUTTING",
            "OPTICS",
            "REFRACTIVE INDEX",
            "DESIGNS THAT WORK HERE",
            "ABSORPTION SPECTRUM",
            "COLOR BY DIRECTION AND LIGHT",
            "COLOR VARIANTS",
            "EFFECTS",
            "SOURCES",
        ]
    );
    assert_eq!(card_titles(&double.concat()), titles);

    let chapter = manual::CHAPTERS
        .iter()
        .find(|chapter| chapter.stem == "06-materials-and-refractive-index")
        .expect("chapter 6");
    let lines = section_lines(chapter.source, "The Material Reference Window");
    let at = lines
        .iter()
        .position(|line| line.starts_with(LEAD))
        .expect("the sentence with the order");
    let (sentence, rest) = lines[at][LEAD.len()..]
        .split_once(". ")
        .expect("the sentence ends");

    let lead_ins: Vec<String> = lines[at + 1..]
        .iter()
        .skip_while(|line| line.trim().is_empty())
        .take_while(|line| line.starts_with("- "))
        .map(|line| {
            let (name, _) = line
                .strip_prefix("- **")
                .and_then(|item| item.split_once(".**"))
                .unwrap_or_else(|| panic!("no lead-in: {line}"));
            name.to_owned()
        })
        .collect();
    assert_eq!(card_mismatch(&titles, &lead_ins), None);

    // "and" stands inside two card names, so only the last entry is split at it.
    let mut named: Vec<String> = sentence.split(", ").map(str::to_uppercase).collect();
    let last = named.pop().expect("an entry");
    let (before, after) = last.rsplit_once(" AND ").expect("the last two cards");
    named.extend([before.to_owned(), after.to_owned()]);
    assert_eq!(card_mismatch(&titles, &named), None);

    let word = ["no", "one", "two", "three", "four", "five", "six"][double[0].len()];
    let left = format!("the first {word} on the left");
    assert_eq!(word, "four");
    assert!(rest.contains(&left), "{left}");
}

#[test]
fn a_missing_or_moved_card_is_noticed() {
    let text = "export component P inherits Rectangle {\n    \
                if !root.two_columns: VerticalLayout { A { } B { } C { } }\n}\n";
    let page = SourceText::new("sample.slint", text).expect("a Slint sample");
    let cards = cards_of(&SlintTree::new(&page), "!root.two_columns").concat();
    assert_eq!(cards, ["A", "B", "C"]);

    let manual = |names: &[&str]| -> Vec<String> {
        names.iter().map(|&name| name.to_owned()).collect()
    };
    assert_eq!(
        card_mismatch(&cards, &manual(&["A", "C"])).as_deref(),
        Some("B is missing in the manual")
    );
    assert_eq!(
        card_mismatch(&cards, &manual(&["B", "A", "C"])).as_deref(),
        Some("A stands at place 1 on the page and 2 in the manual")
    );
    assert_eq!(card_mismatch(&cards, &manual(&["A", "B", "C"])), None);
}

#[test]
fn the_manual_says_whose_designs_the_reference_lists() {
    let section = Page::topic("06-materials-and-refractive-index#designs-that-work-here");
    assert!(section.contains(
        "The list always shows designs of your local library. While you browse a remote library its rows are dimmed; switch back to the local library to open one."
    ));
}

#[test]
fn the_manual_quotes_the_hint_of_pin() {
    let hint = "Pin this tier to the value Deep Solve verified, as an exact scale value.";
    let popup = source("ui/components/editor_log_popup.slint");
    assert!(popup.code_and_strings().contains(hint));
    let section = Page::topic("08-deep-solve-optimize-adopt#pin-to-verified-mast");
    assert!(section.contains(hint));
    assert!(section.contains("A target or a picked corner of the tier goes with the same step"));
}
