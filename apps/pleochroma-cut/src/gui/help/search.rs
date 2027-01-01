//! Searching the whole manual.
//!
//! A search is case-insensitive and every word of the query has to appear in a section,
//! in its heading or in its text. Sections whose heading holds the words rank first, then
//! sections that use them most; the rest keeps the manual's reading order.

use super::manual::{self, ManualChapter, SectionText};

/// The fewest characters a search needs before it looks at the manual.
pub const MIN_QUERY_CHARS: usize = 2;

/// How many characters of context a snippet shows around the first match.
const SNIPPET_CHARS: usize = 150;

/// One matching section.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    /// The index of the chapter in [`manual::chapters`].
    pub chapter: usize,
    /// The index of the section in that chapter.
    pub section: usize,
    /// How well the section matches; higher ranks first.
    pub score: u32,
    /// A line of the section's text around the first match.
    pub snippet: String,
}

/// Searches the embedded manual; returns at most `limit` hits, best first.
#[must_use]
pub fn search(query: &str, limit: usize) -> Vec<Hit> {
    search_in(manual::chapters(), query, limit)
}

/// [`search`] over any list of chapters.
#[must_use]
pub fn search_in(chapters: &[ManualChapter], query: &str, limit: usize) -> Vec<Hit> {
    search_with(chapters, query, limit, snippet)
}

/// A section that holds every word of the query, before its sample is cut.
struct Match {
    chapter: usize,
    section: usize,
    score: u32,
}

/// [`search_in`] with the cutting of a sample handed in. Only the hits that are listed get one.
fn search_with(
    chapters: &[ManualChapter],
    query: &str,
    limit: usize,
    mut sample: impl FnMut(&SectionText, &[String]) -> String,
) -> Vec<Hit> {
    let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
    let phrase = words.join(" ");
    if phrase.chars().count() < MIN_QUERY_CHARS {
        return Vec::new();
    }
    matches_in(chapters, &words, &phrase, limit)
        .into_iter()
        .map(|found| Hit {
            chapter: found.chapter,
            section: found.section,
            score: found.score,
            snippet: sample(&chapters[found.chapter].texts[found.section], &words),
        })
        .collect()
}

/// The sections that hold every word, best first, at most `limit` of them.
fn matches_in(
    chapters: &[ManualChapter],
    words: &[String],
    phrase: &str,
    limit: usize,
) -> Vec<Match> {
    let mut matches = Vec::new();
    for (chapter, entry) in chapters.iter().enumerate() {
        for (section, text) in entry.texts.iter().enumerate() {
            let holds = |word: &String| {
                text.title.contains(word.as_str()) || text.lower.contains(word.as_str())
            };
            if words.iter().all(holds) {
                matches.push(Match {
                    chapter,
                    section,
                    score: score(words, phrase, &text.title, &text.lower),
                });
            }
        }
    }
    // A stable sort keeps the manual's order among equal scores.
    matches.sort_by_key(|found| std::cmp::Reverse(found.score));
    matches.truncate(limit);
    matches
}

/// The score of a section that holds every word.
fn score(words: &[String], phrase: &str, title: &str, text: &str) -> u32 {
    let mut score = 0;
    for word in words {
        if title.contains(word.as_str()) {
            score += 30;
        }
        let uses = text.matches(word.as_str()).count().min(5);
        score += u32::try_from(uses).unwrap_or(5);
    }
    if words.len() > 1 {
        if title.contains(phrase) {
            score += 50;
        }
        if text.contains(phrase) {
            score += 10;
        }
    }
    score
}

/// About [`SNIPPET_CHARS`] characters of the section around the first word that occurs in it,
/// cut at word boundaries and marked with "…" where text was left out. The start of the
/// text when no word occurs in it (the words are in the heading).
fn snippet(text: &SectionText, words: &[String]) -> String {
    let first = words
        .iter()
        .filter_map(|word| text.lower.find(word.as_str()))
        .min();
    // Lower-casing can change a character's length; then the offsets do not line up and
    // the snippet starts at the top instead.
    let at = match first {
        Some(byte) if text.aligned => text.lower[..byte].chars().count(),
        _ => 0,
    };
    let start = at.saturating_sub(SNIPPET_CHARS / 3);
    let mut sample: String = text.plain.chars().skip(start).take(SNIPPET_CHARS).collect();
    if start > 0 {
        // Begin at a word boundary.
        if let Some((_, rest)) = sample.split_once(' ') {
            sample = rest.to_owned();
        }
        sample.insert(0, '\u{2026}');
    }
    if text.plain.chars().nth(start + SNIPPET_CHARS).is_some() {
        if let Some((head, _)) = sample.rsplit_once(' ') {
            sample = head.to_owned();
        }
        sample.push('\u{2026}');
    }
    sample
}

#[cfg(test)]
mod tests {
    use super::*;

    fn manual() -> Vec<ManualChapter> {
        vec![
            ManualChapter::from_source(
                "one",
                "# Solving\n\nSolve computes the masts of every tier.\n\n## Why the tier form matters\n\nThe tier form holds the angle.\n",
            ),
            ManualChapter::from_source(
                "two",
                "# Rendering\n\nA tier form is not needed to render. Rendering uses the masts.\n\n## Tier form\n\nUse the tier form to edit the angle of a tier form.\n",
            ),
        ]
    }

    /// A section's texts, filled as `ManualChapter::from_source` fills them.
    fn section_text(plain: &str) -> SectionText {
        let lower = plain.to_lowercase();
        SectionText {
            title: String::new(),
            aligned: plain.chars().count() == lower.chars().count(),
            lower,
            plain: plain.to_owned(),
        }
    }

    #[test]
    fn only_listed_hits_get_a_sample() {
        let chapters: Vec<ManualChapter> = (0..200)
            .map(|_| ManualChapter::from_source("x", "# T\n\nA stone.\n"))
            .collect();
        for (limit, listed) in [(50, 50), (0, 0), (500, 200)] {
            let mut calls = 0;
            let hits = search_with(&chapters, "stone", limit, |_, _| {
                calls += 1;
                "s".to_owned()
            });
            assert_eq!(hits.len(), listed, "{limit}");
            assert_eq!(calls, listed, "{limit}");
            let first: Vec<usize> = hits.iter().take(3).map(|hit| hit.chapter).collect();
            assert_eq!(first, &[0, 1, 2][..listed.min(3)], "{limit}");
        }
    }

    #[test]
    fn a_sample_is_the_same_text_as_before() {
        let tail = "word ".repeat(60);
        for (plain, word, expected) in [
            ("Short text.".to_owned(), "short", "Short text.".to_owned()),
            (
                format!("needle {tail}"),
                "needle",
                format!("needle{}\u{2026}", " word".repeat(28)),
            ),
            (
                format!(
                    "{}needle{}",
                    "w\u{f6}rd ".repeat(60),
                    " tail".repeat(60)
                ),
                "needle",
                format!(
                    "\u{2026}{}needle{}\u{2026}",
                    "w\u{f6}rd ".repeat(9),
                    " tail".repeat(18)
                ),
            ),
            (
                format!("{tail}needle"),
                "needle",
                format!("\u{2026}{}needle", "word ".repeat(9)),
            ),
            (
                format!("\u{130}stanbul {tail}needle"),
                "needle",
                format!("\u{130}stanbul{}\u{2026}", " word".repeat(28)),
            ),
            (
                "Terms used.".to_owned(),
                "glossary",
                "Terms used.".to_owned(),
            ),
            ("word ".repeat(30), "word", "word ".repeat(30)),
            (
                format!("{}x", "word ".repeat(30)),
                "word",
                format!("{}word\u{2026}", "word ".repeat(29)),
            ),
            (String::new(), "x", String::new()),
        ] {
            let cut = snippet(&section_text(&plain), &[word.to_owned()]);
            assert_eq!(cut, expected, "{plain:?}");
        }
    }

    #[test]
    fn a_short_or_empty_query_finds_nothing() {
        let manual = manual();
        assert_eq!(search_in(&manual, "", 10).len(), 0);
        assert_eq!(search_in(&manual, "   ", 10).len(), 0);
        assert_eq!(search_in(&manual, "t", 10).len(), 0);
    }

    #[test]
    fn matching_ignores_case_and_needs_every_word() {
        let manual = manual();
        let hits = search_in(&manual, "MASTS tier", 10);
        let places: Vec<(usize, usize)> = hits.iter().map(|h| (h.chapter, h.section)).collect();
        // Only the two sections that hold both words.
        assert_eq!(places.len(), 2);
        assert!(places.contains(&(0, 0)) && places.contains(&(1, 0)));
        assert_eq!(search_in(&manual, "masts nonsense", 10).len(), 0);
    }

    #[test]
    fn a_heading_match_ranks_above_a_text_match() {
        let manual = manual();
        let hits = search_in(&manual, "tier form", 10);
        // "Tier form" (chapter two) has the phrase in its heading and the most uses.
        assert_eq!((hits[0].chapter, hits[0].section), (1, 1));
        assert!(hits.windows(2).all(|pair| pair[0].score >= pair[1].score));
    }

    #[test]
    fn the_hit_limit_is_respected() {
        let manual = manual();
        assert_eq!(search_in(&manual, "tier", 2).len(), 2);
        assert_eq!(search_in(&manual, "tier", 0).len(), 0);
    }

    #[test]
    fn a_snippet_shows_the_text_around_the_match() {
        let long = format!("{} needle {}", "word ".repeat(60), "tail ".repeat(60));
        let manual = [ManualChapter::from_source("x", &format!("# T\n\n{long}\n"))];
        let hits = search_in(&manual, "needle", 5);
        assert_eq!(hits.len(), 1);
        let snippet = &hits[0].snippet;
        assert!(snippet.contains("needle"), "{snippet}");
        assert!(snippet.starts_with('\u{2026}') && snippet.ends_with('\u{2026}'));
        assert!(snippet.chars().count() <= SNIPPET_CHARS + 2);
    }

    #[test]
    fn a_title_only_match_gets_the_start_of_the_text() {
        let manual = [ManualChapter::from_source(
            "x",
            "# T\n\n## Glossary\n\nTerms used throughout.\n",
        )];
        let hits = search_in(&manual, "glossary", 5);
        assert_eq!(hits[0].snippet, "Terms used throughout.");
    }

    #[test]
    fn the_real_manual_answers_a_real_question() {
        let hits = search("tier form", 50);
        assert_ne!(hits.len(), 0);
        let chapters = manual::chapters();
        let top = &hits[0];
        let title = &chapters[top.chapter].parsed.sections[top.section].title;
        assert!(title.to_lowercase().contains("tier form"), "{title}");
        assert_eq!(search("zzzzqqqq-not-in-the-manual", 5).len(), 0);
    }

    #[test]
    fn the_real_manual_lists_at_least_six_facet_sections() {
        let hits = search("facet", 50);
        assert!(
            hits.len() >= 6,
            "the manual holds only {} sections about facets",
            hits.len()
        );
    }
}
