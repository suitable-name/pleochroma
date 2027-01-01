//! A small scanner of Rust sources: the module declarations, functions and `use` items of a
//! file together with the `cfg` conditions they sit behind. Comments and string literals are
//! tokenized, so a commented-out or quoted declaration is never counted.

use std::collections::BTreeSet;

/// One token of a Rust source.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Token {
    Word(String),
    Text(String),
    Punct(char),
}

/// A `cfg` predicate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cfg {
    Atom(String),
    All(Vec<Self>),
    Any(Vec<Self>),
    Not(Box<Self>),
}

impl Cfg {
    fn holds(&self, on: &dyn Fn(&str) -> bool) -> bool {
        match self {
            Self::Atom(name) => on(name),
            Self::All(parts) => parts.iter().all(|part| part.holds(on)),
            Self::Any(parts) => parts.iter().any(|part| part.holds(on)),
            Self::Not(part) => !part.holds(on),
        }
    }

    fn atoms(&self, out: &mut BTreeSet<String>) {
        match self {
            Self::Atom(name) => {
                out.insert(name.clone());
            }
            Self::All(parts) | Self::Any(parts) => {
                for part in parts {
                    part.atoms(out);
                }
            }
            Self::Not(part) => part.atoms(out),
        }
    }
}

/// Whether some build satisfies every condition while the atoms in `fixed` hold the given value.
pub fn compiles_with(conditions: &[Cfg], fixed: &[(&str, bool)]) -> bool {
    let mut atoms = BTreeSet::new();
    for condition in conditions {
        condition.atoms(&mut atoms);
    }
    for (name, _) in fixed {
        atoms.remove(*name);
    }
    let free: Vec<String> = atoms.into_iter().collect();
    assert!(
        free.len() <= 16,
        "too many cfg atoms to enumerate: {free:?}"
    );
    (0_u32..1 << free.len()).any(|mask| {
        let on = |name: &str| {
            fixed
                .iter()
                .find(|(fixed_name, _)| *fixed_name == name)
                .map_or_else(
                    || {
                        free.iter()
                            .position(|atom| atom == name)
                            .is_some_and(|bit| mask & (1 << bit) != 0)
                    },
                    |&(_, value)| value,
                )
        };
        conditions.iter().all(|condition| condition.holds(&on))
    })
}

/// How far an item is visible.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Visibility {
    Private,
    Restricted,
    Public,
}

/// What an item declares.
#[derive(Clone, Debug)]
pub enum Kind {
    /// `mod name;`
    ModDecl(String),
    /// `fn name`
    Function(String),
    /// `use ...;` with every word of the path and the list.
    Use(Vec<String>),
}

/// One item of a file.
#[derive(Clone, Debug)]
pub struct Item {
    pub kind: Kind,
    pub visibility: Visibility,
    /// Every condition on the way to the item: the file's inner attributes, the enclosing
    /// inline blocks and the item's own attributes.
    pub gates: Vec<Cfg>,
    /// The item's own `#[cfg]` conditions.
    pub own: Vec<Cfg>,
    /// The inline modules (`mod x { .. }`) the item sits in.
    pub inline: Vec<String>,
}

/// The items of one file and the conditions of its inner attributes.
#[derive(Debug, Default)]
pub struct Scanned {
    pub items: Vec<Item>,
    pub inner: Vec<Cfg>,
}

/// Scans one source file.
pub fn scan(source: &str) -> Scanned {
    let tokens = tokenize(source);
    let mut scanned = Scanned::default();
    let mut at = 0;
    walk(&tokens, &mut at, &[], &[], &mut scanned);
    scanned
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn tokenize(source: &str) -> Vec<Token> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        if c == '/' && next == Some('/') {
            while at < chars.len() && chars[at] != '\n' {
                at += 1;
            }
        } else if c == '/' && next == Some('*') {
            at = skip_block_comment(&chars, at);
        } else if c == '"' {
            at = read_string(&chars, at, &mut tokens);
        } else if c == '\'' {
            at = read_quote(&chars, at, &mut tokens);
        } else if is_word_char(c) {
            at = read_word(&chars, at, &mut tokens);
        } else {
            if !c.is_whitespace() {
                tokens.push(Token::Punct(c));
            }
            at += 1;
        }
    }
    tokens
}

/// The index after the (nesting) block comment that starts at `at`.
fn skip_block_comment(chars: &[char], mut at: usize) -> usize {
    let mut depth = 0_usize;
    while at < chars.len() {
        if chars[at] == '/' && chars.get(at + 1) == Some(&'*') {
            depth += 1;
            at += 2;
        } else if chars[at] == '*' && chars.get(at + 1) == Some(&'/') {
            depth -= 1;
            at += 2;
            if depth == 0 {
                break;
            }
        } else {
            at += 1;
        }
    }
    at
}

fn read_string(chars: &[char], start: usize, tokens: &mut Vec<Token>) -> usize {
    let mut at = start + 1;
    let mut text = String::new();
    while at < chars.len() && chars[at] != '"' {
        if chars[at] == '\\' {
            text.push(chars[at]);
            at += 1;
        }
        if let Some(&c) = chars.get(at) {
            text.push(c);
        }
        at += 1;
    }
    tokens.push(Token::Text(text));
    at + 1
}

/// A raw string whose `#` marks (or quote) start at `at`; `None` when it is a raw identifier.
fn read_raw_string(chars: &[char], at: usize, tokens: &mut Vec<Token>) -> Option<usize> {
    let hashes = chars[at..].iter().take_while(|&&c| c == '#').count();
    let open = at + hashes;
    if chars.get(open) != Some(&'"') {
        return None;
    }
    let mut end = open + 1;
    while end < chars.len() {
        let closes = chars[end] == '"'
            && chars[end + 1..].iter().take_while(|&&c| c == '#').count() >= hashes;
        if closes {
            break;
        }
        end += 1;
    }
    tokens.push(Token::Text(chars[open + 1..end].iter().collect()));
    Some(end + 1 + hashes)
}

/// A char literal, or the quote of a lifetime (dropped; the name follows as a word).
fn read_quote(chars: &[char], at: usize, tokens: &mut Vec<Token>) -> usize {
    let escaped = chars.get(at + 1) == Some(&'\\');
    if !escaped && chars.get(at + 2) != Some(&'\'') {
        return at + 1;
    }
    let mut end = at + if escaped { 3 } else { 2 };
    while end < chars.len() && chars[end] != '\'' {
        end += 1;
    }
    tokens.push(Token::Text(chars[at + 1..end].iter().collect()));
    end + 1
}

fn read_word(chars: &[char], start: usize, tokens: &mut Vec<Token>) -> usize {
    let mut at = start;
    while at < chars.len() && is_word_char(chars[at]) {
        at += 1;
    }
    let word: String = chars[start..at].iter().collect();
    if ["r", "br", "cr"].contains(&word.as_str())
        && matches!(chars.get(at), Some('"' | '#'))
        && let Some(end) = read_raw_string(chars, at, tokens)
    {
        return end;
    }
    tokens.push(Token::Word(word));
    at
}

fn punct(tokens: &[Token], at: usize) -> Option<char> {
    match tokens.get(at) {
        Some(Token::Punct(c)) => Some(*c),
        _ => None,
    }
}

fn word(tokens: &[Token], at: usize) -> Option<&str> {
    match tokens.get(at) {
        Some(Token::Word(word)) => Some(word),
        _ => None,
    }
}

/// The index after the bracket group that opens at `at`.
fn skip_group(tokens: &[Token], mut at: usize) -> usize {
    let mut depth = 0_usize;
    while at < tokens.len() {
        match punct(tokens, at) {
            Some('(' | '[' | '{') => depth += 1,
            Some(')' | ']' | '}') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return at + 1;
                }
            }
            _ => {}
        }
        at += 1;
    }
    at
}

/// The first `{` or `;` from `at` that is inside no `()` or `[]`.
fn body_or_semicolon(tokens: &[Token], mut at: usize) -> usize {
    while at < tokens.len() {
        match punct(tokens, at) {
            Some('{' | ';') => return at,
            Some('(' | '[') => at = skip_group(tokens, at),
            _ => at += 1,
        }
    }
    at
}

/// The predicate that starts at `at`, and the index after it.
fn predicate(tokens: &[Token], at: usize) -> (Cfg, usize) {
    let name = word(tokens, at).unwrap_or_default().to_owned();
    if punct(tokens, at + 1) == Some('(') {
        let mut parts = Vec::new();
        let mut next = at + 2;
        while next < tokens.len() && punct(tokens, next) != Some(')') {
            if punct(tokens, next) == Some(',') {
                next += 1;
                continue;
            }
            let (part, after) = predicate(tokens, next);
            parts.push(part);
            next = after;
        }
        let cfg = match name.as_str() {
            "any" => Cfg::Any(parts),
            "not" => Cfg::Not(Box::new(Cfg::All(parts))),
            _ => Cfg::All(parts),
        };
        return (cfg, next + 1);
    }
    if punct(tokens, at + 1) == Some('=')
        && let Some(Token::Text(value)) = tokens.get(at + 2)
    {
        return (Cfg::Atom(format!("{name}={value}")), at + 3);
    }
    (Cfg::Atom(name), at + 1)
}

/// The state of the item being read.
#[derive(Default)]
struct Pending {
    own: Vec<Cfg>,
    visibility: Option<Visibility>,
}

fn walk(tokens: &[Token], at: &mut usize, outer: &[Cfg], inline: &[String], out: &mut Scanned) {
    let mut scope = outer.to_vec();
    let mut pending = Pending::default();
    while *at < tokens.len() {
        match &tokens[*at] {
            Token::Punct('}') => {
                *at += 1;
                return;
            }
            Token::Punct('#') => attribute(tokens, at, &mut scope, &mut pending, inline, out),
            Token::Punct('(' | '[' | '{') => {
                let braces = punct(tokens, *at) == Some('{');
                *at = skip_group(tokens, *at);
                if braces {
                    pending = Pending::default();
                }
            }
            Token::Punct(';') => {
                pending = Pending::default();
                *at += 1;
            }
            Token::Word(keyword) => item(tokens, at, keyword, &scope, &mut pending, inline, out),
            _ => *at += 1,
        }
    }
}

fn attribute(
    tokens: &[Token],
    at: &mut usize,
    scope: &mut Vec<Cfg>,
    pending: &mut Pending,
    inline: &[String],
    out: &mut Scanned,
) {
    let inner = punct(tokens, *at + 1) == Some('!');
    let open = *at + if inner { 2 } else { 1 };
    if punct(tokens, open) != Some('[') {
        *at += 1;
        return;
    }
    if word(tokens, open + 1) == Some("cfg") && punct(tokens, open + 2) == Some('(') {
        let (cfg, _) = predicate(tokens, open + 3);
        if inner {
            scope.push(cfg.clone());
            if inline.is_empty() {
                out.inner.push(cfg);
            }
        } else {
            pending.own.push(cfg);
        }
    }
    *at = skip_group(tokens, open);
}

fn item(
    tokens: &[Token],
    at: &mut usize,
    keyword: &str,
    scope: &[Cfg],
    pending: &mut Pending,
    inline: &[String],
    out: &mut Scanned,
) {
    let visibility = pending.visibility.unwrap_or(Visibility::Private);
    let mut gates = scope.to_vec();
    gates.extend(pending.own.iter().cloned());
    let mut push = |kind, gates: Vec<Cfg>, own: Vec<Cfg>| {
        out.items.push(Item {
            kind,
            visibility,
            gates,
            own,
            inline: inline.to_vec(),
        });
    };
    let name = word(tokens, *at + 1).map(str::to_owned);
    match (keyword, name) {
        ("pub", _) => {
            let restricted = punct(tokens, *at + 1) == Some('(');
            pending.visibility = Some(if restricted {
                Visibility::Restricted
            } else {
                Visibility::Public
            });
            *at = if restricted {
                skip_group(tokens, *at + 1)
            } else {
                *at + 1
            };
        }
        ("mod", Some(name)) => {
            if punct(tokens, *at + 2) == Some('{') {
                let mut nested = inline.to_vec();
                nested.push(name);
                *at += 3;
                walk(tokens, at, &gates, &nested, out);
            } else {
                push(Kind::ModDecl(name), gates, std::mem::take(&mut pending.own));
                *at += 2;
            }
            *pending = Pending::default();
        }
        ("fn", Some(name)) => {
            push(
                Kind::Function(name),
                gates,
                std::mem::take(&mut pending.own),
            );
            let end = body_or_semicolon(tokens, *at + 2);
            *at = if punct(tokens, end) == Some('{') {
                skip_group(tokens, end)
            } else {
                end + 1
            };
            *pending = Pending::default();
        }
        ("use", _) => {
            let mut words = Vec::new();
            *at += 1;
            while *at < tokens.len() && punct(tokens, *at) != Some(';') {
                if let Some(part) = word(tokens, *at) {
                    words.push(part.to_owned());
                }
                *at += 1;
            }
            push(Kind::Use(words), gates, std::mem::take(&mut pending.own));
        }
        ("impl" | "trait", _) => {
            let open = body_or_semicolon(tokens, *at + 1);
            let has_body = punct(tokens, open) == Some('{');
            *at = open + 1;
            if has_body {
                walk(tokens, at, &gates, inline, out);
            }
            *pending = Pending::default();
        }
        _ => *at += 1,
    }
}
