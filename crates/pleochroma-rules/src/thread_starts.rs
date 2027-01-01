use std::collections::BTreeMap;

use crate::{
    Breach, SourceText, THREAD_START,
    check::{breach, extension, line_text},
    lexer::is_word_byte,
};

/// Compares the thread starts counted per file with `may_start`.
///
/// `may_start` lists the files that may start a thread, each with its reason: a file with a
/// start and no row is a problem, and so is a row whose file starts nothing.
#[must_use]
pub fn problems(starts: &BTreeMap<String, usize>, may_start: &[(&str, &str)]) -> Vec<String> {
    let unlisted = starts
        .iter()
        .filter(|&(path, &count)| count > 0 && may_start.iter().all(|&(listed, _)| listed != path))
        .map(|(path, count)| {
            format!("{path}: {count} thread start(s) without a row; start helpers with `pleochroma::share_out`")
        });
    let stale = may_start
        .iter()
        .filter(|&&(listed, _)| starts.get(listed).is_none_or(|&count| count == 0))
        .map(|&(listed, _)| format!("{listed}: listed, but it starts no thread"));
    unlisted.chain(stale).collect()
}

/// Finds thread creation through bare, builder, or scoped calls, and imports of the bare call.
#[must_use]
pub fn thread_starts(source: &SourceText) -> Vec<Breach> {
    if extension(source.path()) != "rs" {
        return Vec::new();
    }
    let code = source.code();
    let tokens = tokens(&code);
    let mut hits = Vec::new();
    let mut using = false;
    for (index, &(offset, token)) in tokens.iter().enumerate() {
        let next = |n| tokens.get(index + n).map(|&(_, token)| token);
        match (token, next(1), next(2)) {
            ("use", _, _) => using = true,
            (";", _, _) => using = false,
            ("thread", Some("::"), Some("spawn")) | (".", Some("spawn_scoped"), Some("(")) => {
                hits.push(offset);
            }
            ("thread", Some("::"), Some("{")) if using => {
                hits.extend(imported_spawns(&tokens[index + 3..]));
            }
            (".", Some("spawn"), Some("(")) if next(3) != Some(")") && next(3).is_some() => {
                hits.push(offset);
            }
            _ => {}
        }
    }
    hits.sort_unstable();
    hits.dedup();
    let newlines: Vec<_> = code.match_indices('\n').map(|(at, _)| at).collect();
    hits.into_iter().map(|at| {
        let line = newlines.partition_point(|&newline| newline < at) + 1;
        breach(source.path(), line, THREAD_START, line_text(source.text(), line))
    }).collect()
}

fn tokens(code: &str) -> Vec<(usize, &str)> {
    let bytes = code.as_bytes();
    let mut at = 0;
    let mut found = Vec::new();
    while at < bytes.len() {
        if bytes[at].is_ascii_whitespace() {
            at += 1;
            continue;
        }
        let start = at;
        if is_word_byte(bytes[at]) {
            at += bytes[at..].iter().take_while(|&&byte| is_word_byte(byte)).count();
        } else if bytes[at..].starts_with(b"::") {
            at += 2;
        } else {
            at += 1;
        }
        found.push((start, &code[start..at]));
    }
    found
}

fn imported_spawns(tokens: &[(usize, &str)]) -> Vec<usize> {
    let mut hits = Vec::new();
    let mut depth = 1;
    let mut item_start = true;
    for &(at, token) in tokens {
        match token {
            "{" => depth += 1,
            "}" => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            ";" => break,
            "spawn" if depth == 1 && item_start => hits.push(at),
            _ => {}
        }
        item_start = token == ",";
    }
    hits
}

#[cfg(test)]
mod tests {
    use super::thread_starts;
    use crate::{SourceText, THREAD_START};

    #[test]
    fn thread_starts_of_every_form_are_found() {
        let rows: &[(&str, &[usize])] = &[
            ("std::thread::spawn(f);", &[1]),
            ("thread::spawn::<_, ()>(f);", &[1]),
            ("use std::thread::spawn;", &[1]),
            ("use std::thread::{sleep, spawn};", &[1]),
            ("use std::{io::{self}, thread::{spawn as start, sleep}};", &[1]),
            ("scope.spawn(move || work());", &[1]),
            ("s.spawn(move || work());", &[1]),
            ("let t = builder.spawn(f); t.unwrap();", &[1]),
            (r#"b.spawn(f).unwrap_or_else(|e| panic!("{e}"));"#, &[1]),
            ("Builder::new().spawn(f)?;", &[1]),
            ("Builder::new()\n    .name(n)\n    .spawn(\n        f)", &[3]),
            ("b.spawn_scoped(scope, f);", &[1]),
            ("scope.spawn(f); thread::spawn(g);", &[1, 1]),
            (r#"Command::new("x").spawn()?;"#, &[]),
            (".spawn( )", &[]),
            ("Worker::spawn(f);", &[]),
            ("spawn_local(f);", &[]),
            ("my_thread::spawner();", &[]),
            ("use std::thread::{sleep, spawner};", &[]),
            ("Builder::new().name(n);", &[]),
            ("// thread::spawn(f)", &[]),
            (r#"let a = "scope.spawn(f)";"#, &[]),
            ("", &[]),
        ];
        for &(text, expected) in rows {
            let source = SourceText::new("a.rs", text).unwrap_or_else(|| panic!("read sample"));
            let hits = thread_starts(&source);
            assert_eq!(hits.iter().map(|hit| hit.line).collect::<Vec<_>>(), expected, "{text}");
            assert!(hits.iter().all(|hit| hit.rule == THREAD_START), "{text}");
        }
        let slint = SourceText::new("a.slint", "thread::spawn(f)").unwrap_or_else(|| panic!("read sample"));
        assert_eq!(thread_starts(&slint), [] as [crate::Breach; 0]);
    }
}
