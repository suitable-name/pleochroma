//! The `ACCEPT_LOOP` rule: every accept loop goes through its tested wrapper.
//!
//! The viewer, worker, enrollment and single-instance listeners each have a wrapper around
//! `blocks::accept_loop::run_accept_loop` (`serve/accept.rs`, `coordinator/listener.rs`,
//! `enroll/mod.rs`, `platform/instance.rs`), and the tests drive accept errors through those
//! wrappers. A thread body that calls `run_accept_loop` itself, or that loops on
//! `TcpListener::incoming()`, goes around the wrapper and every test stays green. So, in the
//! production code of `src/`:
//!
//! - `run_accept_loop(` is called only in the files of the four wrappers and in
//!   `blocks/accept_loop` itself (the viewer's own `run_accept_loop` in `serve/accept.rs`, which
//!   `serve/mod.rs` calls as `accept::run_accept_loop(`, is the wrapper and is not reported);
//! - `.incoming()` appears nowhere outside `blocks/accept_loop`.
//!
//! Test code is not looked at: a test may run the loop itself to check what a wrapper does not
//! cover, or hold a socket open with a bare loop.

use std::path::Path;

use pleochroma_rules::{Breach, code_identifiers, code_view};

use super::{Sample, assert_samples, breach, is_test_file, test_region_start, walked};

/// A call of the accept loop, or an `incoming()` loop, outside the places that may have one.
pub const ACCEPT_LOOP: &str = "ACCEPT_LOOP";

/// The files of the four wrappers: the only ones that call `run_accept_loop`.
const WRAPPER_FILES: &[&str] = &[
    "src/serve/accept.rs",
    "src/coordinator/listener.rs",
    "src/enroll/mod.rs",
    "src/platform/instance.rs",
];

/// The accept loop itself (and its test double).
fn is_loop_block(path: &str) -> bool {
    path == "src/blocks/accept_loop.rs" || path.starts_with("src/blocks/accept_loop/")
}

/// Whether `prefix` (the text of a line before a `run_accept_loop(` match) makes it something
/// other than a call of the block's loop: the definition of a function of that name, a longer
/// name, or the viewer wrapper called as `accept::run_accept_loop(`.
fn is_no_block_call(prefix: &str) -> bool {
    prefix.trim_end().ends_with("fn")
        || prefix.ends_with("accept::")
        || prefix
            .chars()
            .next_back()
            .is_some_and(|c| c.is_alphanumeric() || c == '_')
}

/// The shared loop call in each wrapper, excluding the listener's own entry point.
fn wrapper_calls_loop(path: &str, text: &str) -> bool {
    let wrapper = match path {
        "src/serve/accept.rs" => "run_viewer_loop",
        "src/coordinator/listener.rs" => "run_worker_loop",
        "src/enroll/mod.rs" => "run_enroll_loop",
        "src/platform/instance.rs" => "run_instance_loop",
        _ => return false,
    };
    let code = code_view(path, text);
    let Some((_, tail)) = code.split_once(&format!("fn {wrapper}")) else {
        return false;
    };
    let Some((_, body)) = tail.split_once('{') else {
        return false;
    };
    let body = body.split("\n}").next().unwrap_or_default();
    body.match_indices("run_accept_loop(")
        .any(|(at, _)| !is_no_block_call(&body[..at]))
}

#[test]
fn the_listener_entry_point_cannot_stand_in_for_the_wrapper() {
    let path = "src/serve/accept.rs";
    let bypass = "fn run_accept_loop() { blocks::run_accept_loop(); }\nfn run_viewer_loop() {\n}";
    assert!(!wrapper_calls_loop(path, bypass));
    assert!(wrapper_calls_loop(
        path,
        "fn run_viewer_loop() {\n    blocks::run_accept_loop();\n}"
    ));
}

/// The lines of the production code of a file of `src` that bypass a wrapper.
pub fn accept_loop_breaches(path: &str, text: &str) -> Vec<Breach> {
    let is_rust = Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"));
    if !is_rust || !path.starts_with("src/") || is_test_file(path) || is_loop_block(path) {
        return Vec::new();
    }
    let lines: Vec<&str> = text.lines().collect();
    let production = test_region_start(&code_identifiers(path, text), &lines)
        .map_or(lines.len(), |start| start - 1);
    let may_call = WRAPPER_FILES.contains(&path);
    let code = code_view(path, text);
    let mut out = Vec::new();
    for (index, line) in code.lines().enumerate().take(production) {
        let calls = line
            .match_indices("run_accept_loop(")
            .any(|(at, _)| !may_call && !is_no_block_call(&line[..at]));
        if calls || line.contains(".incoming()") {
            out.push(breach(path, index + 1, ACCEPT_LOOP, lines[index]));
        }
    }
    out
}

#[test]
fn the_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        (
            "src/join/x.rs",
            "fn body() {\n    accept_loop::run_accept_loop(\"x\", &l, &stop, &t, &env, serve);\n}\n",
        ),
        (
            "src/join/x.rs",
            "use crate::blocks::accept_loop::run_accept_loop;\nfn body() {\n    run_accept_loop(\"x\", &l, &s, &t, &e, f);\n}\n",
        ),
        (
            "src/serve/stream_hub/x.rs",
            "fn body(l: TcpListener) {\n    for stream in l.incoming() {\n    }\n}\n",
        ),
        (
            "src/enroll_client/mod.rs",
            "fn body() {\n    let a = 1;\n    for c in listener.incoming() {}\n}\n#[cfg(test)]\nmod tests {\n}\n",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "src/coordinator/listener.rs",
            "fn body() {\n    accept_loop::run_accept_loop(\"worker port\", l, stop, timing, env, serve);\n}\n",
        ),
        (
            "src/enroll/mod.rs",
            "fn run_accept_loop(a: u8) {}\nfn f() { run_accept_loop(1); }\n",
        ),
        (
            "src/serve/accept.rs",
            "pub fn run_accept_loop() {}\nfn g() { crate::blocks::accept_loop::run_accept_loop(); }\n",
        ),
        (
            "src/platform/instance.rs",
            "fn g() { run_accept_loop(\"single-instance listener\", l, s, t, e, f); }\n",
        ),
        (
            "src/blocks/accept_loop.rs",
            "fn g() { for c in listener.incoming() {} run_accept_loop(); }\n",
        ),
        (
            "src/blocks/accept_loop/test_double.rs",
            "fn g() { run_accept_loop(); }\n",
        ),
        (
            "src/serve/mod.rs",
            "fn f() {\n    accept::run_accept_loop(&listener, &shared, &loop_stop);\n}\n",
        ),
        (
            "src/join/x.rs",
            "fn f() {\n    // accept_loop::run_accept_loop( and l.incoming() in a comment\n    let s = \"run_accept_loop( .incoming()\";\n}\n",
        ),
        (
            "src/control/shutdown.rs",
            "fn f() {}\n#[cfg(test)]\nmod tests {\n    fn t() { run_accept_loop(); for c in l.incoming() {} }\n}\n",
        ),
        (
            "src/serve/tests/a.rs",
            "fn t() { for c in l.incoming() {} }\n",
        ),
        (
            "src/join/x.rs",
            "fn f() { my_run_accept_loop(1); run_accept_loop_with(1); }\n",
        ),
        ("tests/a.rs", "fn t() { for c in l.incoming() {} }\n"),
    ];
    assert_samples(
        "accept loop rule",
        accept_loop_breaches,
        positives,
        negatives,
    );
}

/// The tree is read as it is: each wrapper file still calls the block's loop (so a wrapper that
/// went away, or a rename of the loop, cannot leave the rule with nothing to hold), and no other
/// production file of `src` goes around them.
#[test]
fn the_real_tree_goes_through_its_four_wrappers() {
    let files = walked();
    for wrapper in WRAPPER_FILES {
        let text = files
            .iter()
            .find(|file| file.path == *wrapper)
            .and_then(pleochroma_rules::SourceFile::text)
            .unwrap_or_else(|| panic!("{wrapper} is walked and valid UTF-8"));
        assert!(
            wrapper_calls_loop(wrapper, text),
            "{wrapper} no longer calls the accept loop"
        );
    }
    let mut breaches = Vec::new();
    for file in &files {
        if let Some(text) = file.text() {
            breaches.extend(accept_loop_breaches(&file.path, text));
        }
    }
    assert!(
        breaches.is_empty(),
        "a loop goes around its wrapper: {breaches:?}"
    );
}
