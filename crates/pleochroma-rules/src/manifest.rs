//! A reader of the parts of a `Cargo.toml` that the manifest rule needs.
//!
//! It reads the whole document, so a comment, a string (also a multiline one) or a table of
//! another name is never taken for a setting. It returns the keys the document sets, each with
//! its full path from the root, so a dotted key and the table form of the same setting read
//! alike. A quoted key part is compared decoded: the escapes of a basic string are resolved, a
//! literal string is taken as written. An escape that TOML does not have, or one that names no
//! Unicode scalar value, makes the manifest unreadable. Of a value it tells whether it is
//! `true`, where a string's content stands, or neither.

use std::{ops::Range, str::Chars};

/// What a key is set to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    /// The boolean `true`.
    True,
    /// A string (basic or literal, one line or multiline): the bytes of its content.
    Text(Range<usize>),
    /// Anything else, a table header included.
    Other,
}

/// One key that a manifest sets, or one table header it opens.
#[derive(Debug, PartialEq, Eq)]
pub struct Setting {
    /// The path from the root of the document.
    pub path: Vec<String>,
    /// The one-based line of the key or header.
    pub line: usize,
    /// The value of the key.
    pub value: Value,
}

/// Every setting of `text`, in document order.
///
/// The keys below an array of tables (`[[..]]`) are left out: they set no root value.
///
/// # Errors
///
/// The line at which the text stops being TOML that this reader understands.
pub fn settings(text: &str) -> Result<Vec<Setting>, usize> {
    let mut reader = Reader {
        bytes: text.as_bytes(),
        at: 0,
        line: 1,
        out: Vec::new(),
    };
    reader.document()?;
    Ok(reader.out)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
    line: usize,
    out: Vec<Setting>,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.at).copied()
    }

    fn bump(&mut self) -> Option<u8> {
        let byte = self.peek()?;
        self.at += 1;
        if byte == b'\n' {
            self.line += 1;
        }
        Some(byte)
    }

    fn eat(&mut self, wanted: u8) -> bool {
        let found = self.peek() == Some(wanted);
        if found {
            self.bump();
        }
        found
    }

    fn expect(&mut self, wanted: u8) -> Result<(), usize> {
        if self.eat(wanted) {
            Ok(())
        } else {
            Err(self.line)
        }
    }

    /// Skips white space within a line.
    fn blank(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\r')) {
            self.bump();
        }
    }

    fn comment(&mut self) {
        if self.peek() == Some(b'#') {
            while self.peek().is_some_and(|byte| byte != b'\n') {
                self.bump();
            }
        }
    }

    /// Skips white space, line ends and comments.
    fn trivia(&mut self) {
        loop {
            self.blank();
            self.comment();
            if !self.eat(b'\n') {
                return;
            }
        }
    }

    /// The rest of a line after a header or a value: nothing but a comment.
    fn end_of_line(&mut self) -> Result<(), usize> {
        self.blank();
        self.comment();
        if self.peek().is_none() {
            return Ok(());
        }
        self.expect(b'\n')
    }

    fn document(&mut self) -> Result<(), usize> {
        let mut table: Vec<String> = Vec::new();
        let mut in_array = false;
        loop {
            self.trivia();
            if self.peek().is_none() {
                return Ok(());
            }
            let line = self.line;
            if self.eat(b'[') {
                in_array = self.eat(b'[');
                table = self.key()?;
                self.expect(b']')?;
                if in_array {
                    self.expect(b']')?;
                }
                self.out.push(Setting {
                    path: table.clone(),
                    line,
                    value: Value::Other,
                });
            } else {
                let mut path = table.clone();
                path.extend(self.key()?);
                self.expect(b'=')?;
                let value = self.value((!in_array).then_some(path.as_slice()))?;
                if !in_array {
                    self.out.push(Setting { path, line, value });
                }
            }
            self.end_of_line()?;
        }
    }

    /// A key, dotted or not, with the white space around it.
    fn key(&mut self) -> Result<Vec<String>, usize> {
        let mut parts = Vec::new();
        loop {
            self.blank();
            let part = match self.peek() {
                Some(quote @ (b'"' | b'\'')) => self.quoted_key(quote)?,
                _ => self.bare_key()?,
            };
            parts.push(part);
            self.blank();
            if !self.eat(b'.') {
                return Ok(parts);
            }
        }
    }

    /// The name a quoted key part stands for. A multiline string is no key.
    fn quoted_key(&mut self, quote: u8) -> Result<String, usize> {
        if self.bytes[self.at..].starts_with(&[quote; 3]) {
            return Err(self.line);
        }
        let line = self.line;
        let content = self.string()?;
        let text = String::from_utf8_lossy(&self.bytes[content]);
        if quote == b'"' {
            decoded(&text).ok_or(line)
        } else {
            Ok(text.into_owned())
        }
    }

    /// A string value: the bytes of its content, once a basic string's escapes are valid.
    fn string_value(&mut self) -> Result<Value, usize> {
        let basic = self.peek() == Some(b'"');
        let line = self.line;
        let content = self.string()?;
        if basic && decoded(&String::from_utf8_lossy(&self.bytes[content.clone()])).is_none() {
            return Err(line);
        }
        Ok(Value::Text(content))
    }

    fn bare_key(&mut self) -> Result<String, usize> {
        let start = self.at;
        while self
            .peek()
            .is_some_and(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-')
        {
            self.bump();
        }
        if start == self.at {
            return Err(self.line);
        }
        Ok(String::from_utf8_lossy(&self.bytes[start..self.at]).into_owned())
    }

    /// Reads a basic or literal string, on one line or multiline, and gives the bytes of its
    /// content as written (escapes are not resolved).
    fn string(&mut self) -> Result<Range<usize>, usize> {
        let quote = self.bump().ok_or(self.line)?;
        let multiline = self.bytes[self.at..].starts_with(&[quote, quote]);
        if multiline {
            self.at += 2;
        }
        let start = self.at;
        loop {
            let byte = self.bump().ok_or(self.line)?;
            let escape = byte == b'\\' && quote == b'"';
            let taken = if escape {
                self.bump().ok_or(self.line)?
            } else {
                byte
            };
            if taken == b'\n' && !multiline {
                // The line end is consumed already: the string stops on the line before.
                return Err(self.line - 1);
            }
            if !escape && byte == quote {
                let end = self.at - 1;
                if !multiline {
                    return Ok(start..end);
                }
                if self.bytes[self.at..].starts_with(&[quote, quote]) {
                    self.at += 2;
                    // Up to two quotes right before the closing three belong to the content.
                    while self.peek() == Some(quote) {
                        self.bump();
                    }
                    return Ok(start..self.at - 3);
                }
            }
        }
    }

    /// Reads one value. The keys of an inline table are recorded below `prefix`; without a
    /// prefix (inside an array) they are not.
    fn value(&mut self, prefix: Option<&[String]>) -> Result<Value, usize> {
        self.blank();
        match self.peek() {
            Some(b'"' | b'\'') => self.string_value(),
            Some(b'[') => {
                self.array()?;
                Ok(Value::Other)
            }
            Some(b'{') => {
                self.inline_table(prefix)?;
                Ok(Value::Other)
            }
            _ => {
                let start = self.at;
                while self.peek().is_some_and(|byte| !b",]}#\n".contains(&byte)) {
                    self.bump();
                }
                let bare = self.bytes[start..self.at].trim_ascii();
                if bare.is_empty() {
                    return Err(self.line);
                }
                Ok(if bare == b"true" {
                    Value::True
                } else {
                    Value::Other
                })
            }
        }
    }

    fn array(&mut self) -> Result<(), usize> {
        self.expect(b'[')?;
        loop {
            self.trivia();
            if self.eat(b']') {
                return Ok(());
            }
            self.value(None)?;
            self.trivia();
            if !self.eat(b',') {
                return self.expect(b']');
            }
        }
    }

    fn inline_table(&mut self, prefix: Option<&[String]>) -> Result<(), usize> {
        self.expect(b'{')?;
        loop {
            self.trivia();
            if self.eat(b'}') {
                return Ok(());
            }
            let line = self.line;
            let key = self.key()?;
            let path = prefix.map(|prefix| [prefix, key.as_slice()].concat());
            self.expect(b'=')?;
            let value = self.value(path.as_deref())?;
            if let Some(path) = path {
                self.out.push(Setting { path, line, value });
            }
            self.trivia();
            if !self.eat(b',') {
                return self.expect(b'}');
            }
        }
    }
}

/// The text that the content of a basic string stands for, or `None` for an escape TOML does
/// not have or one that names no Unicode scalar value.
fn decoded(content: &str) -> Option<String> {
    let mut out = String::with_capacity(content.len());
    let mut chars = content.chars();
    while let Some(ch) = chars.next() {
        if ch != '\\' {
            out.push(ch);
            continue;
        }
        if let Some(after) = after_line_end(chars.as_str()) {
            chars = after.chars();
            continue;
        }
        out.push(match chars.next()? {
            'b' => '\u{8}',
            't' => '\t',
            'n' => '\n',
            'f' => '\u{c}',
            'r' => '\r',
            'e' => '\u{1b}',
            '"' => '"',
            '\\' => '\\',
            'x' => scalar(&mut chars, 2)?,
            'u' => scalar(&mut chars, 4)?,
            'U' => scalar(&mut chars, 8)?,
            _ => return None,
        });
    }
    Some(out)
}

/// What follows a line-ending backslash of a multiline string whose text behind the backslash is
/// `rest`: nothing but white space up to the line end, and all white space after it dropped.
fn after_line_end(rest: &str) -> Option<&str> {
    rest.trim_start_matches([' ', '\t', '\r'])
        .starts_with('\n')
        .then(|| rest.trim_start_matches([' ', '\t', '\r', '\n']))
}

/// The character that the next `digits` hexadecimal digits name.
fn scalar(chars: &mut Chars<'_>, digits: usize) -> Option<char> {
    let rest = chars.as_str();
    let hex = rest.get(..digits)?;
    if !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    *chars = rest[digits..].chars();
    char::from_u32(u32::from_str_radix(hex, 16).ok()?)
}
