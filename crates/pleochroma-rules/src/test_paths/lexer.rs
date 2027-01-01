//! A small Rust lexer for the module walk: identifiers, string literals and punctuation, with
//! comments, character literals and lifetimes dropped.

/// One token of a source file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Tok {
    /// An identifier or keyword (a raw identifier keeps its `r#`).
    Ident(String),
    /// The raw text between the quotes of a string literal (escapes are not decoded).
    Str(String),
    /// Any other character that is not white space.
    Punct(char),
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn skip_line(chars: &[char], from: usize) -> usize {
    chars[from..]
        .iter()
        .position(|&c| c == '\n')
        .map_or(chars.len(), |offset| from + offset)
}

/// The index after a (nested) block comment that starts at `from`.
fn skip_block(chars: &[char], from: usize) -> usize {
    let mut depth = 0usize;
    let mut i = from;
    while i < chars.len() {
        if chars[i] == '/' && chars.get(i + 1) == Some(&'*') {
            depth += 1;
            i += 2;
        } else if chars[i] == '*' && chars.get(i + 1) == Some(&'/') {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    chars.len()
}

/// The contents of a string literal whose opening quote is before `start`, and the index after
/// its closing quote.
fn read_string(chars: &[char], start: usize) -> (String, usize) {
    let mut text = String::new();
    let mut i = start;
    while i < chars.len() {
        match chars[i] {
            '\\' => {
                text.push('\\');
                if let Some(&escaped) = chars.get(i + 1) {
                    text.push(escaped);
                }
                i += 2;
            }
            '"' => return (text, i + 1),
            c => {
                text.push(c);
                i += 1;
            }
        }
    }
    (text, chars.len())
}

/// The index after the character literal or lifetime that starts with the quote at `from`.
/// A lifetime consumes only its quote; its name follows as an identifier.
fn skip_quote(chars: &[char], from: usize) -> usize {
    if chars.get(from + 1) == Some(&'\\') {
        let mut i = from + 3;
        while i < chars.len() && chars[i] != '\'' {
            i += 1;
        }
        i + 1
    } else if chars.get(from + 2) == Some(&'\'') {
        from + 3
    } else {
        from + 1
    }
}

/// The contents of a raw string whose `hashes` hashes and opening quote end before `start`, and
/// the index after its terminator.
fn read_raw(chars: &[char], start: usize, hashes: usize) -> (String, usize) {
    let mut i = start;
    while i < chars.len() {
        if chars[i] == '"' && (1..=hashes).all(|k| chars.get(i + k) == Some(&'#')) {
            return (chars[start..i].iter().collect(), i + 1 + hashes);
        }
        i += 1;
    }
    (chars[start..].iter().collect(), chars.len())
}

fn word_end(chars: &[char], from: usize) -> usize {
    let mut i = from;
    while i < chars.len() && is_word(chars[i]) {
        i += 1;
    }
    i
}

/// Lexes the word at `from` (a raw string, a raw identifier or a plain identifier) and returns
/// the index after it.
fn lex_word(chars: &[char], from: usize, toks: &mut Vec<Tok>) -> usize {
    let end = word_end(chars, from);
    let word: String = chars[from..end].iter().collect();
    if matches!(word.as_str(), "r" | "br" | "cr") {
        let mut hashes = 0;
        while chars.get(end + hashes) == Some(&'#') {
            hashes += 1;
        }
        if chars.get(end + hashes) == Some(&'"') {
            let (text, next) = read_raw(chars, end + hashes + 1, hashes);
            toks.push(Tok::Str(text));
            return next;
        }
        if word == "r" && hashes == 1 && chars.get(end + 1).is_some_and(|&c| is_word(c)) {
            let name_end = word_end(chars, end + 1);
            let name: String = chars[end + 1..name_end].iter().collect();
            toks.push(Tok::Ident(format!("r#{name}")));
            return name_end;
        }
    }
    toks.push(Tok::Ident(word));
    end
}

/// The tokens of Rust source `text`.
pub(super) fn tokenize(text: &str) -> Vec<Tok> {
    let chars: Vec<char> = text.chars().collect();
    let mut toks = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let next = chars.get(i + 1);
        if c.is_whitespace() {
            i += 1;
        } else if c == '/' && next == Some(&'/') {
            i = skip_line(&chars, i);
        } else if c == '/' && next == Some(&'*') {
            i = skip_block(&chars, i);
        } else if c == '"' {
            let (text, after) = read_string(&chars, i + 1);
            toks.push(Tok::Str(text));
            i = after;
        } else if c == '\'' {
            i = skip_quote(&chars, i);
        } else if c.is_ascii_digit() {
            i = word_end(&chars, i);
        } else if is_word(c) {
            i = lex_word(&chars, i, &mut toks);
        } else {
            toks.push(Tok::Punct(c));
            i += 1;
        }
    }
    toks
}
