//! Check uses, not just imports. Resolve ordinary and grouped use paths
//! (including renames), keep method receivers, and report each use on its line.

use std::collections::BTreeMap;

use pleochroma_rules::Breach;

use super::{
    Function, Tokens,
    baseline::{CPU, HASH, WORKER},
};

pub(super) const STATIC_MUTEX: &str = "process-wide mutex";
pub(super) const CLOCK: &str = "clock";
pub(super) const FILES: &str = "filesystem";
pub(super) const ENVIRONMENT: &str = "environment";

#[derive(Default)]
struct Imports<'a> {
    paths: BTreeMap<(usize, &'a str), String>,
    scopes: Vec<usize>,
    parents: Vec<usize>,
    wildcards: BTreeMap<usize, Vec<String>>,
}

impl<'a> Imports<'a> {
    fn new(tokens: &Tokens<'a>) -> Self {
        let mut imports = Self {
            scopes: vec![0; tokens.words.len()],
            parents: vec![0],
            ..Self::default()
        };
        let mut scope = 0;
        let mut i = 0;
        while i < tokens.words.len() {
            imports.scopes[i] = scope;
            match tokens.word(i) {
                "use" => i = imports.group(tokens, scope, i + 1, &mut Vec::new()),
                "{" => {
                    imports.parents.push(scope);
                    scope = imports.parents.len() - 1;
                }
                "}" => scope = imports.parents[scope],
                _ => {}
            }
            i += 1;
        }
        imports
    }

    fn lookup(&self, index: usize, name: &'a str) -> Option<&str> {
        let mut scope = self.scopes[index];
        loop {
            if let Some(path) = self.paths.get(&(scope, name)) {
                return Some(path);
            }
            if scope == 0 {
                return None;
            }
            scope = self.parents[scope];
        }
    }

    fn resolve_glob(&self, index: usize, name: &str) -> Option<&'static str> {
        let mut scope = self.scopes[index];
        loop {
            if let Some(modules) = self.wildcards.get(&scope) {
                for module in modules {
                    match module.strip_prefix("std::").unwrap_or(module) {
                        "fs" if matches!(
                            name,
                            "read"
                                | "read_to_string"
                                | "read_dir"
                                | "read_link"
                                | "write"
                                | "copy"
                                | "rename"
                                | "hard_link"
                                | "soft_link"
                                | "exists"
                                | "metadata"
                                | "symlink_metadata"
                                | "set_permissions"
                                | "canonicalize"
                                | "create_dir"
                                | "create_dir_all"
                                | "remove_dir"
                                | "remove_dir_all"
                                | "remove_file"
                        ) =>
                        {
                            return Some(FILES);
                        }
                        "env"
                            if matches!(
                                name,
                                "var"
                                    | "vars"
                                    | "var_os"
                                    | "vars_os"
                                    | "args"
                                    | "args_os"
                                    | "current_dir"
                                    | "current_exe"
                                    | "set_current_dir"
                                    | "remove_var"
                                    | "set_var"
                                    | "home_dir"
                                    | "temp_dir"
                            ) =>
                        {
                            return Some(ENVIRONMENT);
                        }
                        _ => {}
                    }
                }
            }
            if scope == 0 {
                return None;
            }
            scope = self.parents[scope];
        }
    }

    fn group(
        &mut self,
        tokens: &Tokens<'a>,
        scope: usize,
        mut i: usize,
        prefix: &mut Vec<&'a str>,
    ) -> usize {
        let base = prefix.len();
        let mut rename = None;
        while i < tokens.words.len() {
            match tokens.word(i) {
                "::" | "self" => {}
                "as" => {
                    i += 1;
                    rename = Some(tokens.word(i));
                }
                "{" => {
                    i = self.group(tokens, scope, i + 1, prefix);
                    prefix.truncate(base);
                }
                "," | "}" | ";" => {
                    if prefix.len() > base || rename.is_some() || tokens.previous(i) == "self" {
                        let name =
                            rename.unwrap_or_else(|| prefix.last().copied().unwrap_or_default());
                        self.paths.insert((scope, name), prefix.join("::"));
                    }
                    prefix.truncate(base);
                    rename = None;
                    if tokens.word(i) != "," {
                        return i;
                    }
                }
                "*" => {
                    self.wildcards
                        .entry(scope)
                        .or_default()
                        .push(prefix.join("::"));
                    prefix.truncate(base);
                }
                part => prefix.push(part),
            }
            i += 1;
        }
        i
    }

    fn resolve(&self, tokens: &Tokens<'a>, start: usize, end: usize) -> String {
        let head = tokens.word(start);
        let mut path = self.lookup(start, head).unwrap_or(head).to_owned();
        for &piece in &tokens.words[start + 1..=end] {
            path.push_str(piece);
        }
        path
    }
}

fn category(path: &str) -> Option<&'static str> {
    let path = path.strip_prefix("std::").unwrap_or(path);
    let (module, _) = path.split_once("::").unwrap_or(("", path));
    let name = path.rsplit("::").next()?;
    match (module, name) {
        ("fs" | "File" | "OpenOptions" | "DirBuilder", _)
        | (
            _,
            "read_dir" | "is_dir" | "is_file" | "is_symlink" | "exists" | "try_exists"
            | "canonicalize" | "read_link" | "metadata" | "symlink_metadata",
        ) => Some(FILES),
        ("env", _) | (_, "env" | "option_env") => Some(ENVIRONMENT),
        (_, "elapsed" | "now") => Some(CLOCK),
        (_, "available_parallelism") | ("num_cpus", "get" | "get_physical") => Some(CPU),
        (_, "spawn" | "spawn_scoped" | "spawn_unchecked" | "scope") => Some(WORKER),
        _ => None,
    }
}

fn path_start(tokens: &Tokens<'_>, mut index: usize) -> usize {
    while index >= 2
        && tokens.previous(index) == "::"
        && tokens
            .word(index - 2)
            .starts_with(|c: char| c.is_alphabetic() || c == '_')
    {
        index -= 2;
    }
    index
}

fn closing(tokens: &Tokens<'_>, open: usize) -> usize {
    let mut depth = 0_usize;
    for (i, &word) in tokens.words.iter().enumerate().skip(open) {
        match word {
            "(" => depth += 1,
            ")" => {
                depth -= 1;
                if depth == 0 {
                    return i;
                }
            }
            _ => {}
        }
    }
    open
}

/// Retain the constructor, worker expression or CPU call in the key. For
/// `thread::scope` use only the opening of the closure. Its spawn is checked
/// separately, so a change to the work loop cannot hide an extra spawn.
fn matched(tokens: &Tokens<'_>, start: usize, i: usize, rule: &str) -> String {
    let end = if rule == HASH && tokens.word(i + 3) == "(" {
        closing(tokens, i + 3)
    } else if rule == WORKER && tokens.word(i) == "scope" {
        (i + 5).min(tokens.words.len() - 1)
    } else if matches!(rule, CPU | WORKER) && tokens.called(i) {
        closing(tokens, i + 1)
    } else {
        i
    };
    let from = if i >= 2 && tokens.previous(i) == "." {
        i - 2
    } else {
        start
    };
    tokens.words[from..=end].concat()
}

fn inspect<'a>(
    tokens: &Tokens<'a>,
    imports: &Imports<'a>,
    i: usize,
    function: Function<'_>,
    path: &str,
) -> Option<Breach> {
    let word = tokens.word(i);
    if !word.starts_with(|c: char| c.is_alphabetic() || c == '_') || tokens.previous(i) == "fn" {
        return None;
    }
    let imported = imports.lookup(i, word);
    let hash = word == "DefaultHasher" || imported.is_some_and(|p| p.ends_with("::DefaultHasher"));
    let next = tokens.word(i + 1);
    // Inspect the last component only, including references taken as values.
    // A type argument list is part of a call, not another path component.
    if !hash && next == "::" && tokens.word(i + 2) != "<" {
        return None;
    }
    let start = path_start(tokens, i);
    let direct = tokens.called(i) || next == "!" || next == "::";
    let glob = if !imports.wildcards.is_empty()
        && start == i
        && tokens.previous(i) != "."
        && imported.is_none()
        && next != "!"
    {
        imports.resolve_glob(i, word)
    } else {
        None
    };
    let rule = if hash {
        HASH
    } else if let Some(rule) = glob {
        rule
    } else if direct || start < i || imported.is_some() {
        category(&imports.resolve(tokens, start, i))?
    } else {
        return None;
    };
    let native = if function.native { "native " } else { "" };
    let usage = matched(tokens, start, i, rule);
    let text = format!("{native}{}: {usage}", function.name);
    Some(tokens.breach(path, i, rule, text))
}

/// A static inside a function is still shared by the process. Inspect its
/// declared type through nested wrappers, stopping before the initializer.
/// The caller has already masked comments, literals and test-only items.
fn static_mutex<'a>(
    tokens: &Tokens<'a>,
    imports: &Imports<'a>,
    i: usize,
    path: &str,
) -> Option<Breach> {
    let name = i + 1 + usize::from(tokens.word(i + 1) == "mut");
    if tokens.previous(i) == "'" || tokens.word(name + 1) != ":" {
        return None;
    }
    let mut depth = 0_usize;
    for j in name + 2..tokens.words.len() {
        let word = tokens.word(j);
        match word {
            "=" | ";" | "fn" if depth == 0 => break,
            "(" | "[" | "{" | "<" => depth += 1,
            ")" | "]" | "}" | ">" => depth = depth.saturating_sub(1),
            _ => {}
        }
        if word == "Mutex"
            || imports
                .lookup(j, word)
                .is_some_and(|p| p.ends_with("::Mutex"))
        {
            let text = format!(
                "static {}: {}",
                tokens.word(name),
                tokens.words[name + 2..=j].concat()
            );
            return Some(tokens.breach(path, i, STATIC_MUTEX, text));
        }
    }
    None
}

fn static_mutex_findings<'a>(
    path: &str,
    tokens: &Tokens<'a>,
    imports: &Imports<'a>,
) -> Vec<Breach> {
    let mut breaches = Vec::new();
    if path == "src/sweep/workers.rs" {
        return breaches;
    }
    // A thread_local! declaration uses static syntax but owns one value per
    // thread. Only exempt the immediate declarations in that macro.
    let mut groups = Vec::new();
    for (i, &word) in tokens.words.iter().enumerate() {
        match word {
            "{" | "[" | "(" => groups.push(i),
            "}" | "]" | ")" => {
                groups.pop();
            }
            "static" => {
                let local = groups.last().is_some_and(|&open| {
                    open >= 2
                        && tokens.previous(open) == "!"
                        && tokens.word(open - 2) == "thread_local"
                });
                if !local && let Some(hit) = static_mutex(tokens, imports, i, path) {
                    breaches.push(hit);
                }
            }
            _ => {}
        }
    }
    breaches
}

pub(super) fn findings(path: &str, code: &str) -> Vec<Breach> {
    let tokens = Tokens::new(code);
    let imports = Imports::new(&tokens);
    let mut breaches = static_mutex_findings(path, &tokens, &imports);
    let mut in_use = false;
    tokens.visit(|i, function| {
        if tokens.word(i) == "use" {
            in_use = true;
        } else if tokens.word(i) == ";" {
            in_use = false;
        } else if !in_use && let Some(breach) = inspect(&tokens, &imports, i, function, path) {
            breaches.push(breach);
        }
    });
    breaches
}
