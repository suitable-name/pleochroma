//! Every production lighting builder outside the main crate is classified.
//!
//! The rule reads the production Rust of each workspace member (the main crate has its own
//! rule, `no_engine_turns_the_lighting`) and counts the calls of [`rows::NEEDLES`] per
//! enclosing function. Each such function is a row of the table with one class:
//!
//! - [`Class::Picture`]: the description it draws is turned with the frame's camera. The row
//!   states the expression that does it, in the function itself and along the delegation to
//!   the function that turns.
//! - [`Class::Fixed`]: the description stays fixed to the stone, and the function turns
//!   nothing.
//!
//! A call without a row, a row without its call, a missing turn and a turn in a Fixed
//! function are all problems. [`SILENT`] names the members that hold no call.

mod fixtures;
mod rows;

use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use crate::face_up_pitch::{
    gated_modules,
    lex::{Language, is_name, tokens},
};
use pleochroma_rules::{Scan, production_part, workspace_members};

/// Left out of the rule: the main crate and the projects outside the workspace's scope.
const LEFT_OUT: [&str; 3] = [
    "crates/pleochroma",
    concat!("crates/pleochroma-a", "i"),
    concat!("apps/pleochroma-train", "er"),
];

/// The members that hold no needle.
const SILENT: [&str; 23] = [
    "apps/pleochroma-converter",
    "apps/pleochroma-cut/test-support",
    "apps/pleochroma-cut/test-support/ui-units",
    "apps/pleochroma-mobile-android",
    "apps/pleochroma-web",
    "apps/pleochroma-web/test-support/ui-units",
    "apps/pleochroma-web-compute",
    "apps/pleochroma-web-gpu",
    "apps/pleochroma-worker-console",
    "crates/pleochroma-dispatch",
    "crates/pleochroma-editor",
    "crates/pleochroma-figure-golden",
    "crates/pleochroma-formats",
    "crates/pleochroma-library-mirror",
    "crates/pleochroma-net",
    "crates/pleochroma-render-jobs",
    "crates/pleochroma-rules",
    "crates/pleochroma-solid",
    "crates/pleochroma-text",
    "crates/pleochroma-ui-kit",
    "crates/pleochroma-update",
    "crates/pleochroma-vault",
    "crates/pleochroma/build",
];

/// What a function does with the light it builds.
#[derive(Clone, Copy)]
enum Class {
    /// Draws a picture: every step's expression must be found.
    Picture(&'static [Step]),
    /// Stays fixed to the stone.
    Fixed,
}

/// An expression that a function must hold.
#[derive(Clone, Copy)]
struct Step {
    path: &'static str,
    function: &'static str,
    expression: &'static str,
}

/// One classified function and every counted call in it.
#[derive(Clone, Copy)]
struct Row {
    path: &'static str,
    function: &'static str,
    calls: &'static [(&'static str, usize)],
    class: Class,
    reason: &'static str,
}

/// One production file, its tokens by enclosing function.
struct Module {
    path: String,
    functions: BTreeMap<String, Vec<String>>,
}

/// The calls found, by path, function and needle; the value holds one expression per call.
type Inventory = BTreeMap<(String, String, &'static str), Vec<String>>;

/// The tokens of `code` without the commas that only end a list, so that the layout of a
/// call does not change its tokens.
fn normalized(code: &str) -> Vec<String> {
    let all = tokens(code, Language::Rust);
    let closes = |at: usize| {
        all.get(at)
            .is_some_and(|token| matches!(token.as_str(), ")" | "]" | "}"))
    };
    all.iter()
        .enumerate()
        .filter(|(at, token)| token.as_str() != "," || !closes(at + 1))
        .map(|(_, token)| token.clone())
        .collect()
}

/// The name of the innermost function among `scopes`; empty at the level of the file.
fn enclosing(scopes: &[Option<String>]) -> String {
    scopes
        .iter()
        .rev()
        .find_map(Clone::clone)
        .unwrap_or_default()
}

/// The tokens of each function: its signature after the name, and its body. A function's
/// name stays with what surrounds it, behind its `fn`.
fn functions_of(code: &[String]) -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let mut scopes: Vec<Option<String>> = Vec::new();
    // The function whose signature is being read, and its open brackets.
    let mut pending: Option<(String, usize)> = None;
    let mut rest = code.iter().peekable();
    while let Some(token) = rest.next() {
        if token == "fn"
            && let Some(name) = rest.next_if(|next| is_name(next))
        {
            out.entry(enclosing(&scopes))
                .or_default()
                .extend([token.clone(), name.clone()]);
            pending = Some((name.clone(), 0));
            continue;
        }
        let owner = pending
            .as_ref()
            .map_or_else(|| enclosing(&scopes), |(name, _)| name.clone());
        out.entry(owner).or_default().push(token.clone());
        match (token.as_str(), pending.as_mut()) {
            ("(" | "[", Some((_, depth))) => *depth += 1,
            (")" | "]", Some((_, depth))) => *depth = depth.saturating_sub(1),
            ("{", Some((_, 0))) => scopes.push(pending.take().map(|(name, _)| name)),
            (";", Some((_, 0))) => pending = None,
            ("{", _) => scopes.push(None),
            ("}", _) => {
                scopes.pop();
            }
            _ => {}
        }
    }
    out
}

/// Where `wanted` stands in `body` as a call or a use, not as the name of a definition.
fn hits(body: &[String], wanted: &[String]) -> Vec<usize> {
    if wanted.is_empty() {
        return Vec::new();
    }
    body.windows(wanted.len())
        .enumerate()
        .filter(|(at, window)| *window == wanted && (*at == 0 || body[at - 1] != "fn"))
        .map(|(at, _)| at)
        .collect()
}

/// The statement around the token at `at`.
fn expression_at(body: &[String], at: usize) -> String {
    let ends = |token: &String| matches!(token.as_str(), ";" | "{" | "}");
    let start = body[..at].iter().rposition(ends).map_or(0, |end| end + 1);
    let end = body[at..]
        .iter()
        .position(ends)
        .map_or(body.len(), |end| at + end + 1);
    body[start..end].join(" ")
}

fn is_test_file(path: &str) -> bool {
    let name = path.rsplit_once('/').map_or(path, |(_, name)| name);
    let test_name = name == "tests.rs" || name.starts_with("tests_") || name.ends_with("_tests.rs");
    test_name || path.contains("/tests/")
}

/// The production modules among `files`: no test file and no module that only a test build
/// declares, each cut to its production part.
fn modules(files: &[(String, String)]) -> Vec<Module> {
    let gated: Vec<String> = files
        .iter()
        .flat_map(|(path, text)| gated_modules(path, text))
        .collect();
    files
        .iter()
        .filter(|(path, _)| !is_test_file(path))
        .filter(|(path, _)| !gated.iter().any(|test| path.starts_with(test.as_str())))
        .map(|(path, text)| Module {
            path: path.clone(),
            functions: functions_of(&normalized(&production_part(text))),
        })
        .collect()
}

fn inventory(modules: &[Module]) -> Inventory {
    let needles: Vec<(&'static str, Vec<String>)> = rows::NEEDLES
        .iter()
        .map(|needle| (*needle, normalized(needle)))
        .collect();
    let mut found = Inventory::new();
    for module in modules {
        for (function, body) in &module.functions {
            for (needle, wanted) in &needles {
                for at in hits(body, wanted) {
                    found
                        .entry((module.path.clone(), function.clone(), *needle))
                        .or_default()
                        .push(expression_at(body, at));
                }
            }
        }
    }
    found
}

fn body_of<'a>(modules: &'a [Module], path: &str, function: &str) -> &'a [String] {
    modules
        .iter()
        .find(|module| module.path == path)
        .and_then(|module| module.functions.get(function))
        .map_or(&[], Vec::as_slice)
}

/// What the class of `row` demands of the code.
fn class_problems(modules: &[Module], row: &Row) -> Vec<String> {
    let mut problems = Vec::new();
    let at = format!("{}: fn `{}`", row.path, row.function);
    match row.class {
        Class::Picture(proof) => {
            let states_itself = proof
                .iter()
                .any(|step| step.path == row.path && step.function == row.function);
            if !states_itself {
                problems.push(format!("{at}: a Picture row proves nothing of its own"));
            }
            for step in proof {
                let body = body_of(modules, step.path, step.function);
                if hits(body, &normalized(step.expression)).is_empty() {
                    problems.push(format!(
                        "{at}: the turned description is missing: `{}` in {} fn `{}`",
                        step.expression, step.path, step.function
                    ));
                }
            }
        }
        Class::Fixed => {
            let body = body_of(modules, row.path, row.function);
            for turn in [rows::TURN, rows::TURN_SCENE] {
                for hit in hits(body, &normalized(turn)) {
                    problems.push(format!(
                        "{at}: Fixed, yet turns the light: `{}`",
                        expression_at(body, hit)
                    ));
                }
            }
        }
    }
    problems
}

/// Every problem of `modules` under the table `table`.
fn problems(modules: &[Module], table: &[Row]) -> Vec<String> {
    let mut found = inventory(modules);
    let mut problems = Vec::new();
    for row in table {
        if row.reason.trim().is_empty() || row.calls.is_empty() {
            problems.push(format!(
                "{}: fn `{}`: a row needs a reason and a call",
                row.path, row.function
            ));
        }
        for &(needle, expected) in row.calls {
            let key = (row.path.to_owned(), row.function.to_owned(), needle);
            let sites = found.remove(&key).unwrap_or_default();
            if sites.len() != expected {
                let kind = if sites.len() < expected {
                    "missing"
                } else {
                    "extra"
                };
                problems.push(format!(
                    "{kind} site: {}: fn `{}`: `{needle}` found {} times, listed {expected}: {}",
                    row.path,
                    row.function,
                    sites.len(),
                    sites.join(" | ")
                ));
            }
        }
        problems.extend(class_problems(modules, row));
    }
    for ((path, function, needle), sites) in found {
        for expression in sites {
            problems.push(format!(
                "extra site without a row: {path}: fn `{function}`: `{needle}` in `{expression}`"
            ));
        }
    }
    problems
}

/// The members among `members` in which `found` holds no call. A file belongs to the member
/// with the longest path that holds it.
fn silent<'a>(members: &[&'a str], found: &Inventory) -> BTreeSet<&'a str> {
    let loud: BTreeSet<&str> = found
        .keys()
        .filter_map(|(path, ..)| {
            members
                .iter()
                .copied()
                .filter(|member| path.starts_with(&format!("{member}/")))
                .max_by_key(|member| member.len())
        })
        .collect();
    members
        .iter()
        .copied()
        .filter(|member| !loud.contains(member))
        .collect()
}

/// The Rust files of a member: below its `src/`, or below the member itself where its crate
/// root sits there.
fn files_of(workspace: &Path, member: &str) -> Vec<(String, String)> {
    let src = format!("{member}/src");
    let root = if workspace.join(&src).is_dir() {
        src.as_str()
    } else {
        member
    };
    Scan::new(workspace)
        .dir(root)
        .walk()
        .expect("the member's sources are readable")
        .iter()
        .filter(|file| {
            Path::new(&file.path)
                .extension()
                .is_some_and(|extension| extension == "rs")
        })
        .filter_map(|file| Some((file.path.clone(), file.text()?.to_owned())))
        .collect()
}

#[test]
fn every_lighting_builder_is_classified() {
    let workspace = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let listed = workspace_members(&workspace).expect("the root manifest lists the members");
    let members: Vec<&str> = listed
        .iter()
        .map(String::as_str)
        .filter(|member| !LEFT_OUT.contains(member))
        .collect();
    assert!(members.len() >= 25, "the rule saw {members:?}");
    let files: Vec<(String, String)> = members
        .iter()
        .flat_map(|member| files_of(&workspace, member))
        .collect();
    let read = modules(&files);
    assert!(read.len() > 400, "the scan read {} files", read.len());
    let found = inventory(&read);
    let sites: usize = found.values().map(Vec::len).sum();
    assert!(sites > 60, "the scan found {sites} sites");

    let problems = problems(&read, &rows::all());
    assert!(
        problems.is_empty(),
        "{} problem(s):\n{}",
        problems.len(),
        problems.join("\n")
    );
    assert_eq!(
        silent(&members, &found),
        BTreeSet::from(SILENT),
        "the members without a lighting call"
    );
}
