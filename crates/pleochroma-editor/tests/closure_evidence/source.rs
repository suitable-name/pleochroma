//! Resolve the editor's ordinary module declarations and test functions from source.
//! This is a static review aid. The test runner still has to report which tests ran.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

fn block_comment(text: &str) -> usize {
    let mut depth = 1;
    let mut offset = 2;
    while depth > 0 {
        match &text.as_bytes()[offset..] {
            [b'/', b'*', ..] => depth += 1,
            [b'*', b'/', ..] => depth -= 1,
            [] => panic!("unterminated block comment"),
            _ => {
                offset += 1;
                continue;
            }
        }
        offset += 2;
    }
    offset
}

fn literal(text: &str) -> Option<usize> {
    let rest = text.strip_prefix(['b', 'c']).unwrap_or(text);
    if let Some(raw) = rest.strip_prefix('r') {
        let hashes = raw.len() - raw.trim_start_matches('#').len();
        let body = raw[hashes..].strip_prefix('"')?;
        let close = format!("\"{}", &raw[..hashes]);
        return Some(text.len() - body.len() + body.find(&close)? + close.len());
    }
    let quote = rest.chars().next()?;
    if quote == '\'' {
        // A label or lifetime is not a character literal.
        let first = rest[1..].chars().next()?;
        if first != '\\' && !rest[1 + first.len_utf8()..].starts_with('\'') {
            return None;
        }
    } else if quote != '"' {
        return None;
    }
    let mut chars = rest.char_indices().skip(1);
    while let Some((i, ch)) = chars.next() {
        if ch == quote {
            return Some(text.len() - rest.len() + i + 1);
        }
        if ch == '\\' {
            chars.next();
        }
    }
    panic!("unterminated literal");
}

/// Keep each literal as a single operand. Nothing inside it can declare a test.
fn words(mut text: &str) -> Vec<&str> {
    let mut result = Vec::new();
    while !text.is_empty() {
        text = text.trim_start();
        if text.starts_with("//") {
            text = &text[text.find('\n').unwrap_or(text.len())..];
        } else if text.starts_with("/*") {
            text = &text[block_comment(text)..];
        } else if let Some(first) = text.chars().next() {
            let len = literal(text).unwrap_or_else(|| {
                let left = text.trim_start_matches(|c: char| c == '_' || c.is_alphanumeric());
                (text.len() - left.len()).max(first.len_utf8())
            });
            let (word, rest) = text.split_at(len);
            result.push(word);
            text = rest;
        }
    }
    result
}

/// Preserve token boundaries and quoted values across line wrapping and trailing commas.
pub fn normalized(text: &str) -> Vec<&str> {
    let tokens = words(text);
    let mut kept = Vec::new();
    for (i, &token) in tokens.iter().enumerate() {
        if token != "," || !matches!(tokens.get(i + 1).copied(), Some(")" | "]" | "}")) {
            kept.push(token);
        }
    }
    kept
}

fn group_len(tokens: &[&str]) -> usize {
    let mut depth = 0;
    for (i, &token) in tokens.iter().enumerate() {
        match token {
            "{" | "[" | "(" => depth += 1,
            "}" | "]" | ")" => depth -= 1,
            _ => {}
        }
        if depth == 0 {
            return i + 1;
        }
    }
    panic!("unterminated group");
}

#[derive(Default)]
struct File {
    children: BTreeSet<String>,
    tests: BTreeSet<String>,
    functions: BTreeMap<String, String>,
}

impl File {
    fn parse(text: &str) -> Self {
        let mut file = Self::default();
        file.items(&words(text), "");
        file
    }

    fn items(&mut self, mut tokens: &[&str], prefix: &str) {
        while !tokens.is_empty() {
            let mut test = false;
            let mut enabled = true;
            while tokens.starts_with(&["#", "["]) || tokens.starts_with(&["#", "!", "["]) {
                let inner = tokens[1] == "!";
                let start = if inner { 2 } else { 1 };
                let end = start + group_len(&tokens[start..]);
                match &tokens[start + 1..end - 1] {
                    ["test"] => test = true,
                    ["cfg", "(", "test", ")"]
                    | [
                        "cfg",
                        "(",
                        "any",
                        "(",
                        "test",
                        ",",
                        "feature",
                        "=",
                        "\"test-fixtures\"",
                        ")",
                        ")",
                    ]
                    | [
                        "cfg",
                        "(",
                        "not",
                        "(",
                        "target_arch",
                        "=",
                        "\"wasm32\"",
                        ")",
                        ")",
                    ] => {}
                    ["should_panic", "(", "expected", "=", reason, ")"] => {
                        enabled &= reason
                            .strip_prefix('"')
                            .and_then(|s| s.strip_suffix('"'))
                            .is_some_and(|s| !s.trim().is_empty());
                    }
                    ["ignore" | "should_panic" | "cfg" | "cfg_attr" | "path", ..] => {
                        enabled = false;
                    }
                    _ => {}
                }
                if inner && !enabled {
                    return;
                }
                tokens = &tokens[end..];
            }
            if let Some(rest) = tokens.strip_prefix(&["pub"]) {
                tokens = if rest.first() == Some(&"(") {
                    &rest[group_len(rest)..]
                } else {
                    rest
                };
            }
            match tokens {
                ["mod", name, ";", rest @ ..] => {
                    if enabled {
                        self.children.insert(format!("{prefix}{name}"));
                    }
                    tokens = rest;
                }
                ["mod", name, "{", ..] => {
                    let end = 2 + group_len(&tokens[2..]);
                    if enabled {
                        self.items(&tokens[3..end - 1], &format!("{prefix}{name}/"));
                    }
                    tokens = &tokens[end..];
                }
                ["fn", name, "(", ..] => {
                    let mut i = 2 + group_len(&tokens[2..]);
                    while i < tokens.len() && !matches!(tokens[i], "{" | ";") {
                        i += group_len(&tokens[i..]);
                    }
                    if tokens.get(i) == Some(&"{") {
                        let end = i + group_len(&tokens[i..]);
                        if enabled {
                            let body = tokens[i + 1..end - 1].join(" ");
                            if test && !body.is_empty() && !body.starts_with("return ") {
                                self.tests.insert((*name).to_owned());
                            }
                            self.functions.insert((*name).to_owned(), body);
                        }
                        i = end;
                    }
                    tokens = &tokens[i..];
                }
                [] => break,
                _ => tokens = &tokens[group_len(tokens)..],
            }
        }
    }
}

pub fn path_in_editor(path: &str) -> bool {
    matches!(path, "README.md" | "Cargo.toml")
        || (path.starts_with("src/") || path.starts_with("tests/") || path.starts_with("benches/"))
            && path
                .split('/')
                .all(|part| !matches!(part, "" | "." | "..") && !part.contains(['\\', ':']))
}

#[derive(Default)]
pub struct Sources(BTreeMap<String, File>);

impl Sources {
    pub(super) fn replace(&mut self, path: &str, text: &str) {
        self.0.insert(path.to_owned(), File::parse(text));
    }

    fn file(&mut self, path: &str) -> Result<&File, String> {
        if !self.0.contains_key(path) {
            let source = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
                .map_err(|error| format!("{path}: {error}"))?;
            self.replace(path, &source);
        }
        Ok(&self.0[path])
    }

    /// Follow declarations from the library or Cargo's integration test roots.
    /// A file on disk with a disconnected ancestor cannot supply a regression.
    fn registered(&mut self, path: &str) -> Result<(), String> {
        let is_rust = Path::new(path)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
        if !path_in_editor(path) || !is_rust {
            return Err(format!("invalid test path {path}"));
        }
        let mut parts = path.split('/');
        let root = parts.next().expect("root component");
        let mut parent = match root {
            "tests" if path.starts_with("tests/support/") => "tests/rules.rs".to_owned(),
            "src" => "src/lib.rs".to_owned(),
            "tests" => {
                let target = parts.next().expect("integration target");
                if parts.clone().next().is_none() {
                    return Ok(());
                }
                format!("tests/{target}/main.rs")
            }
            _ => return Err(format!("no test root for {path}")),
        };
        let mut dir = parent
            .rsplit_once('/')
            .expect("test directory")
            .0
            .to_owned();
        let mut inline = String::new();
        for part in parts {
            if path == parent {
                return Ok(());
            }
            let name = part.strip_suffix(".rs").unwrap_or(part);
            inline.push_str(name);
            dir.push('/');
            dir.push_str(name);
            let current = self.file(&parent)?;
            if current.children.contains(&inline) {
                parent = format!("{dir}.rs");
                if !Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join(&parent)
                    .is_file()
                {
                    parent = format!("{dir}/mod.rs");
                }
                inline.clear();
            } else {
                inline.push('/');
            }
        }
        if path != parent {
            return Err(format!("{path} not registered below {parent}"));
        }
        Ok(())
    }

    pub(super) fn test(&mut self, location: &str, reviewed: bool) -> Result<(), String> {
        let (path, name) = location
            .split_once("::")
            .ok_or_else(|| location.to_owned())?;
        self.registered(path)?;
        let file = self.file(path)?;
        if !file.tests.contains(name) {
            return Err(format!("missing or disabled test {location}"));
        }
        if reviewed
            && words(&file.functions[name])
                .windows(2)
                .any(|w| w == ["return", ";"])
        {
            return Err(format!(
                "{location} has a premature exit. Review fixture status"
            ));
        }
        Ok(())
    }

    pub(super) fn body(&mut self, path: &str, name: &str) -> Result<&str, String> {
        self.file(path)?
            .functions
            .get(name)
            .map(String::as_str)
            .ok_or_else(|| format!("missing function {path}::{name}"))
    }
}

#[test]
fn refusal_tests_must_name_the_expected_panic() {
    let path = "tests/support/production/tests.rs";
    let location = format!("{path}::empty_module_fails_the_scan");
    let mut sources = Sources::default();
    sources.test(&location, true).expect("specific refusal");
    let source = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
        .expect("guard fixture");
    for broad in ["#[should_panic]", r#"#[should_panic(expected = "")]"#] {
        let changed = source.replace(r#"#[should_panic(expected = "empty source file")]"#, broad);
        sources.replace(path, &changed);
        assert!(sources.test(&location, true).is_err(), "{broad} accepted");
    }
}
