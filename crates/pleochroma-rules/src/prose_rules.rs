use std::collections::{BTreeMap, BTreeSet};

use crate::{
    BRITISH_FORM, Breach, DOC_WORDING, FORBIDDEN_NAME, SourceText,
    check::{breach, doc_prose, extension, flattened, markdown_prose, match_starts, spelling_prose, wording},
    lexer::{Syntax, classify},
};

/// A retired name and its replacement.
pub struct ForbiddenName {
    pub form: &'static str,
    pub say: &'static str,
}

/// Names that no comment, message or document of the workspace uses, and what to say.
pub const FORBIDDEN_NAMES: &[ForbiddenName] =
    &[ForbiddenName { form: concat!("girdle ", "diameter"), say: "girdle width" }];

/// `prose` without the comment marker at the start of a line, so that a name that runs over a
/// line break of a comment reads as one.
fn without_line_markers(prose: &str) -> String {
    prose
        .split('\n')
        .map(|line| {
            let rest = line.trim_start();
            if rest.starts_with("//") {
                rest.trim_start_matches(['/', '!'])
            } else {
                line
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn syntax(path: &str) -> Option<Syntax> {
    match extension(path) {
        "rs" => Some(Syntax::Rust),
        "slint" => Some(Syntax::Slint),
        "wgsl" => Some(Syntax::Wgsl),
        _ => None,
    }
}

/// Finds forbidden wording in Rust and Slint doc comments.
#[must_use]
pub fn doc_comment_wording(path: &str, text: &str) -> Vec<Breach> {
    let Some(syntax @ (Syntax::Rust | Syntax::Slint)) = syntax(path) else {
        return Vec::new();
    };
    let kinds = classify(text, syntax);
    let mut hits = wording(path, text, &doc_prose(text, &kinds));
    for hit in &mut hits {
        hit.rule = DOC_WORDING;
    }
    hits
}

/// Finds retired names in comments, strings and Markdown prose.
#[must_use]
pub fn forbidden_names(path: &str, text: &str, names: &[ForbiddenName]) -> Vec<Breach> {
    let prose = if let Some(syntax) = syntax(path) {
        without_line_markers(&spelling_prose(text, &classify(text, syntax)))
    } else if extension(path) == "md" {
        markdown_prose(text)
    } else {
        return Vec::new();
    };
    let (flat, lines) = flattened(&prose);
    let mut hits: BTreeMap<usize, BTreeMap<&str, &str>> = BTreeMap::new();
    for ForbiddenName { form, say } in names {
        let (pat, _) = flattened(form);
        if pat.is_empty() {
            continue;
        }
        for at in match_starts(&flat, &pat, true) {
            hits.entry(lines[at]).or_default().insert(form, say);
        }
    }
    text.lines().enumerate().filter_map(|(index, text)| {
        let line = index + 1;
        let found = hits.remove(&line)?;
        let words = found.keys().map(|form| (*form).to_owned()).collect();
        let alternatives = found.values().copied().collect::<BTreeSet<_>>()
            .into_iter().collect::<Vec<_>>().join(", ");
        let message = format!("{} (say: {alternatives})", text.trim());
        Some(Breach { words, ..breach(path, line, FORBIDDEN_NAME, &message) })
    }).collect()
}

const BRITISH_FORMS: &[&str] = &[
    concat!("fav", "our"), concat!("neighb", "our"), concat!("behav", "iour"),
    concat!("hon", "our"), concat!("col", "our"), concat!("cen", "tre"),
    concat!("cen", "tred"), concat!("lic", "ence"), concat!("fib", "re"),
    concat!("judge", "ment"), concat!("travel", "led"), concat!("model", "ling"),
    concat!("model", "led"), concat!("label", "led"), concat!("label", "ling"),
    concat!("jewel", "lery"), concat!("recogn", "is"), concat!("optim", "ise"),
    concat!("optim", "ising"), concat!("optim", "ised"), concat!("organ", "is"),
    concat!("normal", "is"), concat!("minim", "is"), concat!("maxim", "is"),
    concat!("custom", "is"), concat!("summar", "is"), concat!("visual", "is"),
    concat!("serial", "is"), concat!("initial", "is"), concat!("real", "ise"),
    concat!("real", "ised"), concat!("anal", "yse"), concat!("gre", "yed"),
    concat!("gre", "y"), concat!("me", "tre"), concat!("polar", "is"),
    concat!("travel", "ling"), concat!("optim", "isation"), concat!("real", "isation"),
    concat!("real", "ising"), concat!("anal", "ysing"), concat!("cata", "logue"),
];

fn british_forms_in(text: &str) -> BTreeSet<&'static str> {
    let mut forms = BTreeSet::new();
    for word in text.split_whitespace() {
        let word = word.trim_matches(|ch: char| !ch.is_alphanumeric());
        if word.contains(|ch: char| ch.is_ascii_digit() || matches!(ch, '_' | '/' | '#' | '.' | ':' | '=')) {
            continue;
        }
        let word = word.to_ascii_lowercase();
        if let Some(form) = BRITISH_FORMS.iter().copied()
            .filter(|form| word.strip_prefix(*form).is_some_and(|rest| {
                !form.ends_with("is") || !rest.starts_with('m')
            }))
            .max_by_key(|form| form.len())
        {
            forms.insert(form);
        }
    }
    forms
}

/// Finds British spellings in Markdown prose and in non-import Slint and Rust strings.
#[must_use]
pub fn british_forms(path: &str, text: &str) -> Vec<Breach> {
    let mut hits: BTreeMap<usize, BTreeSet<&str>> = BTreeMap::new();
    if extension(path) == "md" {
        for (index, line) in markdown_prose(text).lines().enumerate() {
            hits.entry(index + 1).or_default().extend(british_forms_in(line));
        }
    } else if matches!(extension(path), "rs" | "slint")
        && let Some(source) = SourceText::new(path, text)
    {
        for literal in source.literals().into_iter().filter(|literal| !literal.import) {
            for (offset, line) in literal.text.lines().enumerate() {
                hits.entry(literal.line + offset).or_default().extend(british_forms_in(line));
            }
        }
    }
    text.lines().enumerate().filter_map(|(index, text)| {
        let line = index + 1;
        let forms = hits.remove(&line)?.into_iter().map(str::to_owned).collect::<Vec<_>>();
        (!forms.is_empty()).then(|| Breach { words: forms, ..breach(path, line, BRITISH_FORM, text.trim()) })
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::{ForbiddenName, british_forms, doc_comment_wording, forbidden_names};
    use crate::{AllowFile, BRITISH_FORM, DOC_WORDING, FORBIDDEN_NAME, Rules, WORDING, check_source, evaluate_with_files};

    #[test]
    fn forbidden_names_are_found_where_a_reader_meets_them() {
        const FORM: &str = concat!("girdle ", "diameter");
        const NAMES: &[ForbiddenName] = &[ForbiddenName { form: FORM, say: "girdle width" }];
        let cases = [
            ("a.rs", format!("/// The {FORM}.")),
            ("a.rs", concat!("// Girdle ", "Diameter").to_owned()),
            ("a.slint", concat!("Text { text: \"girdle-", "diameter\"; }").to_owned()),
            ("a.md", concat!("the girdle\n", "diameter").to_owned()),
            ("a.rs", format!("// {FORM} and {FORM}")),
        ];
        for (path, text) in cases {
            let hits = forbidden_names(path, &text, NAMES);
            assert_eq!(hits.len(), 1, "{text}");
            assert_eq!(hits[0].line, 1);
            assert_eq!(hits[0].rule, FORBIDDEN_NAME);
            assert_eq!(hits[0].words, [FORM]);
            assert!(hits[0].text.ends_with("(say: girdle width)"));
        }
        for (path, text) in [
            ("a.rs", concat!("let girdle_", "diameter_mm = 1;").to_owned()),
            ("a.rs", format!("/// `{FORM}`")),
            ("a.rs", format!("// the {FORM}s")),
            ("a.toml", FORM.to_owned()),
            ("a.rs", String::new()),
        ] {
            assert!(forbidden_names(path, &text, NAMES).is_empty(), "{text}");
        }
        assert_eq!(forbidden_names("a.md", FORM, &[]), [] as [crate::Breach; 0]);
    }

    #[test]
    fn british_forms_are_found_in_prose_and_strings_only() {
        let fav = concat!("fav", "our");
        let spelling = concat!("col", "our");
        let catalogue = concat!("cata", "logue");
        let gray_form = concat!("gre", "y");
        let neighbor_form = concat!("neighb", "our");
        let cases: &[(&str, String, &[&str])] = &[
            ("a.md", format!("It is a {fav}."), &[fav]),
            ("a.md", concat!("organ", "ise").to_owned(), &[concat!("organ", "is")]),
            ("a.md", "organism, minimism, serialism".to_owned(), &[]),
            ("a.md", format!("[{spelling}](24-rough-{spelling}.md)"), &[spelling]),
            ("a.md", format!("See [Color]({spelling}) and `{gray_form}`; {neighbor_form}."), &[neighbor_form]),
            ("a.md", format!("`{spelling}`\n```\n{spelling}\n```\n<!-- {spelling} -->"), &[]),
            ("a.md", format!("see 02-{catalogue}-and-viewing#the-stone-tab"), &[]),
            ("a.slint", format!("import {{ A }} from \"{spelling}.slint\"; Text {{ text: \"{spelling}\"; }}"), &[spelling]),
            ("a.slint", format!("// {spelling}"), &[]),
            ("a.slint", format!("import {{ A }} from \"{spelling}.slint\";\n// the {spelling} of it\nimport \"{gray_form}\"; hint: \"Merge a {neighbor_form}ing \\\" tier\"; // {fav}"),
                &[neighbor_form]),
            ("a.rs", format!("const A: &str = \"the {catalogue}\"; // {catalogue}"), &[catalogue]),
            ("a.rs", format!("\"rough_{spelling}\" \"{spelling}=1\" \"a.{spelling}\""), &[]),
            ("a.md", concat!("travel", "ling optim", "isation real", "isation real", "ising anal", "ysing").to_owned(),
                &[concat!("anal", "ysing"), concat!("optim", "isation"), concat!("real", "isation"),
                    concat!("real", "ising"), concat!("travel", "ling")]),
            ("a.toml", spelling.to_owned(), &[]),
            ("a.md", String::new(), &[]),
        ];
        for (path, text, expected) in cases {
            let hits = british_forms(path, text);
            if expected.is_empty() {
                assert!(hits.is_empty(), "{text}");
            } else {
                assert_eq!(hits.len(), 1, "{text}");
                assert_eq!(hits[0].rule, BRITISH_FORM);
                assert_eq!(hits[0].words, *expected, "{text}");
                let line = text.lines().nth(hits[0].line - 1).map(str::trim);
                assert_eq!(Some(hits[0].text.as_str()), line);
            }
        }
    }

    #[test]
    fn doc_comment_wording_is_a_rule_of_its_own() {
        const GLOW: &str = concat!("fluor", "escence");
        const LAMP: &str = concat!("uv ", "lamp");
        let text = format!("/// The {GLOW} of a stone.\nconst A: &str = \"{LAMP}\";\n// {GLOW}");
        let hits = doc_comment_wording("a.rs", &text);
        assert_eq!(hits.len(), 1);
        assert_eq!((hits[0].rule, hits[0].line, hits[0].words.as_slice()), (DOC_WORDING, 1, &[GLOW.to_owned()][..]));
        assert_eq!(doc_comment_wording("a.slint", &format!("/// {GLOW}")).len(), 1);
        assert_eq!(doc_comment_wording("a.md", &text), [] as [crate::Breach; 0]);
        let ordinary = check_source("a.rs", text.as_bytes(), &Rules::DEFAULT);
        assert_eq!(ordinary.iter().map(|hit| (hit.rule, hit.line)).collect::<Vec<_>>(),
            [(WORDING, 1), (WORDING, 2)]);
        let allow = AllowFile { path: "a.rs", rule: WORDING, term: concat!("fluor", "esc"), reason: "sample stem" };
        assert_eq!(evaluate_with_files(&hits, &[], &[allow]).len(), 2);
        assert_eq!(
            evaluate_with_files(&hits, &[], &[AllowFile { rule: DOC_WORDING, ..allow }]),
            Vec::<String>::new()
        );
    }
}
