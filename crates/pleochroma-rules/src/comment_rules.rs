use std::collections::BTreeSet;

use crate::{
    Breach, HISTORY, SourceText, WORK_ITEM_ID,
    check::{breach, extension, flattened, match_starts, without_code_spans},
};

const REAL_NAMES: &[&str] = &[
    "UTF-8", "UTF-16", "SHA-256", "CRC-32", "P-256", "ISO-8601",
    "N-BK7", "FVS-044", "RBC-445", "N-F2", "FNV-1a", "MP4", "GG97", "GG26", "GCC1018",
    "AVX-512", "D50", "D65", "CIE76", "F1", "F2", "F3", "F4", "F5", "F6",
    "F7", "F8", "F9", "F10", "F11", "F12", "P1", "P2", "P4", "C1",
];

/// The names of the fixed-width integers: no id in a function name.
const WIDTHS: &[&str] = &["u8", "u16", "u32", "u64", "i8", "i16", "i32", "i64"];

/// Whether `word` is a technical name, of the shared list or of the caller.
fn real(word: &str, names: &[&str]) -> bool {
    REAL_NAMES.contains(&word) || names.contains(&word)
}

const COMMENT_HISTORY: &[&str] = &[
    concat!("old ", "code"), concat!("the old ", "test"), concat!("the old ", "rule"),
    concat!("before the ", "fix"), concat!("re-", "pinned"), concat!("earlier ", "version"),
    concat!("used to ", "be"), concat!("it used ", "to"), concat!("which used ", "to"),
    concat!("each used ", "to"), concat!("split ", "from"), concat!("moved out ", "of"),
    concat!("pure ", "move"), concat!("no change of ", "behavior"),
];

const DOCUMENT_HISTORY: &[&str] = &[
    concat!("older ", "version"), concat!("older ", "build"), concat!("older ", "release"),
    concat!("earlier ", "version"), concat!("earlier ", "build"), concat!("used to ", "be"),
    concat!("as it did ", "before"),
];

fn word_character(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch| !word_character(ch)).filter(|word| !word.is_empty())
}

fn decorated_words(text: &str) -> impl Iterator<Item = &str> {
    text.split(|ch| !word_character(ch) && !matches!(ch, '.' | '-'))
        .map(|word| word.trim_matches('.'))
        .filter(|word| !word.is_empty())
}

fn digits(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit())
}

fn hexadecimal(text: &str, low: usize, high: usize) -> bool {
    (low..=high).contains(&text.len())
        && text.bytes().all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        && text.bytes().any(|byte| byte.is_ascii_digit())
        && text.bytes().any(|byte| byte.is_ascii_lowercase())
}

fn capital_prefix(text: &str, max: usize) -> Option<&str> {
    let count = text.bytes().take_while(u8::is_ascii_uppercase).count();
    (count <= max).then(|| &text[count..])
}

fn capital_digits(text: &str, max: usize) -> bool {
    let Some(rest) = capital_prefix(text, max) else {
        return false;
    };
    text.len() != rest.len() && digits(rest)
}

fn dotted_id(word: &str) -> bool {
    let mut groups = word.split('.');
    let Some(first) = groups.next() else {
        return false;
    };
    if !(2..=3).contains(&first.len()) || !capital_digits(first, 1) {
        return false;
    }
    let Some(second) = groups.next() else {
        return false;
    };
    let valid_group = |group| capital_prefix(group, 1).is_some_and(digits);
    valid_group(second) && groups.next().is_none_or(valid_group) && groups.next().is_none()
}

fn hyphenated_id(word: &str) -> bool {
    let Some((left, right)) = word.split_once('-') else {
        return false;
    };
    if (1..=4).contains(&left.len()) && left.bytes().all(|byte| byte.is_ascii_uppercase()) {
        let Some(number) = capital_prefix(right, 3) else {
            return false;
        };
        return digits(number.strip_suffix(|ch: char| ch.is_ascii_lowercase()).unwrap_or(number));
    }
    // Two capitals and a digit, then one or two digits.
    matches!(left.as_bytes(), [first, second, third]
        if first.is_ascii_uppercase() && second.is_ascii_uppercase() && third.is_ascii_digit())
        && right.len() <= 2
        && digits(right)
}

fn parenthetical_id(text: &str, names: &[&str]) -> bool {
    text.split('(').skip(1).any(|rest| {
        rest.split_once([',', ')']).is_some_and(|(id, _)| {
            capital_digits(id, 3) && !real(id, names)
        })
    })
}

/// The number of a finding at the start of a paragraph; only the names of the caller pass,
/// because a key such as `F4` at that place is one.
fn paragraph_id(text: &str, names: &[&str]) -> bool {
    let marker = text.strip_prefix("Item ").or_else(|| text.strip_prefix("Finding ")).unwrap_or(text);
    let Some((prefix, _)) = marker.split_once(':') else {
        return false;
    };
    let prefix = prefix.trim_end();
    let marker = prefix.split_once(" (").filter(|(_, detail)| detail.ends_with(')'))
        .or_else(|| prefix.split_once(" [").filter(|(_, detail)| detail.ends_with(']')))
        .map_or(prefix, |(id, _)| id);
    !names.contains(&marker)
        && capital_digits(marker.strip_suffix(|ch: char| ch.is_ascii_lowercase()).unwrap_or(marker), 3)
}

fn text_has_id(text: &str, starts_paragraph: bool, names: &[&str]) -> bool {
    words(text).any(|word| hexadecimal(word, 16, 16)
        || word.starts_with(concat!("SE", "EN_"))
        || matches!(word, concat!("SE", "EN") | concat!("48", "af") | concat!("a9", "95")))
        || decorated_words(text)
            .any(|word| (dotted_id(word) || hyphenated_id(word)) && !real(word, names))
        || parenthetical_id(text, names)
        || (starts_paragraph && paragraph_id(text, names))
        || {
            let (flat, _) = flattened(text);
            [concat!("test ", "loop"), concat!("open tasks ", "board")].iter()
                .any(|phrase| match_starts(&flat, phrase, true).next().is_some())
        }
}

/// Whether a function name begins with a technical name, written in small letters.
fn starts_with_name(function: &str, names: &[&str]) -> bool {
    REAL_NAMES.iter().chain(names).any(|name| {
        let small = name.to_ascii_lowercase().replace(['-', '.'], "_");
        function
            .strip_prefix(small.as_str())
            .is_some_and(|rest| rest.starts_with('_'))
    })
}

/// One or two letters and a digit at the start of `rest`.
fn lane_number(rest: &str) -> bool {
    let letters = rest.bytes().take_while(u8::is_ascii_lowercase).count();
    (1..=2).contains(&letters)
        && rest.as_bytes().get(letters).is_some_and(u8::is_ascii_digit)
}

/// Two small letters and one to three digits, or one small letter other than `f` and `v` and
/// two or three digits.
fn short_id(first: &str) -> bool {
    let letters = first.bytes().take_while(u8::is_ascii_lowercase).count();
    let number = &first[letters..];
    digits(number)
        && match letters {
            1 => !first.starts_with(['f', 'v']) && (2..=3).contains(&number.len()),
            2 => number.len() <= 3,
            _ => false,
        }
}

fn function_name_has_id(name: &str, names: &[&str]) -> bool {
    let Some((first, rest)) = name.split_once('_') else {
        return false;
    };
    if WIDTHS.contains(&first) || starts_with_name(name, names) {
        return false;
    }
    (first == concat!("se", "en") && lane_number(rest))
        || short_id(first)
        || hexadecimal(first, 8, 16)
        || (first.len() == 2 && first.as_bytes()[0].is_ascii_alphabetic()
            && !first.starts_with(['f', 'F']) && first.as_bytes()[1].is_ascii_digit())
        || ((1..=3).contains(&first.len()) && first.bytes().all(|b| b.is_ascii_alphabetic())
            && rest.split_once('_').is_some_and(|(number, _)| digits(number)))
}

fn function_ids(source: &SourceText, names: &[&str]) -> impl Iterator<Item = usize> {
    let code = source.code();
    let mut lines = Vec::new();
    let mut next_is_name = false;
    for (index, line) in code.lines().enumerate() {
        for word in words(line) {
            if next_is_name && function_name_has_id(word, names) {
                lines.push(index + 1);
            }
            next_is_name = word == "fn";
        }
    }
    lines.into_iter()
}

/// Where the comment of a line of a `.toml` file begins; `open` carries a multi-line string
/// from line to line.
fn toml_comment_start(line: &str, open: &mut Option<&'static str>) -> Option<usize> {
    let bytes = line.as_bytes();
    let mut quote = None;
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let byte = bytes[at];
        if let Some(end) = *open {
            if end == "\"\"\"" && byte == b'\\' {
                at += 2;
            } else if rest.starts_with(end.as_bytes()) {
                *open = None;
                at += end.len();
            } else {
                at += 1;
            }
        } else if let Some(end) = quote {
            if end == b'"' && byte == b'\\' {
                at += 2;
                continue;
            }
            if byte == end {
                quote = None;
            }
            at += 1;
        } else if rest.starts_with(b"\"\"\"") {
            *open = Some("\"\"\"");
            at += 3;
        } else if rest.starts_with(b"'''") {
            *open = Some("'''");
            at += 3;
        } else {
            match byte {
                b'"' | b'\'' => quote = Some(byte),
                b'#' => return Some(at),
                _ => {}
            }
            at += 1;
        }
    }
    None
}

/// The comments of a `.toml` file as `(line, text behind the hash sign)`.
fn toml_comments(text: &str) -> Vec<(usize, &str)> {
    let mut open = None;
    text.lines()
        .enumerate()
        .filter_map(|(index, line)| {
            let at = toml_comment_start(line, &mut open)?;
            Some((index + 1, &line[at + 1..]))
        })
        .collect()
}

fn toml_id_lines(text: &str, names: &[&str]) -> Vec<usize> {
    let mut previous = None;
    let mut lines = Vec::new();
    for (line, comment) in toml_comments(text) {
        let comment = comment.trim_start_matches('#').trim();
        let header = previous != Some(line - 1)
            || comment.starts_with("Item ")
            || comment.starts_with("Finding ");
        previous = Some(line);
        if text_has_id(comment, header, names) {
            lines.push(line);
        }
    }
    lines
}

/// Finds references to work items in prose and Rust function names.
#[must_use]
pub fn work_item_ids(path: &str, text: &str) -> Vec<Breach> {
    work_item_ids_but(path, text, &[])
}

/// [`work_item_ids`] of a crate that has names of the same shape: a word of `names` is no id.
#[must_use]
pub fn work_item_ids_but(path: &str, text: &str, names: &[&str]) -> Vec<Breach> {
    let mut lines = BTreeSet::new();
    if let Some(source) = SourceText::new(path, text) {
        lines.extend(source.comments().into_iter()
            .filter(|comment| {
                let header = comment.starts_paragraph
                    || comment.text.starts_with("Item ") || comment.text.starts_with("Finding ");
                text_has_id(&comment.text, header, names)
            })
            .map(|comment| comment.line));
        if extension(path) == "rs" {
            lines.extend(function_ids(&source, names));
        }
    } else if extension(path) == "toml" {
        lines.extend(toml_id_lines(text, names));
    } else if matches!(extension(path), "md" | "ps1" | "py" | "sh") {
        lines.extend(text.lines().enumerate()
            .filter_map(|(index, line)| text_has_id(line, false, names).then_some(index + 1)));
    }
    numbered_breaches(path, text, WORK_ITEM_ID, &lines)
}

fn numbered_breaches(path: &str, text: &str, rule: &'static str, lines: &BTreeSet<usize>) -> Vec<Breach> {
    text.lines().enumerate()
        .filter(|(index, _)| lines.contains(&(index + 1)))
        .map(|(index, line)| breach(path, index + 1, rule, line.trim()))
        .collect()
}

fn comment_prose(source: &SourceText) -> String {
    let mut comments = source.comments().into_iter().peekable();
    let mut prose = String::new();
    for line in 1..=source.text().lines().count() {
        if let Some(comment) = comments.next_if(|comment| comment.line == line) {
            prose.push_str(&comment.text);
        } else {
            prose.push('\u{1}');
        }
        prose.push('\n');
    }
    prose
}

fn dated(word: &str) -> bool {
    let Some(remainder) = word.strip_prefix("20") else {
        return false;
    };
    let mut groups = remainder.split('-');
    groups.by_ref().take(3).filter(|group| group.len() == 2 && digits(group)).count() == 3
        && groups.next().is_none()
}

fn version_number(word: &str) -> bool {
    let mut groups = word.split('.');
    groups.by_ref().take(3).filter(|group| digits(group)).count() == 3 && groups.next().is_none()
}

/// Finds descriptions of past implementations in comments or Markdown prose.
#[must_use]
pub fn history(path: &str, text: &str) -> Vec<Breach> {
    let document = extension(path) == "md";
    let prose = if document {
        crate::check::markdown_prose(text)
    } else if let Some(source) = SourceText::new(path, text) {
        without_code_spans(&comment_prose(&source))
    } else {
        return Vec::new();
    };
    let phrases = if document { DOCUMENT_HISTORY } else { COMMENT_HISTORY };
    let (flat, source_lines) = flattened(&prose);
    let mut hits = BTreeSet::new();
    for phrase in phrases {
        let (phrase, _) = flattened(phrase);
        hits.extend(match_starts(&flat, &phrase, true).map(|offset| source_lines[offset]));
    }
    let has_number = if document { version_number } else { dated };
    hits.extend(prose.lines().enumerate().filter_map(|(index, line)| {
        decorated_words(line).any(has_number).then_some(index + 1)
    }));
    numbered_breaches(path, text, HISTORY, &hits)
}

#[cfg(test)]
mod tests {
    use super::{history, work_item_ids, work_item_ids_but};
    use crate::{HISTORY, WORK_ITEM_ID};

    #[test]
    fn the_ids_of_the_other_crates_are_found_by_shape() {
        let seen = concat!("SE", "EN_W4");
        let finding = concat!("/// Finding LH2", "-21: a bank");
        let area = format!("//! Area `{seen}`.");
        let lane = concat!("fn se", "en_w1_cd_1_the_tests() {}");
        let four = concat!(
            "fn ll", "27_the_rule() {}\nfn lh", "1_11_a_frame() {}\n",
            "fn b", "02_the_digest() {}\nfn ar", "04_angles() {}"
        );
        let technical = "fn u8_mean() {}\nfn u16_at() {}\nfn f32_of() {}\nfn f16_bits() {}\n\
            fn d65_table() {}\nfn p1_margin() {}\nfn v43_appends() {}\nfn uv_map() {}\n\
            fn abc12_x() {}";
        let header = concat!("/// F4", ": the line ends with the mean");
        let edge = concat!("# LL", "-20: an edge");
        let open = concat!("x = \"\"\"\n# LL", "-20\n\"\"\" # LL", "-21");
        let quoted = concat!("x = \"a # LL", "-20\"");
        let behind = concat!("x = 1 # LL", "-20");
        let rows: [(&str, &str, &[usize]); 13] = [
            ("a.rs", finding, &[1]),
            ("a.rs", &area, &[1]),
            ("a.rs", lane, &[1]),
            ("a.rs", "fn seen_now() {}", &[]),
            ("a.rs", four, &[1, 2, 3, 4]),
            ("a.rs", technical, &[]),
            ("a.rs", header, &[1]),
            ("a.rs", "/// the species (F4) keeps it", &[]),
            ("a.toml", edge, &[1]),
            ("a.toml", "site = \"Octahedral Al (C3)\"", &[]),
            ("a.toml", quoted, &[]),
            ("a.toml", open, &[3]),
            ("a.toml", behind, &[1]),
        ];
        for (path, text, expected) in rows {
            let hits = work_item_ids(path, text);
            let lines: Vec<usize> = hits.iter().map(|hit| hit.line).collect();
            assert_eq!(lines, expected, "{text}");
        }
        assert_eq!(work_item_ids("a.toml", ""), [] as [crate::Breach; 0]);
    }

    #[test]
    fn the_names_a_crate_allows_pass_and_no_other() {
        let crown = concat!("/// M", "5: the crown");
        let two = concat!("/// (M", "5) and (M", "6)");
        let moves = concat!("fn s", "1_fires() {}");
        let cie = concat!("fn cie_", "1931_cmf() {}");
        let iron = concat!("fn fe", "3_bands() {}");
        let beside = concat!("/// M", "8 326bc211", "b72a1b96: a plane");
        let rows: [(&str, &[&str], usize); 10] = [
            (crown, &["M5"], 0),
            (crown, &["M6"], 1),
            (two, &["M5"], 1),
            (two, &["M5", "M6"], 0),
            (moves, &["S1"], 0),
            (cie, &["CIE-1931"], 0),
            (cie, &[], 1),
            (iron, &["FE3"], 0),
            (iron, &[], 1),
            (beside, &["M8"], 1),
        ];
        for (text, names, expected) in rows {
            assert_eq!(work_item_ids_but("a.rs", text, names).len(), expected, "{text} {names:?}");
        }
    }

    #[test]
    fn work_item_ids_are_found_by_shape_and_real_names_are_not() {
        let id = concat!("0e6cf0fb", "8d95108b");
        let cut = concat!("CUT-", "0094");
        let rows: &[(&str, &str, &[usize])] = &[
            ("a.rs", concat!("// see 0e6cf0fb", "8d95108b"), &[1]),
            ("a.rs", concat!("// H3.", "2\n// K1.", "4.1\n// A15.", "E6.3"), &[1, 2, 3]),
            ("a.slint", concat!("// WEB-", "121\n// V-", "H13\n// CUT-", "0094"), &[1, 2, 3]),
            ("a.rs", concat!("// WEB-", "121b"), &[1]),
            ("a.wgsl", concat!("// (E", "3, more)\n// (N", "17)\n// [G", "2]"), &[1, 2]),
            ("a.rs", concat!("/// G", "4: the rule\n\n/// B", "2d (material refusal): x"), &[1, 3]),
            ("a.rs", concat!("// Item G", "4: x\n// Finding B", "2: x"), &[1, 2]),
            ("a.rs", concat!("// SE", "EN W3\n// test ", "loop 48af\n// a9", "95\n// Test ", "Loop\n// the open-tasks ", "board"), &[1, 2, 3, 4, 5]),
            ("a.rs", concat!("fn le_", "6_x() {}\nfn web_", "121_x() {}\nfn a_", "3_1_x() {}\nfn r", "1_x() {}\nfn e6cf", "0fb8_x() {}"), &[1, 2, 3, 4, 5]),
            ("a.md", concat!("The CUT-", "0094 rule"), &[1]),
            ("a.rs", concat!("// CUT-", "0094 and WEB-", "121"), &[1]),
        ];
        for &(path, text, expected) in rows {
            let hits = work_item_ids(path, text);
            assert_eq!(hits.iter().map(|hit| hit.line).collect::<Vec<_>>(), expected, "{text}");
            assert!(hits.iter().all(|hit| hit.rule == WORK_ITEM_ID
                && text.lines().nth(hit.line - 1).is_some_and(|line| line.trim() == hit.text)));
        }
        for (path, text) in [
            ("a.rs", "/// 64-bit FNV-1a: stable across runs"),
            ("a.rs", "// one video per tutorial (MP4, captions)"),
            ("a.md", "Table 1 (GG97)."),
            ("a.md", "a study of glass-ceramics (GG26)"),
            ("a.md", "its N-F2 is a different glass"),
            ("a.md", "Pavilion needs RI 1.50 or more (P2)"),
            ("a.md", "Check tier 8 (P4)."),
        ] {
            assert_eq!(work_item_ids(path, text), [] as [crate::Breach; 0], "{text}");
        }
        for path in ["a.ps1", "a.py", "a.sh", "a.toml"] {
            assert_eq!(work_item_ids(path, &format!("# {cut}")).len(), 1);
        }
        for name in [
            "UTF-8", "UTF-16", "SHA-256", "CRC-32", "P-256", "ISO-8601",
            "N-BK7", "FVS-044", "RBC-445", "N-F2", "FNV-1a", "MP4", "GG97", "GG26", "GCC1018",
            "AVX-512", "D50", "D65", "CIE76", "F1", "F2", "F3", "F4", "F5", "F6",
            "F7", "F8", "F9", "F10", "F11", "F12", "P1", "P2", "P4", "C1",
        ] {
            for text in [format!("// use {name} here"), format!("// ({name})")] {
                assert!(work_item_ids("a.rs", &text).is_empty(), "{text}");
            }
        }
        let clean = [
            format!("let a = \"{id}\";"), format!("// 0x{id}"),
            "// aaaaaaaaaaaaaaaa\n// 1234567890123456".to_owned(),
            format!("// {}\n// {id}b", &id[..15]), "// 10-11".to_owned(),
            concat!("// line one\n// Q", "2: goes on\n// (F5)").to_owned(),
            "fn f1_key() {}\nfn seen_twice() {}\n// has seen it".to_owned(), String::new(),
        ];
        for text in clean {
            assert!(work_item_ids("a.rs", &text).is_empty(), "{text}");
        }
        assert_eq!(work_item_ids("a.txt", cut), [] as [crate::Breach; 0]);
        for path in ["a.md", "a.toml"] {
            let headings = concat!("Item G", "4: heading\nFinding B", "2: heading\nC", "8: heading");
            assert!(work_item_ids(path, headings).is_empty(), "{path}");
        }
        assert_eq!(
            work_item_ids("a.md", "Gems & Gemology, Summer 2026 (GG26)\nfn a() {}"),
            [] as [crate::Breach; 0]
        );
    }

    #[test]
    fn history_phrases_are_found_and_reasons_are_not() {
        let comment_phrases = [
            concat!("old ", "code"), concat!("the old ", "test"), concat!("the old ", "rule"),
            concat!("before the ", "fix"), concat!("re-", "pinned"), concat!("earlier ", "version"),
            concat!("used to ", "be"), concat!("it used ", "to"), concat!("which used ", "to"),
            concat!("each used ", "to"), concat!("split ", "from"), concat!("moved out ", "of"),
            concat!("pure ", "move"), concat!("no change of ", "behavior"),
        ];
        for phrase in comment_phrases {
            for phrase in [phrase.to_string(), phrase.to_ascii_uppercase()] {
                let text = format!("// {phrase}");
                let hits = history("a.rs", &text);
                assert_eq!(hits.iter().map(|hit| (hit.line, hit.rule, hit.text.as_str())).collect::<Vec<_>>(),
                    [(1, HISTORY, text.as_str())], "{text}");
            }
        }
        let document_phrases = [
            concat!("older ", "version"), concat!("older ", "build"), concat!("older ", "release"),
            concat!("earlier ", "version"), concat!("earlier ", "build"), concat!("used to ", "be"),
            concat!("as it did ", "before"),
        ];
        for phrase in document_phrases {
            let hits = history("a.md", phrase);
            assert_eq!(hits.iter().map(|hit| (hit.line, hit.rule, hit.text.as_str())).collect::<Vec<_>>(),
                [(1, HISTORY, phrase)], "{phrase}");
        }
        let module = concat!("//! the file length rule, no change of ", "behavior).");
        assert_eq!(history("a.rs", module).iter().map(|hit| (hit.line, hit.rule, hit.text.as_str())).collect::<Vec<_>>(),
            [(1, HISTORY, module)]);
        let broken = concat!("//! the file length rule, no change of\n", "//! behavior).");
        assert_eq!(history("a.rs", broken).iter().map(|hit| (hit.line, hit.rule, hit.text.as_str())).collect::<Vec<_>>(),
            [(1, HISTORY, "//! the file length rule, no change of")]);
        let literal = concat!("let a = \"no change of ", "behavior\";");
        assert_eq!(history("a.rs", literal), [] as [crate::Breach; 0]);
        let wrapped = concat!("// it used\n", "// to be red");
        assert_eq!(history("a.rs", wrapped).iter().map(|hit| (hit.line, hit.rule, hit.text.as_str())).collect::<Vec<_>>(),
            [(1, HISTORY, "// it used")]);
        for (path, line) in [("a.rs", concat!("// done 2026-", "12-23")), ("a.md", concat!("since 0.11", ".1"))] {
            let text = format!("Title\n{line}");
            assert_eq!(history(path, &text).iter().map(|hit| (hit.line, hit.rule, hit.text.as_str())).collect::<Vec<_>>(),
                [(2, HISTORY, line)]);
        }
        for text in [
            "// is used to size the stone", "// a file that no longer exists",
            "// Split out of `a` to keep the function short",
            concat!("// writes `2026-", "12-23`"), concat!("// 1999-", "12-23"),
            concat!("let a = \"used to ", "be\";"), concat!("// older ", "version"),
        ] {
            assert!(history("a.rs", text).is_empty(), "{text}");
        }
        for text in [concat!("the tag `0.11", ".1`"), "127.0.0.1", "version 0.11"] {
            assert!(history("a.md", text).is_empty(), "{text}");
        }
        assert_eq!(history("a.toml", concat!("used to ", "be")), [] as [crate::Breach; 0]);
    }
}
