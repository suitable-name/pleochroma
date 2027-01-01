//! Where the files are, and the small Markdown scanner the checks share (fenced blocks, prose
//! lines, code spans, links and heading anchors). No Markdown library: the documents of this
//! crate use a handful of constructs and a hand scanner keeps the test free of a dependency.

use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
};

/// One text file of the crate that documents or packages the program.
pub struct Doc {
    /// The path below the crate directory, with `/` separators (`docs/security.md`).
    pub rel: String,
    /// The absolute path.
    pub path: PathBuf,
    /// The text, with `\n` line endings.
    pub text: String,
}

impl Doc {
    pub fn is_markdown(&self) -> bool {
        Path::new(&self.rel)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
    }

    pub fn dir(&self) -> PathBuf {
        self.path
            .parent()
            .map_or_else(PathBuf::new, Path::to_path_buf)
    }
}

/// The crate directory (`apps/pleochroma-worker`).
pub fn worker_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

/// The workspace root, two levels above the crate.
pub fn workspace_dir() -> PathBuf {
    worker_dir()
        .parent()
        .and_then(Path::parent)
        .expect("the crate sits two levels below the workspace root")
        .to_path_buf()
}

/// Every file below `dir`, in a fixed order.
pub fn files_under(dir: &Path) -> Vec<PathBuf> {
    let mut entries: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", dir.display()))
        .map(|entry| entry.expect("directory entry").path())
        .collect();
    entries.sort();
    let mut files = Vec::new();
    for path in entries {
        if path.is_dir() {
            files.extend(files_under(&path));
        } else {
            files.push(path);
        }
    }
    files
}

/// Reads one file of the crate (`rel` below the crate directory).
pub fn read_doc(rel: &str) -> Doc {
    let path = worker_dir().join(rel);
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", path.display()))
        .replace("\r\n", "\n");
    Doc {
        rel: rel.to_owned(),
        path,
        text,
    }
}

/// The README, every file below `docs/` and every file below `packaging/`.
pub fn all_docs() -> Vec<Doc> {
    let base = worker_dir();
    let mut paths = vec![base.join("README.md")];
    for folder in ["docs", "packaging"] {
        paths.extend(files_under(&base.join(folder)));
    }
    paths
        .iter()
        .map(|path| {
            let rel = path
                .strip_prefix(&base)
                .expect("below the crate")
                .to_string_lossy()
                .replace('\\', "/");
            read_doc(&rel)
        })
        .collect()
}

/// A fenced code block.
pub struct Block {
    /// The text after the opening fence (`mermaid`, `rust`, empty).
    pub info: String,
    /// The 1-based line number of the first line inside the block.
    pub first_line: usize,
    pub lines: Vec<String>,
}

/// The fenced blocks of a Markdown text, and its prose lines (outside every fence) with their
/// 1-based line numbers.
pub fn split_markdown(text: &str) -> (Vec<Block>, Vec<(usize, String)>) {
    let mut blocks = Vec::new();
    let mut prose = Vec::new();
    let mut open: Option<Block> = None;
    for (index, line) in text.lines().enumerate() {
        let number = index + 1;
        if line.trim_start().starts_with("```") {
            match open.take() {
                Some(block) => blocks.push(block),
                None => {
                    open = Some(Block {
                        info: line.trim_start().trim_start_matches('`').trim().to_owned(),
                        first_line: number + 1,
                        lines: Vec::new(),
                    });
                }
            }
        } else if let Some(block) = open.as_mut() {
            block.lines.push(line.to_owned());
        } else {
            prose.push((number, line.to_owned()));
        }
    }
    (blocks, prose)
}

/// The inline code spans (`like this`) of one prose line.
pub fn code_spans(line: &str) -> Vec<String> {
    let parts: Vec<&str> = line.split('`').collect();
    if parts.len() % 2 == 0 {
        return Vec::new();
    }
    parts
        .iter()
        .enumerate()
        .filter(|(index, _)| index % 2 == 1)
        .map(|(_, part)| (*part).to_owned())
        .collect()
}

/// The targets of the inline links (`[text](target)`) of one prose line.
pub fn link_targets(line: &str) -> Vec<String> {
    let mut targets = Vec::new();
    let mut rest = line;
    while let Some(start) = rest.find("](") {
        let after = &rest[start + 2..];
        let Some(end) = after.find(')') else { break };
        targets.push(after[..end].to_owned());
        rest = &after[end + 1..];
    }
    targets
}

/// The GitHub anchor of a heading text.
fn slug(heading: &str) -> String {
    heading
        .trim()
        .to_lowercase()
        .chars()
        .filter_map(|c| match c {
            ' ' => Some('-'),
            '-' | '_' => Some(c),
            c if c.is_alphanumeric() => Some(c),
            _ => None,
        })
        .collect()
}

/// Every anchor a Markdown text offers: one per heading, a repeated heading with `-1`, `-2`.
pub fn anchors(text: &str) -> Vec<String> {
    let (_, prose) = split_markdown(text);
    let mut seen: BTreeMap<String, usize> = BTreeMap::new();
    let mut out = Vec::new();
    for (_, line) in prose {
        if !line.starts_with('#') {
            continue;
        }
        let base = slug(line.trim_start_matches('#'));
        let count = seen.entry(base.clone()).or_insert(0);
        out.push(if *count == 0 {
            base
        } else {
            format!("{base}-{count}")
        });
        *count += 1;
    }
    out
}

/// Every `--flag` the text names, with its 1-based line number. A flag directly after the word
/// "no" (as in "there is no `--force`") is a statement that the flag does not exist and is left out.
///
/// A `--` right after `#` is a link anchor (`#--headless-the-command-line`), not a flag. A name
/// followed by `*` names a family of flags (`--only-*`) and is returned as that pattern, `*`
/// included.
pub fn flag_tokens(text: &str) -> Vec<(usize, String)> {
    let mut found = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let bytes = line.as_bytes();
        let mut at = 0;
        while let Some(offset) = line[at..].find("--") {
            let start = at + offset;
            at = start + 2;
            let before_ok = start == 0
                || !(bytes[start - 1].is_ascii_alphanumeric()
                    || bytes[start - 1] == b'-'
                    || bytes[start - 1] == b'#');
            let letter = bytes.get(start + 2).is_some_and(u8::is_ascii_lowercase);
            if !before_ok || !letter {
                continue;
            }
            let end = line[start + 2..]
                .find(|c: char| !(c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-'))
                .map_or(line.len(), |n| start + 2 + n);
            let pattern;
            let name = if line[end..].starts_with('*') {
                pattern = format!("{}*", &line[start..end]);
                pattern.as_str()
            } else {
                line[start..end].trim_end_matches('-')
            };
            let head = &line[..start];
            if head.ends_with("no `") || head.ends_with("no ") {
                continue;
            }
            found.push((index + 1, name.to_owned()));
            at = end;
        }
    }
    found
}
