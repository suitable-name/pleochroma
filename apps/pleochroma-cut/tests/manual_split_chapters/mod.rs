//! Chapters that were divided: the moved text stands once, and references follow it.

use pleochroma_cut::gui::help::manual;
use pleochroma_cut_test_support::markdown::Page;
use pleochroma_rules::flat;

/// What is wrong when a split moved a sentence: `new` lacks it, or `old` still holds it.
fn left_or_lost(new: &str, old: &str, sentences: &[&str]) -> Vec<String> {
    sentences
        .iter()
        .flat_map(|sentence| {
            let lost = (!new.contains(sentence)).then(|| format!("lost: {sentence}"));
            let left = old.contains(sentence).then(|| format!("left: {sentence}"));
            lost.into_iter().chain(left)
        })
        .collect()
}

/// The sentences that moved from one chapter into another stand in the chapter that has them
/// and nowhere in the one that had them.
///
/// Fails when a moved passage is dropped, and when it is copied instead of moved.
#[test]
fn a_split_chapter_keeps_its_text() {
    assert_eq!(left_or_lost("a b", "c", &["a", "b"]), [] as [String; 0]);
    assert_eq!(left_or_lost("a", "b", &["b"]), ["lost: b", "left: b"]);

    for (from, to, sentences) in [
        (
            "02-catalogue-and-viewing",
            "32-how-the-figures-are-measured",
            &[
                "There are two cards, and you see one of them at a time.",
                "The pick changes only the view, not the design in the library.",
                "how does the stone's performance hold up as it tips away from being viewed \
                 straight-on?",
                "An empty cell means the table is not seen at that tilt.",
            ][..],
        ),
        (
            "02-catalogue-and-viewing",
            "33-the-side-panel",
            &[
                "The design's tiers, the stone, its light and the technical render options live \
                 in one *side panel*",
                "The tilt chart is not on this tab",
            ][..],
        ),
        (
            "04-editing-tiers",
            "34-girdle-size-targets-and-relations",
            &[
                "\"Girdle size\" can mean two things, and each is set in its own place:",
                "Use a relation for the things that are meant to stay in step",
                "A position can fall between two teeth of the new gear.",
            ][..],
        ),
        (
            "06-materials-and-refractive-index",
            "35-retargeting-a-design",
            &[
                "a dialog that proposes new pavilion and crown angles for a different",
                "so there is no separate *which material did Optimize actually score against* \
                 question.",
            ][..],
        ),
        (
            "11-saving-and-file-formats",
            "36-the-cutting-sheet",
            &[
                "Three further exports live in the command bar's **File** menu.",
                "it holds only for light entering through the table.",
            ][..],
        ),
        (
            "15-planning-a-rough",
            "24-planning-results",
            &[
                "Step 4, **Plan Settings**, sets up what the planner may use",
                "Restore one under Candidate Designs, or widen the filter.",
            ][..],
        ),
        (
            "15-planning-a-rough",
            "37-saved-rough-plans",
            &[
                "Plans are saved in your library database, so they survive restarts",
                "is refused with the file named, and nothing is stored.",
            ][..],
        ),
    ] {
        let problems = left_or_lost(&Page::topic(to), &Page::topic(from), sentences);
        assert_eq!(problems, [] as [String; 0], "{from} to {to}");
    }
}

/// Whether the sentence sends a reader of targets, relations, break facets or the gear to
/// chapter 4.
fn wrong_four(sentence: &str) -> bool {
    let topic = [
        "relation",
        "Cut to Depth",
        "Setting the Girdle Size",
        "Break Facets",
        "changes the gear",
        "remaps every tier",
    ]
    .iter()
    .any(|topic| sentence.contains(topic));
    let four = sentence
        .split("Chapter 4")
        .skip(1)
        .any(|rest| !rest.starts_with(|next: char| next.is_ascii_digit()));
    topic && four
}

/// The chapter numbers that `text` names: `Chapter 5`, `Chapters 4 and 5`, `Chapters 3, 35,
/// and 8`, `Chapters 4 to 6` (the two ends).
fn named_chapters(text: &str) -> Vec<u32> {
    let mut found = Vec::new();
    for rest in text.split("Chapter").skip(1) {
        let mut rest = rest.strip_prefix('s').unwrap_or(rest).trim_start();
        loop {
            let digits = rest
                .find(|next: char| !next.is_ascii_digit())
                .unwrap_or(rest.len());
            let Ok(number) = rest[..digits].parse() else {
                break;
            };
            found.push(number);
            let after = &rest[digits..];
            let Some(next) = [", and ", ", ", " and ", " to "]
                .iter()
                .find_map(|joint| after.strip_prefix(joint))
            else {
                break;
            };
            rest = next;
        }
    }
    found
}

/// Whether the sentence speaks of the cutting sheet and sends the reader to chapter 11 for it,
/// without naming chapter 36 too.
fn sheet_in_eleven(sentence: &str) -> bool {
    let chapters = named_chapters(sentence);
    sentence.to_lowercase().contains("cutting sheet")
        && chapters.contains(&11)
        && !chapters.contains(&36)
}

/// Every sentence about the cutting sheet sends the reader to its own chapter.
///
/// Fails on a bare "Chapter 11" for the sheet, which chapter 36 explains.
#[test]
fn no_text_sends_the_reader_of_the_sheet_to_chapter_eleven() {
    for (sample, expected) in [
        ("The cutting sheet says so (Chapter 11).", true),
        ("The cutting sheet says so (Chapter 36).", false),
        (
            "the cutting sheet says so, and it is saved (Chapters 11 and 36)",
            false,
        ),
        ("Saving is in Chapter 11.", false),
        ("on the cutting sheet (Chapters 3 and 11)", true),
    ] {
        assert_eq!(sheet_in_eleven(sample), expected, "{sample}");
    }

    let hits: Vec<String> = manual::CHAPTERS
        .iter()
        .filter(|chapter| {
            ![
                "11-saving-and-file-formats",
                "36-the-cutting-sheet",
                manual::CONTENTS_STEM,
            ]
            .contains(&chapter.stem)
        })
        .flat_map(|chapter| {
            flat(chapter.source)
                .split(". ")
                .filter(|sentence| sheet_in_eleven(sentence))
                .map(|sentence| format!("{}: {sentence}", chapter.stem))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(hits, [] as [String; 0]);
}

/// Whether the block speaks of the planner, and not of the color zones of a stone.
fn means_the_planner(block: &str) -> bool {
    let lower = block.to_lowercase();
    let words: Vec<&str> = lower.split(|next: char| !next.is_alphabetic()).collect();
    let any = |wanted: &[&str]| words.iter().any(|word| wanted.contains(word));
    any(&["plan", "planner", "planning", "layout", "layouts", "rough"])
        && !any(&["zone", "zones", "wizard"])
}

/// A bare "Chapter 24" means the results of the planner.
///
/// Fails on a text that means another subject by that number.
#[test]
fn chapter_twenty_four_is_about_the_planner() {
    for (sample, expected) in [
        ("Planning is in Chapter 24.", true),
        ("read Chapters 15 and 24 to plan a rough", true),
        ("the Rough Color wizard (Chapter 24)", false),
        ("a stone with color zones (Chapter 24)", false),
        ("the plane (Chapter 24)", false),
    ] {
        assert_eq!(means_the_planner(sample), expected, "{sample}");
    }

    let mut asked = 0_usize;
    let mut wrong = Vec::new();
    for chapter in manual::chapters() {
        if chapter.stem == "24-planning-results" {
            continue;
        }
        for block in &chapter.parsed.blocks {
            let text = std::iter::once(&block.text)
                .chain(&block.cells)
                .map(String::as_str)
                .collect::<Vec<_>>()
                .join(" ");
            if !named_chapters(&text).contains(&24) {
                continue;
            }
            asked += 1;
            if !means_the_planner(&text) {
                wrong.push(format!("{}: {text}", chapter.stem));
            }
        }
    }
    assert!(asked >= 2, "only {asked} blocks name chapter 24");
    assert_eq!(wrong, [] as [String; 0]);
}

/// No chapter besides 4 and 34 sends a reader of targets, relations or the gear to chapter 4.
///
/// Fails on a reference that was not moved to chapter 34.
#[test]
fn no_chapter_sends_a_reader_of_targets_to_chapter_four() {
    assert!(wrong_four("A relation (Chapter 4) holds."));
    assert!(wrong_four("Break Facets are in Chapter 4, \"Facets\"."));
    assert!(!wrong_four("A relation (Chapter 34) holds."));
    assert!(!wrong_four("A relation (Chapter 41) holds."));
    assert!(!wrong_four("Frosting is in Chapter 4."));

    let hits: Vec<String> = manual::CHAPTERS
        .iter()
        .filter(|chapter| {
            !["04-editing-tiers", "34-girdle-size-targets-and-relations"].contains(&chapter.stem)
        })
        .flat_map(|chapter| {
            flat(chapter.source)
                .split(". ")
                .filter(|sentence| wrong_four(sentence))
                .map(|sentence| format!("{}: {sentence}", chapter.stem))
                .collect::<Vec<_>>()
        })
        .collect();
    assert_eq!(hits, [] as [String; 0]);
}
