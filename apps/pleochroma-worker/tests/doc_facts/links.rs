//! Check 4 and the name checks: links, anchors, file paths, environment variables, feature and
//! program names against the tree.

use super::tree::{
    Doc, anchors, code_spans, files_under, link_targets, split_markdown, worker_dir, workspace_dir,
};
use pleochroma_worker::test_support::TempDir;
use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

/// Every relative link resolves to a file or folder, and every `#anchor` to a heading.
pub fn link_problems(docs: &[Doc]) -> Vec<String> {
    let mut problems = Vec::new();
    for doc in docs.iter().filter(|doc| doc.is_markdown()) {
        let (_, prose) = split_markdown(&doc.text);
        for (line, text) in prose {
            for target in link_targets(&text) {
                if target.contains("://") || target.starts_with("mailto:") {
                    continue;
                }
                let (file, anchor) = target.split_once('#').unwrap_or((target.as_str(), ""));
                let place = format!("{}:{line}", doc.rel);
                let destination = if file.is_empty() {
                    doc.path.clone()
                } else {
                    doc.dir().join(file)
                };
                if !destination.exists() {
                    problems.push(format!("{place}: the link {target:?} leads to no file"));
                    continue;
                }
                if !anchor.is_empty() && !has_anchor(&destination, anchor) {
                    problems.push(format!("{place}: the link {target:?} leads to no heading"));
                }
            }
        }
    }
    problems
}

fn has_anchor(file: &Path, anchor: &str) -> bool {
    if file.extension().is_none_or(|ext| ext != "md") {
        return false;
    }
    let text = fs::read_to_string(file)
        .unwrap_or_default()
        .replace("\r\n", "\n");
    anchors(&text).iter().any(|found| found == anchor)
}

/// The folders a document's relative path may be written against.
fn roots(doc: &Doc) -> [PathBuf; 3] {
    [doc.dir(), worker_dir(), workspace_dir()]
}

const PATH_PREFIXES: [&str; 12] = [
    "apps/",
    "crates/",
    "scripts/",
    "docs/",
    "packaging/",
    "src/",
    "assets/",
    "tests/",
    "examples/",
    "ui/",
    "systemd/",
    "openrc/",
];

const FILE_EXTENSIONS: [&str; 14] = [
    "md", "rs", "toml", "txt", "py", "sh", "ps1", "ico", "png", "slint", "json", "service",
    "confd", "yml",
];

/// Whether a word of a code span names a file or folder of the repository.
///
/// A word written from the current folder (`./`) counts only below a known folder of the
/// repository: elsewhere it is a file the program reads or writes where it runs.
fn looks_like_repo_path(word: &str) -> bool {
    let (from_here, path) = word
        .strip_prefix("./")
        .map_or((false, word), |rest| (true, rest));
    if path.contains([
        '<', '>', '{', '}', '*', '|', '%', '$', '~', '\\', '=', ':', '(', ')',
    ]) || path.starts_with('/')
        || !path.contains('/')
    {
        return false;
    }
    PATH_PREFIXES.iter().any(|prefix| path.starts_with(prefix))
        || (!from_here
            && Path::new(path)
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| FILE_EXTENSIONS.contains(&ext)))
}

/// Check 4, paths: every repository path a document names in a code span exists, and every
/// `--example` it runs is an example of the crate it names.
pub fn path_problems(docs: &[Doc]) -> Vec<String> {
    path_problems_under(docs, roots)
}

/// [`path_problems`] with the folders a document's paths are written against.
fn path_problems_under(docs: &[Doc], roots_of: impl Fn(&Doc) -> [PathBuf; 3]) -> Vec<String> {
    let mut problems = Vec::new();
    for doc in docs.iter().filter(|doc| doc.is_markdown()) {
        let (_, prose) = split_markdown(&doc.text);
        for (line, text) in prose {
            for span in code_spans(&text) {
                for word in span.split_whitespace() {
                    let word = word.trim_end_matches([',', ';', '.']);
                    if looks_like_repo_path(word)
                        && !roots_of(doc).iter().any(|root| root.join(word).exists())
                    {
                        problems.push(format!(
                            "{}:{line}: names {word}, which is not in the tree",
                            doc.rel
                        ));
                    }
                }
            }
        }
        problems.extend(example_problems(doc));
    }
    problems
}

/// A crate or example name as a command line writes it: a command quoted in a code span ends in
/// its closing backtick, and a sentence may go on with punctuation, so only letters, digits, `_`
/// and `-` are kept at the ends.
fn bare_name(word: &str) -> &str {
    word.trim_matches(|c: char| !(c.is_ascii_alphanumeric() || c == '_' || c == '-'))
}

/// `cargo run ... [-p crate] --example name` lines: the example exists.
fn example_problems(doc: &Doc) -> Vec<String> {
    let mut problems = Vec::new();
    for (index, line) in doc.text.lines().enumerate() {
        let words: Vec<&str> = line.split_whitespace().collect();
        let Some(at) = words.iter().position(|word| *word == "--example") else {
            continue;
        };
        let Some(name) = words.get(at + 1).map(|word| bare_name(word)) else {
            continue;
        };
        let package = words
            .iter()
            .position(|word| *word == "-p")
            .and_then(|p| words.get(p + 1))
            .map_or("pleochroma-worker", |word| bare_name(word));
        let found = [
            workspace_dir().join("apps").join(package),
            workspace_dir().join("crates").join(package),
        ]
        .iter()
        .any(|dir| {
            dir.join("examples").join(format!("{name}.rs")).exists()
                || dir.join("examples").join(name).join("main.rs").exists()
        });
        if !found {
            problems.push(format!(
                "{}:{}: runs --example {name} of {package}, which does not exist",
                doc.rel,
                index + 1
            ));
        }
    }
    problems
}

/// A missing source file is reported with its line whether or not it is written from the
/// current folder; a file the program uses where it runs is not, and a relative link and its
/// anchor are checked as before. Skipping every `./` word, accepting every path or checking
/// every `./` word fails this.
#[test]
fn a_missing_source_path_is_reported_with_and_without_a_leading_dot() {
    let temp = TempDir::new("doc-facts-paths");
    let [doc_dir, worker, workspace] = ["doc", "worker", "workspace"].map(|name| temp.join(name));
    for dir in [&doc_dir, &worker.join("src"), &workspace] {
        fs::create_dir_all(dir).expect("a fixture folder");
    }
    fs::write(worker.join("src/main.rs"), "").expect("a source file");
    fs::write(doc_dir.join("other.md"), "# Heading\n").expect("a linked file");
    let lines = [
        "`src/main.rs` `./src/main.rs`",
        "`src/absent.rs`",
        "`./src/absent.rs`",
        "`./asset-cache` `./certs/settings.toml`",
        "[ok](other.md#heading) [gone](gone.md) [anchor](other.md#none)",
    ];
    let docs = [Doc {
        rel: "README.md".to_owned(),
        path: doc_dir.join("README.md"),
        text: lines.join("\n"),
    }];
    let found = path_problems_under(&docs, |doc| [doc.dir(), worker.clone(), workspace.clone()]);
    assert_eq!(
        found,
        [
            "README.md:2: names src/absent.rs, which is not in the tree",
            "README.md:3: names ./src/absent.rs, which is not in the tree",
        ]
    );
    assert_eq!(
        link_problems(&docs),
        [
            "README.md:5: the link \"gone.md\" leads to no file",
            "README.md:5: the link \"other.md#none\" leads to no heading",
        ]
    );
}

/// A `cargo run --example` quoted in a code span names the example without its closing
/// backtick: a real example passes, a missing one is still reported.
#[test]
fn an_example_quoted_in_a_code_span_is_found_without_its_backtick() {
    let doc = |text: &str| Doc {
        rel: "docs/architecture.md".to_owned(),
        path: PathBuf::new(),
        text: text.to_owned(),
    };
    let real =
        doc("Run `cargo run -p pleochroma --features gpu --example gpu_equivalence_harness`.");
    assert_eq!(example_problems(&real), Vec::<String>::new());
    let missing = doc("Run `cargo run -p pleochroma --example no_such_example`.");
    assert_eq!(example_problems(&missing).len(), 1);
}

/// Every `.rs` file below `dir`.
fn rust_files(dir: &Path) -> Vec<PathBuf> {
    if !dir.is_dir() {
        return Vec::new();
    }
    files_under(dir)
        .into_iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "rs"))
        .collect()
}

/// Every `PLEOCHROMA_...` variable a document names appears in the source of the workspace.
pub fn env_problems(docs: &[Doc]) -> Vec<String> {
    let mut wanted: Vec<(String, usize, String)> = Vec::new();
    for doc in docs {
        for (index, line) in doc.text.lines().enumerate() {
            for word in
                line.split(|c: char| !(c.is_ascii_uppercase() || c == '_' || c.is_ascii_digit()))
            {
                if word.starts_with("PLEOCHROMA_") && word.len() > "PLEOCHROMA_".len() {
                    wanted.push((word.to_owned(), index + 1, doc.rel.clone()));
                }
            }
        }
    }
    let mut missing: BTreeSet<String> = wanted.iter().map(|(name, ..)| name.clone()).collect();
    let mut sources = rust_files(&worker_dir().join("src"));
    sources.extend(rust_files(&workspace_dir().join("crates")));
    for path in sources {
        if missing.is_empty() {
            break;
        }
        let Ok(text) = fs::read_to_string(&path) else {
            continue;
        };
        missing.retain(|name| !text.contains(name.as_str()));
    }
    wanted
        .into_iter()
        .filter(|(name, ..)| missing.contains(name))
        .map(|(name, line, file)| {
            format!("{file}:{line}: names the environment variable {name}, which no source file mentions")
        })
        .collect()
}

/// Feature and program names: the README feature table lists the features of `Cargo.toml` (both
/// ways), and the README names every program the manifest builds.
pub fn manifest_problems(readme: &Doc) -> Vec<String> {
    let manifest = fs::read_to_string(worker_dir().join("Cargo.toml"))
        .expect("Cargo.toml")
        .replace("\r\n", "\n");
    let mut problems = Vec::new();
    let mut features = BTreeSet::new();
    let mut bins = Vec::new();
    let mut section = String::new();
    for line in manifest.lines() {
        if line.starts_with('[') {
            line.trim().clone_into(&mut section);
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        if section == "[features]" && value.starts_with('[') && !key.starts_with('#') {
            features.insert(key.to_owned());
        }
        if section == "[[bin]]" && key == "name" {
            bins.push(value.trim_matches('"').to_owned());
        }
    }
    // `default` is the default set, `test-support` exists for the crate's own tests.
    let documented: BTreeSet<String> = readme
        .text
        .lines()
        .skip_while(|line| !line.starts_with("| Feature |"))
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .filter_map(|line| code_spans(line.split('|').nth(1).unwrap_or_default()).pop())
        .collect();
    for feature in features
        .iter()
        .filter(|f| !["default", "test-support"].contains(&f.as_str()))
    {
        if !documented.contains(feature) {
            problems.push(format!(
                "README.md's feature table has no row for the feature `{feature}` of Cargo.toml"
            ));
        }
    }
    for name in &documented {
        if !features.contains(name) {
            problems.push(format!(
                "README.md's feature table lists `{name}`, which is no feature of Cargo.toml"
            ));
        }
    }
    for bin in bins {
        if !readme.text.contains(&bin) {
            problems.push(format!(
                "README.md never names the program `{bin}` that Cargo.toml builds"
            ));
        }
    }
    problems
}
