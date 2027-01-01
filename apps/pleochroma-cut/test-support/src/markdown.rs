//! Reads a Markdown page by heading and table.

pub use pleochroma_rules::flat;

use pleochroma_editor::help::markdown::parse_chapter;

use crate::app_source;

/// The level and title of a Markdown heading line.
fn heading_of(line: &str) -> Option<(usize, &str)> {
    let title = line.trim_start_matches('#');
    let level = line.len() - title.len();
    (level > 0)
        .then(|| title.strip_prefix(' '))
        .flatten()
        .map(|title| (level, title.trim()))
}

/// Each line of a page with its heading, if it is one. A `#` line inside a code fence is none.
fn marked_lines(page: &str) -> impl Iterator<Item = (&str, Option<(usize, &str)>)> {
    let mut fenced = false;
    page.lines().map(move |line| {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
        }
        (line, heading_of(line).filter(|_| !fenced))
    })
}

/// The lines under the `nth` heading (counted from 0) up to the next heading of the same or a
/// higher level.
fn lines_below(chapter: &str, nth: usize) -> Vec<&str> {
    let mut seen = 0;
    let mut level = None;
    let mut lines = Vec::new();
    for (line, heading) in marked_lines(chapter) {
        match (level, heading) {
            (None, Some((found, _))) => {
                if seen == nth {
                    level = Some(found);
                }
                seen += 1;
            }
            (None, None) => {}
            (Some(own), Some((found, _))) if found <= own => break,
            (Some(_), _) => lines.push(line),
        }
    }
    lines
}

/// The lines under `heading` up to the next heading of the same or a higher level. A `#` line
/// inside a code fence is no heading.
///
/// # Panics
///
/// Panics when the heading is missing.
#[must_use]
pub fn section_lines<'a>(chapter: &'a str, heading: &str) -> Vec<&'a str> {
    let nth = marked_lines(chapter)
        .filter_map(|(_, found)| found)
        .position(|(_, title)| title == heading);
    let Some(nth) = nth else {
        panic!("no heading {heading:?}");
    };
    lines_below(chapter, nth)
}

/// The flat text of the section of `text` that the topic `id` names: the heading whose anchor
/// in the help window is the part after `#`, or the whole page without one.
fn topic_of(text: &str, id: &str) -> String {
    let Some((_, anchor)) = id.split_once('#') else {
        return flat(text);
    };
    let chapter = parse_chapter(text);
    // Text before the first heading has a section of its own without a title or an anchor.
    let preamble = chapter
        .sections
        .first()
        .is_some_and(|section| section.title.is_empty() && section.slug.is_empty());
    let sections = &chapter.sections[usize::from(preamble)..];
    let headings = marked_lines(text).filter(|(_, found)| found.is_some()).count();
    assert_eq!(headings, sections.len(), "{id}: the headings are read differently");
    let Some(nth) = sections.iter().position(|section| section.slug == anchor) else {
        panic!("{id}: no such anchor");
    };
    flat(&lines_below(text, nth).join("\n"))
}

/// [`section_lines`] as one flat text.
#[must_use]
pub fn section(chapter: &str, heading: &str) -> String {
    flat(&section_lines(chapter, heading).join("\n"))
}

/// The glossary's entry of `term`: the paragraph that begins with it in bold.
pub fn glossary_entry(glossary: &str, term: &str) -> Option<String> {
    let start = format!("**{term}** \u{2014}");
    glossary
        .replace("\r\n", "\n")
        .split("\n\n")
        .find(|paragraph| paragraph.starts_with(&start))
        .map(flat)
}

/// The entries of `claims` that `text` does not state.
#[must_use]
pub fn missing<'a>(text: &str, claims: &[&'a str]) -> Vec<&'a str> {
    claims
        .iter()
        .copied()
        .filter(|claim| !text.contains(claim))
        .collect()
}

 
/// A Markdown page with normalized line endings and a whitespace-folded view.
pub struct Page {
    text: String,
    flat: String,
}

impl Page {
    /// Reads an app-relative Markdown file.
    ///
    /// # Panics
    ///
    /// Panics with its path when the file cannot be read.
    #[must_use]
    pub fn open(path: &str) -> Self {
        Self::of(&app_source::read(path))
    }

    /// Reads Markdown held in memory.
    #[must_use]
    pub fn of(text: &str) -> Self {
        let text = text.replace("\r\n", "\n");
        let flat = flat(&text);
        Self { text, flat }
    }

    /// The text of a manual section with its subsections, white space collapsed, by topic id
    /// (`05-solving#the-overall-verdict`, or a chapter's stem for the whole chapter).
    ///
    /// # Panics
    ///
    /// Panics with the id when the chapter or the anchor does not exist.
    #[must_use]
    pub fn topic(id: &str) -> String {
        let stem = id.split_once('#').map_or(id, |(stem, _)| stem);
        let path = format!("docs/manual/{stem}.md");
        assert!(app_source::app_root().join(&path).is_file(), "{id}: no chapter {path}");
        topic_of(&app_source::read(&path), id)
    }

    /// The complete text with runs of whitespace folded.
    #[must_use]
    pub fn flat(&self) -> &str {
        &self.flat
    }

    /// The text under the given heading with whitespace folded.
    ///
    /// # Panics
    ///
    /// Panics when the heading is missing.
    #[must_use]
    pub fn section(&self, heading: &str) -> String {
        section(&self.text, heading)
    }

    /// The cells of the first table under the heading, starting with the headers.
    ///
    /// # Panics
    ///
    /// Panics when the heading or its table is missing.
    #[must_use]
    pub fn table(&self, heading: &str) -> Vec<Vec<String>> {
        first_table(&section_lines(&self.text, heading))
            .unwrap_or_else(|| panic!("no table under heading {heading:?}"))
    }

    /// The first table of the page whose header row begins with the cell `first`, as
    /// [`Page::table`] gives it.
    ///
    /// # Panics
    ///
    /// When the page has no such table; the message names the cell.
    #[must_use]
    pub fn table_headed(&self, first: &str) -> Vec<Vec<String>> {
        let lines: Vec<&str> = self.text.lines().collect();
        find_table(&lines, |headers| {
            headers.first().is_some_and(|cell| cell == first)
        })
        .unwrap_or_else(|| panic!("no table headed {first:?}"))
    }
}

fn first_table(lines: &[&str]) -> Option<Vec<Vec<String>>> {
    find_table(lines, |_| true)
}

/// The first table of `lines`, outside code fences, whose header row is `wanted`.
fn find_table(lines: &[&str], wanted: impl Fn(&[String]) -> bool) -> Option<Vec<Vec<String>>> {
    let mut fenced = false;
    for (index, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        if fenced {
            continue;
        }
        let Some(headers) = table_cells(line) else {
            continue;
        };
        let Some(divider) = lines.get(index + 1).and_then(|line| table_cells(line)) else {
            continue;
        };
        if headers.len() == divider.len() && divider.iter().all(|cell| {
            let dashes = cell.trim_matches(':');
            !dashes.is_empty() && dashes.bytes().all(|byte| byte == b'-')
        }) && wanted(&headers) {
            let mut rows = vec![headers];
            rows.extend(lines[index + 2..].iter().map_while(|line| table_cells(line)));
            return Some(rows);
        }
    }
    None
}

fn table_cells(line: &str) -> Option<Vec<String>> {
    let mut chars = line.trim().chars().peekable();
    chars.next_if_eq(&'|');
    let mut row = Vec::new();
    let mut cell = String::new();
    let mut has_border = line.trim_start().starts_with('|');
    while let Some(ch) = chars.next() {
        match ch {
            '|' => {
                has_border = true;
                row.push(cell.trim().to_owned());
                cell.clear();
            }
            '\\' if chars.peek().is_some_and(|ch| matches!(ch, '|' | '\\')) => {
                cell.extend(chars.next());
            }
            _ => cell.push(ch),
        }
    }
    if !cell.is_empty() {
        row.push(cell.trim().to_owned());
    }
    (has_border && !row.is_empty()).then_some(row)
}

#[cfg(test)]
mod tests {
    use super::{Page, glossary_entry, missing, topic_of};

    /// Pins that a fact test gets a section with its subsections by the topic id.
    #[test]
    fn a_topic_is_its_section_with_its_subsections() {
        let verdict = Page::topic("05-solving#the-overall-verdict");
        assert!(verdict.contains("The Reasons, Show and Fix"));
        assert!(verdict.contains("What the Figures Ignore"));
        assert!(!verdict.contains("Activity Strip and Cancelling"));
        let chapter = Page::topic("16-concave-tiers");
        assert!(chapter.contains("What You Will Do") && chapter.contains("Saving and Exporting"));
        let viewport = Page::topic("02-catalogue-and-viewing#the-picture-of-the-stone");
        for text in [verdict, chapter, viewport] {
            assert!(!text.is_empty() && !text.contains('\n') && !text.contains("  "));
        }
    }

    /// Pins that the anchors are those of the help window, also for a repeated heading, code
    /// marks in a heading and a `#` line in a code fence.
    #[test]
    fn a_repeated_heading_is_found_by_its_numbered_anchor() {
        let text = [
            "# 9. T",
            "## Notes",
            "first",
            "### Deep",
            "inner",
            "## Other",
            "```\n# not a heading\n```",
            "## Notes",
            "second",
            "## The `x` Key",
            "third",
        ]
        .join("\n\n");
        assert_eq!(topic_of(&text, "9-t#notes"), "first ### Deep inner");
        assert_eq!(topic_of(&text, "9-t#notes-1"), "second");
        assert_eq!(topic_of(&text, "9-t#the-x-key"), "third");
        assert_eq!(topic_of(&text, "9-t#deep"), "inner");
        let other = topic_of(&text, "9-t#other");
        assert!(other.contains("# not a heading") && !other.contains("second"), "{other}");
        let whole = topic_of(&text, "9-t");
        assert!(whole.starts_with("# 9. T") && whole.ends_with("third"), "{whole}");
        let error = std::panic::catch_unwind(|| topic_of(&text, "9-t#notes-2"))
            .err()
            .and_then(|error| error.downcast::<String>().ok());
        assert!(error.is_some_and(|error| error.contains("9-t#notes-2")));
    }

    #[test]
    #[should_panic(expected = "99-none")]
    fn an_unknown_chapter_fails_with_its_id() {
        let _ = Page::topic("99-none");
    }

    #[test]
    #[should_panic(expected = "05-solving#gone")]
    fn an_unknown_topic_fails_with_its_id() {
        let _ = Page::topic("05-solving#gone");
    }

    #[test]
    fn a_page_gives_its_sections_and_tables() {
        let text = [
            "# T", "intro", "## One", "a  b", "```", "# no heading", "```", "### Sub", "c",
            r"| K \| 1 | V |", "|---|---|", "| x | y |", "", "| second | table |",
            "## Two", "d", "", "**Table** — the flat top.",
        ].join("\r\n");
        let page = Page::of(&text);
        assert!(page.flat().starts_with("# T intro ## One a b") && !page.flat().contains('\r'));
        let one = page.section("One");
        assert!(one.contains("a b") && one.contains("# no heading") && one.contains("### Sub c"));
        assert!(!one.split_whitespace().any(|word| word == "d"));
        assert!(page.section("Two").starts_with('d'));
        assert_eq!(page.table("Sub"), [["K | 1", "V"], ["x", "y"]]);
        assert_eq!(glossary_entry(&text, "Table").as_deref(), Some("**Table** — the flat top."));
        assert!(glossary_entry(&text, "Crown").is_none());
        assert_eq!(missing(&text, &["a", "zz"]), ["zz"]);
    }

    #[test]
    fn a_table_is_found_by_its_first_header_cell() {
        let text = [
            "| A | B |", "|---|---|", "| 1 | 2 |", "", "```", "| View | Fenced |", "|---|---|",
            "| no | no |", "```", "", "  | View | Rig |", "  |---|---|", r"  | x | a \| b |", "",
            "A paragraph behind it.",
        ]
        .join("\n");
        let page = Page::of(&text);
        assert_eq!(page.table_headed("View"), [["View", "Rig"], ["x", "a | b"]]);
        assert_eq!(page.table_headed("A"), [["A", "B"], ["1", "2"]]);
    }

    #[test]
    #[should_panic(expected = "Rig")]
    fn a_page_without_the_headed_table_fails_by_name() {
        let _ = Page::of("| View | Rig |\n|---|---|\n| x | y |\n").table_headed("Rig");
    }

    #[test]
    fn a_page_without_the_heading_or_table_fails_by_name() {
        let cases: &[(&str, fn())] = &[
            ("Gone", || { let _ = Page::of("# T\n").section("Gone"); }),
            ("T", || { let _ = Page::of("# T\ntext\n").table("T"); }),
            ("docs/no-such-page.md", || { let _ = Page::open("docs/no-such-page.md"); }),
        ];
        for &(expected, call) in cases {
            let error = std::panic::catch_unwind(call).err().and_then(|error| error.downcast::<String>().ok());
            assert!(error.is_some_and(|error| error.contains(expected)), "{expected}");
        }
    }
}
