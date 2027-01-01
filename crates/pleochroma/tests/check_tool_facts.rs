//! `scripts/check_tool.py`, run on made listing and run logs: which ignored tests the long round
//! picks and for which test binary, and what the sign-off check accepts. Long-test selection
//! previews the command, and sign-off also wraps a small receipt-producing process. Needs Python 3.

mod check_tool_facts {
    mod signoff;
}

use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn script(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../scripts")
        .join(name)
}

/// A repository root below the temporary folder, removed when dropped.
struct Root(PathBuf);

impl Root {
    fn new(name: &str) -> Self {
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock after epoch")
            .as_nanos();
        let root = std::env::temp_dir().join(format!(
            "pleochroma-check-tool-{name}-{}-{nonce}",
            std::process::id()
        ));
        fs::create_dir_all(root.join("out")).expect("a fixture folder");
        Self(root)
    }

    fn write(&self, path: &str, text: &str) -> PathBuf {
        let full = self.0.join(path);
        fs::create_dir_all(full.parent().expect("a parent")).expect("a fixture folder");
        fs::write(&full, text).expect("a fixture file");
        full
    }

    fn lines(&self, path: &str) -> Vec<String> {
        fs::read_to_string(self.0.join(path))
            .unwrap_or_else(|error| panic!("{path}: {error}"))
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// The marker line the runner prints for the binary `exe` of the package folder `package`.
    fn marker(&self, package: &str, exe: &str) -> String {
        format!(
            "== check-target {}\t{}",
            self.0.join(package).display(),
            self.0.join(exe).display()
        )
    }

    fn tool(&self, args: &[&str]) -> Command {
        let python = if cfg!(windows) { "python" } else { "python3" };
        let mut command = Command::new(python);
        command
            .arg(script("check_tool.py"))
            .args(args)
            .current_dir(&self.0);
        command
    }

    fn run(&self, args: &[&str]) -> Output {
        self.tool(args).output().expect("python can be started")
    }

    /// What the runner would start for the binary `exe`: the line after `exec `, or nothing.
    fn would_run(&self, exe: &str) -> Option<String> {
        let exe = self.0.join(exe);
        let exe = exe.to_str().expect("a UTF-8 path");
        let output = self
            .tool(&["runner", "out/plan.json", exe, "--ignored"])
            .env("CARGO_MANIFEST_DIR", self.0.join("a"))
            .env("CHECK_RUNNER_PRINT", "1")
            .output()
            .expect("python can be started");
        assert!(output.status.success(), "{output:?}");
        String::from_utf8_lossy(&output.stdout)
            .lines()
            .find_map(|line| line.strip_prefix("exec ").map(str::to_owned))
    }
}

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const PROBE_AND_CHECKS: &str = r#"
mod tools {
    #[test]
    #[ignore = "manual probe"]
    fn sample() {}
}
mod checks {
    #[test]
    #[ignore = "over 60 s"]
    fn sample() {}
}
mod control {
    #[test]
    #[cfg_attr(not(miri), ignore = "over 60 s")]
    fn slow() {}
}
"#;

/// The same paths in a second target, where `tools::sample` is a check.
const SECOND_TARGET: &str = r#"
mod tools {
    #[test]
    #[ignore = "over 60 s"]
    fn sample() {}
}
mod checks {
    #[test]
    #[ignore = "over 60 s"]
    fn sample() {}
}
"#;

fn assert_success(output: &Output) {
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

/// The summary of a round names each reported skip once and nothing else.
#[test]
fn the_skips_of_a_run_are_listed_once() {
    let root = Root::new("skips");
    root.write(
        "run.log",
        "skipped: A needs the design library\n\
         skipped: A needs the design library\n\
         test x::y ... skipped: B: no pwsh\n\
         test z - should panic ... skipped: C\n\
         test result: ok. 3 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out\n\
         warning: 2 designs skipped: no usable file\n\
         skipped:\n\
         ok\n",
    );
    let output = root.run(&["skips", "run.log"]);
    assert_success(&output);
    let listed: Vec<String> = String::from_utf8_lossy(&output.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    assert_eq!(listed, ["A needs the design library", "B: no pwsh", "C"]);

    root.write("empty.log", "");
    let output = root.run(&["skips", "empty.log"]);
    assert_success(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");

    let output = root.run(&["skips"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let usage = String::from_utf8_lossy(&output.stderr);
    assert!(usage.contains("skips RUN_LOG"), "{usage}");
}

/// A tool takes only itself out of the long round, not a check of the same
/// name, in its own target or another; each binary gets its own exact names. Fails when tests
/// are told apart by function name or by path alone.
#[test]
fn a_tool_is_told_apart_from_a_check_of_the_same_name() {
    let root = Root::new("select");
    root.write("a/src/lib.rs", PROBE_AND_CHECKS);
    root.write("a/tests/two.rs", SECOND_TARGET);
    let lib = [
        "     Running unittests src/lib.rs (target/debug/deps/a-1)".to_owned(),
        root.marker("a", "exe/lib"),
        "tools::sample: test".to_owned(),
        "checks::sample: test".to_owned(),
        "control::slow: test".to_owned(),
    ]
    .join("\n");
    root.write("lib.log", &lib);
    assert_success(&root.run(&["select", "lib.log", "out"]));
    assert_eq!(root.lines("out/left-out.txt"), ["tools::sample"]);
    assert_eq!(
        root.lines("out/selected.txt"),
        ["checks::sample", "control::slow"]
    );
    assert_success(&root.run(&["select", "lib.log", "out", "--only", "checks::sample"]));
    assert_eq!(root.lines("out/selected.txt"), ["checks::sample"]);
    let started = root.would_run("exe/lib").expect("the lib binary runs");
    assert!(
        started.ends_with(r#""--ignored", "--exact", "checks::sample"]"#),
        "{started}"
    );

    let both = format!(
        "{lib}\n     Running tests/two.rs (target/debug/deps/two-2)\n{}\ntools::sample: test\nchecks::sample: test\n",
        root.marker("a", "exe/two")
    );
    root.write("both.log", &both);
    assert_success(&root.run(&["select", "both.log", "out"]));
    assert_eq!(
        root.lines("out/left-out.txt"),
        ["tools::sample [a:src/lib.rs]"]
    );
    assert_eq!(
        root.lines("out/selected.txt"),
        [
            "checks::sample [a:src/lib.rs]",
            "checks::sample [a:tests/two.rs]",
            "control::slow",
            "tools::sample [a:tests/two.rs]",
        ]
    );
    let started = root.would_run("exe/lib").expect("the lib binary runs");
    assert!(
        started.ends_with(r#""--exact", "checks::sample", "control::slow"]"#),
        "{started}"
    );
    let started = root.would_run("exe/two").expect("the second binary runs");
    assert!(
        started.ends_with(r#""--exact", "checks::sample", "tools::sample"]"#),
        "{started}"
    );
    assert_eq!(root.would_run("exe/unknown"), None);
    assert_stalled_run_leaves_the_plan(&root);
}

/// A stalled run of the lib binary: what finished or hung leaves the plan, the other target
/// stays.
fn assert_stalled_run_leaves_the_plan(root: &Root) {
    let stalled = format!(
        "     Running unittests src/lib.rs (target/debug/deps/a-1)\n{}\ntest checks::sample ... ok\ntest control::slow has been running for over 60 seconds\n",
        root.marker("a", "exe/lib")
    );
    root.write("stalled.log", &stalled);
    let output = root.run(&["remaining", "out", "stalled.log"]);
    assert_success(&output);
    assert_eq!(String::from_utf8_lossy(&output.stdout).trim(), "2");
    assert_eq!(
        root.lines("out/stalled.txt"),
        ["control::slow [a:src/lib.rs]"]
    );
    assert_eq!(root.would_run("exe/lib"), None);
}

/// A test made by a macro whose body holds a tool's reason cannot be told;
/// it is reported, not run and not dropped silently.
#[test]
fn a_test_that_cannot_be_told_is_reported() {
    let root = Root::new("ambiguous");
    root.write(
        "a/src/lib.rs",
        "macro_rules! made {\n    ($name:ident) => {\n        #[test]\n        #[ignore = \"manual probe\"]\n        fn $name() {}\n    };\n}\nmade!(made_one);\n",
    );
    let log = format!(
        "     Running unittests src/lib.rs (target/debug/deps/a-1)\n{}\nmade_one: test\n",
        root.marker("a", "exe/lib")
    );
    root.write("list.log", &log);
    let output = root.run(&["select", "list.log", "out"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(root.lines("out/ambiguous.txt"), ["made_one"]);
    assert_eq!(root.lines("out/selected.txt"), [] as [String; 0]);
    assert_eq!(root.lines("out/left-out.txt"), [] as [String; 0]);
}

/// A tree with a module file below an inline module, spaced attributes and every way a test can
/// lack a readable reason.
const NESTED_LIB: &str = r#"
mod outer {
    #[path = "probe.rs"]
    mod tools;
}
mod deep;
mod checks {
    #[test]
    #[ignore = "over 60 s"]
    fn sample() {}
}
mod spaced {
    #[test]
    # [ ignore = "manual probe"]
    fn sample() {}
}
mod gone {
    # [path = "missing.rs"]
    mod lost;
}
#[cfg_attr(unix, path = "another.rs")]
mod uncertain;
mod unread {
    #[test]
    #[ignore]
    fn bare() {}
    #[test]
    #[ignore = concat!("over ", "60 s")]
    fn built() {}
}
macro_rules! probes {
    ($($name:ident => $body:expr;)*) => {
        $(
            #[test]
            #[ignore = "stall reproduction"]
            fn $name() {
                $body;
            }
        )*
    };
}
macro_rules! matrix {
    ($($name:ident => $value:expr),+) => {
        $(
            #[test]
            #[ignore = "over 60 s"]
            fn $name() {
                let _ = $value;
            }
        )+
    };
}
probes! {
    m00 => ();
    m01 => match 1 { 1 => (), _ => () };
}
matrix!(raw_a => 1, raw_b => 2);
macro_rules! unplaced {
    ($name:ident) => {
        #[test]
        #[ignore = "over 60 s"]
        fn $name() {}
    };
}
unplaced!(unplaced_check);
"#;

/// A module file below an inline module is found where the compiler looks, a tool's reason is
/// read through spaced attributes and macro rows, and what cannot be told is reported and not
/// run. Fails when a `path` inside an inline module is ignored (the probe becomes a check), when
/// `# [ignore = ..]` loses its reason, or when a test without source counts as a check.
#[test]
fn a_nested_tree_is_mapped_to_each_tests_module_and_reason() {
    let root = Root::new("nested");
    root.write("a/src/lib.rs", NESTED_LIB);
    let probe = "#[test]\n#[ignore = \"manual probe\"]\nfn sample() {}\n";
    root.write("a/src/outer/probe.rs", probe);
    root.write("a/src/deep.rs", "mod inner {\n    #[path = \"p.rs\"]\n    mod tool;\n}\n");
    root.write("a/src/deep/inner/p.rs", probe);
    root.write(
        "a/src/uncertain.rs",
        "#[test]\n#[ignore = \"over 60 s\"]\nfn sample() {}\n",
    );
    let mut log = vec![
        "     Running unittests src/lib.rs (target/debug/deps/a-1)".to_owned(),
        root.marker("a", "exe/lib"),
    ];
    log.extend(
        [
            "outer::tools::sample",
            "deep::inner::tool::sample",
            "checks::sample",
            "spaced::sample",
            "gone::lost::sample",
            "uncertain::sample",
            "unread::bare",
            "unread::built",
            "unplaced_check",
            "m00",
            "m01",
            "raw_a",
            "raw_b",
        ]
        .map(|name| format!("{name}: test")),
    );
    root.write("list.log", &log.join("\n"));
    let output = root.run(&["select", "list.log", "out"]);
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    assert_eq!(
        root.lines("out/left-out.txt"),
        [
            "deep::inner::tool::sample",
            "m00",
            "m01",
            "outer::tools::sample",
            "spaced::sample",
        ]
    );
    assert_eq!(
        root.lines("out/selected.txt"),
        ["checks::sample", "raw_a", "raw_b"]
    );
    assert_eq!(
        root.lines("out/ambiguous.txt"),
        [
            "gone::lost::sample",
            "uncertain::sample",
            "unplaced_check",
            "unread::bare",
            "unread::built",
        ]
    );
    let started = root.would_run("exe/lib").expect("the lib binary runs");
    assert!(
        started.ends_with(r#""--exact", "checks::sample", "raw_a", "raw_b"]"#),
        "{started}"
    );
}

