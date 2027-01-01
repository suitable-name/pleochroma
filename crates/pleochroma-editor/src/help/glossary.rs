//! The glossary: Appendix A of the manual, read as a list of terms.
//!
//! Each entry of the appendix is one paragraph, `**Term** — what it means.` This module
//! holds the pure functions every front end shares: reading a parsed chapter as entries,
//! looking one term up and filtering the list. A front end that embeds the manual in its
//! own crate keeps its own stored list and its lookup over that list.
//!
//! [`without_chapter_references`] strips the manual's chapter citations for a front end
//! without the manual.

use super::markdown::{BlockKind, Chapter, plain_text};

/// One term of the glossary.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlossaryEntry {
    /// The term as the appendix prints it, e.g. `Refractive index (RI)`.
    pub term: String,
    /// The explanation, as inline Markdown.
    pub text: String,
    /// The explanation without formatting marks.
    pub plain: String,
    /// Every name the term answers to, lower case: the whole term, each part of
    /// `Detach / Reattach`, and the words inside and outside brackets.
    pub aliases: Vec<String>,
    /// `plain` in lower case, for filtering.
    lower: String,
}

impl GlossaryEntry {
    /// The first sentence of the explanation, shortened to fit a tooltip.
    #[must_use]
    pub fn summary(&self) -> String {
        const LIMIT: usize = 160;
        let sentence_end = self
            .plain
            .match_indices(". ")
            .next()
            .map_or(self.plain.len(), |(at, _)| at + 1);
        let sentence = &self.plain[..sentence_end];
        if sentence.chars().count() <= LIMIT {
            return sentence.to_owned();
        }
        let cut: String = sentence.chars().take(LIMIT).collect();
        let cut = cut.rsplit_once(' ').map_or(cut.as_str(), |(head, _)| head);
        format!("{cut}\u{2026}")
    }

    /// Removes the manual's chapter references from `text` and `plain`, keeping the
    /// lower-case search text in step, for a front end without the manual.
    pub fn strip_chapter_references(&mut self) {
        self.text = without_chapter_references(&self.text);
        self.plain = plain_text(&self.text);
        self.lower = self.plain.to_lowercase();
    }
}

/// Reads the entries of the glossary chapter.
///
/// An entry is every top-level paragraph that opens with a bold term followed by a dash.
/// The appendix's introductory notes open with a bold phrase too, but no dash follows it,
/// so they are left out.
#[must_use]
pub fn parse_glossary(chapter: &Chapter) -> Vec<GlossaryEntry> {
    chapter
        .blocks
        .iter()
        .filter(|block| block.kind == BlockKind::Paragraph && block.indent == 0)
        .filter_map(|block| entry_of(&block.text))
        .collect()
}

fn entry_of(paragraph: &str) -> Option<GlossaryEntry> {
    let rest = paragraph.strip_prefix("**")?;
    let (term, after) = rest.split_once("**")?;
    let after = after.trim_start();
    let text = ["\u{2014}", "\u{2013}", "--", "- "]
        .iter()
        .find_map(|dash| after.strip_prefix(dash))?
        .trim();
    let term = term.trim();
    if term.is_empty() || text.is_empty() {
        return None;
    }
    let plain = plain_text(text);
    Some(GlossaryEntry {
        term: term.to_owned(),
        text: text.to_owned(),
        aliases: aliases_of(term),
        lower: plain.to_lowercase(),
        plain,
    })
}

/// Every name a term answers to, lower case.
fn aliases_of(term: &str) -> Vec<String> {
    let lower = term.trim().to_lowercase();
    let mut aliases: Vec<String> = Vec::new();
    let mut add = |name: &str| {
        let name = name.trim();
        if !name.is_empty() && !aliases.iter().any(|alias| alias == name) {
            aliases.push(name.to_owned());
        }
    };
    add(&lower);
    for part in lower.split(" / ") {
        add(part);
        if let Some((outside, inside)) = part.split_once('(') {
            add(outside);
            add(inside.trim_end_matches(')'));
        }
    }
    aliases
}

/// The entry for `term` in any list of entries: any of its names, in any case, singular
/// or plural (`RI`, `tiers`, `Reattach`).
#[must_use]
pub fn lookup_in<'a>(entries: &'a [GlossaryEntry], term: &str) -> Option<&'a GlossaryEntry> {
    let wanted = term.trim().to_lowercase();
    if wanted.is_empty() {
        return None;
    }
    let singular = wanted.strip_suffix('s');
    entries.iter().find(|entry| {
        entry.aliases.iter().any(|alias| {
            alias.as_str() == wanted || singular.is_some_and(|singular| alias.as_str() == singular)
        })
    })
}

/// The entries that match `query`, best first; [`filter_indices`] says how they are ranked.
#[must_use]
pub fn filter<'a>(entries: &'a [GlossaryEntry], query: &str) -> Vec<&'a GlossaryEntry> {
    filter_indices(entries, query)
        .into_iter()
        .map(|at| &entries[at])
        .collect()
}

/// The positions of the entries that match `query`, best first.
///
/// An empty query lists everything in the appendix's order. A term whose name is the query
/// ranks first, then names that start with it, names that contain it, and last
/// explanations that mention it.
#[must_use]
pub fn filter_indices(entries: &[GlossaryEntry], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return (0..entries.len()).collect();
    }
    let mut ranked: Vec<(u8, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(at, entry)| rank(entry, &query).map(|rank| (rank, at)))
        .collect();
    // A stable sort keeps the appendix's order among equal ranks.
    ranked.sort_by_key(|&(rank, _)| rank);
    ranked.into_iter().map(|(_, at)| at).collect()
}

fn rank(entry: &GlossaryEntry, query: &str) -> Option<u8> {
    if entry.aliases.iter().any(|alias| alias == query) {
        Some(0)
    } else if entry.aliases.iter().any(|alias| alias.starts_with(query)) {
        Some(1)
    } else if entry.aliases.iter().any(|alias| alias.contains(query)) {
        Some(2)
    } else if entry.lower.contains(query) {
        Some(3)
    } else {
        None
    }
}

/// `text` without its references to the manual's chapters, for a front end without the
/// manual.
///
/// A parenthesized group whose content starts with `Chapter` (`(Chapter 26)`,
/// `(Chapters 2 and 6)`, `(Chapter 4; Chapter 13, "Picked corner")`) is removed with the
/// space before it; nested parentheses inside the group count toward its balance. In any
/// other parenthesized group, a top-level comma-separated item that starts with a chapter
/// citation is dropped (`(see *Picked corner*, Chapter 4)` becomes `(see *Picked corner*)`),
/// and a group with no other item is removed. Every sentence that cites a chapter (`See
/// Chapter 23.`, `... is in Chapter 2, "How the Figures Are Measured".`) is removed
/// as well. The result has no double spaces and no space before punctuation.
#[must_use]
pub fn without_chapter_references(text: &str) -> String {
    let without_groups = remove_chapter_groups(text);
    let without_sentences = remove_chapter_sentences(&without_groups);
    tidy_spacing(&without_sentences)
}

/// `text` without every parenthesized group that starts with `Chapter` or carries a chapter
/// citation as a comma-separated item, and without the space just before a removed group.
fn remove_chapter_groups(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        if chars[at] == '('
            && let Some(close) = matching_paren(&chars, at)
            && let Some(kept) = group_without_chapter_items(&chars, at, close)
        {
            if kept.is_empty() && out.ends_with(' ') {
                out.pop();
            } else if !kept.is_empty() {
                out.push('(');
                out.push_str(&kept);
                out.push(')');
            }
            at = close + 1;
            continue;
        }
        out.push(chars[at]);
        at += 1;
    }
    out
}

/// The replacement for the parenthesized group `chars[open..=close]` when it carries a
/// chapter citation, or `None` when it stays as written.
///
/// A group whose content starts with `Chapter` goes entirely (an empty replacement). In any
/// other group, top-level comma-separated items that start with a chapter citation are
/// dropped: `(see *Picked corner*, Chapter 4)` keeps `see *Picked corner*`.
fn group_without_chapter_items(chars: &[char], open: usize, close: usize) -> Option<String> {
    if starts_with_word(chars, open + 1, "Chapter") {
        return Some(String::new());
    }
    let items = comma_items(chars, open, close);
    let cites_chapter = |(start, end): (usize, usize)| {
        let first = trim_start_index(chars, start, end);
        first < end && starts_with_chapter_citation(chars, first)
    };
    if !items.iter().copied().any(cites_chapter) {
        return None;
    }
    let kept: Vec<String> = items
        .iter()
        .copied()
        .filter(|&item| !cites_chapter(item))
        .map(|(start, end)| chars[start..end].iter().collect::<String>())
        .collect();
    Some(kept.join(","))
}

/// The top-level comma-separated items of the parenthesized group `chars[open..=close]`, as
/// `(start, end)` index ranges; commas inside nested parentheses stay inside their item.
fn comma_items(chars: &[char], open: usize, close: usize) -> Vec<(usize, usize)> {
    let mut items = Vec::new();
    let mut depth = 0usize;
    let mut start = open + 1;
    for (index, &c) in chars.iter().enumerate().take(close).skip(open + 1) {
        match c {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                items.push((start, index));
                start = index + 1;
            }
            _ => {}
        }
    }
    items.push((start, close));
    items
}

/// The first index in `start..end` of a non-whitespace character, or `end` when all of it is
/// white space.
fn trim_start_index(chars: &[char], start: usize, end: usize) -> usize {
    (start..end)
        .find(|&index| !chars[index].is_whitespace())
        .unwrap_or(end)
}

/// The index of the `)` that closes the `(` at `open`, counting nested pairs; `None` when
/// the group never closes.
fn matching_paren(chars: &[char], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (at, &c) in chars.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether `word` sits in `chars` starting at `at`.
fn starts_with_word(chars: &[char], at: usize, word: &str) -> bool {
    (at..)
        .zip(word.chars())
        .all(|(index, expected)| chars.get(index) == Some(&expected))
}

/// Whether `chars` at `at` begin a chapter citation: `Chapter` or `Chapters` followed by
/// white space and a number.
fn starts_with_chapter_citation(chars: &[char], at: usize) -> bool {
    const CHAPTER: &str = "Chapter";
    if !starts_with_word(chars, at, CHAPTER) {
        return false;
    }
    let mut index = at + CHAPTER.chars().count();
    if chars.get(index) == Some(&'s') {
        index += 1;
    }
    let gap = chars[index..]
        .iter()
        .take_while(|c| c.is_whitespace())
        .count();
    gap > 0 && chars.get(index + gap).is_some_and(char::is_ascii_digit)
}

/// Whether `c` ends a sentence when it is a `.`, `!` or `?`.
const fn is_sentence_terminator(c: char) -> bool {
    matches!(c, '.' | '!' | '?')
}

/// Whether `c` can be part of a word.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether the `.`, `!` or `?` at `at` ends a sentence: closing quotes or brackets, white
/// space, then an upper-case letter or the end of the text follow it. A full stop inside an
/// abbreviation before a number or a lower-case word (`et al. 2004`) does not end a sentence.
fn closes_sentence(chars: &[char], at: usize) -> bool {
    if !chars.get(at).is_some_and(|&c| is_sentence_terminator(c)) {
        return false;
    }
    let mut index = at + 1;
    while chars
        .get(index)
        .is_some_and(|c| matches!(c, '"' | '\'' | ')' | ']' | '\u{201D}' | '\u{2019}'))
    {
        index += 1;
    }
    if index >= chars.len() {
        return true;
    }
    if !chars[index].is_whitespace() {
        return false;
    }
    chars[index..]
        .iter()
        .find(|c| !c.is_whitespace())
        .is_none_or(|&next| {
            next.is_uppercase() || matches!(next, '"' | '\'' | '\u{201C}' | '\u{2018}' | '(')
        })
}

/// The index just past the sentence that starts at `at`: its closing `.`, `!` or `?`, or the
/// end of the text when it has none.
fn sentence_end(chars: &[char], at: usize) -> usize {
    let mut index = at;
    while let Some(&c) = chars.get(index) {
        index += 1;
        if is_sentence_terminator(c) && closes_sentence(chars, index - 1) {
            break;
        }
    }
    index
}

/// Whether the sentence starting at `at` cites a chapter of the manual.
fn sentence_cites_chapter(chars: &[char], at: usize) -> bool {
    let end = sentence_end(chars, at);
    (at..end).any(|index| {
        (index == 0 || !is_word_char(chars[index - 1]))
            && starts_with_chapter_citation(chars, index)
    })
}

/// `text` without every sentence that cites a chapter (`See Chapter 23.`,
/// `... is in Chapter 11.`).
fn remove_chapter_sentences(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut sentence_start = true;
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c.is_whitespace() {
            out.push(c);
            at += 1;
        } else if sentence_start && sentence_cites_chapter(&chars, at) {
            if out.ends_with(' ') {
                out.pop();
            }
            at = sentence_end(&chars, at);
            sentence_start = true;
        } else {
            out.push(c);
            at += 1;
            sentence_start = closes_sentence(&chars, at - 1);
        }
    }
    out
}

/// `text` with runs of spaces collapsed, no space before punctuation, and no white space
/// at either end.
fn tidy_spacing(text: &str) -> String {
    let mut collapsed = String::with_capacity(text.len());
    for c in text.chars() {
        if c == ' ' && collapsed.ends_with(' ') {
            continue;
        }
        collapsed.push(c);
    }
    let mut out = String::with_capacity(collapsed.len());
    let mut chars = collapsed.chars().peekable();
    while let Some(c) = chars.next() {
        if c == ' ' && chars.peek().is_some_and(|&next| is_punctuation(next)) {
            continue;
        }
        out.push(c);
    }
    out.trim().to_owned()
}

/// Punctuation that takes no space before it.
const fn is_punctuation(c: char) -> bool {
    matches!(c, '.' | ',' | ';' | ':' | '!' | '?' | ')' | ']')
}

#[cfg(test)]
mod tests;
