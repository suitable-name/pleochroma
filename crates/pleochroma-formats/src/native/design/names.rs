//! The one file-name and collision policy of attachments, and the one rule for the stem of a
//! file name made from a title ([`portable_file_stem`]).
//!
//! A *portable* name extracts on every file system: it is not empty and at most
//! [`MAX_ATTACHMENT_NAME_BYTES`] bytes of UTF-8, holds no path separator, control character or
//! any of `: < > " | ? *`, does not end in a dot or a space, is not a Windows device name, and
//! differs from every other name of its design in more than letter case. The writer refuses
//! every other name; the reader accepts the looser names older files hold, and
//! [`extraction_safe_name`] and [`make_names_writable`] turn them into portable ones. A
//! portable name is never changed.

use super::attachment::{AttachmentBlob, AttachmentProblem, MAX_ATTACHMENT_NAME_BYTES};
use std::collections::BTreeSet;

/// Which name rules a check of the array applies.
///
/// A file that opened once must open again, so reading keeps the rules the reader always had
/// (no path separator or control character; names that differ only in case are different
/// names). Writing adds the rules that keep a name portable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NameRules {
    /// The reader's rules.
    Read,
    /// The writer's rules: the whole portable-name contract of the module documentation.
    Write,
}

/// A character no rule set accepts.
const fn is_unreadable_char(c: char) -> bool {
    matches!(c, '/' | '\\') || c.is_control()
}

/// A character the reader accepts but some file system cannot hold.
const fn is_unportable_char(c: char) -> bool {
    matches!(c, ':' | '<' | '>' | '"' | '|' | '?' | '*')
}

/// Whether `name` alone is acceptable under `rules`.
pub(super) fn check_name(name: &str, rules: NameRules) -> Result<(), AttachmentProblem> {
    if name.is_empty() {
        Err(AttachmentProblem::EmptyName)
    } else if name.len() > MAX_ATTACHMENT_NAME_BYTES {
        Err(AttachmentProblem::NameTooLong { len: name.len() })
    } else if name.chars().any(is_unreadable_char)
        || (rules == NameRules::Write
            && (name.chars().any(is_unportable_char)
                || name.ends_with(['.', ' '])
                || is_reserved_device_name(name)))
    {
        Err(AttachmentProblem::NameInvalid)
    } else {
        Ok(())
    }
}

/// Cuts `text` to at most `max` bytes, on a character boundary.
fn cut_to_bytes(text: &mut String, max: usize) {
    let mut end = max.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.truncate(end);
}

/// Drops trailing dots and spaces from `text`.
fn drop_trailing_dots_and_spaces(text: &mut String) {
    let kept = text.trim_end_matches(['.', ' ']).len();
    text.truncate(kept);
}

/// `name` as a portable name: a name that already is one comes back byte for byte, and
/// applying this to its own result changes nothing.
///
/// Every character a portable name cannot hold becomes `_`, a name too long is cut on a
/// character boundary, trailing dots and spaces are dropped, an empty result becomes
/// `attachment`, and a Windows device name (`NUL`, `CON.pdf`, `COM1`, ...) gets a leading
/// `_`. Leading spaces and every other character stay.
#[must_use]
pub fn extraction_safe_name(name: &str) -> String {
    let mut cleaned: String = name
        .chars()
        .map(|c| {
            if is_unreadable_char(c) || is_unportable_char(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    cut_to_bytes(&mut cleaned, MAX_ATTACHMENT_NAME_BYTES);
    drop_trailing_dots_and_spaces(&mut cleaned);
    if cleaned.is_empty() {
        return "attachment".to_string();
    }
    // Last: dropping a trailing dot can uncover a device name (`NUL.`).
    if is_reserved_device_name(&cleaned) {
        cleaned.insert(0, '_');
        cut_to_bytes(&mut cleaned, MAX_ATTACHMENT_NAME_BYTES);
        drop_trailing_dots_and_spaces(&mut cleaned);
    }
    cleaned
}

/// `name` with ` (n)` inserted before its extension (the text after the last `.`), or
/// appended when there is none, with the stem shortened so the result stays within
/// [`MAX_ATTACHMENT_NAME_BYTES`].
fn numbered_name(name: &str, n: usize) -> String {
    let (stem, extension) = match name.rfind('.') {
        // An extension of half the limit or more would leave no room for the stem.
        Some(at) if at > 0 && name.len() - at <= MAX_ATTACHMENT_NAME_BYTES / 2 => name.split_at(at),
        _ => (name, ""),
    };
    let tail = format!(" ({n}){extension}");
    let mut stem = stem.to_string();
    cut_to_bytes(
        &mut stem,
        MAX_ATTACHMENT_NAME_BYTES.saturating_sub(tail.len()),
    );
    stem.push_str(&tail);
    stem
}

/// Makes the names of `blobs` portable and different in more than case.
///
/// Names that are portable already are reserved first, wherever they stand in the list, so
/// no made-up name takes their place; of two that differ only in case the first is reserved.
/// Every other blob then gets its [`extraction_safe_name`], numbered ` (2)`, ` (3)`, ...
/// before the extension until it is free.
pub fn make_names_writable(blobs: &mut [AttachmentBlob]) {
    let mut taken = BTreeSet::new();
    let kept: Vec<bool> = blobs
        .iter()
        .map(|blob| {
            check_name(&blob.name, NameRules::Write).is_ok()
                && taken.insert(blob.name.to_lowercase())
        })
        .collect();
    for (blob, kept) in blobs.iter_mut().zip(kept) {
        if kept {
            continue;
        }
        let base = extraction_safe_name(&blob.name);
        let mut name = base.clone();
        let mut n = 2;
        while !taken.insert(name.to_lowercase()) {
            name = numbered_name(&base, n);
            n += 1;
        }
        blob.name = name;
    }
}

/// The most characters of the stem of a file name made from a title.
pub const MAX_FILE_STEM_CHARS: usize = 120;

/// A portable file name stem of at most `max_chars` characters made from `title`.
///
/// Control characters and the characters Windows forbids in file names become `_`. A Windows
/// device name gets a leading `_`, also with an extension behind it, within `max_chars`.
/// Leading blanks and trailing dots and blanks are dropped. The result is empty when nothing
/// is left; the caller supplies its own name for that case.
#[must_use]
pub fn portable_file_stem(title: &str, max_chars: usize) -> String {
    let mut name: String = title
        .trim_start_matches(|c: char| c.is_whitespace() && !c.is_control())
        .chars()
        .take(max_chars)
        .map(|c| {
            if is_unreadable_char(c) || is_unportable_char(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    if is_reserved_device_name(&name) {
        if name.chars().count() == max_chars {
            name.pop();
        }
        name.insert(0, '_');
    }
    let kept = name
        .trim_end_matches(|c: char| c == '.' || c.is_whitespace())
        .len();
    name.truncate(kept);
    name
}

/// Whether `name` is a Windows device name (`NUL`, `CON.pdf`, `COM1`, `COM¹`, ...).
///
/// Such a name is the device whatever the extension and the case, also with spaces between
/// the stem and the dot (`CON .txt`).
#[must_use]
pub fn is_reserved_device_name(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end();
    let upper = stem.to_ascii_uppercase();
    matches!(
        upper.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || upper
        .strip_prefix("COM")
        .or_else(|| upper.strip_prefix("LPT"))
        .is_some_and(|port| {
            matches!(
                port,
                "1" | "2"
                    | "3"
                    | "4"
                    | "5"
                    | "6"
                    | "7"
                    | "8"
                    | "9"
                    | "\u{b9}"
                    | "\u{b2}"
                    | "\u{b3}"
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// DT10-3: fails when the length limit is not the caller's, when a device name pushes the
    /// stem past it, or when a title with nothing usable is given a name here.
    #[test]
    fn a_stem_keeps_the_callers_limit_and_may_be_empty() {
        assert_eq!(portable_file_stem("abcdef", 3), "abc");
        assert_eq!(portable_file_stem("nul.abc", 7), "_nul.ab");
        assert_eq!(portable_file_stem("a\u{7f}b/c. .", 120), "a_b_c");
        assert_eq!(portable_file_stem(" . .", 120), "");
    }
}
