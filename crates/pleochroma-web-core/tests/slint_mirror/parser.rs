//! A small reader of `.slint` source for the mirror checks: elements, their bindings and
//! whether they can be seen.
//!
//! It reads structure, not types: comments are dropped, an element is what a `{` opens
//! after an element header, and every `{ name: value }` group inside a value (a model's
//! struct literal) is an element of its own, of kind [`RECORD`].

/// The kind of the element made from a struct literal inside a value.
pub const RECORD: &str = "{}";

/// One token of a `.slint` file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Token {
    /// A string literal: the text between the quotes, with its escapes as written.
    Str(String),
    /// An identifier, keyword or number.
    Word(String),
    /// Anything else.
    Punct(String),
}

impl Token {
    /// Whether this is the punctuation or word `text`.
    pub fn is(&self, text: &str) -> bool {
        match self {
            Self::Word(found) | Self::Punct(found) => found == text,
            Self::Str(_) => false,
        }
    }

    /// The word, when this is one.
    pub fn word(&self) -> Option<&str> {
        match self {
            Self::Word(word) => Some(word),
            Self::Str(_) | Self::Punct(_) => None,
        }
    }
}

/// One `name: value` of an element; a statement without a name (a callback handler) has an
/// empty one.
#[derive(Debug)]
pub struct Binding {
    /// The name, with `_` written as `-`, as Slint treats them.
    pub name: String,
    /// The tokens of the value.
    pub value: Vec<Token>,
}

/// One element of a file.
#[derive(Debug)]
pub struct Element {
    /// The type name (the last word of the element's header).
    pub kind: String,
    /// The enclosing element; `None` for the file itself.
    pub parent: Option<usize>,
    /// The name of the component this element declares.
    pub component: Option<String>,
    /// Declared under an `if`.
    pub conditional: bool,
    /// Declared under `if false`.
    pub dead: bool,
    /// Its own bindings.
    pub bindings: Vec<Binding>,
}

/// The elements of one file; index 0 is the file itself.
#[derive(Debug)]
pub struct Tree {
    pub elements: Vec<Element>,
}

impl Tree {
    /// Whether the element can be seen: neither it nor an ancestor is declared under
    /// `if false` or bound to `visible: false`.
    pub fn is_live(&self, id: usize) -> bool {
        let element = &self.elements[id];
        let hidden = element.dead
            || element.bindings.iter().any(|binding| {
                binding.name == "visible"
                    && binding.value.len() == 1
                    && binding.value[0].is("false")
            });
        !hidden && element.parent.is_none_or(|parent| self.is_live(parent))
    }

    /// The direct children of `id`.
    pub fn children(&self, id: usize) -> impl Iterator<Item = usize> + '_ {
        (0..self.elements.len()).filter(move |&child| self.elements[child].parent == Some(id))
    }

    /// The component `id` belongs to: its ancestor (or itself) directly under the file.
    fn component_of(&self, id: usize) -> usize {
        match self.elements[id].parent {
            Some(parent) if parent != 0 => self.component_of(parent),
            _ => id,
        }
    }

    /// The literals `binding` of the element `id` can show: its own, and those of the
    /// `root.` and `self.` properties it reads.
    pub fn literals(&self, id: usize, binding: &Binding) -> Vec<String> {
        let mut found = Vec::new();
        self.collect_literals(id, &binding.value, 2, &mut found);
        found
    }

    fn collect_literals(&self, id: usize, value: &[Token], depth: u8, found: &mut Vec<String>) {
        for (at, token) in value.iter().enumerate() {
            if let Token::Str(text) = token {
                found.push(text.clone());
                continue;
            }
            let owner = if token.is("root") {
                self.component_of(id)
            } else if token.is("self") {
                id
            } else {
                continue;
            };
            let Some(name) = value
                .get(at + 1)
                .filter(|dot| dot.is("."))
                .and_then(|_| value.get(at + 2))
                .and_then(Token::word)
            else {
                continue;
            };
            let name = name.replace('_', "-");
            if depth == 0 {
                continue;
            }
            for property in &self.elements[owner].bindings {
                if property.name == name {
                    self.collect_literals(owner, &property.value, depth - 1, found);
                }
            }
        }
    }
}

/// Reads the string literal whose opening quote is at `chars[at]`; returns its text and the
/// position after the closing quote. An interpolation `\{...}` is kept as written.
fn read_string(chars: &[char], mut at: usize) -> (String, usize) {
    let mut text = String::new();
    at += 1;
    while let Some(&ch) = chars.get(at) {
        match ch {
            '"' => return (text, at + 1),
            '\\' => {
                text.push('\\');
                let Some(&escaped) = chars.get(at + 1) else {
                    break;
                };
                text.push(escaped);
                at += 2;
                if escaped == '{' {
                    let mut depth = 1_usize;
                    while depth > 0
                        && let Some(&inner) = chars.get(at)
                    {
                        if inner == '"' {
                            let (nested, after) = read_string(chars, at);
                            text.push('"');
                            text.push_str(&nested);
                            text.push('"');
                            at = after;
                            continue;
                        }
                        depth += usize::from(inner == '{');
                        depth -= usize::from(inner == '}');
                        text.push(inner);
                        at += 1;
                    }
                }
            }
            other => {
                text.push(other);
                at += 1;
            }
        }
    }
    (text, chars.len())
}

/// The tokens of `source`, comments dropped.
pub fn tokens(source: &str) -> Vec<Token> {
    let chars: Vec<char> = source.chars().collect();
    let mut tokens = Vec::new();
    let mut at = 0;
    let is_word = |ch: char| ch.is_alphanumeric() || ch == '_' || ch == '-';
    while let Some(&ch) = chars.get(at) {
        let next = chars.get(at + 1).copied();
        if ch.is_whitespace() {
            at += 1;
        } else if ch == '/' && next == Some('/') {
            while chars.get(at).is_some_and(|&inner| inner != '\n') {
                at += 1;
            }
        } else if ch == '/' && next == Some('*') {
            at += 2;
            while at < chars.len() && !(chars[at] == '*' && chars.get(at + 1) == Some(&'/')) {
                at += 1;
            }
            at += 2;
        } else if ch == '"' {
            let (text, after) = read_string(&chars, at);
            tokens.push(Token::Str(text));
            at = after;
        } else if ch.is_alphanumeric() || ch == '_' {
            let start = at;
            while chars.get(at).is_some_and(|&inner| is_word(inner)) {
                at += 1;
            }
            tokens.push(Token::Word(chars[start..at].iter().collect()));
        } else {
            let rest: String = chars[at..chars.len().min(at + 3)].iter().collect();
            let punct = [
                "<=>", ":=", "=>", "==", "!=", ">=", "<=", "&&", "||", "+=", "-=",
            ]
            .into_iter()
            .find(|punct| rest.starts_with(punct))
            .map_or_else(|| ch.to_string(), str::to_owned);
            at += punct.chars().count();
            tokens.push(Token::Punct(punct));
        }
    }
    tokens
}

/// What the `{` after a header opens.
enum Brace {
    /// Part of the statement's value (a struct literal or a struct declaration).
    Value,
    /// A block of code that ends the statement.
    Code,
    /// An element.
    Element,
}

fn classify(head: &[Token]) -> Brace {
    let has = |text: &str| head.iter().any(|token| token.is(text));
    let first = |text: &str| head.first().is_some_and(|token| token.is(text));
    if first("if") || first("for") || has(":=") {
        Brace::Element
    } else if first("import") || (first("export") && head.len() == 1) {
        Brace::Value
    } else if has("=>") || has("function") {
        Brace::Code
    } else if has("struct") || has("enum") || has("property") || has(":") || has("=") {
        Brace::Value
    } else {
        Brace::Element
    }
}

/// The position of the `}` matching the `{` at `open`, or the last token.
fn matching_brace(tokens: &[Token], open: usize) -> usize {
    let mut depth = 0_usize;
    for (at, token) in tokens.iter().enumerate().skip(open) {
        if token.is("{") {
            depth += 1;
        } else if token.is("}") {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return at;
            }
        }
    }
    tokens.len().saturating_sub(1)
}

/// The position of the first of `marks` in `tokens` outside every bracket.
fn top_level(tokens: &[Token], marks: &[&str]) -> Option<usize> {
    let mut depth = 0_i32;
    tokens.iter().position(|token| {
        if ["(", "[", "{"].iter().any(|open| token.is(open)) {
            depth += 1;
        } else if [")", "]", "}"].iter().any(|close| token.is(close)) {
            depth -= 1;
        }
        depth == 0 && marks.iter().any(|mark| token.is(mark))
    })
}

/// `statement` as a binding, when a name precedes its first top-level `:`.
fn named_binding(statement: &[Token]) -> Option<Binding> {
    let colon = top_level(statement, &[":"])?;
    let name = statement.get(colon.checked_sub(1)?)?.word()?;
    Some(Binding {
        name: name.replace('_', "-"),
        value: statement[colon + 1..].to_vec(),
    })
}

/// Adds one statement of the element `owner`, and an element for every struct literal in it.
fn add_statement(tree: &mut Tree, owner: usize, statement: &[Token]) {
    if statement.is_empty() {
        return;
    }
    let binding = named_binding(statement).unwrap_or_else(|| Binding {
        name: String::new(),
        value: statement.to_vec(),
    });
    for open in 0..binding.value.len() {
        if !binding.value[open].is("{") {
            continue;
        }
        let close = matching_brace(&binding.value, open);
        let mut rest = &binding.value[open + 1..close.max(open + 1)];
        let mut fields = Vec::new();
        while !rest.is_empty() {
            let end = top_level(rest, &[",", ";"]).unwrap_or(rest.len());
            fields.extend(named_binding(&rest[..end]));
            rest = &rest[rest.len().min(end + 1)..];
        }
        if !fields.is_empty() {
            tree.elements.push(Element {
                kind: RECORD.to_owned(),
                parent: Some(owner),
                component: None,
                conditional: false,
                dead: false,
                bindings: fields,
            });
        }
    }
    tree.elements[owner].bindings.push(binding);
}

/// The elements of `source`.
pub fn parse(source: &str) -> Tree {
    let tokens = tokens(source);
    let mut tree = Tree {
        elements: vec![Element {
            kind: String::new(),
            parent: None,
            component: None,
            conditional: false,
            dead: false,
            bindings: Vec::new(),
        }],
    };
    let mut open_elements = vec![0_usize];
    let mut head: Vec<Token> = Vec::new();
    let mut depth = 0_i32;
    let mut at = 0;
    while let Some(token) = tokens.get(at) {
        let owner = open_elements.last().copied().unwrap_or(0);
        if token.is("(") || token.is("[") {
            depth += 1;
            head.push(token.clone());
        } else if token.is(")") || token.is("]") {
            depth -= 1;
            head.push(token.clone());
            // `states [...]` and `transitions [...]` end without a `;`.
            let block = head
                .first()
                .is_some_and(|first| first.is("states") || first.is("transitions"));
            if depth == 0 && block && token.is("]") {
                add_statement(&mut tree, owner, &std::mem::take(&mut head));
            }
        } else if depth == 0 && token.is(";") {
            add_statement(&mut tree, owner, &std::mem::take(&mut head));
        } else if depth == 0 && token.is("{") {
            match classify(&head) {
                brace @ (Brace::Value | Brace::Code) => {
                    // A `struct` or `enum` declaration ends at its brace, without a `;`;
                    // what follows it is no part of it.
                    let declaration = head
                        .iter()
                        .any(|token| token.is("struct") || token.is("enum"));
                    let close = matching_brace(&tokens, at);
                    head.extend_from_slice(&tokens[at..=close]);
                    if declaration || matches!(brace, Brace::Code) {
                        add_statement(&mut tree, owner, &std::mem::take(&mut head));
                    }
                    at = close;
                }
                Brace::Element => {
                    let conditional = head.first().is_some_and(|first| first.is("if"));
                    let component = head
                        .iter()
                        .position(|token| token.is("component"))
                        .and_then(|at| head.get(at + 1))
                        .and_then(Token::word)
                        .map(str::to_owned);
                    let dead = conditional
                        && head.get(1).is_some_and(|condition| condition.is("false"))
                        && head.get(2).is_some_and(|colon| colon.is(":"));
                    let kind = head
                        .iter()
                        .rev()
                        .find_map(Token::word)
                        .unwrap_or_default()
                        .to_owned();
                    head.clear();
                    open_elements.push(tree.elements.len());
                    tree.elements.push(Element {
                        kind,
                        parent: Some(owner),
                        component,
                        conditional,
                        dead,
                        bindings: Vec::new(),
                    });
                }
            }
        } else if depth == 0 && token.is("}") {
            add_statement(&mut tree, owner, &std::mem::take(&mut head));
            if open_elements.len() > 1 {
                open_elements.pop();
            }
        } else {
            head.push(token.clone());
        }
        at += 1;
    }
    add_statement(&mut tree, 0, &head);
    tree
}
