//! The rules test of `pleochroma`, on `pleochroma-rules`.
//!
//! Scanned: `src`, `tests`, `benches`, `examples`, `build.rs` and `build/`, `docs`, the README
//! and the manifest, with every rule of the rules crate: lint attributes, file length (also
//! for the WGSL shaders, which also hold each function to 100 code lines), the spelling "color", the doc wording (`.md` files), encoding, the
//! `[lints] workspace = true` table of the manifest, and `.rs` files that no module
//! declaration reaches. The files under `data/`, `tests/data` and the JSON, CSV and TSV files
//! of `docs` are checked for encoding only.
//!
//! The one allow list is `rules/allow_lints.rs`: exact texts, one entry per breach, each with
//! a reason. The hard rules forbid lint attributes and long files; the only entry is the
//! owner-approved Android attribute. An entry that matches no breach fails the test.

mod allow_lints;
mod allow_wording;
mod comments;
mod arithmetic_rules;
mod fused_inventory;
mod production_part;
mod scan_tests;
mod thread_starts;
mod zeroed_uniform;

use std::path::Path;

use pleochroma_rules::{
    Allow, Breach, ENCODING, FILE_LENGTH, FORBIDDEN_SPELLING, FORBIDDEN_WORDS, FUNCTION_LENGTH,
    LINT_ATTRIBUTE, LINTS_TABLE, Rules, SPELLING, Scan, WORDING, assert_breaches_allowed,
    assert_breaches_allowed_in_files, check_source, evaluate, module_doc,
};

fn crate_dir() -> &'static Path {
    Path::new(env!("CARGO_MANIFEST_DIR"))
}

/// The scan of the sources and docs: the standard roots plus the build helpers and the docs,
/// file length also for the WGSL shaders.
fn source_scan() -> Scan {
    source_scan_of(crate_dir())
}

/// [`source_scan`] of the crate folder `base`.
fn source_scan_of(base: &Path) -> Scan {
    Scan::standard(base)
        .dir("build")
        .module_root("build/lib.rs")
        .dir("docs")
        .length_extensions(&["rs", "slint", "wgsl"])
}

/// The scan of the data files: encoding only.
fn data_scan() -> Scan {
    data_scan_of(crate_dir())
}

/// [`data_scan`] of the crate folder `base`.
fn data_scan_of(base: &Path) -> Scan {
    Scan::new(base)
        .dir("data")
        .dir("tests/data")
        .dir("docs")
        .with_extensions(&["csv", "json", "tsv", "txt"])
}

/// The encoding breaches of the data files below `base`.
fn data_encoding_breaches(base: &Path) -> Vec<Breach> {
    data_scan_of(base)
        .check()
        .expect("the data files can be read")
        .into_iter()
        .filter(|breach| breach.rule == ENCODING)
        .collect()
}

#[test]
fn the_crate_sources_follow_the_hard_rules_except_the_listed_places() {
    let breaches = source_scan()
        .check()
        .expect("the crate sources can be read");
    assert_breaches_allowed_in_files(&breaches, allow_lints::ALLOW, allow_wording::FILES);
}

// No source file of the crate (src, tests, benches, examples, build) carries a
// `#[path]` attribute; the module tree follows the folder tree.
pleochroma_rules::path_attribute_test!(
    no_module_of_the_crate_is_declared_with_a_path_attribute,
    "build"
);

#[test]
fn the_data_files_are_well_encoded() {
    assert_breaches_allowed(&data_encoding_breaches(crate_dir()), &[]);
}

/// The wasm32 `wgpu` dependency enables `fragile-send-sync-non-atomic-wasm`, so the async
/// GPU entry points return `Send` futures, and `frame/async_impl.rs` holds no
/// `future_not_send` attribute (its file left the allow list of lint attributes).
#[test]
fn the_wasm32_wgpu_line_names_the_send_feature_and_async_impl_has_no_future_not_send() {
    let manifest = std::fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    let wasm_table = manifest
        .split("[target.'cfg(target_arch = \"wasm32\")'.dependencies]")
        .nth(1)
        .expect("the wasm32 dependency table exists");
    let table = wasm_table
        .split("\n[")
        .next()
        .expect("the table has a body");
    let wgpu_line = table
        .lines()
        .find(|line| line.starts_with("wgpu ="))
        .expect("the wasm32 table names wgpu");
    assert!(
        wgpu_line.contains("\"fragile-send-sync-non-atomic-wasm\""),
        "the wasm32 wgpu line lacks the Send feature: {wgpu_line}"
    );
    let async_impl =
        std::fs::read_to_string(crate_dir().join("src/renderer/gpu/frame/async_impl.rs"))
            .expect("async_impl.rs");
    assert!(
        !async_impl.contains("future_not_send"),
        "async_impl.rs must not silence clippy::future_not_send"
    );
    assert!(
        !allow_lints::ALLOW
            .iter()
            .any(|entry| entry.path == "src/renderer/gpu/frame/async_impl.rs"),
        "async_impl.rs left the lint-attribute allow list"
    );
}

/// The fragile Send feature needs wgpu's `std`: without it wgpu-sync's mutex is a `Cell<bool>`
/// and wgpu's own Send + Sync assertions fail to compile on wasm32. An error-scope guard is never
/// Send, so the async frame consumes both guards before its first await, and the native-only
/// imports of `prepared.rs` are gated like their user.
#[test]
fn every_fragile_wgpu_line_has_std_and_the_scope_guards_never_cross_an_await() {
    let manifest = std::fs::read_to_string(crate_dir().join("Cargo.toml")).expect("the manifest");
    let fragile: Vec<&str> = manifest
        .lines()
        .filter(|line| {
            line.starts_with("wgpu =") && line.contains("\"fragile-send-sync-non-atomic-wasm\"")
        })
        .collect();
    assert_ne!(
        fragile,
        Vec::<&str>::new(),
        "Cargo.toml has a fragile wgpu line"
    );
    for line in fragile {
        assert!(line.contains("\"std\""), "Cargo.toml: {line} lacks \"std\"");
    }
    let async_impl =
        std::fs::read_to_string(crate_dir().join("src/renderer/gpu/frame/async_impl.rs"))
            .expect("async_impl.rs");
    assert!(
        !async_impl.contains(".pop().await"),
        "an error-scope guard must be consumed before the await"
    );
    let prepared = std::fs::read_to_string(crate_dir().join("src/renderer/gpu/frame/prepared.rs"))
        .expect("prepared.rs");
    let (statements, ungated) = turn_use_statements(&prepared);
    assert_ne!(
        statements, 0,
        "prepared.rs imports TurnRequest or TurnSetup"
    );
    assert_eq!(
        ungated,
        Vec::<usize>::new(),
        "the native-only imports of prepared.rs are gated (first lines of the ungated statements)"
    );
}

/// The `use` statements of `text` that name `TurnRequest` or `TurnSetup`, wherever the statement
/// breaks its lines: how many there are, and the one-based first lines of those whose previous
/// line is not the wasm32 gate.
fn turn_use_statements(text: &str) -> (usize, Vec<usize>) {
    const GATE: &str = "#[cfg(not(target_arch = \"wasm32\"))]";
    let lines: Vec<&str> = text.lines().collect();
    let (mut statements, mut ungated) = (0, Vec::new());
    let mut index = 0;
    while index < lines.len() {
        let start = index;
        let first = lines[start].trim_start();
        if !(first.starts_with("use ") || first.starts_with("pub use ")) {
            index += 1;
            continue;
        }
        let mut statement = String::new();
        while index < lines.len() {
            statement.push_str(lines[index]);
            index += 1;
            if lines[index - 1].contains(';') {
                break;
            }
        }
        if statement.contains("TurnRequest") || statement.contains("TurnSetup") {
            statements += 1;
            if start == 0 || lines[start - 1].trim() != GATE {
                ungated.push(start + 1);
            }
        }
    }
    (statements, ungated)
}

/// The statement helper reads a gated multi-line `use`, a gated one-line `use` and an ungated
/// one, and ignores a `use` that names neither type.
#[test]
fn the_turn_use_statement_helper_tells_gated_from_ungated() {
    let gated = "#[cfg(not(target_arch = \"wasm32\"))]\nuse super::{\n    TurnRequest, TurnSetup,\n    dispatch::X,\n};\n";
    assert_eq!(turn_use_statements(gated), (1, Vec::new()));
    let one_line = "#[cfg(not(target_arch = \"wasm32\"))]\nuse super::{TurnRequest, TurnSetup};\n";
    assert_eq!(turn_use_statements(one_line), (1, Vec::new()));
    let ungated = "use super::Other;\nuse super::{\n    TurnSetup,\n    X,\n};\n";
    assert_eq!(turn_use_statements(ungated), (1, vec![2]));
    assert_eq!(turn_use_statements("use super::Other;\n"), (0, Vec::new()));
}

/// The wasm32 `futures-channel` dependency is used only by the GPU code, so it is optional and the
/// `gpu` feature turns it on; a plain wasm32 build would otherwise carry an unused dependency.
#[test]
fn the_wasm32_futures_channel_comes_with_the_gpu_feature() {
    let manifest = std::fs::read_to_string(crate_dir().join("Cargo.toml")).expect("Cargo.toml");
    let channel_line = manifest
        .lines()
        .find(|line| line.starts_with("futures-channel ="))
        .expect("the manifest names futures-channel");
    assert!(
        channel_line.contains("optional = true"),
        "futures-channel must be optional: {channel_line}"
    );
    let gpu_line = manifest
        .lines()
        .find(|line| line.starts_with("gpu = ["))
        .expect("the manifest has a gpu feature");
    assert!(
        gpu_line.contains("\"dep:futures-channel\""),
        "the gpu feature must turn on futures-channel: {gpu_line}"
    );
}

#[test]
fn the_scans_read_the_whole_crate() {
    let files = source_scan().walk().expect("the crate sources can be read");
    let count_of = |ext: &str| files.iter().filter(|file| file.path.ends_with(ext)).count();
    assert!(
        count_of(".rs") > 700,
        "the scan read {} .rs files",
        count_of(".rs")
    );
    assert!(
        count_of(".wgsl") > 80,
        "the scan read {} shaders",
        count_of(".wgsl")
    );
    assert!(
        count_of(".md") >= 3,
        "the scan read {} .md files",
        count_of(".md")
    );
    // One named file of every scan root, so a root taken out of the scan fails here.
    for named in [
        "src/lib.rs",
        "tests/rules/main.rs",
        "examples/ew_kernel_probe.rs",
        "benches/tracer_cpu.rs",
        "build/source_files.rs",
    ] {
        assert!(
            files.iter().any(|file| file.path == named),
            "the source scan misses {named}"
        );
    }
    let data = data_scan().walk().expect("the data files can be read");
    assert!(
        data.iter()
            .any(|file| file.path == "data/chromophores.toml"),
        "the data scan misses data/chromophores.toml"
    );
}

/// Every rule used here finds a breach in a sample made for it, so a rule whose pattern matches
/// nothing cannot pass unnoticed.
#[test]
fn every_rule_matches_its_sample() {
    let lint = format!("#[{}(dead_code)]\nfn f() {{}}\n", "expect");
    let long = "fn f() {}\n".repeat(801);
    let spelling = format!("// a {FORBIDDEN_SPELLING} word\n");
    let word = FORBIDDEN_WORDS
        .iter()
        .find(|word| **word == allow_wording::STATUS_WORD)
        .expect("the word list names the status word");
    let wording = format!("a {word} here\n");
    let mixed = "a\r\nb\n";
    let shader = format!("fn f() {{\n{}}}\n", "    x = 1.0;\n".repeat(99));
    let cases: [(&str, &[u8], &str); 10] = [
        ("x.wgsl", shader.as_bytes(), FUNCTION_LENGTH),
        ("x.rs", lint.as_bytes(), LINT_ATTRIBUTE),
        ("x.rs", b"#[cfg(not(clippy))]\nfn f() {}\n", LINT_ATTRIBUTE),
        ("Cargo.toml", b"[package]\nname = \"x\"\n", LINTS_TABLE),
        ("x.rs", long.as_bytes(), FILE_LENGTH),
        ("x.rs", spelling.as_bytes(), SPELLING),
        ("x.md", wording.as_bytes(), WORDING),
        ("x.rs", mixed.as_bytes(), ENCODING),
        ("x.rs", b"\xFF\xFE", ENCODING),
        ("x.rs", b"a\rb", ENCODING),
    ];
    for (path, bytes, rule) in cases {
        let breaches = check_source(path, bytes, &Rules::DEFAULT);
        assert!(
            breaches.iter().any(|breach| breach.rule == rule),
            "rule {rule} found nothing in its sample {path}: {breaches:?}"
        );
    }
    let bare_cr = check_source("x.rs", b"a\rb", &Rules::DEFAULT);
    assert!(
        bare_cr
            .iter()
            .any(|b| b.rule == ENCODING && b.text.starts_with("lone carriage return")),
        "{bare_cr:?}"
    );
}

/// The manifest is held to the workspace lints; without the table the scan sees a breach.
#[test]
fn the_manifest_is_held_to_the_workspace_lints() {
    let manifest = std::fs::read_to_string(crate_dir().join("Cargo.toml")).expect("the manifest");
    let table = |text: &str| {
        check_source("Cargo.toml", text.as_bytes(), &Rules::DEFAULT)
            .into_iter()
            .filter(|breach| breach.rule == LINTS_TABLE)
            .count()
    };
    assert_eq!(table(&manifest), 0);
    let mut after_table = false;
    let mut dropped = false;
    let mut kept = Vec::new();
    for line in manifest.lines() {
        if line.trim() == "[lints]" {
            after_table = true;
        } else if after_table && !dropped && line.trim() == "workspace = true" {
            dropped = true;
            continue;
        }
        kept.push(line);
    }
    assert!(dropped, "the manifest has a [lints] workspace = true line");
    assert_eq!(table(&kept.join("\n")), 1);
}

/// A second `expect` in an allowed file is a breach, and the space form of `allow` is
/// reported with its own text.
#[test]
fn a_second_expect_in_an_allowed_file_is_a_breach() {
    let expect = "expect";
    let text = format!(
        "#[{expect}(dead_code)]\nfn a() {{}}\n#[{expect}(dead_code)]\nfn b() {{}}\n#[allow (dead_code)]\nfn c() {{}}\n"
    );
    let breaches: Vec<Breach> = check_source("src/lib.rs", text.as_bytes(), &Rules::DEFAULT)
        .into_iter()
        .filter(|breach| breach.rule == LINT_ATTRIBUTE)
        .collect();
    assert_eq!(breaches.len(), 3, "{breaches:?}");
    assert_eq!(breaches[2].text, "#[allow (dead_code)]");
    let one = [Allow {
        path: "src/lib.rs",
        rule: LINT_ATTRIBUTE,
        text: "#[expect(dead_code)]",
        reason: "sample",
    }];
    assert_eq!(evaluate(&breaches, &one).len(), 2);
    assert_eq!(allow_lints::ALLOW.len(), 1);
    let real = allow_lints::ALLOW[0].text;
    assert!(real.starts_with("#![cfg_attr("), "{real}");
    assert!(real.contains("target_os = \"android\""), "{real}");
}

/// The docs of the rules files describe the lists they hold.
#[test]
fn the_rules_files_describe_the_lists_they_hold() {
    let read = |name: &str| {
        std::fs::read_to_string(crate_dir().join(name))
            .unwrap_or_else(|error| panic!("{name}: {error}"))
    };
    let wording = read("tests/rules/allow_wording.rs");
    let doc = module_doc(&wording).expect("allow_wording.rs has a module doc");
    assert!(doc.contains("no per-line entries"), "{doc}");
    assert!(!allow_wording::FILES.is_empty());
    assert!(!wording.contains("pub const SPELLING_WORDS"));
    assert!(!wording.contains("pub const WORDING_WORDS"));
    let lints = read("tests/rules/allow_lints.rs");
    let doc = module_doc(&lints).expect("allow_lints.rs has a module doc");
    assert!(doc.contains("exactly one breach"), "{doc}");
    assert!(doc.contains("Android"), "{doc}");
    assert_eq!(allow_lints::ALLOW.len(), 1);
    let rules = read("tests/rules/main.rs");
    let doc = module_doc(&rules).expect("rules.rs has a module doc");
    assert!(doc.contains("one entry per breach"), "{doc}");
    assert!(!rules.contains(concat!("const ", "REASON_")));
}

/// The comments of this crate's `Cargo.toml` name only public crates: no crate of the
/// training tool, and no "zero-dependency" claim.
#[test]
fn the_manifest_comments_name_only_public_crates() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()))
        .to_lowercase();
    let comments: Vec<&str> = text
        .lines()
        .filter_map(|line| line.trim().strip_prefix('#'))
        .collect();
    for word in [concat!("train", "er"), "zero-dependency"] {
        assert!(
            !comments.iter().any(|line| line.contains(word)),
            "a Cargo.toml comment names {word:?}"
        );
    }
}

/// The string literals of one line of Rust source (text between unescaped double quotes; a
/// character literal that holds a quote is skipped).
fn string_literals(line: &str) -> Vec<String> {
    let chars: Vec<char> = line.chars().collect();
    let mut found = Vec::new();
    let mut current: Option<String> = None;
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        if let Some(mut text) = current.take() {
            if c == '"' {
                found.push(text);
            } else {
                text.push(c);
                if c == '\\'
                    && let Some(next) = chars.get(i + 1)
                {
                    text.push(*next);
                    i += 1;
                }
                current = Some(text);
            }
        } else if c == '\'' && chars.get(i + 1) == Some(&'"') && chars.get(i + 2) == Some(&'\'') {
            i += 2;
        } else if c == '"' {
            current = Some(String::new());
        }
        i += 1;
    }
    found
}

/// Whether a string literal names a path of another crate or of an app: after its leading `../`
/// groups it starts with the apps folder or with the crates folder and a crate other than this
/// one, it climbs to a sibling crate (`/../pleochroma-...`), or it is the bare folder name of
/// the apps or the crates (the argument of a directory walk over the workspace).
fn names_another_crates_file(literal: &str) -> bool {
    let mut rest = literal;
    while let Some(stripped) = rest.strip_prefix("../") {
        rest = stripped;
    }
    let apps = concat!("app", "s/");
    let crates = concat!("crate", "s/");
    let sibling = concat!("/../", "pleochroma-");
    let own = concat!("crate", "s/pleochroma/");
    let climbs_to_sibling = rest != literal && rest.starts_with("pleochroma-");
    literal == concat!("app", "s")
        || literal == concat!("crate", "s")
        || rest.starts_with(apps)
        || (rest.starts_with(crates) && rest != own.trim_end_matches('/') && !rest.starts_with(own))
        || literal.contains(sibling)
        || climbs_to_sibling
}

fn scan_test_boundary(root: &Path) -> (usize, Vec<String>) {
    let files = Scan::new(root)
        .dir("tests")
        .dir("benches")
        .dir("examples")
        .with_extensions(&["rs"])
        .walk()
        .expect("crate-owned test sources can be listed");
    let mut breaches = Vec::new();
    for file in &files {
        let text = file.text().expect("a crate-owned test source is UTF-8");
        for (number, line) in text.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            for literal in string_literals(line) {
                if names_another_crates_file(&literal) {
                    breaches.push(format!("{}:{}: {literal:?}", file.path, number + 1));
                }
            }
        }
    }
    (files.len(), breaches)
}

#[test]
fn the_crate_boundary_scan_accepts_own_tree_and_rejects_foreign_paths() {
    struct Fixture(std::path::PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .expect("clock after epoch")
        .as_nanos();
    let dir = Fixture(std::env::temp_dir().join(format!(
        "pleochroma-boundary-{}-{nonce}",
        std::process::id()
    )));
    for root in ["tests", "benches", "examples"] {
        std::fs::create_dir_all(dir.0.join(root)).unwrap();
    }
    let file = dir.0.join("tests/probe.rs");
    std::fs::write(
        &file,
        "const DATA: &str = include_str!(\"fixtures/example.txt\");\n",
    )
    .unwrap();
    let (scanned, breaches) = scan_test_boundary(&dir.0);
    assert_eq!(scanned, 1);
    assert!(breaches.is_empty(), "{breaches:?}");

    let foreign = concat!("../", "../", "app", "s/other/src/main.rs");
    std::fs::write(&file, format!("fn probe() {{ read({foreign:?}); }}\n")).unwrap();
    let (scanned, breaches) = scan_test_boundary(&dir.0);
    assert_eq!(scanned, 1);
    assert_eq!(breaches, [format!("tests/probe.rs:1: {foreign:?}")]);
}

/// A test, bench or example of this crate names no file of another crate or of an
/// app. A fact about another crate's file is pinned by that crate's own tests; the half that
/// needs this crate's data gets it through the public API. A source scan is the right tool: the
/// fact shows only in the test sources.
#[test]
fn the_tests_of_this_crate_read_no_file_of_another_crate() {
    let sample_flagged = [
        concat!("app", "s/pleochroma-web-gpu/src/entry/ray.rs"),
        concat!("../../app", "s/pleochroma-web-gpu/Cargo.toml"),
        concat!("crate", "s/pleochroma-net/src/messages/mod.rs"),
        concat!("crate", "s/pleochroma-a", "i/src/gpu_optics/mod.rs"),
        concat!("{}/../", "pleochroma-cut-core/src/x.asc"),
        concat!("../", "pleochroma-vault/src/lib.rs"),
        concat!("../../", "pleochroma-net/Cargo.toml"),
        concat!("app", "s"),
        concat!("crate", "s"),
    ];
    let sample_passed = [
        concat!("crate", "s/pleochroma/src/renderer/whitted/mod.rs"),
        "docs/chromophores/beryl_topaz_tourmaline_andalusite.md",
        "scripts/pgo-build.ps1",
        "../examples/meet_oracle_probe/db.rs",
        "pleochroma-net",
    ];
    for literal in sample_flagged {
        assert!(
            names_another_crates_file(literal),
            "{literal} is not flagged"
        );
    }
    for literal in sample_passed {
        assert!(!names_another_crates_file(literal), "{literal} is flagged");
    }
    assert_eq!(
        string_literals(r#"a("x/y", '"', "z\"w")"#),
        ["x/y", "z\\\"w"]
    );

    let (scanned, breaches) = scan_test_boundary(crate_dir());
    assert!(scanned > 30, "the scan read {scanned} files");
    assert!(
        breaches.is_empty(),
        "a test names a file of another crate or app: {breaches:#?}"
    );
}

/// The lines of `text` that carry a second copy of the GPU skip rule: a read of the variable
/// `PLEOCHROMA_REQUIRE_GPU` (or its constant, or the helper that reads it), a printed skip
/// note, or a call that reports a skip by itself. Comment lines do not count; a print statement is read up to its closing `);`.
fn second_skip_rule_lines(text: &str) -> Vec<usize> {
    const READS: [&str; 5] = [
        "env::var(\"PLEOCHROMA_REQUIRE_GPU\")",
        "env::var_os(\"PLEOCHROMA_REQUIRE_GPU\")",
        "REQUIRE_GPU_ENV",
        "gpu_required(",
        "report_skip(",
    ];
    const NOTES: [&str; 3] = ["skipping ", " is skipped", "skipped:"];
    let lines: Vec<&str> = text.lines().collect();
    let mut found = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        if line.trim_start().starts_with("//") {
            continue;
        }
        let mut hit = READS.iter().any(|read| line.contains(*read));
        if line.contains("println!(") {
            let statement: String = lines[index..]
                .iter()
                .scan(false, |ended, next| {
                    if *ended {
                        return None;
                    }
                    *ended = next.contains(");");
                    Some(*next)
                })
                .collect::<Vec<_>>()
                .join("\n");
            hit |= NOTES.iter().any(|note| statement.contains(*note));
        }
        if hit {
            found.push(index + 1);
        }
    }
    found
}

/// A GPU test skips through the helpers of `renderer::gpu::test_support`
/// only. No other file of `src/renderer` reads `PLEOCHROMA_REQUIRE_GPU` or prints its own skip
/// note, so the rule exists once and a skip cannot pass under `PLEOCHROMA_REQUIRE_GPU=1`.
#[test]
fn gpu_tests_skip_through_the_shared_helper_only() {
    let assert_flags = |text: &str, expected: &[usize]| {
        assert_eq!(second_skip_rule_lines(text), expected, "{text}");
    };
    assert_flags(
        "assert!(!std::env::var(\"PLEOCHROMA_REQUIRE_GPU\").is_ok_and(|v| v == \"1\"));\n",
        &[1],
    );
    assert_flags("println!(\"skipping x: no GPU adapter\");\n", &[1]);
    assert_flags("eprintln!(\n    \"skipping x: {error}\"\n);\n", &[1]);
    assert_flags("report_skip(\"x: no adapter\");\n", &[1]);
    assert_flags(
        "//! Skips without an adapter (PLEOCHROMA_REQUIRE_GPU=1 makes it a failure).\n",
        &[],
    );
    assert_flags(
        "let Some(ctx) = context_or_skip(\"x\") else { return; };\n",
        &[],
    );

    let helper = "src/renderer/gpu/test_support.rs";
    let files = Scan::new(crate_dir())
        .dir("src/renderer")
        .with_extensions(&["rs"])
        .walk()
        .expect("the renderer sources can be read");
    let mut second_copies = Vec::new();
    let mut users = 0;
    for file in &files {
        let text = file.text().expect("a renderer source is UTF-8");
        if [
            "or_skip(",
            "able_or_skip(",
            "context_or_skip(",
            "require_gpu(",
        ]
        .iter()
        .any(|call| text.contains(*call))
        {
            users += 1;
        }
        if file.path != helper {
            second_copies.extend(
                second_skip_rule_lines(text)
                    .into_iter()
                    .map(|line| format!("{}:{line}", file.path)),
            );
        }
    }
    assert!(
        second_copies.is_empty(),
        "a second copy of the GPU skip rule: {second_copies:?}"
    );
    assert!(
        users >= 20,
        "only {users} renderer files use the skip helpers"
    );
}

/// A transport uniform built from zero holds a zero sky axis until it is set, so each
/// such site sets its own `sky_axis` before anything else reads the binding. The two sites have
/// their byte checks beside them. Fails on a site without the assignment, on a comment in its
/// place and on a third, unfilled site.
#[test]
fn a_zeroed_transport_uniform_gets_its_sky_axis() {
    let files = Scan::new(crate_dir())
        .dir("src")
        .dir("benches")
        .dir("examples")
        .with_extensions(&["rs"])
        .walk()
        .expect("the sources can be read");
    let mut sites = Vec::new();
    for file in &files {
        let text = file.text().expect("a source is UTF-8");
        for filled in zeroed_uniform::zeroed_sites(&file.path, text) {
            sites.push((file.path.clone(), filled));
        }
    }
    sites.sort();
    assert_eq!(
        sites,
        [
            (
                "src/renderer/gpu/event_wavefront/accumulate/test_dispatch.rs".to_owned(),
                true
            ),
            (
                "src/renderer/gpu/event_wavefront/chunk/rounds.rs".to_owned(),
                true
            ),
        ]
    );
}

/// The scope of the Stone Shadow and the Tray Reflection is asked of
/// `LightingPreset::tray_options_apply` at both places of this crate that decide it. Fails if
/// one of them compares with the contrast view itself again.
#[test]
fn the_tray_scope_is_asked_in_one_place() {
    for file in [
        "src/render_setup/tray_mirror.rs",
        "src/optics/raytracer/environment/tray_shadow/build.rs",
    ] {
        let path = crate_dir().join(file);
        let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
        assert!(
            text.contains(concat!("tray_options", "_apply(")),
            "{file} does not ask the preset rule"
        );
        for comparison in ["==", "!="] {
            let own = format!("{comparison} {}", concat!("LightingPreset::", "Aset"));
            assert!(!text.contains(&own), "{file} compares itself: {own}");
        }
    }
}

/// No engine turns the lighting itself. A frame's host pairs the camera and the
/// lighting (`FrameScene::lit_for_viewer`); below `src/renderer` and `src/optics` only the
/// description and that method call `for_viewer`. Fails if a tracer turns what it is given.
#[test]
fn no_engine_turns_the_lighting() {
    let allowed = [
        "src/optics/raytracer/environment/source.rs",
        "src/renderer/frame_scene.rs",
    ];
    let mut named = 0;
    for (path, source) in production_part::production_source_files(crate_dir()) {
        if allowed.contains(&path.as_str()) {
            named += 1;
        } else if path.starts_with("src/renderer/") || path.starts_with("src/optics/") {
            assert!(
                !pleochroma_rules::production_part(&source).contains(concat!("for_", "viewer(")),
                "{path} turns the lighting"
            );
        }
    }
    assert_eq!(named, allowed.len(), "the walk misses one of {allowed:?}");
}
