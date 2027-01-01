//! Tests of the shared glossary terms, their filtering and chapter-reference removal.

use super::*;
use crate::help::markdown::parse_chapter;

const SAMPLE: &str = "# Glossary\n\nIntro text.\n\n**A note on things.** More words follow.\n\n\
    **Anchor** \u{2014} A tier whose scale is stated directly. It needs no neighbors.\n\n\
    **Refractive index (RI)** \u{2014} A measure of how strongly a material bends\nlight.\n\n\
    **Detach / Reattach** - The toggle.\n\n**Tier** \u{2014} One row of the cutting instructions.\n\n\
    **Pinned tier** \u{2014} A tier with a stated scale.\n\n- **Not** \u{2014} a list item, ignored.\n";

fn sample() -> Vec<GlossaryEntry> {
    parse_glossary(&parse_chapter(SAMPLE))
}

#[test]
fn entries_are_the_bold_term_paragraphs_only() {
    let terms: Vec<String> = sample().into_iter().map(|entry| entry.term).collect();
    assert_eq!(
        terms,
        [
            "Anchor",
            "Refractive index (RI)",
            "Detach / Reattach",
            "Tier",
            "Pinned tier"
        ]
    );
}

#[test]
fn wrapped_text_is_joined_and_marks_are_stripped_in_plain() {
    let entries = sample();
    assert_eq!(
        entries[1].plain,
        "A measure of how strongly a material bends light."
    );
    assert_eq!(
        entries[0].text,
        "A tier whose scale is stated directly. It needs no neighbors."
    );
}

#[test]
fn aliases_cover_parts_and_brackets() {
    let entries = sample();
    assert_eq!(
        entries[1].aliases,
        ["refractive index (ri)", "refractive index", "ri"]
    );
    assert_eq!(
        entries[2].aliases,
        ["detach / reattach", "detach", "reattach"]
    );
}

#[test]
fn lookup_finds_any_name_in_any_case_and_a_plural() {
    let entries = sample();
    let term = |wanted: &str| lookup_in(&entries, wanted).map(|e| e.term.as_str());
    assert_eq!(term("RI"), Some("Refractive index (RI)"));
    assert_eq!(term("  refractive INDEX "), Some("Refractive index (RI)"));
    assert_eq!(term("Reattach"), Some("Detach / Reattach"));
    assert_eq!(term("tiers"), Some("Tier"));
    assert_eq!(term("pinned tiers"), Some("Pinned tier"));
    assert_eq!(term("no such term"), None);
    assert_eq!(term(""), None);
}

#[test]
fn filtering_ranks_names_before_explanations() {
    let entries = sample();
    let terms = |query: &str| -> Vec<&str> {
        filter(&entries, query)
            .into_iter()
            .map(|e| e.term.as_str())
            .collect()
    };
    // The exact name first, then a name that contains the word, then the explanation
    // that merely mentions it.
    assert_eq!(terms("tier"), ["Tier", "Pinned tier", "Anchor"]);
    assert_eq!(terms("bends"), ["Refractive index (RI)"]);
    assert_eq!(terms("").len(), 5);
    assert_eq!(terms("zzzz").len(), 0);
}

#[test]
fn the_filter_and_its_positions_agree() {
    let entries = parse_glossary(&parse_chapter(
        "**Anchor** \u{2014} A tier with a scale.\n\n**Tier** \u{2014} One row.\n\n\
         **Pinned tier** \u{2014} Fixed.\n\n**Refractive index (RI)** \u{2014} A number.\n",
    ));
    let cases: [(&str, &[usize]); 7] = [
        ("", &[0, 1, 2, 3]),
        (" ", &[0, 1, 2, 3]),
        ("tier", &[1, 2, 0]),
        ("TIER", &[1, 2, 0]),
        ("ri", &[3]),
        ("an", &[0]),
        ("zzzz", &[]),
    ];
    for (query, positions) in cases {
        assert_eq!(filter_indices(&entries, query), positions, "{query:?}");
        let named: Vec<&str> = filter(&entries, query)
            .into_iter()
            .map(|entry| entry.term.as_str())
            .collect();
        let wanted: Vec<&str> = positions.iter().map(|&at| entries[at].term.as_str()).collect();
        assert_eq!(named, wanted, "{query:?}");
    }
}

#[test]
fn a_summary_is_the_first_sentence_and_fits_a_tooltip() {
    let entries = sample();
    assert_eq!(
        entries[0].summary(),
        "A tier whose scale is stated directly."
    );
    let long = parse_glossary(&parse_chapter(&format!(
        "**Long** \u{2014} {}\n",
        "word ".repeat(80)
    )));
    let summary = long[0].summary();
    assert!(summary.ends_with('\u{2026}'));
    assert!(summary.chars().count() <= 161);
}

#[test]
fn chapter_references_are_removed() {
    let cases = [
        (
            "Set with Width and Wear in the Stone tab (Chapter 26).",
            "Set with Width and Wear in the Stone tab.",
        ),
        (
            "A broad family of plates inside the stone (Chapters 2 and 6).",
            "A broad family of plates inside the stone.",
        ),
        (
            "A corner where the named facets meet (Chapter 4; Chapter 13, \"Picked corner\").",
            "A corner where the named facets meet.",
        ),
        (
            "A saved set of render settings, waiting to be rendered. See Chapter 23.",
            "A saved set of render settings, waiting to be rendered.",
        ),
        (
            "Expressed as n at a reference wavelength (this manual, like the app, says so).",
            "Expressed as n at a reference wavelength (this manual, like the app, says so).",
        ),
        // Nested parentheses balance the removed group.
        (
            "A note (Chapter 4 (with its notes)) stays.",
            "A note stays.",
        ),
        // A See Chapter sentence in the middle goes, and the spacing around it is tidied.
        (
            "Saved with the design. See Chapter 11 for the file version. An exported file carries the angle.",
            "Saved with the design. An exported file carries the angle.",
        ),
        // A group that is the whole text leaves nothing behind.
        ("(Chapters 2 and 6)", ""),
        // No double spaces and no space before punctuation remain after a removal.
        ("First (Chapter 2) ,  then (Chapter 6) .", "First, then."),
        // A sentence that cites a chapter in its prose goes, abbreviation and all.
        (
            "A number from 0 to 100. Its relation to the \"pattern\" wording of Moses et al. 2004 (Gems & Gemology 40(3)) is in Chapter 2, \"How the Figures Are Measured\".",
            "A number from 0 to 100.",
        ),
        // A citation that is a comma-separated item of another parenthesized group is dropped
        // and the rest of the group stays; commas inside nested parentheses do not split.
        (
            "The solver takes the shallowest corner, unless you have picked one (see *Picked corner*, Chapter 4).",
            "The solver takes the shallowest corner, unless you have picked one (see *Picked corner*).",
        ),
        (
            "A reference (see *Zones (ASET-style)*, Chapters 2 and 6) stays.",
            "A reference (see *Zones (ASET-style)*) stays.",
        ),
        // A sentence naming a chapter at its start or in its middle goes as well.
        (
            "Chapter 3 lists the tiers. The tiers are rows.",
            "The tiers are rows.",
        ),
        (
            "First sentence. Its steps are in Chapter 4. Last sentence.",
            "First sentence. Last sentence.",
        ),
    ];
    for (source, expected) in cases {
        assert_eq!(without_chapter_references(source), expected, "{source}");
    }
}

#[test]
fn stripped_chapter_references_leave_the_search_in_step() {
    let mut entries = parse_glossary(&parse_chapter(
        "**Contrast** \u{2014} A number from 0 to 100. Its relation to the \"pattern\" wording is in Chapter 2, \"How the Figures Are Measured\".\n\n\
         **Meet point** \u{2014} The shallowest corner, unless you have picked one (see *Picked corner*, Chapter 4).\n",
    ));
    for entry in &mut entries {
        entry.strip_chapter_references();
    }
    assert_eq!(entries[0].text, "A number from 0 to 100.");
    assert_eq!(entries[0].plain, "A number from 0 to 100.");
    assert_eq!(
        entries[1].text,
        "The shallowest corner, unless you have picked one (see *Picked corner*)."
    );
    assert_eq!(
        entries[1].plain,
        "The shallowest corner, unless you have picked one (see Picked corner)."
    );
    assert!(
        filter(&entries, "chapter").is_empty(),
        "the dropped citation must not stay searchable"
    );
    assert_eq!(filter(&entries, "picked").len(), 1);
}
