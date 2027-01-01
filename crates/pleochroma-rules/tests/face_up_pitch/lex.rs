//! Tokens, number literals and statements of code whose comments and literal texts are blanked.

/// Whether the text is Rust or Slint: they differ in names with `-` and in number suffixes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Rust,
    Slint,
}

/// A number literal.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Literal {
    /// The value in the unit it is written in (a Slint `turn` is given in degrees).
    pub value: f64,
    /// Whether it is written as a float (a point, an exponent or an `f` suffix).
    pub float: bool,
    /// Whether the literal itself says degrees (Slint `deg` and `turn`).
    pub degrees: bool,
}

/// One statement: its tokens and the names around it, of functions and of `let` bindings whose
/// value is a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Statement {
    pub tokens: Vec<String>,
    pub functions: Vec<String>,
}

fn starts_name(c: char) -> bool {
    c.is_alphabetic() || c == '_'
}

fn in_name(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Whether the token is an identifier or a keyword.
pub fn is_name(token: &str) -> bool {
    token.chars().next().is_some_and(starts_name)
}

/// The end (exclusive) of the number that starts at `start`.
fn number_end(chars: &[char], start: usize) -> usize {
    let mut at = start + 1;
    while at < chars.len() {
        let c = chars[at];
        let next = chars.get(at + 1).copied();
        let point = c == '.' && !next.is_some_and(|n| n == '.' || starts_name(n));
        let sign = (c == '+' || c == '-')
            && matches!(chars[at - 1], 'e' | 'E')
            && chars[at - 2].is_ascii_digit()
            && next.is_some_and(|n| n.is_ascii_digit());
        if !(in_name(c) || point || sign) {
            break;
        }
        at += 1;
    }
    at
}

/// The end (exclusive) of the name that starts at `start`; a Slint name may hold `-`.
fn name_end(chars: &[char], start: usize, language: Language) -> usize {
    let mut at = start + 1;
    while at < chars.len() {
        let joins = language == Language::Slint
            && chars[at] == '-'
            && chars.get(at + 1).copied().is_some_and(starts_name);
        if !(in_name(chars[at]) || joins) {
            break;
        }
        at += 1;
    }
    at
}

/// The tokens of `code`: names, numbers and single punctuation characters.
pub fn tokens(code: &str, language: Language) -> Vec<String> {
    let chars: Vec<char> = code.chars().collect();
    let mut out = Vec::new();
    let mut at = 0;
    while at < chars.len() {
        let c = chars[at];
        if c.is_whitespace() {
            at += 1;
            continue;
        }
        let end = if c.is_ascii_digit() {
            number_end(&chars, at)
        } else if starts_name(c) {
            name_end(&chars, at, language)
        } else {
            at + 1
        };
        out.push(chars[at..end].iter().collect());
        at = end;
    }
    out
}

/// The number a token states; `None` for any other token and for a Slint length or time.
pub fn literal(token: &str, language: Language) -> Option<Literal> {
    let clean = token.replace('_', "");
    let bytes = clean.as_bytes();
    if !bytes.first()?.is_ascii_digit() {
        return None;
    }
    let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
    let mut end = 0;
    while digit(end) || bytes.get(end) == Some(&b'.') {
        end += 1;
    }
    let mut float = clean[..end].contains('.');
    if matches!(bytes.get(end), Some(b'e' | b'E')) {
        let signed = matches!(bytes.get(end + 1), Some(b'+' | b'-'));
        let first = end + 1 + usize::from(signed);
        if digit(first) {
            end = first;
            while digit(end) {
                end += 1;
            }
            float = true;
        }
    }
    let value: f64 = clean[..end].parse().ok()?;
    let suffix = &clean[end..];
    float |= suffix.starts_with('f');
    let (value, degrees) = match (language, suffix) {
        (Language::Slint, "deg") => (value, true),
        (Language::Slint, "turn") => (value * 360.0, true),
        (Language::Slint, "" | "rad") | (Language::Rust, _) => (value, false),
        (Language::Slint, _) => return None,
    };
    Some(Literal {
        value,
        float,
        degrees,
    })
}

/// The name a block gets from what opens it: a function, or a `let` of one name whose value it
/// is (`let pitch = if up {`).
fn block_name(opening: &[String]) -> Option<String> {
    let function = opening
        .windows(2)
        .find(|pair| pair[0] == "fn" || pair[0] == "function");
    if let Some(pair) = function {
        return Some(pair[1].clone());
    }
    match opening {
        [keyword, name, equals, ..] if keyword == "let" && equals == "=" => Some(name.clone()),
        _ => None,
    }
}

/// The statements of `tokens`.
///
/// A statement ends at `;` or `,` outside brackets and at every brace. A brace that follows
/// `fn name`, `function name` or `let name =` opens a block of that name.
pub fn statements(tokens: &[String]) -> Vec<Statement> {
    let mut out = Vec::new();
    let mut current: Vec<String> = Vec::new();
    let mut scopes: Vec<(Option<String>, usize)> = Vec::new();
    let mut depth = 0_usize;
    // The name of the block just closed, which an `else` block takes over.
    let mut closed: Option<String> = None;
    for token in tokens {
        let text = token.as_str();
        let ends = matches!(text, "{" | "}") || (depth == 0 && matches!(text, ";" | ","));
        if !ends {
            match text {
                "(" | "[" => depth += 1,
                ")" | "]" => depth = depth.saturating_sub(1),
                _ => {}
            }
            current.push(token.clone());
            continue;
        }
        let opened = if current.first().is_some_and(|first| first == "else") {
            closed.clone()
        } else {
            block_name(&current)
        };
        if !current.is_empty() {
            out.push(Statement {
                tokens: std::mem::take(&mut current),
                functions: scopes.iter().filter_map(|(name, _)| name.clone()).collect(),
            });
        }
        if text == "{" {
            scopes.push((opened, depth));
            depth = 0;
        } else if text == "}" {
            let (name, outer) = scopes.pop().unwrap_or_default();
            closed = name;
            depth = outer;
        }
    }
    if !current.is_empty() {
        out.push(Statement {
            tokens: current,
            functions: Vec::new(),
        });
    }
    out
}
