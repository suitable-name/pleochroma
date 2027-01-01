//! The names of locally imported files: numbering a name that is taken, and the key two names are
//! compared by.
//!
//! A local design's catalogue key is its bare file name (`local://<file_name>`). A different
//! design that arrives under a taken name is stored under a numbered one, and a name that
//! differs from a stored one only in letter case or in the Unicode form of an accented letter is
//! the same name.

use super::search::fold;

/// How many numbered names [`free_local_name`] tries before it gives up: `name`, `name (2)` up to
/// `name (999)`.
const MAX_NUMBERED_NAMES: u32 = 999;

/// The name a design gets when the plain one is taken.
///
/// It is `file_name` for number 1, else `<stem> (<number>)<extension>` (`round.asc` becomes
/// `round (2).asc`). The extension is everything from the last dot, so a name without a dot
/// gets the number at its end.
///
/// The one rule every front end numbers by; the mobile library numbers its imports the same way.
#[must_use]
pub fn numbered_name(file_name: &str, number: u32) -> String {
    if number <= 1 {
        return file_name.to_owned();
    }
    let (stem, extension) = file_name
        .rfind('.')
        .map_or((file_name, ""), |dot| file_name.split_at(dot));
    format!("{stem} ({number}){extension}")
}

/// The first free name among `file_name`, `<stem> (2).<ext>`, `<stem> (3).<ext>` and so on.
///
/// A name is free when `taken` does not hold it. `taken` is given the candidate file name, without the `local://` prefix; a caller
/// asks the library with `Database::local_entry_id_for_file_name` (so a name in another
/// letter case counts as taken) and, where it has them, the names of the designs it must not
/// replace. `None` when the first 999 names are all taken.
#[must_use]
pub fn free_local_name(file_name: &str, taken: impl Fn(&str) -> bool) -> Option<String> {
    (1..=MAX_NUMBERED_NAMES)
        .map(|number| numbered_name(file_name, number))
        .find(|candidate| !taken(candidate))
}

/// Where a stored name stands in the name family of a file. Orders as the family is searched.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct FamilyPlace {
    /// The two names have different design extensions (`round.psdd` and `round.asc`).
    pub other_kind: bool,
    /// 1 for the plain name, n for `<stem> (n)`.
    pub number: u32,
}

/// The place of `candidate` in the name family of `file_name`, or `None` when it is not in it.
///
/// Both names are split at their last dot (a name without a dot is all stem). The extensions are
/// either equal, or both names are design files (`.psdd`, `.asc`, `.gem`, `.gcs`). The number is
/// 1 for equal stems and n when the candidate's stem is `<stem> (n)` with n from 2 to 999 and no
/// leading zero; stems are compared by [`file_name_key`]. The names [`numbered_name`] makes are
/// exactly the ones that count.
#[must_use]
pub fn family_place(file_name: &str, candidate: &str) -> Option<FamilyPlace> {
    let other_kind = other_extension(file_name, candidate);
    if other_kind
        && !(super::reimport::is_design_file_name(file_name)
            && super::reimport::is_design_file_name(candidate))
    {
        return None;
    }
    let stem = file_name_key(split_extension(file_name).0);
    let candidate_stem = file_name_key(split_extension(candidate).0);
    let number = if candidate_stem == stem {
        1
    } else {
        sibling_number(&stem, &candidate_stem)?
    };
    Some(FamilyPlace { other_kind, number })
}

/// The n of `candidate_stem` when it is `<stem> (n)` with n from 2 to 999 and no leading zero.
fn sibling_number(stem: &str, candidate_stem: &str) -> Option<u32> {
    let digits = candidate_stem
        .strip_prefix(stem)?
        .strip_prefix(" (")?
        .strip_suffix(')')?;
    if digits.starts_with('0') || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let number: u32 = digits.parse().ok()?;
    (2..=MAX_NUMBERED_NAMES).contains(&number).then_some(number)
}

/// `file_name` cut at its last dot: the stem, and the extension with its dot (empty without one).
fn split_extension(file_name: &str) -> (&str, &str) {
    file_name
        .rfind('.')
        .map_or((file_name, ""), |dot| file_name.split_at(dot))
}

/// Whether two file names end in different extensions, compared by [`file_name_key`]; a name
/// without a dot has the empty one.
pub(super) fn other_extension(a: &str, b: &str) -> bool {
    file_name_key(split_extension(a).1) != file_name_key(split_extension(b).1)
}

/// The edition of [`file_name_key`]'s rule. Raise it with every change of the result: libraries
/// hold an index of these keys.
pub const NAME_KEY_VERSION: u32 = 1;

/// The key `text` (a local file name or a `local://` url) is compared by.
///
/// The key is `text` [`fold`]ed, with a
/// Latin letter followed by a combining accent replaced by the composed letter, so `Round.asc`
/// and `round.asc` have one key, and so do a composed `e` with acute accent and an `e` followed by
/// the combining acute accent (the two forms macOS and Windows hand over for one file name).
///
/// The composition covers the lower-case Latin letters of Latin-1 Supplement and Latin
/// Extended-A with the combining grave, acute, circumflex, tilde, diaeresis, ring above, caron and
/// cedilla: the letters `sort_key` also knows. It is not the whole of Unicode normalization,
/// which needs a data table this crate does not carry.
#[must_use]
pub fn file_name_key(text: &str) -> String {
    let folded = fold(text);
    let mut key = String::with_capacity(folded.len());
    for ch in folded.chars() {
        if let Some(composed) = key.chars().next_back().and_then(|last| compose(last, ch)) {
            key.pop();
            key.push(composed);
        } else {
            key.push(ch);
        }
    }
    key
}

/// The composed letter for the lower-case Latin `base` followed by the combining `mark`.
const fn compose(base: char, mark: char) -> Option<char> {
    Some(match (base, mark) {
        ('a', '\u{300}') => 'à',
        ('a', '\u{301}') => 'á',
        ('a', '\u{302}') => 'â',
        ('a', '\u{303}') => 'ã',
        ('a', '\u{308}') => 'ä',
        ('a', '\u{30a}') => 'å',
        ('c', '\u{301}') => 'ć',
        ('c', '\u{30c}') => 'č',
        ('c', '\u{327}') => 'ç',
        ('d', '\u{30c}') => 'ď',
        ('e', '\u{300}') => 'è',
        ('e', '\u{301}') => 'é',
        ('e', '\u{302}') => 'ê',
        ('e', '\u{308}') => 'ë',
        ('e', '\u{30c}') => 'ě',
        ('i', '\u{300}') => 'ì',
        ('i', '\u{301}') => 'í',
        ('i', '\u{302}') => 'î',
        ('i', '\u{308}') => 'ï',
        ('l', '\u{301}') => 'ĺ',
        ('l', '\u{30c}') => 'ľ',
        ('n', '\u{301}') => 'ń',
        ('n', '\u{303}') => 'ñ',
        ('n', '\u{30c}') => 'ň',
        ('o', '\u{300}') => 'ò',
        ('o', '\u{301}') => 'ó',
        ('o', '\u{302}') => 'ô',
        ('o', '\u{303}') => 'õ',
        ('o', '\u{308}') => 'ö',
        ('r', '\u{301}') => 'ŕ',
        ('r', '\u{30c}') => 'ř',
        ('s', '\u{301}') => 'ś',
        ('s', '\u{30c}') => 'š',
        ('s', '\u{327}') => 'ş',
        ('t', '\u{30c}') => 'ť',
        ('u', '\u{300}') => 'ù',
        ('u', '\u{301}') => 'ú',
        ('u', '\u{302}') => 'û',
        ('u', '\u{308}') => 'ü',
        ('u', '\u{30a}') => 'ů',
        ('y', '\u{301}') => 'ý',
        ('y', '\u{308}') => 'ÿ',
        ('z', '\u{301}') => 'ź',
        ('z', '\u{30c}') => 'ž',
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_number_goes_before_the_extension_and_one_is_the_name_itself() {
        assert_eq!(numbered_name("round.asc", 1), "round.asc");
        assert_eq!(numbered_name("round.asc", 0), "round.asc");
        assert_eq!(numbered_name("round.asc", 2), "round (2).asc");
        assert_eq!(numbered_name("a.b.psdd", 3), "a.b (3).psdd");
        assert_eq!(numbered_name("noext", 2), "noext (2)");
    }

    #[test]
    fn the_free_name_is_the_first_one_not_taken() {
        let taken = ["round.asc", "round (2).asc"];
        let free = free_local_name("round.asc", |name| taken.contains(&name));
        assert_eq!(free.as_deref(), Some("round (3).asc"));
        assert_eq!(
            free_local_name("other.asc", |name| taken.contains(&name)).as_deref(),
            Some("other.asc")
        );
        assert_eq!(free_local_name("round.asc", |_| true), None);
    }

    #[test]
    fn names_in_another_case_or_unicode_form_have_one_key() {
        assert_eq!(file_name_key("Round.ASC"), file_name_key("round.asc"));
        // A composed e-acute and an `e` with the combining acute accent.
        assert_eq!(
            file_name_key("Caf\u{e9}.asc"),
            file_name_key("Cafe\u{301}.asc")
        );
        assert_eq!(
            file_name_key("\u{c9}COLE.asc"),
            file_name_key("e\u{301}cole.asc")
        );
        // Different letters stay different.
        assert_ne!(file_name_key("cafe.asc"), file_name_key("caf\u{e9}.asc"));
        assert_ne!(file_name_key("a.asc"), file_name_key("a (2).asc"));
    }

    /// The numbered names of one stem in the four design kinds are one family; the own kind
    /// comes first.
    #[test]
    fn the_four_design_kinds_of_one_stem_are_one_family_and_the_own_kind_comes_first() {
        let place = |other_kind, number| Some(FamilyPlace { other_kind, number });
        let own = |number| place(false, number);
        let other = |number| place(true, number);

        assert!(!other_extension("a.asc", "b.ASC"));
        assert!(other_extension("a.asc", "a.psdd"));
        assert!(!other_extension("noext", "noext (3)"));
        assert!(other_extension("a", "a.asc"));

        let rows = [
            ("round.asc", "round.asc", own(1)),
            ("round.asc", "ROUND.asc", own(1)),
            ("round.asc", "round (2).asc", own(2)),
            ("round.asc", "Round (999).ASC", own(999)),
            ("round.asc", "round (1000).asc", None),
            ("round.asc", "round (02).asc", None),
            ("round.asc", "round (1).asc", None),
            ("round.asc", "round (x).asc", None),
            ("round.asc", "round () .asc", None),
            ("round.asc", "rounder (2).asc", None),
            ("ring.psdd", "ring.asc", other(1)),
            ("ring.psdd", "Ring (3).GEM", other(3)),
            ("ring.gcs", "ring.gem", other(1)),
            ("round.asc", "round (2).psdd", other(2)),
            ("ring.pdf", "ring.asc", None),
            ("ring.asc", "ring.pdf", None),
            ("ring.asc", "ring", None),
            ("noext", "noext (3)", own(3)),
            ("Caf\u{e9}.asc", "Cafe\u{301}.psdd", other(1)),
        ];
        for (file, candidate, expected) in rows {
            assert_eq!(family_place(file, candidate), expected, "{file} / {candidate}");
        }
        assert!(own(3) < other(1));
        assert!(own(1) < own(2));
    }
}
