//! The commands of the `run` steps of a GitHub workflow.
//!
//! The reading covers the block style the workflows use: inline, quoted, plain multi-line and
//! block (`|`, `>`) scalars, and the shell of a step (its `shell`, the job's or the workflow's
//! default, else the runner's). A flow mapping or sequence with a `run` key is not read and is
//! reported as such, so a step cannot hide in one.

use crate::shell_commands::{Command, Shell, compiles_directly, split_commands};

/// One logical command of a `run` step.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct WorkflowCommand {
    /// One-based line of the workflow on which the command starts.
    pub line: usize,
    /// The unquoted words of the command, joined by one space.
    pub text: String,
    /// Whether it compiles with a bare `rustc` (a version or other query is not that).
    pub compiles_directly: bool,
}

/// What [`read_workflow`] found.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workflow {
    /// The number of `run` steps read.
    pub run_steps: usize,
    /// Their commands, by line.
    pub commands: Vec<WorkflowCommand>,
    /// Lines with a `run` key in a flow collection, which is not read.
    pub unreadable: Vec<usize>,
}

/// Script or scalar lines with their source line numbers.
type Lines = Vec<(usize, String)>;

/// An open key or sequence item while reading.
#[derive(Clone, Debug)]
struct Frame {
    column: usize,
    name: String,
    id: usize,
}

/// One `key: value` of the workflow.
struct Entry {
    line: usize,
    /// The keys and items around it, outermost first.
    parents: Vec<Frame>,
    key: String,
    value: Lines,
}

impl Entry {
    fn under(&self, names: &[&str]) -> bool {
        self.parents.len() == names.len()
            && self
                .parents
                .iter()
                .zip(names)
                .all(|(frame, name)| frame.name == *name)
    }

    fn text(&self) -> String {
        let parts: Vec<&str> = self.value.iter().map(|(_, text)| text.as_str()).collect();
        parts.join(" ")
    }
}

/// Reads the `run` steps of the workflow `text`.
#[must_use]
pub fn read_workflow(text: &str) -> Workflow {
    let mut found = Workflow::default();
    let entries = entries(text, &mut found.unreadable);
    for entry in &entries {
        let is_step = entry.key == "run"
            && entry.parents.last().is_some_and(|frame| frame.name == "-")
            && entry.parents.iter().any(|frame| frame.name == "steps");
        if !is_step {
            continue;
        }
        found.run_steps += 1;
        for shell in shells(entry, &entries) {
            for command in split_commands(&entry.value, shell) {
                add(&mut found.commands, &command, shell);
            }
        }
    }
    found.commands.sort_by_key(|command| command.line);
    found
}

/// Records one reading of a command; two shells reading the same text give one entry.
fn add(commands: &mut Vec<WorkflowCommand>, command: &Command, shell: Shell) {
    let read = WorkflowCommand {
        line: command.line,
        text: command.words.join(" "),
        compiles_directly: compiles_directly(command, shell),
    };
    if !commands.contains(&read) {
        commands.push(read);
    }
}

/// The shell of a step; both readings when the workflow does not decide it.
fn shells(step: &Entry, entries: &[Entry]) -> Vec<Shell> {
    let item = step.parents.last().map(|frame| frame.id);
    let job = step.parents.get(1).map_or("", |frame| frame.name.as_str());
    let own = entries
        .iter()
        .find(|entry| entry.key == "shell" && entry.parents.last().map(|frame| frame.id) == item);
    let named = own
        .or_else(|| {
            entries.iter().find(|entry| {
                entry.key == "shell" && entry.under(&["jobs", job, "defaults", "run"])
            })
        })
        .or_else(|| {
            entries
                .iter()
                .find(|entry| entry.key == "shell" && entry.under(&["defaults", "run"]))
        });
    let either = || vec![Shell::Posix, Shell::Pwsh];
    if let Some(shell) = named {
        return match shell.text().as_str() {
            "pwsh" | "powershell" => vec![Shell::Pwsh],
            "cmd" => vec![Shell::Cmd],
            text if text.contains("${{") => either(),
            _ => vec![Shell::Posix],
        };
    }
    let runner = entries
        .iter()
        .find(|entry| entry.key == "runs-on" && entry.under(&["jobs", job]))
        .map_or_default(Entry::text);
    if runner.contains("windows") {
        vec![Shell::Pwsh]
    } else if runner.contains("ubuntu") || runner.contains("macos") {
        vec![Shell::Posix]
    } else {
        either()
    }
}

/// `key: value` of a line's content.
fn key_value(content: &str) -> Option<(&str, &str)> {
    let (key, value) = content
        .split_once(": ")
        .or_else(|| content.strip_suffix(':').map(|key| (key, "")))?;
    Some((key.trim().trim_matches(['"', '\'']), value.trim()))
}

fn indent(line: &str) -> usize {
    line.len() - line.trim_start().len()
}

/// Every `key: value` of the block-style document.
fn entries(text: &str, unreadable: &mut Vec<usize>) -> Vec<Entry> {
    let lines: Vec<&str> = text.lines().collect();
    let mut stack: Vec<Frame> = Vec::new();
    let mut found = Vec::new();
    let mut ids = 0_usize;
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        at += 1;
        let number = at;
        let mut content = line.trim_start();
        if content.is_empty() || content.starts_with('#') {
            continue;
        }
        let mut column = indent(line);
        while content == "-" || content.starts_with("- ") {
            while stack
                .last()
                .is_some_and(|f| f.column > column || (f.column == column && f.name == "-"))
            {
                stack.pop();
            }
            ids += 1;
            stack.push(Frame {
                column,
                name: "-".to_owned(),
                id: ids,
            });
            let rest = content[1..].trim_start();
            column += content.len() - rest.len();
            content = rest;
        }
        let flow = |text: &str| text.starts_with(['{', '[']) && text.contains("run:");
        if flow(content) {
            unreadable.push(number);
            continue;
        }
        let Some((key, value)) = key_value(content) else {
            continue;
        };
        while stack.last().is_some_and(|frame| frame.column >= column) {
            stack.pop();
        }
        // An anchor names the value and is not part of it.
        let value = value.strip_prefix('&').map_or(value, |rest| {
            rest.split_once(' ').map_or("", |(_, v)| v.trim())
        });
        let value = if value.starts_with('#') { "" } else { value };
        if flow(value) {
            unreadable.push(number);
        }
        let step_run = key == "run" && stack.last().is_some_and(|frame| frame.name == "-");
        let value = scalar(&lines, &mut at, column, (number, value), step_run);
        found.push(Entry {
            line: number,
            parents: stack.clone(),
            key: key.to_owned(),
            value,
        });
        ids += 1;
        stack.push(Frame {
            column,
            name: key.to_owned(),
            id: ids,
        });
    }
    found.sort_by_key(|entry| entry.line);
    found
}

/// The value of the key at `column` whose text on its own line is `first`; the lines it goes
/// on over are consumed. An empty value opens a mapping, except for a step's `run`.
fn scalar(
    lines: &[&str],
    at: &mut usize,
    column: usize,
    first: (usize, &str),
    step_run: bool,
) -> Lines {
    let value = first.1;
    if value.starts_with(['|', '>']) {
        let block = block_scalar(lines, at, column);
        if value.starts_with('>') {
            folded(block)
        } else {
            block
        }
    } else if !value.is_empty() || step_run {
        inline_scalar(lines, at, column, first)
    } else {
        Vec::new()
    }
}

/// The lines of a block scalar under a key at `column`, without the block's indentation.
fn block_scalar(lines: &[&str], at: &mut usize, column: usize) -> Lines {
    let mut block = Vec::new();
    let mut margin = None;
    while let Some(line) = lines.get(*at) {
        let blank = line.trim().is_empty();
        if !blank && indent(line) <= column {
            break;
        }
        let cut = if blank {
            indent(line)
        } else {
            *margin.get_or_insert_with(|| indent(line))
        };
        *at += 1;
        let text = line.get(cut..).unwrap_or_else(|| line.trim_start());
        block.push((*at, text.to_owned()));
    }
    block
}

/// The lines of a `>` scalar: neighbouring lines of the same margin are one line.
fn folded(block: Lines) -> Lines {
    let mut out: Lines = Vec::new();
    let mut joins = false;
    for (number, text) in block {
        let plain = !text.is_empty() && !text.starts_with([' ', '\t']);
        match out.last_mut() {
            Some((_, last)) if joins && plain => {
                last.push(' ');
                last.push_str(&text);
            }
            _ => out.push((number, text)),
        }
        joins = plain;
    }
    out
}

/// A plain or quoted scalar that starts with `first` and goes on over deeper lines.
fn inline_scalar(lines: &[&str], at: &mut usize, column: usize, first: (usize, &str)) -> Lines {
    let (mut number, start) = first;
    let mut text = start.to_owned();
    while let Some(line) = lines.get(*at) {
        if line.trim().is_empty() || indent(line) <= column {
            break;
        }
        *at += 1;
        if text.is_empty() {
            number = *at;
        } else {
            text.push(' ');
        }
        text.push_str(line.trim());
    }
    vec![(number, unquoted(&text))]
}

/// The value of a flow scalar: quotes resolved, or a trailing comment removed.
fn unquoted(text: &str) -> String {
    for quote in ['\'', '"'] {
        if let Some(rest) = text.strip_prefix(quote) {
            let inner = rest.rfind(quote).map_or(rest, |end| &rest[..end]);
            return if quote == '\'' {
                inner.replace("''", "'")
            } else {
                inner.replace("\\\"", "\"").replace("\\\\", "\\")
            };
        }
    }
    text.split_once(" #")
        .map_or(text, |(value, _)| value.trim_end())
        .to_owned()
}
