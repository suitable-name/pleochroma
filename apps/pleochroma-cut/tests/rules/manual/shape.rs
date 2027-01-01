//! The shape of the manual: its contents page, the case of its headings and no figure that is
//! only a comment.

use pleochroma_rules::{Breach, flat};

/// The words a heading writes in lower case inside itself.
const SMALL: &[&str] = &[
    "a", "an", "and", "as", "at", "but", "by", "for", "from", "in", "into", "nor", "of", "on", "or",
    "per", "the", "to", "vs", "via", "with",
];

/// The note of an author where a picture is still missing.
const FIGURE_NOTE: &str = "<!-- figure:";

/// What is wrong with the contents page `contents`, given the stem and title of every chapter
/// and appendix in reading order.
pub fn contents_problems(contents: &str, chapters: &[(&str, &str)]) -> Vec<String> {
    let listed = contents_links(contents);
    let mut problems = Vec::new();
    for (at, (stem, text)) in listed.iter().enumerate() {
        let Some(&(_, title)) = chapters.iter().find(|(known, _)| known == stem) else {
            problems.push(format!("{stem}: no such chapter"));
            continue;
        };
        let title = link_title(title);
        match listed[..at].iter().filter(|(other, _)| other == stem).count() {
            0 if title != text => problems.push(format!(
                "{stem}: the link reads \"{text}\", the title is \"{title}\""
            )),
            1 => problems.push(format!("{stem}: listed twice")),
            _ => {}
        }
    }
    let place = |stem: &str| listed.iter().position(|(listed, _)| listed == stem);
    for &(stem, _) in chapters {
        if place(stem).is_none() {
            problems.push(format!("{stem}: not listed"));
        }
    }
    for pair in chapters.windows(2) {
        let (before, stem) = (pair[0].0, pair[1].0);
        if let (Some(first), Some(second)) = (place(before), place(stem))
            && second < first
        {
            problems.push(format!("{stem}: listed before {before}"));
        }
    }
    problems
}

/// The stem and text of every link below the heading `## Contents`, up to the next heading of
/// level 1 or 2.
fn contents_links(contents: &str) -> Vec<(String, String)> {
    let mut lines = contents.lines();
    let _heading = lines.by_ref().find(|line| line.trim_end() == "## Contents");
    let body: Vec<&str> = lines
        .take_while(|line| !line.starts_with("# ") && !line.starts_with("## "))
        .collect();
    let body = flat(&body.join(" "));
    let mut found = Vec::new();
    for (at, _) in body.match_indices("](") {
        let Some(open) = body[..at].rfind('[') else {
            continue;
        };
        let Some((target, _)) = body[at + 2..].split_once(')') else {
            continue;
        };
        let file = target.split('#').next().unwrap_or(target);
        let stem = file.strip_suffix(".md").unwrap_or(file);
        found.push((stem.to_owned(), flat(&body[open + 1..at])));
    }
    found
}

/// A chapter's title without its number; an appendix keeps the whole title.
fn link_title(title: &str) -> &str {
    title
        .split_once(". ")
        .filter(|(number, _)| !number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .map_or(title, |(_, rest)| rest)
}

/// The heading lines of a chapter outside its code fences: the line number and the title.
pub fn heading_lines(source: &str) -> Vec<(usize, &str)> {
    let mut found = Vec::new();
    let mut fenced = false;
    for (index, line) in source.lines().enumerate() {
        let start = line.trim_start();
        if start.starts_with("```") || start.starts_with("~~~") {
            fenced = !fenced;
            continue;
        }
        let after = line.trim_start_matches('#');
        if !fenced
            && after.len() < line.len()
            && let Some(title) = after.strip_prefix(' ')
        {
            found.push((index + 1, title.trim()));
        }
    }
    found
}

/// One word of a heading.
struct Word {
    start: usize,
    end: usize,
    /// Whether the word starts inside a code span or a quoted text.
    spanned: bool,
    /// Whether a colon or a dash stands before the word.
    after_break: bool,
}

fn words_of(title: &str) -> Vec<Word> {
    let mut words = Vec::new();
    let mut open: Option<(usize, bool)> = None;
    let (mut code, mut quoted, mut broken) = (false, false, false);
    for (at, ch) in title.char_indices().chain([(title.len(), ' ')]) {
        let dash = matches!(ch, '\u{2014}' | '\u{2013}');
        if ch.is_whitespace() || dash {
            if let Some((start, spanned)) = open.take() {
                words.push(Word {
                    start,
                    end: at,
                    spanned,
                    after_break: broken,
                });
                broken = title[start..at].ends_with(':');
            }
            broken |= dash;
            continue;
        }
        if open.is_none() {
            open = Some((at, code || quoted));
        }
        if ch == '`' {
            code = !code;
        } else if ch == '"' && !code {
            quoted = !quoted;
        }
    }
    words
}

/// The title as it should read in Title Case, or `None` when it reads so already.
pub fn heading_problem(title: &str) -> Option<String> {
    let words = words_of(title);
    let numbered = |word: &Word| title[word.start..].starts_with(|ch: char| ch.is_ascii_digit());
    let first = words.iter().position(|word| !numbered(word));
    let mut fixed = String::new();
    let mut copied = 0;
    for (index, word) in words.iter().enumerate() {
        let text = &title[word.start..word.end];
        let letter_before_colon = text.chars().count() == 2 && text.ends_with(':');
        if word.spanned || letter_before_colon || !text.starts_with(char::is_alphabetic) {
            continue;
        }
        let part = text.split('-').next().unwrap_or(text);
        let core = part.trim_end_matches([':', ',', ';', '?', '!', '.', ')']);
        let edge = word.after_break || first == Some(index) || index + 1 == words.len();
        let lower = core.to_lowercase();
        let wanted = if !edge && SMALL.contains(&lower.as_str()) {
            lower
        } else {
            capitalized(core)
        };
        if wanted != core {
            fixed.push_str(&title[copied..word.start]);
            fixed.push_str(&wanted);
            copied = word.start + core.len();
        }
    }
    (copied > 0).then(|| fixed + &title[copied..])
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

/// The headings of one chapter that are not in Title Case, and its figure notes.
pub fn shape_breaches(rule: &'static str, stem: &str, source: &str) -> Vec<Breach> {
    let breach = |line: usize, text: &str| Breach {
        path: format!("docs/manual/{stem}.md"),
        line,
        rule,
        text: text.to_owned(),
        words: Vec::new(),
    };
    let mut found: Vec<Breach> = heading_lines(source)
        .into_iter()
        .filter(|(_, title)| heading_problem(title).is_some())
        .map(|(line, title)| breach(line, title))
        .collect();
    found.extend(
        source
            .lines()
            .enumerate()
            .filter(|(_, line)| line.contains(FIGURE_NOTE))
            .map(|(index, line)| breach(index + 1, line.trim())),
    );
    found
}
