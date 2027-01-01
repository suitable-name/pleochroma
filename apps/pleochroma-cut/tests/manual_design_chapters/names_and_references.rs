//! Labels, names and references of chapters 6 to 8, compared with the screen.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::{app_source::source, markdown::Page};
use pleochroma_editor::help::markdown::BlockKind;

use super::{IMPROVING, MATERIALS, RETARGETING, TROUBLE, WORKED_EXAMPLE};
use crate::{assert_absent, block_texts};

/// The five labels that mean an uncertain tier are written as the program writes them.
#[test]
fn the_strategy_text_uses_the_labels_of_the_rows() {
    let rows = source("../../crates/pleochroma-editor/src/view_model/rows.rs").literals();
    let section = Page::topic(&format!(
        "{IMPROVING}#when-a-tiers-strategy-cannot-be-trusted"
    ));
    for label in [
        "Least-squares est.",
        "FAILED (untrusted)",
        "not solved",
        "blocked",
        "no anchor yet",
    ] {
        assert!(rows.iter().any(|literal| literal.text == label), "{label}");
        assert!(section.contains(&format!("\"{label}\"")), "{label}: {section}");
    }
    assert!(section.contains("in the line **Strategy**"), "{section}");

    let chapter = Page::topic(IMPROVING);
    assert!(!chapter.contains("SOLVE"));
    assert!(!chapter.to_lowercase().contains("mast error"));
    assert_absent(
        &[TROUBLE],
        &["Trusting the SOLVE Column", "SOLVE strategy"],
    );
}

/// The row menu has no Pin for an uncertain tier, and the chapter names the button that does.
#[test]
fn the_remedies_for_an_uncertain_tier_are_offered() {
    let menu = source("ui/components/editor_tier_table/tier_row_actions.slint").folded();
    let pin = menu
        .split_once("pin-shown: self.advanced")
        .and_then(|(_, rest)| rest.split_once(';'))
        .map(|(statement, _)| statement)
        .expect("the statement behind pin-shown");
    let buttons = block_texts(
        "ui/components/editor_inspector/tier_form_tab/meets_rows.slint",
        &["TipButton"],
        "text",
    );
    let section = Page::topic(&format!(
        "{IMPROVING}#when-a-tiers-strategy-cannot-be-trusted"
    ));

    assert!(pin.contains("!self.tier.strategy-is-uncertain"), "{pin}");
    assert!(buttons.iter().any(|text| text == "Use Solved"), "{buttons:?}");
    for said in [
        "choose **Scale** under **Meets** and press **Use Solved** (Advanced interface)",
        "does not offer **Pin** for an uncertain tier",
    ] {
        assert!(section.contains(said), "{said}: {section}");
    }
    for gone in [
        "**Pin** it as an exact anchor",
        "**Center Point**",
        "**Named Facet(s)**",
    ] {
        assert!(!section.contains(gone), "{gone}");
    }
}

/// The reader of the mini sweep is sent to the text about the plateau.
#[test]
fn the_plateau_is_explained_where_chapter_8_says() {
    let explained = Page::topic("21-angle-sweeps#two-tiers-crown-against-pavilion");
    let tune = Page::topic(&format!("{IMPROVING}#tune-improving-a-design-by-hand"));
    assert!(explained.contains("This is the plateau"), "{explained}");
    assert!(
        tune.contains("(the plateau; Chapter 21, \"Two Tiers: Crown Against Pavilion\")"),
        "{tune}"
    );
    assert!(!tune.contains("Chapter 14)"), "{tune}");
}

/// A chapter and the text it holds.
struct Reference {
    stem: &'static str,
    said: &'static str,
}

const fn reference(stem: &'static str, said: &'static str) -> Reference {
    Reference { stem, said }
}

/// References name the chapter and the heading that hold the subject.
#[test]
fn the_references_name_the_chapter_that_holds_the_subject() {
    const RENDERING: &str = "09-rendering-and-export";
    const REMOTE: &str = "10-remote-worker-setup";
    for row in [
        reference(
            IMPROVING,
            "Tone does not see color zones (Chapter 29, \"Color Patterns\")",
        ),
        reference(
            RENDERING,
            "(Chapter 29, \"Dispersion Coefficients (Sellmeier and Cauchy)\")",
        ),
        reference(
            RETARGETING,
            "a full tilt sweep (Chapter 32, \"Reading the Tilt Chart\")",
        ),
        reference(MATERIALS, "Chapter 36, \"The RI Range Row\", shows"),
        reference(WORKED_EXAMPLE, "as in Chapter 35, \"Doing It by Hand\""),
        reference(WORKED_EXAMPLE, "(see Chapter 3, \"Anchors and Blocks\")"),
        reference(REMOTE, "\"Option B: Redeem an Enrollment Token\""),
    ] {
        let text = Page::topic(row.stem);
        assert!(text.contains(row.said), "{}: {}", row.stem, row.said);
    }
    assert_absent(
        &[MATERIALS, WORKED_EXAMPLE, IMPROVING, RENDERING, REMOTE],
        &["Chapter 24", "Chapter 3's", "Chapter 6's"],
    );
    assert_absent(&[MATERIALS], &["(Chapter 6, \"Color Variants"]);
}

/// The number in the sentence on the objectives is the number of weight columns.
#[test]
fn the_objective_text_counts_the_weights_of_its_table() {
    let head = Page::open("docs/manual/08-deep-solve-optimize-adopt.md")
        .table("Objective")
        .remove(0);
    let section = Page::topic(&format!("{IMPROVING}#objective"));
    assert_eq!(
        head,
        [
            "Objective",
            "Windowing",
            "Extinction",
            "Tilt Brilliance",
            "Yield",
            "Tone"
        ]
    );
    assert!(section.contains("the same five weights"), "{section}");
    assert!(!Page::topic(IMPROVING).contains("four weights"));
}

/// The Tone column has a dash for the five objectives without a tone and names the other two.
#[test]
fn the_tone_column_has_a_dash_where_an_objective_has_no_tone() {
    let rows = Page::open("docs/manual/08-deep-solve-optimize-adopt.md").table("Objective");
    let tone: Vec<&str> = rows[1..].iter().map(|row| row[5].as_str()).collect();
    assert_eq!(
        tone,
        [
            "\u{2014}",
            "\u{2014}",
            "\u{2014}",
            "\u{2014}",
            "\u{2014}",
            "3 lighter",
            "3 deeper"
        ]
    );
}

/// The card of a library design, the badge and the legacy row are named as drawn.
#[test]
fn the_card_of_a_library_design_is_named_as_drawn() {
    let chips = block_texts(
        "ui/components/parameters_panel/stone_tab/library_card.slint",
        &["StoneChip"],
        "text",
    );
    let badge = block_texts("ui/components/material_chip.slint", &["Text"], "text");
    let rows = source("../../crates/pleochroma-editor/src/material/color_entry.rs").literals();
    let preview = Page::topic(&format!("{MATERIALS}#preview-as-looking-at-another-material"));
    let variants = Page::topic(&format!("{MATERIALS}#color-variants-and-pleochroism"));

    assert!(chips.iter().any(|text| text == "View only"), "{chips:?}");
    for part in ["Previewing ", ": not the design's material"] {
        assert!(badge.iter().any(|text| text == part), "{part}: {badge:?}");
    }
    assert!(
        rows.iter()
            .any(|literal| literal.text == "Legacy: {label} (No Pleochroism)")
    );
    for said in [
        "marked **View only**",
        "**Previewing \u{2039}material\u{203a}: not the design's material**",
    ] {
        assert!(preview.contains(said), "{said}: {preview}");
    }
    assert!(!preview.contains("Library design: shown as"), "{preview}");
    assert!(
        variants.contains("**Legacy: \u{2039}name\u{203a} (No Pleochroism)**"),
        "{variants}"
    );
    assert_absent(&[MATERIALS], &["<material>", "<name>"]);
}

/// The Tune section shows the picture of the Tune view.
#[test]
fn the_tune_section_shows_its_picture() {
    let chapter = manual::chapters()
        .iter()
        .find(|chapter| chapter.stem == IMPROVING)
        .expect("chapter 8");
    let parsed = &chapter.parsed;
    let at = parsed
        .section_by_slug("tune-improving-a-design-by-hand")
        .expect("the Tune section");
    let figures: Vec<_> = parsed
        .section_body(at)
        .iter()
        .filter(|block| block.kind == BlockKind::Figure)
        .collect();
    assert_eq!(figures.len(), 1);
    assert!(figures[0].marker.ends_with("assets/optimizer_tune.png"));
    assert_eq!(
        figures[0].text,
        "The Tune view of the Optimize tab with the pavilion main selected."
    );
}
