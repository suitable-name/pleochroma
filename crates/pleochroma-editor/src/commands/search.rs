//! Fuzzy search over the command table.
//!
//! A query is split into words. Every word must match somewhere in a command's title,
//! keywords or category, as a case-insensitive subsequence: `nd` finds "New Design...",
//! `png` finds "Export Diagram (PNG)...". Matches score higher when the letters sit in one
//! run, when they start words, and when they are found in the title rather than in a
//! keyword. The listing is stable: equal scores keep the table's order.
//!
//! An empty query lists the recently used commands first (most recent first), then every
//! other command by category and title.

use std::{
    cmp::Reverse,
    collections::hash_map::DefaultHasher,
    hash::{Hash, Hasher},
};

/// What the search looks at for one command.
#[derive(Debug, Clone, Copy)]
pub struct Entry<'a> {
    /// The command's stable id, matched against the recent list.
    pub id: &'a str,
    /// The title shown in the palette.
    pub title: &'a str,
    /// Extra words that also match.
    pub keywords: &'a str,
    /// The category label, which also matches.
    pub category: &'a str,
}

/// Points for every matched letter.
const BASE: i32 = 16;
/// Extra points when a matched letter starts a word.
const WORD_START: i32 = 20;
/// Extra points when a matched letter directly follows the previous matched letter.
const CONSECUTIVE: i32 = 18;
/// Points lost for each letter skipped between two matched letters, up to [`GAP_CAP`].
const GAP: i32 = 2;
/// The most letters a skipped stretch can cost.
const GAP_CAP: usize = 6;
/// Points lost for each letter before the first match, up to [`LEADING_CAP`].
const LEADING: i32 = 1;
/// The most letters the leading stretch can cost.
const LEADING_CAP: usize = 8;
/// Extra points when the whole word appears as one unbroken run.
const RUN_BONUS: i32 = 30;
/// Extra points when that run starts a word.
const RUN_AT_WORD_START: i32 = 40;
/// Extra points when that run is at the very start of the field.
const RUN_AT_START: i32 = 20;

/// How much a match in each field counts. The title outweighs a keyword, which outweighs
/// the category.
const TITLE_WEIGHT: i32 = 10;
const KEYWORD_WEIGHT: i32 = 6;
const CATEGORY_WEIGHT: i32 = 5;

/// The most recently used commands the palette remembers.
pub const RECENT_LIMIT: usize = 8;

fn fold(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// The two score rows of [`score_word_in`], kept between calls so a query allocates them
/// once, not once per letter.
#[derive(Default)]
struct Rows {
    best: Vec<Option<i32>>,
    next: Vec<Option<i32>>,
}

/// The best earlier score a letter at `j` can follow: the letter just before it counts as
/// consecutive, a gap of at most [`GAP_CAP`] skipped letters is looked at exactly, and any
/// farther start costs the capped gap, so `far` (the best of those, as a prefix maximum)
/// stands for all of them.
fn best_before(best: &[Option<i32>], j: usize, i: usize, far: Option<i32>) -> Option<i32> {
    let cap = i32::try_from(GAP_CAP).unwrap_or(0);
    let consecutive = best[j - 1].map(|prior| prior + CONSECUTIVE);
    let near_from = (j - 1).saturating_sub(GAP_CAP).max(i - 1);
    let near = (near_from..j - 1).filter_map(|k| {
        let skipped = i32::try_from(j - k - 1).unwrap_or(cap);
        Some(best[k]? - GAP * skipped)
    });
    let far = far.map(|prior| prior - GAP * cap);
    near.chain(consecutive).chain(far).max()
}

/// The best score for matching `word` as a subsequence of the folded field `hay`, or `None`
/// when it does not match. `word` is already folded to lower case. The work is
/// O(letters x field length) for a fixed [`GAP_CAP`].
fn score_word_in(word: &[char], hay: &[char], rows: &mut Rows) -> Option<i32> {
    let (m, n) = (word.len(), hay.len());
    if m == 0 || m > n {
        return None;
    }
    let starts_word =
        |j: usize| -> bool { j == 0 || hay.get(j - 1).is_none_or(|prev| !prev.is_alphanumeric()) };

    // best[j]: the best score of matching the word so far with its latest letter at hay[j].
    rows.best.clear();
    rows.best.resize(n, None);
    for (i, &letter) in word.iter().enumerate() {
        rows.next.clear();
        rows.next.resize(n, None);
        // The best earlier score at least GAP_CAP + 1 letters before the current position.
        let mut far: Option<i32> = None;
        for j in i..n {
            if j > GAP_CAP && j - 1 - GAP_CAP >= i.saturating_sub(1) {
                far = far.max(rows.best[j - 1 - GAP_CAP]);
            }
            if hay[j] != letter {
                continue;
            }
            let mut here = BASE + if starts_word(j) { WORD_START } else { 0 };
            let before = if i == 0 {
                let skipped = i32::try_from(j.min(LEADING_CAP)).unwrap_or(0);
                Some(-LEADING * skipped)
            } else {
                // `j >= i >= 1` here, so `j - 1` exists.
                best_before(&rows.best, j, i, far)
            };
            if let Some(before) = before {
                here += before;
                rows.next[j] = Some(here);
            }
        }
        std::mem::swap(&mut rows.best, &mut rows.next);
    }
    let mut score = rows.best.iter().copied().flatten().max()?;

    // An unbroken run beats the same letters scattered across the field.
    if let Some(at) = hay.windows(m).position(|window| window == word) {
        score += RUN_BONUS;
        if starts_word(at) {
            score += RUN_AT_WORD_START;
        }
        if at == 0 {
            score += RUN_AT_START;
        }
    }
    Some(score)
}

/// An entry's three fields, folded to lower case once.
struct Folded {
    title: Vec<char>,
    keywords: Vec<char>,
    category: Vec<char>,
}

impl Folded {
    fn new(entry: &Entry<'_>) -> Self {
        let fold_all = |text: &str| text.chars().map(fold).collect();
        Self {
            title: fold_all(entry.title),
            keywords: fold_all(entry.keywords),
            category: fold_all(entry.category),
        }
    }
}

/// The query's words, each folded to lower case once.
fn fold_words(query: &str) -> Vec<Vec<char>> {
    query
        .split_whitespace()
        .map(|word| word.chars().map(fold).collect())
        .collect()
}

/// The score of one query word against an entry, or `None` when it matches nowhere.
fn score_word(word: &[char], entry: &Folded, rows: &mut Rows) -> Option<i32> {
    // A short title beats a long one with the same match, so "Save" ranks above "Save As...".
    let title = score_word_in(word, &entry.title, rows).map(|score| {
        let length = i32::try_from(entry.title.len()).unwrap_or(0);
        (score - length / 2) * TITLE_WEIGHT
    });
    let keywords = score_word_in(word, &entry.keywords, rows).map(|score| score * KEYWORD_WEIGHT);
    let category = score_word_in(word, &entry.category, rows).map(|score| score * CATEGORY_WEIGHT);
    [title, keywords, category].into_iter().flatten().max()
}

/// The score of the folded `words` against a folded entry; `None` when a word matches nothing.
fn score_folded(words: &[Vec<char>], entry: &Folded, rows: &mut Rows) -> Option<i32> {
    words
        .iter()
        .map(|word| score_word(word, entry, rows))
        .sum::<Option<i32>>()
}

/// The order for an empty query: `recent` first, then everything by category and title.
fn browse_order(entries: &[Entry<'_>], recent: &[&str]) -> Vec<usize> {
    let mut order: Vec<usize> = recent
        .iter()
        .filter_map(|id| entries.iter().position(|entry| entry.id == *id))
        .collect();
    let mut rest: Vec<usize> = (0..entries.len())
        .filter(|index| !order.contains(index))
        .collect();
    rest.sort_by(|&a, &b| {
        (entries[a].category, entries[a].title).cmp(&(entries[b].category, entries[b].title))
    });
    order.extend(rest);
    order
}

/// A fingerprint of everything the search reads from `entries`; another command set (or a
/// retitled command) gives another value.
fn signature_of(entries: &[Entry<'_>]) -> u64 {
    let mut hasher = DefaultHasher::new();
    entries.len().hash(&mut hasher);
    for entry in entries {
        entry.id.hash(&mut hasher);
        entry.title.hash(&mut hasher);
        entry.keywords.hash(&mut hasher);
        entry.category.hash(&mut hasher);
    }
    hasher.finish()
}

/// Ranks the commands for a query, reusing what a keystroke can.
///
/// The folded fields of every command are kept until the command set changes, and the
/// score rows are kept between calls. The palette owns one for its session, so a
/// keystroke folds only the query.
#[derive(Default)]
pub struct Ranker {
    signature: Option<u64>,
    folded: Vec<Folded>,
    rows: Rows,
    /// How many times the commands were folded.
    folds: usize,
}

impl Ranker {
    /// Folds `entries` again when they are not the set the cache was made for.
    fn sync(&mut self, entries: &[Entry<'_>]) {
        let signature = signature_of(entries);
        if self.signature != Some(signature) || self.folded.len() != entries.len() {
            self.folded = entries.iter().map(Folded::new).collect();
            self.signature = Some(signature);
            self.folds += 1;
        }
    }

    /// The order to list `entries` in for `query`, as indices into `entries`, reusing the
    /// folded commands while `entries` stays the same set.
    ///
    /// A non-empty query keeps only the entries it matches, best first, with ties in table
    /// order. An empty query lists `recent` ids first (the slice is most recent first; ids
    /// that are not in `entries` are skipped), then every other entry by category and title.
    #[must_use]
    pub fn rank(&mut self, query: &str, entries: &[Entry<'_>], recent: &[&str]) -> Vec<usize> {
        if query.split_whitespace().next().is_none() {
            return browse_order(entries, recent);
        }
        self.sync(entries);
        let words = fold_words(query);
        let mut scored: Vec<(usize, i32)> = Vec::new();
        for (index, folded) in self.folded.iter().enumerate() {
            if let Some(points) = score_folded(&words, folded, &mut self.rows) {
                scored.push((index, points));
            }
        }
        // `sort_by_key` is stable, so equal scores keep the table's order.
        scored.sort_by_key(|&(_, points)| Reverse(points));
        scored.into_iter().map(|(index, _)| index).collect()
    }
}

#[cfg(test)]
mod tests;
