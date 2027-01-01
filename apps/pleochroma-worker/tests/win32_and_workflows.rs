//! Rules of the worker's release tooling, over the source tree:
//!
//! - no Rust file of a desktop or web app package (library, binaries, build script, tests,
//!   examples, benches) declares Win32 functions by hand (a `link` attribute on a system-ABI
//!   `extern` block): the typed `windows-sys` bindings do (the Android app is not scanned);
//! - no workflow compiles with a bare `rustc` command: a program is a cargo package, so the
//!   workspace lints, clippy and `cargo test` cover it.

use std::path::{Path, PathBuf};

use pleochroma_rules::{Scan, Workflow, linked_system_blocks, read_workflow};
use pleochroma_worker::test_support::TempDir;

/// The app packages the declaration rule covers.
const PACKAGES: [&str; 8] = [
    "pleochroma-cli",
    "pleochroma-converter",
    "pleochroma-cut",
    "pleochroma-web",
    "pleochroma-web-compute",
    "pleochroma-web-gpu",
    "pleochroma-worker",
    "pleochroma-worker-console",
];

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The number of Rust files read below `base/apps/<package>`, and one `package: path:line:
/// declaration` per hand-written system block in them.
fn linked_declarations(base: &Path, packages: &[&str]) -> (usize, Vec<String>) {
    let (mut read, mut found) = (0, Vec::new());
    for package in packages {
        let files = Scan::new(base)
            .dir(&format!("apps/{package}"))
            .walk()
            .unwrap_or_else(|e| panic!("{package}: {e}"));
        for file in files {
            if Path::new(&file.path)
                .extension()
                .is_none_or(|ext| ext != "rs")
            {
                continue;
            }
            let text = file.text().expect("a UTF-8 source file");
            read += 1;
            for block in linked_system_blocks(text) {
                found.push(format!(
                    "{package}: {}:{}: {}",
                    file.path, block.line, block.declaration
                ));
            }
        }
    }
    (read, found)
}

/// The app packages hold no hand-written `link` block of system functions.
#[test]
fn no_windows_function_is_declared_by_hand_in_the_apps() {
    let (read, found) = linked_declarations(&workspace_root(), &PACKAGES);
    assert!(read > 100, "the walk found only {read} files");
    assert_eq!(
        found,
        [] as [String; 0],
        "system functions declared by hand"
    );
}

/// A temporary tree, removed when the test ends.
struct TempTree(TempDir);

impl TempTree {
    fn new(name: &str) -> Self {
        Self(TempDir::new(name))
    }

    fn write(&self, path: &str, text: &str) {
        let full = self.0.join(path);
        let folder = full.parent().expect("a file has a folder");
        std::fs::create_dir_all(folder).expect("the sample folder");
        std::fs::write(full, text).expect("the sample file");
    }
}

/// Fails when the rule misses a linked system block because of its
/// layout (indented, spaced, multi-line, stacked or inner attributes, `cfg_attr`) or its
/// target (library, binary, build script, test, example), or reports a control.
#[test]
fn a_linked_system_block_is_found_whatever_its_layout_and_target() {
    let tree = TempTree::new("linked-blocks");
    tree.write(
        "apps/sample/src/lib.rs",
        "#[link(name = \"kernel32\")]\nunsafe extern \"system\" {\n}\n\
         mod m {\n    # [ link ( name = \"user32\" ) ]\n    extern \"system\" {}\n}\n",
    );
    tree.write(
        "apps/sample/src/main.rs",
        "#[link(\n    name = \"advapi32\",\n    kind = \"dylib\"\n)]\n#[cfg(windows)]\n\
         // between the attributes and the block\nunsafe extern /* abi */ \"system\"\n{\n}\n",
    );
    tree.write(
        "apps/sample/build.rs",
        "#[cfg_attr(windows, link(name = \"shell32\"))] extern \"stdcall\" {}\n\
         extern \"system\" {\n    #![link(name = \"ole32\")]\n}\n",
    );
    tree.write(
        "apps/sample/examples/e.rs",
        "#[cfg(windows)]\n#[link(name = \"gdi32\")] unsafe extern \"system\" {}\n",
    );
    tree.write(
        "apps/sample/tests/controls.rs",
        "//! #[link(name = \"a\")] extern \"system\" {}\n\
         use windows_sys::Win32::System::Console::SetConsoleCtrlHandler;\n\
         // #[link(name = \"b\")] extern \"system\" {}\n\
         const S: &str = r#\"#[link(name = \"c\")] extern \"system\" {}\"#;\n\
         #[link(name = \"m\")]\nunsafe extern \"C\" {}\n\
         unsafe extern \"system\" {}\n\
         #[link_section = \".x\"]\npub extern \"system\" fn exported() {}\n",
    );
    let (read, found) = linked_declarations(tree.0.path(), &["sample"]);
    assert_eq!(read, 5);
    assert_eq!(
        found,
        [
            "sample: apps/sample/build.rs:1: \
             #[cfg_attr(windows, link(name = \"shell32\"))] extern \"stdcall\" {}",
            "sample: apps/sample/build.rs:2: extern \"system\" {",
            "sample: apps/sample/examples/e.rs:2: \
             #[link(name = \"gdi32\")] unsafe extern \"system\" {}",
            "sample: apps/sample/src/lib.rs:2: unsafe extern \"system\" {",
            "sample: apps/sample/src/lib.rs:6: extern \"system\" {}",
            "sample: apps/sample/src/main.rs:7: unsafe extern /* abi */ \"system\"",
        ]
    );
}

/// Every workflow of the repository with its text.
fn live_workflows() -> Vec<(String, String)> {
    let files = Scan::new(workspace_root().join(".github/workflows"))
        .with_extensions(&["yml", "yaml"])
        .dir(".")
        .walk()
        .expect("the workflows are readable");
    files
        .into_iter()
        .filter(|file| {
            Path::new(&file.path)
                .extension()
                .is_some_and(|ext| ext == "yml" || ext == "yaml")
        })
        .map(|file| {
            let text = file.text().expect("a UTF-8 workflow").to_owned();
            (file.path, text)
        })
        .collect()
}

/// The lines of the direct compilations.
fn compilation_lines(workflow: &Workflow) -> Vec<usize> {
    workflow
        .commands
        .iter()
        .filter(|command| command.compiles_directly)
        .map(|command| command.line)
        .collect()
}

/// No workflow compiles with a bare `rustc`; every `run` step is read.
#[test]
fn no_workflow_compiles_with_a_bare_rustc() {
    let workflows = live_workflows();
    assert!(!workflows.is_empty(), "the walk found no workflow");
    for (path, text) in &workflows {
        let workflow = read_workflow(text);
        assert_eq!(workflow.unreadable, [] as [usize; 0], "{path}");
        // A `run:` with something after it is a step; `defaults: run:` has nothing after it.
        let steps = text
            .lines()
            .map(|line| line.trim_start().trim_start_matches("- "))
            .filter(|line| line.starts_with("run: "))
            .count();
        assert_eq!(workflow.run_steps, steps, "{path}");
        assert_eq!(compilation_lines(&workflow), [] as [usize; 0], "{path}");
    }
}

/// The live half: the reader sees the release and test commands of
/// the workflows that build the worker, so the rule above did not pass on nothing.
#[test]
fn the_release_and_test_commands_of_the_live_workflows_are_read() {
    let workflows = live_workflows();
    let commands = |name: &str| -> Vec<String> {
        let (_, text) = workflows
            .iter()
            .find(|(path, _)| path == name)
            .unwrap_or_else(|| panic!("no workflow {name}"));
        read_workflow(text)
            .commands
            .into_iter()
            .map(|command| command.text)
            .collect()
    };
    let worker = commands("build-worker.yml");
    for wanted in [
        "rustc -vV",
        "cargo test -p pleochroma-worker --lib --features adaptive-sampling",
        "cargo test -p pleochroma-worker-console",
        "cargo build --release -p pleochroma-worker-console",
    ] {
        assert!(
            worker.iter().any(|read| read == wanted),
            "{wanted}: {worker:#?}"
        );
    }
    let twins = commands("windows-console-twins.yml");
    for wanted in [
        "cargo test -p pleochroma-worker-console",
        "cargo build --release -p pleochroma-worker-console",
    ] {
        assert!(
            twins.iter().any(|read| read == wanted),
            "{wanted}: {twins:#?}"
        );
    }
}

/// Fails when a direct compilation is missed (inline `run`, block
/// script, five continuation lines, call operator, quoted path, a query before it, a wrapper)
/// or a query, comment, quoted text or cargo command is reported.
#[test]
fn a_bare_compiler_call_is_reported_at_its_line() {
    let text = r#"
jobs:
  windows:
    runs-on: windows-latest
    steps:
      - run: rustc launcher.rs
      - name: continued
        run: |
          $out = 'x.exe'
          rustc +stable `
            --edition 2024 `
            -C opt-level=3 `
            -C strip=symbols `
            -o $out `
            tools/launcher.rs
      - run: |
          & "C:\Program Files\Rust\bin\rustc.exe" a.rs
          rustc --version; rustc b.rs
          cd tools\
          rustc c.rs
  linux:
    runs-on: ubuntu-latest
    steps:
      - run: "rustc -vV && rustc d.rs"
      - run: >
          rustc --edition 2024
          e.rs
      - run: |
          python3 - <<'PY'
          # it's data
          PY
          RUSTFLAGS=x sudo rustup run stable rustc f.rs
          bash -c 'rustc g.rs'
          echo "$(rustc $src)"
  controls:
    runs-on: ubuntu-latest
    defaults:
      run:
        shell: bash
    steps:
      - run: rustc --version
      - run: |
          # rustc h.rs
          rustc -vV | grep host
          rustc --print cfg > cfg.txt 2>&1
          echo "then rustc i.rs"
          command -v rustc
          cargo rustc --release -p x
          cargo build --release -p x && cargo test -p x
"#;
    let workflow = read_workflow(text);
    assert_eq!(workflow.unreadable, [] as [usize; 0]);
    assert_eq!(workflow.run_steps, 8);
    assert_eq!(
        compilation_lines(&workflow),
        [6, 10, 17, 18, 20, 24, 26, 32, 33, 34]
    );
    // A flow mapping is not read, and is reported rather than passed over.
    let flow = "jobs:\n  a:\n    steps:\n      - { run: rustc a.rs }\n";
    assert_eq!(read_workflow(flow).unreadable, [4]);
}
