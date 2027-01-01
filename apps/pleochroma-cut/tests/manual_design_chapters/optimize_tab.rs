//! What chapter 8 says about the Optimize tab: when its buttons are off, its views, its result
//! cards and its words.

use std::collections::BTreeSet;

use pleochroma::geometry::stone_metrics::ExternalProportions;
use pleochroma_cut_core::OptimizeOptions;
use pleochroma_cut_test_support::{
    app_source::{parts_text, source},
    markdown::Page,
};
use pleochroma_editor::{
    deep_solve::availability,
    optimize_view::{optimize_availability, selected_scope},
};

use super::{IMPROVING, block_texts, pinned_design};

const TAB: &str = "ui/components/editor_inspector/optimize_tab.slint";

/// The button is off with an empty selection, and the chapter quotes its reason.
#[test]
fn an_empty_selection_switches_optimize_off_as_the_manual_says() {
    let options = OptimizeOptions {
        only_tiers: selected_scope(true, &BTreeSet::new()),
        ..OptimizeOptions::default()
    };
    let (available, hint) = optimize_availability(&pinned_design(), 800, &options);
    assert!(!available);
    assert_eq!(
        hint,
        "Only Selected Tiers is ticked and no tier is selected. Select tiers in the tier table, or untick it."
    );
    let section = Page::topic(&format!("{IMPROVING}#what-may-change"));
    assert!(section.contains(&format!("\"{hint}\"")), "{section}");
    assert!(section.contains("the **Optimize** button is off"), "{section}");
    assert!(!section.contains("nothing selected, Optimize moves every tier"));
}

/// With nothing free to move both buttons are off, and the chapter says so of both.
#[test]
fn deep_solve_and_optimize_are_both_off_without_work() {
    let design = pinned_design();
    let printed = ExternalProportions {
        lw: Some(1.0),
        ..ExternalProportions::default()
    };
    let (deep, why) = availability(&design, Some(&printed));
    let (search, _) = optimize_availability(&design, 800, &OptimizeOptions::default());
    assert!(!deep);
    assert!(!search);
    assert_eq!(
        why,
        "Every tier is pinned. Use Adopt on an imported meet before Deep Solve has anything to repair."
    );
    let chapter = Page::topic(IMPROVING);
    assert!(chapter.contains(
        "Like **Deep Solve** (Advanced interface), the **Optimize** button is off while there is nothing it could do"
    ));
    assert!(!chapter.contains("stays clickable"));
    assert!(!chapter.contains("Unlike Deep Solve"));
}

/// The Tune section names the views of the tab in their order.
#[test]
fn the_tune_section_names_every_view_of_the_optimize_tab() {
    let segments = block_texts(TAB, &["KitSegment"], "text");
    let section = Page::topic(&format!("{IMPROVING}#tune-improving-a-design-by-hand"));
    assert_eq!(segments, ["Search", "Tune", "Paths"]);
    assert!(section.contains(&format!(
        "**{}**, **{}** and **{}**",
        segments[0], segments[1], segments[2]
    )));
    let buttons = block_texts(TAB, &["KitButton"], "text");
    assert!(
        buttons.iter().any(|text| text == "Explore Paths..."),
        "{buttons:?}"
    );
    assert!(section.contains("with the button **Explore Paths...** under **Optimize**"));
    assert!(!section.contains("two pills"));
    assert!(!section.contains("**Advanced only.**"));
}

/// The time estimate stands under the button, and the chapter says so both times.
#[test]
fn the_estimate_is_placed_under_the_optimize_button() {
    let tab = parts_text(TAB);
    let button = tab.find("optimize_button := R3Wide").expect("the button");
    let estimate = tab
        .find("text: OptimizeModel.estimate_text")
        .expect("the estimate");
    assert!(button < estimate);
    let run = Page::topic(&format!("{IMPROVING}#run"));
    assert!(
        run.contains("A line under the **Optimize** button gives the estimated time."),
        "{run}"
    );
    let speed = Page::topic(&format!("{IMPROVING}#how-fast-is-it"));
    assert!(
        speed.contains(
            "The estimate under **Optimize** allows one full-fidelity score for the baseline \
             and one per requested candidate."
        ),
        "{speed}"
    );
}

/// The figures of a result card are listed from left to right as the card draws them.
#[test]
fn the_result_cards_are_described_in_screen_order() {
    let card = source("ui/components/editor_inspector/candidate_row.slint").code_and_strings();
    let section = Page::topic(&format!("{IMPROVING}#reading-the-candidates"));
    let mut drawn = Vec::new();
    let mut written = Vec::new();
    for figure in ["Score", "Bril.", "Wind.", "Ext.", "Yield", "Tone"] {
        drawn.push(
            card.find(&format!("\"{figure} \""))
                .unwrap_or_else(|| panic!("the card draws no {figure}")),
        );
        written.push(
            section
                .find(&format!("**{figure}**"))
                .unwrap_or_else(|| panic!("the section names no {figure}")),
        );
    }
    assert!(drawn.is_sorted(), "{drawn:?}");
    assert!(written.is_sorted(), "{written:?}");
}

/// The headings, the links and the fold of the tab are named as drawn, where the reader needs
/// them.
#[test]
fn chapter_eight_uses_the_words_of_the_optimize_tab() {
    struct Word {
        text: &'static str,
        drawn: Vec<String>,
        anchor: &'static str,
    }
    let part = |name: &str| format!("ui/components/editor_inspector/optimize_tab/{name}.slint");
    let drawn = |names: [&str; 2], kind: &str, binding: &str| -> Vec<String> {
        names
            .iter()
            .flat_map(|name| block_texts(&part(name), &[kind], binding))
            .collect()
    };
    let headings = drawn(["objective", "results"], "KitSection", "label");
    let links = drawn(["ranges", "results"], "R3Link", "text");
    let texts = block_texts(&part("run_card"), &["Text"], "text");
    let words = [
        Word {
            text: "AIM FOR",
            drawn: headings.clone(),
            anchor: "objective",
        },
        Word {
            text: "RESULTS",
            drawn: headings,
            anchor: "reading-the-candidates",
        },
        Word {
            text: "Details",
            drawn: links.clone(),
            anchor: "reading-the-candidates",
        },
        Word {
            text: "Edit...",
            drawn: links.clone(),
            anchor: "angle-ranges",
        },
        Word {
            text: "Hide",
            drawn: links,
            anchor: "angle-ranges",
        },
        Word {
            text: "Run",
            drawn: texts,
            anchor: "run",
        },
    ];
    for word in words {
        assert!(
            word.drawn.iter().any(|text| text == word.text),
            "{} is not drawn",
            word.text
        );
        let section = Page::topic(&format!("{IMPROVING}#{}", word.anchor));
        assert!(
            section.contains(&format!("**{}**", word.text)),
            "{}: {}",
            word.anchor,
            word.text
        );
    }

    let chapter = Page::topic(IMPROVING);
    for said in [
        "![The Optimize tab: the tiles under AIM FOR and the Optimize button.]",
        "every other ending (stopped, nothing found, no gain, failed) shows without it",
        "They are folded into one line, **Run**",
        "each card as \"Starting Stone\"",
    ] {
        assert!(chapter.contains(said), "{said}");
    }
    for gone in [
        "**Candidates** list",
        "Hide Angle Ranges",
        "**Angle Ranges...**",
        "Objective list",
        "candidate list gains",
        "last entry",
    ] {
        assert!(!chapter.contains(gone), "{gone}");
    }
    assert_eq!(chapter.matches("**Objective** list").count(), 1);
    let tune = Page::topic(&format!("{IMPROVING}#tune-improving-a-design-by-hand"));
    assert!(tune.contains("**Objective** list"));
}
