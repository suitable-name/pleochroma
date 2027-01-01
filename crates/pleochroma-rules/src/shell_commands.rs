//! The commands of a shell script and which of them compile with a bare `rustc`.
//!
//! A script is split into logical commands the way its shell reads it: quotes, the line
//! continuation of the shell, comments, command separators and substitutions, here-documents
//! and here-strings. A compilation is a `rustc` invocation that is not a pure query (version,
//! help, `--print`, `--explain`).

/// The shell that reads a script.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shell {
    /// `bash`, `sh` and other POSIX shells.
    Posix,
    /// `pwsh` and `powershell`.
    Pwsh,
    /// The Windows command prompt.
    Cmd,
}

impl Shell {
    const fn escape(self) -> char {
        match self {
            Self::Posix => '\\',
            Self::Pwsh => '`',
            Self::Cmd => '^',
        }
    }
}

/// One logical command: its unquoted words and the source line of its first word.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Command {
    pub line: usize,
    pub words: Vec<String>,
}

/// A character of a script with its source line.
type Char = (char, usize);

/// The logical commands of a script given as `(source line, text)` lines.
pub fn split_commands(script: &[(usize, String)], shell: Shell) -> Vec<Command> {
    let chars: Vec<Char> = script
        .iter()
        .flat_map(|(line, text)| {
            text.chars()
                .chain(std::iter::once('\n'))
                .map(move |ch| (ch, *line))
        })
        .collect();
    split(&chars, shell)
}

fn split(chars: &[Char], shell: Shell) -> Vec<Command> {
    let mut splitter = Splitter {
        chars,
        at: 0,
        shell,
        words: Vec::new(),
        word: None,
        line: 0,
        documents: Vec::new(),
        out: Vec::new(),
    };
    while splitter.at < chars.len() {
        splitter.step();
    }
    splitter.end_command();
    splitter.out
}

struct Splitter<'a> {
    chars: &'a [Char],
    at: usize,
    shell: Shell,
    words: Vec<String>,
    word: Option<String>,
    /// Source line of the first word of the open command.
    line: usize,
    /// Delimiters of the here-documents that start after the current line.
    documents: Vec<String>,
    out: Vec<Command>,
}

impl Splitter<'_> {
    fn peek(&self, ahead: usize) -> Option<char> {
        self.chars.get(self.at + ahead).map(|&(ch, _)| ch)
    }

    fn push(&mut self, ch: char) {
        self.open_word();
        if let Some(word) = self.word.as_mut() {
            word.push(ch);
        }
    }

    fn open_word(&mut self) {
        if self.word.is_none() {
            if self.words.is_empty() {
                self.line = self.chars.get(self.at).map_or(0, |&(_, line)| line);
            }
            self.word = Some(String::new());
        }
    }

    fn end_word(&mut self) {
        if let Some(word) = self.word.take() {
            self.words.push(word);
        }
    }

    fn end_command(&mut self) {
        self.end_word();
        if !self.words.is_empty() {
            self.out.push(Command {
                line: self.line,
                words: std::mem::take(&mut self.words),
            });
        }
    }

    /// Reads the token at the current position.
    fn step(&mut self) {
        let Some(ch) = self.peek(0) else {
            return;
        };
        if ch == self.shell.escape() {
            self.escaped();
            return;
        }
        match ch {
            '\'' => self.single_quoted(),
            '"' => self.double_quoted(),
            '#' if self.word.is_none() && self.shell != Shell::Cmd => self.skip_to_line_end(),
            '\n' => {
                self.end_command();
                self.at += 1;
                self.here_documents();
            }
            '<' if self.shell == Shell::Pwsh && self.peek(1) == Some('#') => {
                self.skip_block_comment();
            }
            '<' if self.shell == Shell::Posix && self.peek(1) == Some('<') => {
                self.document_start();
            }
            '@' if self.shell == Shell::Pwsh
                && matches!(self.peek(1), Some('\'' | '"'))
                && self.peek(2) == Some('\n') =>
            {
                self.here_string();
            }
            '$' if self.peek(1) == Some('{') => self.braced_variable(),
            // A backtick is a POSIX substitution; PowerShell's is its escape, read above.
            ';' | '|' | '(' | ')' | '{' | '}' | '`' => {
                self.end_command();
                self.at += 1;
            }
            '&' => self.ampersand(),
            ch if ch.is_whitespace() => {
                self.end_word();
                self.at += 1;
            }
            ch => {
                self.push(ch);
                self.at += 1;
            }
        }
    }

    /// The escape character: a line continuation, or the next character taken literally.
    fn escaped(&mut self) {
        match self.peek(1) {
            Some('\n') => {
                if self.shell != Shell::Posix {
                    self.end_word();
                }
            }
            Some(next) => {
                self.open_word();
                self.push(next);
            }
            None => {}
        }
        self.at += 2;
    }

    /// `&` separates commands (and is `PowerShell`'s call operator), except in a redirection.
    fn ampersand(&mut self) {
        let redirect =
            self.word.as_ref().is_some_and(|word| word.ends_with('>')) || self.peek(1) == Some('>');
        if redirect {
            self.push('&');
        } else {
            self.end_command();
        }
        self.at += 1;
    }

    fn single_quoted(&mut self) {
        self.open_word();
        self.at += 1;
        while let Some(ch) = self.peek(0) {
            self.at += 1;
            if ch == '\'' {
                break;
            }
            self.push(ch);
        }
    }

    fn double_quoted(&mut self) {
        self.open_word();
        self.at += 1;
        while let Some(ch) = self.peek(0) {
            if ch == '"' {
                self.at += 1;
                break;
            }
            let escape = ch == self.shell.escape()
                && (self.shell != Shell::Posix
                    || matches!(self.peek(1), Some('$' | '`' | '"' | '\\' | '\n')));
            if escape {
                if let Some(next) = self.peek(1).filter(|&next| next != '\n') {
                    self.push(next);
                }
                self.at += 2;
            } else if ch == '$' && self.peek(1) == Some('(') {
                self.substitution();
            } else {
                self.push(ch);
                self.at += 1;
            }
        }
    }

    /// A `$(..)` inside a quoted string: its commands run like any other.
    fn substitution(&mut self) {
        let start = self.at + 2;
        let mut depth = 0_usize;
        let mut end = start;
        while let Some(&(ch, _)) = self.chars.get(end) {
            match ch {
                '(' => depth += 1,
                ')' if depth == 0 => break,
                ')' => depth -= 1,
                _ => {}
            }
            end += 1;
        }
        let inner = self.chars.get(start..end).unwrap_or_default();
        self.out.extend(split(inner, self.shell));
        self.at = end + 1;
    }

    /// `${NAME}` and `${{ expression }}` belong to the word they stand in.
    fn braced_variable(&mut self) {
        let mut depth = 0_usize;
        self.push('$');
        self.at += 1;
        while let Some(ch) = self.peek(0) {
            self.push(ch);
            self.at += 1;
            match ch {
                '{' => depth += 1,
                '}' => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                }
                _ => {}
            }
        }
    }

    fn skip_to_line_end(&mut self) {
        while self.peek(0).is_some_and(|ch| ch != '\n') {
            self.at += 1;
        }
    }

    fn skip_block_comment(&mut self) {
        self.at += 2;
        while self.peek(0).is_some() {
            if self.peek(0) == Some('#') && self.peek(1) == Some('>') {
                self.at += 2;
                return;
            }
            self.at += 1;
        }
    }

    /// `<<WORD`, `<<-'WORD'`: remembers the delimiter. `<<<` is a here-string of one word.
    fn document_start(&mut self) {
        self.end_word();
        self.at += 2;
        if self.peek(0) == Some('<') {
            self.at += 1;
            return;
        }
        if self.peek(0) == Some('-') {
            self.at += 1;
        }
        while self.peek(0).is_some_and(|ch| ch == ' ' || ch == '\t') {
            self.at += 1;
        }
        let mut delimiter = String::new();
        while let Some(ch) = self
            .peek(0)
            .filter(|&ch| !ch.is_whitespace() && !";|&<>()".contains(ch))
        {
            if !"'\"\\".contains(ch) {
                delimiter.push(ch);
            }
            self.at += 1;
        }
        if !delimiter.is_empty() {
            self.documents.push(delimiter);
        }
    }

    /// The bodies of the pending here-documents, each split on its own, so that a quote in
    /// one cannot swallow the commands after it.
    fn here_documents(&mut self) {
        for delimiter in std::mem::take(&mut self.documents) {
            let start = self.at;
            let mut end = self.chars.len();
            while self.at < self.chars.len() {
                let line_start = self.at;
                let mut text = String::new();
                while let Some(ch) = self.peek(0) {
                    self.at += 1;
                    if ch == '\n' {
                        break;
                    }
                    text.push(ch);
                }
                if text.trim() == delimiter {
                    end = line_start;
                    break;
                }
            }
            let body = self.chars.get(start..end).unwrap_or_default();
            self.out.extend(split(body, self.shell));
        }
    }

    /// `@'` .. `'@` and `@"` .. `"@`, the body split on its own.
    fn here_string(&mut self) {
        let quote = self.peek(1);
        let start = self.at + 3;
        let mut end = start;
        while end < self.chars.len()
            && !(Some(self.chars[end].0) == quote
                && self.chars.get(end + 1).is_some_and(|&(ch, _)| ch == '@')
                && self.chars[end - 1].0 == '\n')
        {
            end += 1;
        }
        let body = self.chars.get(start..end).unwrap_or_default();
        self.out.extend(split(body, self.shell));
        self.open_word();
        self.at = end + 2;
    }
}

/// The lower-case file name of a program word, without `.exe`.
fn program_name(word: &str) -> String {
    let name = word.rsplit(['/', '\\']).next().unwrap_or(word);
    let name = name.trim_start_matches('@').to_ascii_lowercase();
    name.strip_suffix(".exe")
        .map_or_else(|| name.clone(), str::to_owned)
}

fn is_compiler(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    program_name(word) == "rustc"
        || [
            "$rustc",
            "${rustc}",
            "$env:rustc",
            "%rustc%",
            "${rustc:-rustc}",
        ]
        .contains(&lower.as_str())
}

/// How many leading words are a variable assignment (`A=1`, `$x=..`, `$x = ..`).
fn assignment_words(words: &[String]) -> usize {
    let Some(first) = words.first() else {
        return 0;
    };
    if first.starts_with('$')
        && words
            .get(1)
            .is_some_and(|word| matches!(word.as_str(), "=" | "+="))
    {
        return 2;
    }
    let named = first.split_once('=').is_some_and(|(name, _)| {
        !name.is_empty()
            && name
                .chars()
                .all(|ch| ch.is_ascii_alphanumeric() || "_$:+".contains(ch))
    });
    usize::from(named)
}

/// Whether the arguments of a `rustc` invocation only ask for information.
fn is_query(args: &[String]) -> bool {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        match word.as_str() {
            "-V" | "-v" | "-vV" | "-Vv" | "--version" | "--verbose" | "-h" | "--help" => {}
            // The value of the flag, or the file of a redirection, is not an input.
            "--print" | "--explain" | ">" | ">>" | "1>" | "2>" => {
                words.next();
            }
            other
                if other.starts_with("--print=")
                    || other.starts_with('+')
                    || other.starts_with('>')
                    || other.starts_with("1>")
                    || other.starts_with("2>")
                    || other.starts_with("&>") => {}
            _ => return false,
        }
    }
    true
}

/// Whether `command` compiles with a bare `rustc`, also through a wrapper (`sudo`, `env`,
/// `rustup run`, `Start-Process`, ..) or a script handed to a shell (`bash -c`, `cmd /c`).
pub fn compiles_directly(command: &Command, shell: Shell) -> bool {
    let mut words = command.words.as_slice();
    loop {
        words = &words[assignment_words(words)..];
        let Some(first) = words.first() else {
            return false;
        };
        if is_compiler(first) {
            return !is_query(&words[1..]);
        }
        let inner_shell = match program_name(first).as_str() {
            "bash" | "sh" | "zsh" => Some(Shell::Posix),
            "pwsh" | "powershell" => Some(Shell::Pwsh),
            "cmd" => Some(Shell::Cmd),
            "eval" | "iex" | "invoke-expression" => {
                return script_compiles(command.line, &words[1..], shell);
            }
            "if" | "then" | "elif" | "else" | "do" | "while" | "until" | "!" | "time" | "exec"
            | "command" | "sudo" | "env" | "nohup" | "nice" | "xargs" | "call" | "."
            | "start-process" | "rustup" => None,
            _ => return false,
        };
        if let Some(inner) = inner_shell {
            let script = words.iter().position(|word| {
                let flag = word.to_ascii_lowercase();
                matches!(
                    flag.as_str(),
                    "-c" | "-lc" | "-ec" | "-command" | "/c" | "/k"
                )
            });
            return script.is_some_and(|at| script_compiles(command.line, &words[at + 1..], inner));
        }
        match words.iter().skip(1).position(|word| is_compiler(word)) {
            Some(at) => words = &words[at + 1..],
            None => return false,
        }
    }
}

/// Whether the script made of `words` holds a direct compilation.
fn script_compiles(line: usize, words: &[String], shell: Shell) -> bool {
    split_commands(&[(line, words.join(" "))], shell)
        .iter()
        .any(|command| compiles_directly(command, shell))
}
