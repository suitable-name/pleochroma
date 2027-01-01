//! The texts the program joins at run time.
//!
//! A phrase is the list of the fixed parts of one text, in order. What stands between two parts
//! is filled in while the program runs.

use pleochroma_rules::SourceText;

use super::normalized;

/// The marks of Slint code that part two texts: the arms of a choice, the rows of a list and
/// the statements of a handler.
const SEPARATORS: &[char] = &['?', ':', ',', ';', '{', '}'];

/// The fixed parts of one Rust literal.
pub(super) fn of_literal(text: &str) -> Vec<String> {
    parts_of([text])
}

/// The phrases of a piece of Slint code. The literals between two separators are one phrase; a
/// literal inside the `\{..}` of another one is a phrase of its own.
pub(super) fn of_slint(code: &str) -> Vec<Vec<String>> {
    let Some(source) = SourceText::new("value.slint", code) else {
        return Vec::new();
    };
    let literals = source.literals();
    let inside_a_literal = |at: usize| literals.iter().any(|literal| literal.span.contains(&at));
    let cuts: Vec<usize> = source
        .text()
        .char_indices()
        .zip(source.code().chars())
        .filter(|&((at, _), shown)| SEPARATORS.contains(&shown) && !inside_a_literal(at))
        .map(|((at, _), _)| at)
        .collect();
    let mut pieces: Vec<Vec<&str>> = vec![Vec::new(); cuts.len() + 1];
    let mut nested = Vec::new();
    let mut end = 0;
    for literal in &literals {
        if literal.span.start < end {
            nested.push(of_literal(&literal.text));
            continue;
        }
        end = literal.span.end;
        pieces[cuts.partition_point(|&cut| cut < literal.span.start)].push(&literal.text);
    }
    pieces
        .into_iter()
        .map(parts_of)
        .chain(nested)
        .filter(|phrase| !phrase.is_empty())
        .collect()
}

fn parts_of<'t>(texts: impl IntoIterator<Item = &'t str>) -> Vec<String> {
    texts
        .into_iter()
        .flat_map(cut_at_fields)
        .map(|part| normalized(&part))
        .filter(|part| !part.is_empty())
        .collect()
}

/// A text cut at each `{..}`, a value that is filled in. A doubled brace is a brace.
fn cut_at_fields(text: &str) -> Vec<String> {
    let mut parts = Vec::new();
    let mut part = String::new();
    let mut depth = 0_usize;
    let mut chars = text.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '{' | '}' if depth == 0 && chars.next_if_eq(&ch).is_some() => part.push(ch),
            '{' => {
                if depth == 0 {
                    parts.push(std::mem::take(&mut part));
                }
                depth += 1;
            }
            '}' if depth > 0 => depth -= 1,
            _ if depth == 0 => part.push(ch),
            _ => {}
        }
    }
    parts.push(part);
    parts
}

/// Whether a quote has a fixed part with a letter in it; without one no text says it.
pub(super) fn has_fixed_letters(quote: &str) -> bool {
    fixed_parts(quote).iter().any(|part| letters(part) > 0)
}

/// Whether a phrase says a quote: the quote is the phrase or most of it, or the quote is an
/// example of the phrase with values where the program fills them in.
pub(super) fn fits(phrase: &[String], quote: &str) -> bool {
    let held: usize = phrase.iter().map(|part| letters(part)).sum();
    let quoted = letters(quote);
    let example = 2 * held >= quoted && in_order(phrase.iter().map(String::as_str), quote);
    example || (2 * quoted >= held && is_most_of(phrase, quote, held))
}

/// Whether the fixed parts of the quote stand in the phrase and hold half of its letters.
fn is_most_of(phrase: &[String], quote: &str, held: usize) -> bool {
    let parts = fixed_parts(quote);
    if 2 * parts.iter().map(|part| letters(part)).sum::<usize>() < held {
        return false;
    }
    let joined = phrase
        .iter()
        .flat_map(|part| cut_at_numbers(part))
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    in_order(parts, &joined)
}

/// The parts of a quote beside its placeholders, its `...` and its numbers.
fn fixed_parts(quote: &str) -> Vec<&str> {
    quote
        .split('\u{2039}')
        .enumerate()
        .map(|(at, piece)| match piece.split_once('\u{203a}') {
            Some((_, after)) if at > 0 => after,
            _ => piece,
        })
        .flat_map(|piece| piece.split("..."))
        .flat_map(cut_at_numbers)
        .map(str::trim)
        .filter(|part| !part.is_empty())
        .collect()
}

/// A text cut at each number: digits, with `.` or `,` between digits.
fn cut_at_numbers(text: &str) -> Vec<&str> {
    let bytes = text.as_bytes();
    let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let mut parts = Vec::new();
    let mut start = 0;
    let mut at = 0;
    while at < bytes.len() {
        if !digit(at) {
            at += 1;
            continue;
        }
        parts.push(&text[start..at]);
        while digit(at) || (matches!(bytes.get(at), Some(b'.' | b',')) && digit(at + 1)) {
            at += 1;
        }
        start = at;
    }
    parts.push(&text[start..]);
    parts
}

/// Whether all parts occur in the text, one behind the other.
fn in_order<'p>(parts: impl IntoIterator<Item = &'p str>, mut text: &str) -> bool {
    for part in parts {
        let Some(at) = text.find(part) else {
            return false;
        };
        text = &text[at + part.len()..];
    }
    true
}

/// The letters of a text, without digits and signs.
fn letters(text: &str) -> usize {
    text.chars().filter(|ch| ch.is_alphabetic()).count()
}
