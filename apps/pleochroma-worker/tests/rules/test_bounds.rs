//! The bounds of the networked tests: one wait constant and no unbounded client socket.
//!
//! - The tests of `src/coordinator/`, `src/serve/`, `src/stream_emit/` and `src/gui/` wait with
//!   `test_support::WAIT` and declare no `const WAIT` of their own (a bound that has another
//!   purpose, such as a client timeout that must stay below a production bound, has another name).
//! - The tests of `src/serve/tests/` open a client socket with `test_support::connect_client`
//!   (which sets read and write timeouts) and never call `TcpStream::connect(..)`, which can wait
//!   for ever; `TcpStream::connect_timeout(..)` is bounded and allowed.
//!
//! There is no allow list for these rules: they must end clean.

use std::path::Path;

use pleochroma_rules::{Breach, code_identifiers};

use super::{Sample, assert_samples, breach, is_test_file, walked};

/// The rule name of a local `const WAIT`.
pub const LOCAL_WAIT: &str = "LOCAL_WAIT";
/// The rule name of a bare `TcpStream::connect(..)` in the serve tests.
pub const BARE_CONNECT: &str = "BARE_CONNECT";

/// The trees whose tests share `test_support::WAIT`.
const WAIT_TREES: &[&str] = &[
    "src/coordinator/",
    "src/serve/",
    "src/stream_emit/",
    "src/gui/",
];

/// The tree whose tests connect through `connect_client`.
const SERVE_TESTS: &str = "src/serve/tests/";

fn is_rust(path: &str) -> bool {
    Path::new(path)
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
}

/// Every `const WAIT` of a test file below one of the trees above.
pub fn local_wait_breaches(path: &str, text: &str) -> Vec<Breach> {
    let in_tree = WAIT_TREES.iter().any(|tree| path.starts_with(tree));
    if !is_rust(path) || !in_tree || !is_test_file(path) {
        return Vec::new();
    }
    let ids = code_identifiers(path, text);
    let raw: Vec<&str> = text.lines().collect();
    ids.windows(2)
        .filter(|pair| pair[0].1 == "const" && pair[1].1 == "WAIT" && pair[0].0 == pair[1].0)
        .map(|pair| {
            let line = pair[0].0;
            breach(path, line, LOCAL_WAIT, raw.get(line - 1).unwrap_or(&""))
        })
        .collect()
}

/// Every `TcpStream::connect(..)` of a file below `src/serve/tests/`.
pub fn bare_connect_breaches(path: &str, text: &str) -> Vec<Breach> {
    if !is_rust(path) || !path.starts_with(SERVE_TESTS) {
        return Vec::new();
    }
    let ids = code_identifiers(path, text);
    let raw: Vec<&str> = text.lines().collect();
    ids.windows(2)
        .filter(|pair| pair[0].1 == "TcpStream" && pair[1].1 == "connect" && pair[0].0 == pair[1].0)
        .map(|pair| {
            let line = pair[0].0;
            breach(path, line, BARE_CONNECT, raw.get(line - 1).unwrap_or(&""))
        })
        .collect()
}

#[test]
fn local_wait_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        (
            "src/gui/pages/pair/tests.rs",
            "const WAIT: Duration = Duration::from_secs(10);",
        ),
        (
            "src/coordinator/tests/jobs.rs",
            "const WAIT: Duration = Duration::from_secs(20);",
        ),
        (
            "src/serve/tests/a.rs",
            "pub const WAIT: Duration = Duration::from_secs(5);",
        ),
        (
            "src/stream_emit/tests/a.rs",
            "const WAIT: Duration = Duration::from_secs(5);",
        ),
        (
            "src/coordinator/batch/tests/manager.rs",
            "const WAIT: Duration = Duration::from_secs(10);",
        ),
        (
            "src/coordinator/lanes/chunk/a_tests.rs",
            "const WAIT: Duration = Duration::from_secs(10);",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "src/gui/pages/pair/tests.rs",
            "use crate::test_support::WAIT;\nfn f() { wait_for(WAIT, || true); }",
        ),
        (
            "src/coordinator/tests/a.rs",
            "use crate::test_support::WAIT;\nfn f() { wait_for(WAIT, || true); }",
        ),
        (
            "src/serve/tests/a.rs",
            "const STALL_WAIT: Duration = Duration::from_secs(5);",
        ),
        (
            "src/serve/tests/a.rs",
            "// const WAIT: Duration = Duration::from_secs(5);",
        ),
        (
            "src/serve/tests/a.rs",
            "const S: &str = \"const WAIT: Duration\";",
        ),
        (
            "src/test_support/mod.rs",
            "pub const WAIT: Duration = Duration::from_secs(60);",
        ),
        (
            "src/jobs/store/lifecycle_tests.rs",
            "const WAIT: Duration = Duration::from_millis(5);",
        ),
        (
            "src/coordinator/relay.rs",
            "pub(super) const WORKER_WAIT: Duration = Duration::from_secs(5);",
        ),
    ];
    assert_samples("local wait rule", local_wait_breaches, positives, negatives);
}

#[test]
fn bare_connect_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        (
            "src/serve/tests/a.rs",
            "fn f() { let c = TcpStream::connect(addr).unwrap(); }",
        ),
        (
            "src/serve/tests/a.rs",
            "fn f() { std::net::TcpStream::connect(addr).unwrap(); }",
        ),
        (
            "src/serve/tests/sub/a.rs",
            "assert!(TcpStream::connect(free).is_err());",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "src/serve/tests/a.rs",
            "fn f() { connect_client(addr); TcpStream::connect_timeout(&addr, PROBE); }",
        ),
        (
            "src/serve/tests/a.rs",
            "socket.connect(&addr.into()).unwrap();",
        ),
        ("src/serve/tests/a.rs", "// TcpStream::connect(addr)"),
        (
            "src/serve/tests/a.rs",
            "const S: &str = \"TcpStream::connect(\";",
        ),
        (
            "src/test_support/server.rs",
            "let c = TcpStream::connect(addr).expect(\"x\");",
        ),
        ("src/serve/connection/mod.rs", "TcpStream::connect(addr)"),
    ];
    assert_samples(
        "bare connect rule",
        bare_connect_breaches,
        positives,
        negatives,
    );
}

#[test]
fn bare_connect_rule_reports_the_line_of_the_call() {
    let found = bare_connect_breaches(
        "src/serve/tests/a.rs",
        "fn f() {\n    let _ = 1;\n    let c = TcpStream::connect(addr);\n}\n",
    );
    assert_eq!(found.iter().map(|b| b.line).collect::<Vec<_>>(), [3]);
    assert!(found.iter().all(|b| b.rule == BARE_CONNECT));
}

/// The breaches of one rule over the whole walked tree.
fn tree_breaches(rule: fn(&str, &str) -> Vec<Breach>) -> Vec<Breach> {
    let mut breaches = Vec::new();
    for file in &walked() {
        if let Some(text) = file.text() {
            breaches.extend(rule(&file.path, text));
        }
    }
    breaches
}

/// The rule is live on the real tree: the shared bound and the helper it points to exist where
/// the rules say, and no test file of the trees keeps a copy of the bound.
#[test]
fn the_shared_wait_exists_and_no_test_declares_its_own() {
    let files = walked();
    let text_of = |path: &str| {
        files
            .iter()
            .find(|file| file.path == path)
            .and_then(|file| file.text())
            .unwrap_or_else(|| panic!("{path} is walked"))
    };
    assert!(text_of("src/test_support/mod.rs").contains("pub const WAIT:"));
    let breaches = tree_breaches(local_wait_breaches);
    assert!(breaches.is_empty(), "{breaches:#?}");
}

/// Every client socket of the serve tests is opened by `connect_client`, which sets the read and
/// write timeouts. Fails on any new bare `TcpStream::connect(..)`.
#[test]
fn serve_tests_connect_through_connect_client() {
    let files = walked();
    let helper = files
        .iter()
        .find(|file| file.path == "src/test_support/server.rs")
        .and_then(|file| file.text())
        .expect("the server fixture is walked");
    assert!(helper.contains("pub fn connect_client("));
    let breaches = tree_breaches(bare_connect_breaches);
    assert!(breaches.is_empty(), "{breaches:#?}");
}
