//! Follow the editor's library modules in all potentially non-test configurations.
//! Keep source coordinates intact for diagnostics across all production rules.

mod attrs;
mod lex;
mod tests;

use std::{
    collections::BTreeMap,
    io,
    path::{Component, Path, PathBuf},
};

use attrs::Attributes;
use lex::{Token, blank};

/// The usual module search directory and the base for an explicit path differ
/// in a file such as sweep.rs, but coincide inside an inline module.
struct Directory {
    normal: PathBuf,
    explicit: PathBuf,
}

struct Module {
    path: PathBuf,
    fallback: Option<PathBuf>,
}

impl Directory {
    fn child(&self, name: &str, path: Option<&str>, inline: bool) -> PathBuf {
        let Some(literal) = path else {
            return self.normal.join(name.strip_prefix("r#").unwrap_or(name));
        };
        let start = literal.find('"').expect("quoted module path");
        let end = literal.rfind('"').expect("quoted module path");
        let relative = &literal[start + 1..end];
        let base = if inline { &self.normal } else { &self.explicit };
        let mut result = base.clone();
        for part in Path::new(relative).components() {
            match part {
                Component::Normal(name) => result.push(name),
                Component::CurDir => {}
                Component::ParentDir if result != Path::new("src") => {
                    assert!(result.pop(), "invalid module path {relative}");
                }
                _ => panic!("module path outside src: {relative}"),
            }
        }
        result
    }
}

fn after_visibility(tokens: &[Token<'_>]) -> usize {
    if tokens.first().is_none_or(|t| t.word != "pub") {
        0
    } else if tokens.get(1).is_some_and(|t| t.word == "(") {
        1 + tokens[1].span
    } else {
        1
    }
}

/// Skip a declaration or body as a unit, including brace groups in imports,
/// signatures and initializers. A field may also end at a comma or parent brace.
fn item_len(tokens: &[Token<'_>]) -> usize {
    let mut i = after_visibility(tokens);
    let kind = tokens[i].word;
    let next = tokens.get(i + 1).map_or("", |t| t.word);
    let semicolon = matches!(kind, "use" | "static" | "type" | "let")
        || kind == "const" && !matches!(next, "fn" | "unsafe" | "extern" | "async");
    let field = matches!(next, ":" | "," | "(" | "=");
    let mut angles = 0_usize;
    while i < tokens.len() {
        let token = tokens[i];
        match token.word {
            "<" => angles += 1,
            ">" => angles = angles.saturating_sub(1),
            ";" => return i + 1,
            "," if field && angles == 0 => return i + 1,
            "{" if !semicolon && angles == 0 => return i + token.span,
            _ => {}
        }
        i += token.span;
    }
    i
}

// Keep just the architecture discriminator needed to identify the native worker
// guard. Do not expose arbitrary strings, even within documentation attributes.
fn mark_architecture(tokens: &[Token<'_>], output: &mut [u8]) {
    if !matches!(tokens.first().map(|t| t.word), Some("cfg" | "cfg_attr")) {
        return;
    }
    for clause in tokens.windows(3) {
        let value = clause[2];
        if clause[0].word == "target_arch" && clause[1].word == "=" && value.word == "\"wasm32\"" {
            output[value.start..value.start + 6].copy_from_slice(b"wasm32");
        }
    }
}

struct Production {
    bytes: Vec<u8>,
    children: Vec<Module>,
}

impl Production {
    fn visit(&mut self, tokens: &[Token<'_>], dir: &Directory) {
        let mut i = 0;
        'scan: while i < tokens.len() {
            let start = i;
            let mut attrs = Attributes::default();
            while tokens.get(i).is_some_and(|t| t.word == "#") {
                let inner = tokens.get(i + 1).is_some_and(|t| t.word == "!");
                let open = i + 1 + usize::from(inner);
                let Some(group) = tokens.get(open).filter(|t| t.word == "[") else {
                    break;
                };
                i = open + group.span;
                let attribute = &tokens[open + 1..i - 1];
                mark_architecture(attribute, &mut self.bytes);
                attrs.add(attribute);
                if inner {
                    if attrs.excluded {
                        blank(&mut self.bytes[tokens[0].start..tokens[tokens.len() - 1].end()]);
                        return;
                    }
                    continue 'scan;
                }
            }
            if attrs.excluded {
                i += item_len(&tokens[i..]);
                blank(&mut self.bytes[tokens[start].start..tokens[i - 1].end()]);
                continue;
            }
            if i == tokens.len() {
                break;
            }
            let keyword = i + after_visibility(&tokens[i..]);
            if let Some([item, name, body]) = tokens.get(keyword..keyword + 3)
                && item.word == "mod"
                && matches!(body.word, ";" | "{")
            {
                let inline = body.word == "{";
                let path = dir.child(name.word, attrs.path, inline);
                i = keyword + 2 + body.span;
                if inline {
                    let child = Directory {
                        normal: path.clone(),
                        explicit: path,
                    };
                    self.visit(&tokens[keyword + 3..i - 1], &child);
                } else if attrs.path.is_some() {
                    self.children.push(Module {
                        path,
                        fallback: None,
                    });
                } else {
                    self.children.push(Module {
                        path: path.with_extension("rs"),
                        fallback: Some(path.join("mod.rs")),
                    });
                }
                continue;
            }
            let next = i + tokens[i].span;
            if tokens[i].span > 1 {
                self.visit(&tokens[i + 1..next - 1], dir);
            }
            i = next;
        }
    }
}

fn parse(text: &str, dir: &Directory) -> (String, Vec<Module>) {
    let mut source = Production {
        bytes: text.as_bytes().to_vec(),
        children: Vec::new(),
    };
    let tokens = lex::tokens(text, &mut source.bytes);
    source.visit(&tokens, dir);
    let masked = String::from_utf8(source.bytes).expect("blanking preserves UTF-8");
    (masked, source.children)
}

/// Mask comments and literal contents while retaining test modules and items.
pub(super) fn code_with_tests(text: &str) -> String {
    let mut bytes = text.as_bytes().to_vec();
    lex::tokens(text, &mut bytes);
    String::from_utf8(bytes).expect("blanking preserves UTF-8")
}

pub(super) fn code(text: &str) -> String {
    let dir = Directory {
        normal: PathBuf::from("src"),
        explicit: PathBuf::from("src"),
    };
    parse(text, &dir).0
}

fn walk(mut read: impl FnMut(&Path) -> io::Result<String>) -> Vec<(String, String)> {
    let root = Path::new("src/lib.rs");
    let mut pending = vec![Module {
        path: root.to_owned(),
        fallback: None,
    }];
    let mut found = BTreeMap::new();
    while let Some(module) = pending.pop() {
        let mut path = module.path;
        let ordinary = module.fallback.is_some();
        let mut result = read(&path);
        if result
            .as_ref()
            .is_err_and(|e| e.kind() == io::ErrorKind::NotFound)
            && let Some(other) = module.fallback
        {
            path = other;
            result = read(&path);
        }
        let text = result.unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
        let key = path.to_str().expect("UTF-8 source path").replace('\\', "/");
        if found.contains_key(&key) {
            continue;
        }
        assert!(!text.trim().is_empty(), "empty source file {key}");
        let explicit = path.parent().expect("source parent").to_owned();
        let normal = if ordinary && !path.ends_with("mod.rs") {
            path.with_extension("")
        } else {
            explicit.clone()
        };
        let (masked, modules) = parse(&text, &Directory { normal, explicit });
        if path == root {
            assert!(!masked.trim().is_empty(), "empty production root {key}");
        }
        found.insert(key, masked);
        pending.extend(modules);
    }
    found
        .into_iter()
        .filter(|(_, text)| !text.trim().is_empty())
        .collect()
}

pub(super) fn sources(root: &Path) -> Vec<(String, String)> {
    walk(|path| std::fs::read_to_string(root.join(path)))
}
