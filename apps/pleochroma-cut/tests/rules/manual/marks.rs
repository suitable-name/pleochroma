//! The marks of a chapter: the controls it names, the texts it quotes and its references.
//!
//! The reading follows the rules for authors and judges nothing.

use pleochroma_cut::gui::help::manual::ManualChapter;
use pleochroma_editor::help::markdown::{BlockKind, plain_text};
use pleochroma_rules::flat;

/// The stem of the glossary, where bold at the start of a block is the term.
const GLOSSARY: &str = "appendix-a-glossary";

/// What a mark says.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// A bold name of a control.
    Control,
    /// A text of the program in straight quotes, or a block quote.
    Quote,
    /// A chapter or a heading.
    Reference,
}

/// One mark of a chapter.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub kind: Kind,
    pub stem: &'static str,
    /// The index of the section in the parsed chapter.
    pub section: usize,
    /// The index of the block in the parsed chapter.
    pub block: usize,
    pub text: String,
}

/// A mark found in one text, with its byte position.
type Found = (usize, Kind, String);

/// The marks of a chapter, in text order.
pub fn marks(chapter: &ManualChapter) -> Vec<Mark> {
    let mut marks = Vec::new();
    for (index, block) in chapter.parsed.blocks.iter().enumerate() {
        let texts: Vec<&str> = match block.kind {
            BlockKind::Paragraph | BlockKind::ListItem | BlockKind::Quote => vec![block.text.as_str()],
            BlockKind::TableRow => block.cells.iter().map(String::as_str).collect(),
            BlockKind::Heading | BlockKind::Code | BlockKind::Figure | BlockKind::Rule => continue,
        };
        let mut found = Vec::new();
        for (at, text) in texts.into_iter().enumerate() {
            found.extend(marks_in(chapter, text, at == 0));
        }
        if block.kind == BlockKind::Quote {
            found.push((0, Kind::Quote, flat(&plain_text(&block.text))));
        }
        marks.extend(found.into_iter().map(|(_, kind, text)| Mark {
            kind,
            stem: chapter.stem,
            section: block.section,
            block: index,
            text,
        }));
    }
    marks
}

/// The marks of one text of a block, in the order of their places.
fn marks_in(chapter: &ManualChapter, text: &str, opens_block: bool) -> Vec<Found> {
    let text = without_code(text);
    let mut found = bold_marks(&text, chapter.stem == GLOSSARY && opens_block);
    found.extend(quote_marks(chapter, &text));
    found.sort_by_key(|&(at, ..)| at);
    found
}

/// The text with every code span replaced by spaces of the same length.
pub(super) fn without_code(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(open) = rest.find('`') {
        let ticks = rest[open..].chars().take_while(|&ch| ch == '`').count();
        let inside = open + ticks;
        out.push_str(&rest[..open]);
        if let Some(length) = closing_ticks(&rest[inside..], ticks) {
            let end = inside + length + ticks;
            out.extend(std::iter::repeat_n(' ', end - open));
            rest = &rest[end..];
        } else {
            out.push_str(&rest[open..inside]);
            rest = &rest[inside..];
        }
    }
    out.push_str(rest);
    out
}

/// Where the run of exactly `ticks` backticks that closes a code span starts.
fn closing_ticks(text: &str, ticks: usize) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = text[from..].find('`').map(|at| from + at) {
        let run = text[at..].chars().take_while(|&ch| ch == '`').count();
        if run == ticks {
            return Some(at);
        }
        from = at + run;
    }
    None
}

/// The controls: every bold span that is not a lead-in, split at menu and choice separators.
fn bold_marks(text: &str, term: bool) -> Vec<Found> {
    let mut found = Vec::new();
    let mut from = 0;
    while let Some(open) = text[from..].find("**").map(|at| from + at) {
        let Some(length) = text[open + 2..].find("**") else {
            break;
        };
        let inner = &text[open + 2..open + 2 + length];
        from = open + length + 4;
        let opens = text[..open].trim().is_empty();
        let lead_in = inner.ends_with(['.', ':', '?']) && !inner.ends_with("...");
        if opens && (term || lead_in) {
            continue;
        }
        let inner = inner.replace("\\|", "|");
        found.extend(
            inner
                .split(" > ")
                .flat_map(|part| part.split(" | "))
                .map(flat)
                .filter(|part| !part.is_empty())
                .map(|part| (open, Kind::Control, part)),
        );
    }
    found
}

/// The quotes and references of a text.
fn quote_marks(chapter: &ManualChapter, text: &str) -> Vec<Found> {
    let places: Vec<usize> = text.match_indices('"').map(|(at, _)| at).collect();
    let pairs: Vec<(usize, usize)> = if places.len().is_multiple_of(2) {
        places.as_chunks::<2>().0.iter().map(|&pair| pair.into()).collect()
    } else {
        Vec::new()
    };
    let mut found = Vec::new();
    let mut taken = vec![false; pairs.len()];
    for (start, _) in text.match_indices("Chapter") {
        if text[..start].ends_with(char::is_alphanumeric) {
            continue;
        }
        let Some((mut end, plural)) = chapter_numbers(text, start) else {
            continue;
        };
        if !plural
            && text[end..].starts_with(", \"")
            && let Some(at) = pairs.iter().position(|&(open, _)| open == end + 2)
        {
            taken[at] = true;
            end = pairs[at].1 + 1;
        }
        let reference = flat(&text[start..end]).replace(",\"", "\"");
        found.push((start, Kind::Reference, reference));
    }
    for (&(open, close), _) in pairs.iter().zip(taken).filter(|&(_, taken)| !taken) {
        let inner = &text[open + 1..close];
        let quoted = flat(inner.strip_suffix(',').unwrap_or(inner));
        if quoted.is_empty() {
            continue;
        }
        let before = text[..open].trim_end();
        let see = ["see", "See"].iter().find_map(|word| {
            before
                .strip_suffix(word)
                .filter(|rest| !rest.ends_with(char::is_alphanumeric))
                .map(|rest| (rest.len(), *word))
        });
        if let Some((start, word)) = see {
            found.push((start, Kind::Reference, format!("{word} \"{quoted}\"")));
        } else if is_heading(chapter, &quoted) {
            found.push((open, Kind::Reference, quoted));
        } else {
            found.push((open, Kind::Quote, quoted));
        }
    }
    found
}

fn is_heading(chapter: &ManualChapter, quoted: &str) -> bool {
    let quoted = quoted.to_lowercase();
    chapter
        .parsed
        .sections
        .iter()
        .any(|section| section.title.to_lowercase() == quoted)
}

/// The end of the chapter numbers of a reference that starts with `Chapter` at `start`, and
/// whether it is the plural form.
fn chapter_numbers(text: &str, start: usize) -> Option<(usize, bool)> {
    let word_end = start + "Chapter".len();
    let plural = text[word_end..].starts_with('s');
    let word_end = word_end + usize::from(plural);
    let mut end = number_after(text, word_end, " ")?;
    if !plural {
        return Some((end, plural));
    }
    if let Some(last) = number_after(text, end, " to ") {
        return Some((last, plural));
    }
    let mut probe = end;
    loop {
        if let Some(last) =
            number_after(text, probe, ", and ").or_else(|| number_after(text, probe, " and "))
        {
            end = last;
            break;
        }
        let Some(next) = number_after(text, probe, ", ") else {
            break;
        };
        probe = next;
    }
    Some((end, plural))
}

/// The end of the number that follows `separator` at `at`.
fn number_after(text: &str, at: usize, separator: &str) -> Option<usize> {
    let rest = text[at..].strip_prefix(separator)?;
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    (digits > 0).then_some(at + separator.len() + digits)
}

#[cfg(test)]
mod tests {
    use pleochroma_cut::gui::help::manual::ManualChapter;

    use super::{Kind, marks};

    const C: Kind = Kind::Control;
    const Q: Kind = Kind::Quote;
    const R: Kind = Kind::Reference;

    fn read(stem: &'static str, body: &str) -> Vec<(Kind, String)> {
        let chapter = ManualChapter::from_source(stem, &format!("# 5. Solving\n\n{body}\n"));
        marks(&chapter)
            .into_iter()
            .map(|mark| (mark.kind, mark.text))
            .collect()
    }

    /// The text of a chapter below its title, and its marks.
    const CASES: &[(&str, &[(Kind, &str)])] = &[
            ("Click **Solve** now.", &[(C, "Solve")]),
            ("**File > Render Jobs...**", &[(C, "File"), (C, "Render Jobs...")]),
            ("**Export\u{2026}** writes", &[(C, "Export\u{2026}")]),
            ("use **A | B**", &[(C, "A"), (C, "B")]),
            ("**Note.** text", &[]),
            ("**Why?** text", &[]),
            ("**Colors:** text", &[]),
            ("**Colors**: text", &[(C, "Colors")]),
            ("**Colors** \u{2014} text", &[(C, "Colors")]),
            ("**Colors** (all)", &[(C, "Colors")]),
            ("Text **Note.** more", &[(C, "Note.")]),
            ("| H | I |\n|---|---|\n| **Solve** | x |", &[(C, "Solve")]),
            ("| H | I |\n|---|---|\n| **Solve:** x | y |", &[]),
            ("- **Solve** the design", &[(C, "Solve")]),
            ("- **Reset Filters** \u{2014} clears them", &[(C, "Reset Filters")]),
            ("> **Solve** it", &[(C, "Solve"), (Q, "Solve it")]),
            ("reads \"Done\"", &[(Q, "Done")]),
            ("reads \"Done,\" then", &[(Q, "Done")]),
            ("**\u{2039} Back**", &[(C, "\u{2039} Back")]),
            (
                "\"Show \u{2039}N\u{203a} designs\"",
                &[(Q, "Show \u{2039}N\u{203a} designs")],
            ),
            ("Chapter 5, \"Solving\"", &[(R, "Chapter 5, \"Solving\"")]),
            ("see \"Solving\"", &[(R, "see \"Solving\"")]),
            ("See \"Solving\"", &[(R, "See \"Solving\"")]),
            ("the \"5. SOLVING\" part", &[(R, "5. SOLVING")]),
            ("Chapters 4 and 5", &[(R, "Chapters 4 and 5")]),
            ("Chapters 4, 5 and 6", &[(R, "Chapters 4, 5 and 6")]),
            ("Chapters 4, 5, and 6", &[(R, "Chapters 4, 5, and 6")]),
            ("Chapters 4 to 6", &[(R, "Chapters 4 to 6")]),
            ("Chapter 3's \"Other\"", &[(R, "Chapter 3"), (Q, "Other")]),
            ("in Chapters 4\nand 5 too", &[(R, "Chapters 4 and 5")]),
            ("`**x** \"y\"`", &[]),
            ("```\n**x** \"y\"\n```", &[]),
            ("## **Bold** \"Quote\"", &[]),
            ("![**x** \"y\"](a.png)", &[]),
            ("an unclosed \"quote", &[]),
    ];

    /// Pins that bold is a control unless it is a lead-in, that quotes and references are told
    /// apart, and that code, headings and figures hold no marks.
    #[test]
    fn the_marks_of_a_chapter_are_read_by_the_authors_rules() {
        for &(body, expected) in CASES {
            let expected: Vec<_> = expected
                .iter()
                .map(|&(kind, text)| (kind, text.to_owned()))
                .collect();
            assert_eq!(read("05-solving", body), expected, "{body}");
        }
        let entry = read("appendix-a-glossary", "**Culet** \u{2014} the point, see **Solve**.");
        assert_eq!(entry, [(C, "Solve".to_owned())]);

        let source = "# 5. Solving\n\nfirst\n\n## More\n\nClick **Solve**.\n";
        let chapter = ManualChapter::from_source("05-solving", source);
        let found = marks(&chapter);
        assert_eq!(found.len(), 1);
        let block = chapter
            .parsed
            .blocks
            .iter()
            .position(|block| block.text.contains("Solve**"))
            .unwrap_or_else(|| panic!("the paragraph is parsed"));
        assert_eq!(
            (found[0].stem, found[0].section, found[0].block),
            ("05-solving", chapter.parsed.blocks[block].section, block)
        );
        assert_eq!(found[0].section, 1);
    }
}
