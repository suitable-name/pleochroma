//! The wiring rule: a `.rs` file that no module declaration reaches is never compiled.
//!
//! The walk starts at the crate roots (`src/lib.rs`, `src/main.rs`, `src/bin/*.rs`,
//! `src/bin/*/main.rs`, `build.rs`, and the top-level files of `tests`, `benches` and
//! `examples`, plus `main.rs` one directory below those) and follows every `mod x;` in code
//! (comments and strings are masked by the lexer, `cfg` attributes do not matter) to the file
//! it names, which is `name.rs` or `name/mod.rs` below the module's folder: the module tree
//! matches the folder tree, and a `#[path]` attribute is not followed (it is a breach of its
//! own, [`crate::PATH_ATTRIBUTE`]). Whatever is left over is a breach.

use std::collections::{BTreeMap, HashSet};

use crate::{
    Breach, SourceFile, UNWIRED_FILE,
    lexer::{Kind, Syntax, classify},
};

/// One token of the code of a file; comments are dropped.
#[derive(Debug, PartialEq, Eq)]
enum Tok {
    Word(String),
    Punct(char),
}

/// One `mod name;` declaration.
struct Decl {
    name: String,
    /// The names of the inline modules around the declaration, outermost first.
    inline: Vec<String>,
}

/// A file that is part of the module tree, and how its child modules are laid out.
struct Wired {
    path: String,
    /// A crate root or a `mod.rs` file: its children sit next to it, not in a folder named
    /// after it.
    mod_rs: bool,
}

fn is_word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn tokens(text: &str) -> Vec<Tok> {
    let kinds = classify(text, Syntax::Rust);
    let mut out = Vec::new();
    let mut chars = text.char_indices().peekable();
    while let Some((at, ch)) = chars.next() {
        let mut end = at + ch.len_utf8();
        match kinds[at] {
            Kind::Code if is_word_char(ch) => {
                while let Some(&(next, more)) = chars.peek() {
                    if kinds[next] != Kind::Code || !is_word_char(more) {
                        break;
                    }
                    end = next + more.len_utf8();
                    chars.next();
                }
                out.push(Tok::Word(text[at..end].to_owned()));
            }
            Kind::Code if !ch.is_whitespace() => out.push(Tok::Punct(ch)),
            Kind::Text | Kind::Comment | Kind::Code => {}
        }
    }
    out
}

/// True when the `[` at `index` opens an attribute (`#[` or `#![`).
fn opens_attribute(toks: &[Tok], index: usize) -> bool {
    let hash = Tok::Punct('#');
    let bang = Tok::Punct('!');
    (index >= 1 && toks[index - 1] == hash)
        || (index >= 2 && toks[index - 1] == bang && toks[index - 2] == hash)
}

/// Every `mod name;` of the code, with its inline nesting. A `#[path]` attribute is not read:
/// the module tree matches the folder tree (the [`crate::PATH_ATTRIBUTE`] rule reports the
/// attribute), so a file named only by one is unwired.
fn declarations(text: &str) -> Vec<Decl> {
    let toks = tokens(text);
    let mut out = Vec::new();
    let mut stack: Vec<Option<String>> = Vec::new();
    let mut attr_depth = 0_usize;
    let mut index = 0;
    while index < toks.len() {
        match &toks[index] {
            Tok::Punct('[') if attr_depth > 0 || opens_attribute(&toks, index) => attr_depth += 1,
            Tok::Punct(']') => attr_depth = attr_depth.saturating_sub(1),
            Tok::Word(word) if word == "mod" && attr_depth == 0 => {
                if let (Some(Tok::Word(name)), Some(Tok::Punct(end))) =
                    (toks.get(index + 1), toks.get(index + 2))
                    && (*end == ';' || *end == '{')
                {
                    if *end == ';' {
                        let inline = stack.iter().flatten().cloned().collect();
                        out.push(Decl {
                            name: name.clone(),
                            inline,
                        });
                    } else {
                        stack.push(Some(name.clone()));
                    }
                    index += 3;
                    continue;
                }
            }
            Tok::Punct('{') if attr_depth == 0 => stack.push(None),
            Tok::Punct('}') if attr_depth == 0 => {
                stack.pop();
            }
            _ => {}
        }
        index += 1;
    }
    out
}

fn normalize(path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for seg in path.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            other => parts.push(other),
        }
    }
    parts.join("/")
}

fn join(dir: &str, rel: &str) -> String {
    normalize(&format!("{dir}/{rel}"))
}

fn parent(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// The folder that holds the child modules of `file`.
fn module_dir(file: &Wired) -> String {
    let dir = parent(&file.path);
    if file.mod_rs {
        dir.to_owned()
    } else {
        let name = file_name(&file.path);
        join(dir, name.strip_suffix(".rs").unwrap_or(name))
    }
}

/// The files a declaration can mean, each with whether it is laid out like a `mod.rs`.
fn candidates(file: &Wired, decl: &Decl) -> Vec<(String, bool)> {
    let mdir = module_dir(file);
    let nested = decl.inline.join("/");
    let base = join(&mdir, &nested);
    vec![
        (join(&base, &format!("{}.rs", decl.name)), false),
        (join(&base, &format!("{}/mod.rs", decl.name)), true),
    ]
}

/// True for the files the compiler is pointed at directly.
fn is_root(path: &str) -> bool {
    let segs: Vec<&str> = path.split('/').collect();
    let n = segs.len();
    let last = segs[n - 1];
    let anchored = |end: usize| !segs[..end].contains(&"src");
    if last == "build.rs" {
        return anchored(n - 1);
    }
    if n >= 2 && segs[n - 2] == "src" && matches!(last, "lib.rs" | "main.rs") {
        return anchored(n - 2);
    }
    if n >= 3 && segs[n - 3] == "src" && segs[n - 2] == "bin" {
        return anchored(n - 3);
    }
    if n >= 4 && segs[n - 4] == "src" && segs[n - 3] == "bin" && last == "main.rs" {
        return anchored(n - 4);
    }
    ["tests", "benches", "examples"].iter().any(|dir| {
        (n >= 2 && segs[n - 2] == *dir && anchored(n - 2))
            || (n >= 3 && segs[n - 3] == *dir && last == "main.rs" && anchored(n - 3))
    })
}

/// The `.rs` files of `files` that no module declaration reaches from a crate root, one
/// breach each at line 1. `file_roots` are paths the caller named as single files; they are
/// starting points and are never reported. `module_roots` are crate roots outside the standard
/// layout (a `[lib] path` such as `build/lib.rs`): like `src/lib.rs` they start the walk, and
/// their child modules sit next to them.
#[must_use]
pub fn unwired_files(
    files: &[SourceFile],
    file_roots: &[String],
    module_roots: &[String],
) -> Vec<Breach> {
    let rs: BTreeMap<&str, &SourceFile> = files
        .iter()
        .filter(|file| {
            std::path::Path::new(&file.path)
                .extension()
                .is_some_and(|ext| ext == "rs")
        })
        .map(|file| (file.path.as_str(), file))
        .collect();
    let mut wired: HashSet<String> = HashSet::new();
    let mut queue: Vec<Wired> = Vec::new();
    for path in rs.keys() {
        let root = is_root(path) || module_roots.iter().any(|known| known == path);
        if root || file_roots.iter().any(|known| known == path) {
            wired.insert((*path).to_owned());
            let mod_rs = root || file_name(path) == "mod.rs";
            queue.push(Wired {
                path: (*path).to_owned(),
                mod_rs,
            });
        }
    }
    while let Some(file) = queue.pop() {
        let Some(text) = rs[file.path.as_str()].text() else {
            continue;
        };
        for decl in declarations(text) {
            let hit = candidates(&file, &decl)
                .into_iter()
                .find(|(path, _)| rs.contains_key(path.as_str()));
            if let Some((path, mod_rs)) = hit
                && wired.insert(path.clone())
            {
                queue.push(Wired { path, mod_rs });
            }
        }
    }
    rs.keys()
        .filter(|path| !wired.contains(**path))
        .map(|path| Breach {
            words: Vec::new(),
            path: (*path).to_owned(),
            line: 1,
            rule: UNWIRED_FILE,
            text: "not reached by any mod declaration".to_owned(),
        })
        .collect()
}
