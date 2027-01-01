//! The modules and functions of one scope, with the attributes that switch them off.

use std::collections::BTreeSet;

use super::lex::group_len;

/// What a build enables. The evidence host is Linux on `x86_64` with debug assertions.
#[derive(Debug)]
pub struct Build {
    /// The active features of the package.
    pub features: BTreeSet<String>,
}

impl Build {
    /// The value of the `cfg` predicate in `tokens`, `None` when it cannot be told.
    fn predicate(&self, tokens: &[String]) -> Option<bool> {
        let name = tokens.first()?.as_str();
        match tokens.get(1).map(String::as_str) {
            None => match name {
                "test" | "unix" | "debug_assertions" => Some(true),
                "windows" => Some(false),
                _ => None,
            },
            Some("=") => {
                let value = tokens.get(2)?.trim_matches('"');
                match name {
                    "feature" => Some(self.features.contains(value)),
                    "target_os" => Some(value == "linux"),
                    "target_family" => Some(value == "unix"),
                    "target_arch" => Some(value == "x86_64"),
                    "target_env" => Some(value == "gnu"),
                    "target_pointer_width" => Some(value == "64"),
                    _ => None,
                }
            }
            Some("(") => {
                let end = 1 + group_len(&tokens[1..]);
                let parts = arguments(&tokens[2..end - 1]);
                let mut values = parts.into_iter().map(|part| self.predicate(part));
                match name {
                    "all" => values.try_fold(true, |all, value| Some(value? && all)),
                    "any" => values.try_fold(false, |any, value| Some(value? || any)),
                    "not" => values.next()?.map(|value| !value),
                    _ => None,
                }
            }
            Some(_) => None,
        }
    }
}

/// The comma-separated parts of an argument list, commas in nested groups kept.
pub fn arguments(mut tokens: &[String]) -> Vec<&[String]> {
    let mut parts = Vec::new();
    let mut offset = 0;
    while offset < tokens.len() {
        if tokens[offset] == "," {
            parts.push(&tokens[..offset]);
            tokens = &tokens[offset + 1..];
            offset = 0;
        } else {
            offset += group_len(&tokens[offset..]);
        }
    }
    if !tokens.is_empty() {
        parts.push(tokens);
    }
    parts
}

/// The attributes of one item.
#[derive(Clone, Default)]
pub struct Marks {
    /// The item carries `#[test]`.
    pub test: bool,
    /// The item is `#[ignore]`d in this build.
    pub ignored: bool,
    /// Why the item is not compiled in this build.
    pub off: Option<String>,
}

impl Marks {
    fn apply(&mut self, attribute: &[String], build: &Build) {
        let Some(name) = attribute.first() else {
            return;
        };
        match name.as_str() {
            "test" if attribute.len() == 1 => self.test = true,
            "ignore" => self.ignored = true,
            "path" => self.off = Some("a path attribute redirects it".to_owned()),
            "cfg" if attribute.len() > 3 => {
                let inside = &attribute[2..attribute.len() - 1];
                if build.predicate(inside) != Some(true) {
                    self.off = Some(format!("cfg({})", inside.join(" ")));
                }
            }
            "cfg_attr" if attribute.len() > 3 => {
                let parts = arguments(&attribute[2..attribute.len() - 1]);
                let Some((predicate, rest)) = parts.split_first() else {
                    return;
                };
                if build.predicate(predicate) != Some(false) {
                    for part in rest {
                        self.apply(part, build);
                    }
                }
            }
            _ => {}
        }
    }
}

/// A `mod` declaration.
pub struct Module {
    pub name: String,
    pub marks: Marks,
    /// The tokens between the braces of an inline module, `None` for a file module.
    pub inline: Option<Vec<String>>,
}

/// A function with a body.
pub struct Function {
    pub name: String,
    pub marks: Marks,
    pub body: Vec<String>,
}

/// The items of one file or inline module.
#[derive(Default)]
pub struct Scope {
    pub modules: Vec<Module>,
    pub functions: Vec<Function>,
    /// Why the whole scope is not compiled (an inner attribute).
    pub off: Option<String>,
}

/// Reads the attributes at the front of `tokens` and returns what follows them.
fn attributes<'a>(
    mut tokens: &'a [String],
    build: &Build,
    marks: &mut Marks,
    scope: &mut Scope,
) -> &'a [String] {
    while tokens.first().is_some_and(|token| token == "#") {
        let inner = tokens.get(1).is_some_and(|token| token == "!");
        let open = if inner { 2 } else { 1 };
        if tokens.get(open).is_none_or(|token| token != "[") {
            break;
        }
        let end = open + group_len(&tokens[open..]);
        let attribute = &tokens[open + 1..end - 1];
        if inner {
            let mut own = Marks::default();
            own.apply(attribute, build);
            scope.off = scope.off.take().or(own.off);
        } else {
            marks.apply(attribute, build);
        }
        tokens = &tokens[end..];
    }
    tokens
}

/// Skips visibility and function qualifiers.
fn qualifiers(mut tokens: &[String]) -> &[String] {
    loop {
        match tokens.first().map(String::as_str) {
            Some("pub") => {
                tokens = &tokens[1..];
                if tokens.first().is_some_and(|token| token == "(") {
                    tokens = &tokens[group_len(tokens)..];
                }
            }
            Some("const" | "async" | "unsafe")
                if tokens
                    .get(1)
                    .is_some_and(|next| matches!(next.as_str(), "fn" | "async" | "unsafe")) =>
            {
                tokens = &tokens[1..];
            }
            _ => return tokens,
        }
    }
}

/// The `mod` or `fn` item at the front of `tokens`; returns what follows it.
fn item<'a>(tokens: &'a [String], marks: Marks, scope: &mut Scope) -> &'a [String] {
    let keyword = tokens[0].as_str();
    if !matches!(keyword, "mod" | "fn") || tokens.len() < 3 {
        return &tokens[group_len(tokens)..];
    }
    let name = tokens[1].clone();
    let mut at = 2;
    while at < tokens.len() && tokens[at] != "{" && tokens[at] != ";" {
        at += group_len(&tokens[at..]);
    }
    let Some(opener) = tokens.get(at) else {
        return &[];
    };
    let (end, body) = if opener == "{" {
        let end = at + group_len(&tokens[at..]);
        (end, Some(tokens[at + 1..end - 1].to_vec()))
    } else {
        (at + 1, None)
    };
    if keyword == "mod" {
        scope.modules.push(Module {
            name,
            marks,
            inline: body,
        });
    } else if let Some(body) = body {
        scope.functions.push(Function { name, marks, body });
    }
    &tokens[end..]
}

/// The modules and functions declared directly in `tokens`.
pub fn scope(mut tokens: &[String], build: &Build) -> Scope {
    let mut scope = Scope::default();
    while !tokens.is_empty() {
        let mut marks = Marks::default();
        tokens = attributes(tokens, build, &mut marks, &mut scope);
        tokens = qualifiers(tokens);
        if !tokens.is_empty() {
            tokens = item(tokens, marks, &mut scope);
        }
    }
    scope
}
