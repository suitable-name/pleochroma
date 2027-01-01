//! The manifest and the build script say and do what the tree needs.
//!
//! Every entry of `[dependencies]` is named in the app's shipped code (an optional one anywhere in
//! `src`) and an optional one is switched on by a feature, every `[build-dependencies]` entry is
//! named in `build.rs`, every `[dev-dependencies]` entry in the tests, examples or sources, and a
//! dev-dependency that repeats a normal dependency adds something: a feature, or an optional
//! crate. A crate that the workspace pins is pinned there alone, the comments of the manifest name
//! what exists, and the build script watches only paths that exist.

use std::path::Path;

use pleochroma_cut_test_support::app_source::{
    app_root, production_sources, read, source, sources,
};
use pleochroma_rules::{SlintTree, SourceText, flat};

/// The comment- and string-free text of each of `files`.
fn codes_of(files: &[SourceText]) -> Vec<String> {
    files.iter().map(SourceText::code).collect()
}

/// Whether some feature of the manifest switches the optional dependency `name` on.
fn is_switched_on(manifest: &toml::Table, name: &str) -> bool {
    let exact = format!("dep:{name}");
    let feature_of = format!("{name}/");
    manifest
        .get("features")
        .and_then(toml::Value::as_table)
        .is_some_and(|features| {
            features
                .values()
                .filter_map(toml::Value::as_array)
                .flatten()
                .filter_map(toml::Value::as_str)
                .any(|entry| entry == exact || entry.starts_with(&feature_of))
        })
}

/// The features an entry of the manifest asks for.
fn asked_features(entry: &toml::Value) -> Vec<&str> {
    entry
        .get("features")
        .and_then(toml::Value::as_array)
        .map_or_else(Vec::new, |list| {
            list.iter().filter_map(toml::Value::as_str).collect()
        })
}

/// The features the dev entry asks for beyond the normal one.
fn added_features(normal: &toml::Value, dev: &toml::Value) -> Vec<String> {
    let already = asked_features(normal);
    asked_features(dev)
        .into_iter()
        .filter(|feature| !already.contains(feature))
        .map(str::to_owned)
        .collect()
}

fn is_optional(entry: &toml::Value) -> bool {
    entry.get("optional").and_then(toml::Value::as_bool) == Some(true)
}

/// True when masked Rust `source` names the crate `ident` as a path root (`ident::`), not as part
/// of a longer identifier or of a deeper path (`other::ident::`).
fn names_crate(source: &str, ident: &str) -> bool {
    let needle = format!("{ident}::");
    source.match_indices(&needle).any(|(at, _)| {
        let before = source[..at].chars().next_back();
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_' || c == ':')
    })
}

/// The dependency keys of one table of the manifest (empty when the table is missing).
fn keys(manifest: &toml::Table, table: &str) -> Vec<(String, toml::Value)> {
    manifest
        .get(table)
        .and_then(toml::Value::as_table)
        .map_or_else(Vec::new, |t| {
            t.iter().map(|(k, v)| (k.clone(), v.clone())).collect()
        })
}

/// A manifest, named relative to the app's folder.
fn manifest_of(path: &str) -> toml::Table {
    read(path)
        .parse::<toml::Table>()
        .unwrap_or_else(|error| panic!("{path}: {error}"))
}

fn manifest() -> toml::Table {
    manifest_of("Cargo.toml")
}

/// The dependencies of `table`, including the `[target.*.<table>]` ones.
fn all_keys(manifest: &toml::Table, table: &str) -> Vec<(String, toml::Value)> {
    let mut found = keys(manifest, table);
    if let Some(targets) = manifest.get("target").and_then(toml::Value::as_table) {
        for target in targets.values().filter_map(toml::Value::as_table) {
            found.extend(keys(target, table));
        }
    }
    found
}

/// Names of the entries of `deps` that no source in `texts` names.
fn unused(deps: &[(String, toml::Value)], texts: &[String]) -> Vec<String> {
    deps.iter()
        .map(|(name, _)| name.clone())
        .filter(|name| {
            let ident = name.replace('-', "_");
            !texts.iter().any(|text| names_crate(text, &ident))
        })
        .collect()
}

/// The matcher counts a path root only.
///
/// A comment, a string, a longer identifier and a deeper path do not satisfy a declared
/// dependency.
#[test]
fn a_mention_is_not_a_use_of_a_declared_dependency() {
    let code = |text: &str| {
        SourceText::new("sample.rs", text).unwrap_or_else(|| panic!("read sample")).code()
    };
    assert!(names_crate(
        &code("let x = same_file::is_same_file(a, b);"),
        "same_file"
    ));
    assert!(names_crate(&code("use same_file::Handle;"), "same_file"));
    assert!(!names_crate(&code("// same_file::Handle"), "same_file"));
    assert!(!names_crate(
        &code("let s = \"same_file::Handle\";"),
        "same_file"
    ));
    assert!(!names_crate(
        &code("let x = not_same_file::f();"),
        "same_file"
    ));
    assert!(!names_crate(
        &code("let x = crate::same_file::f();"),
        "same_file"
    ));
}

#[test]
fn an_optional_dependency_is_switched_on_by_a_whole_entry() {
    let manifest = |text: &str| text.parse::<toml::Table>().expect("the sample parses");
    for (entries, on) in [
        ("[\"dep:uiprobe-hooks\"]", false),
        ("[\"dep:uiprobe\"]", true),
        ("[\"uiprobe/screenshots\"]", true),
        ("[\"uiprobe?/screenshots\"]", false),
        ("[\"uiprobe-hooks/x\"]", false),
        ("[]", false),
    ] {
        let sample = manifest(&format!("[features]\nh = {entries}"));
        assert_eq!(is_switched_on(&sample, "uiprobe"), on, "{entries}");
    }
    let two = manifest("[features]\na = []\nb = [\"x\", \"dep:uiprobe\"]");
    assert!(is_switched_on(&two, "uiprobe"));
    assert!(!is_switched_on(&manifest("[package]\nname = \"a\""), "uiprobe"));
}

#[test]
fn a_dev_dependency_that_adds_no_feature_is_found() {
    let entry = |text: &str| {
        let table = format!("x = {text}")
            .parse::<toml::Table>()
            .expect("the sample parses");
        table.get("x").cloned().expect("the sample has x")
    };
    let two = "{ version = \"1\", features = [\"a\", \"b\"] }";
    let cases: &[(&str, &str, &[&str])] = &[
        (two, "{ version = \"1\", features = [\"b\", \"a\"] }", &[]),
        (two, "{ version = \"1\", features = [\"a\", \"c\"] }", &["c"]),
        (two, "{ version = \"1\" }", &[]),
        (two, "\"1\"", &[]),
        ("\"0.6.7\"", "{ version = \"1\", features = [\"a\"] }", &["a"]),
        ("{ version = \"1\" }", "{ version = \"1\", features = [] }", &[]),
    ];
    for &(normal, dev, added) in cases {
        assert_eq!(
            added_features(&entry(normal), &entry(dev)),
            added,
            "{normal} -> {dev}"
        );
    }
}

/// `[dependencies]` names only crates the shipped code uses; an optional one is used in `src`,
/// which holds the harness code, and switched on by a feature.
#[test]
fn every_normal_dependency_is_used_by_the_app() {
    let manifest = manifest();
    let normal = all_keys(&manifest, "dependencies");
    assert!(
        normal.len() > 10,
        "only {} dependencies found",
        normal.len()
    );
    let (optional, required): (Vec<_>, Vec<_>) = normal
        .into_iter()
        .partition(|(_, value)| is_optional(value));
    let dead = unused(&required, &codes_of(&production_sources()));
    assert_eq!(
        dead,
        [] as [String; 0],
        "dependencies no shipped code of the app names (remove them, or move a test-only crate \
         to [dev-dependencies])"
    );
    let dead = unused(&optional, &codes_of(&sources("src", "rs")));
    assert_eq!(dead, [] as [String; 0], "optional dependencies nothing in src names");
    for (name, _) in &optional {
        assert!(
            is_switched_on(&manifest, name),
            "optional dependency {name} is switched on by no feature"
        );
    }
    for name in ["uiprobe", "uiprobe-hooks"] {
        assert!(optional.iter().any(|(other, _)| other == name), "{name}");
    }
}

/// `[build-dependencies]` names only crates `build.rs` uses.
#[test]
fn every_build_dependency_is_used_by_the_build_script() {
    let manifest = manifest();
    let sources = [source("build.rs").code()];
    let build = all_keys(&manifest, "build-dependencies");
    assert!(!build.is_empty(), "no build dependencies found");
    let dead = unused(&build, &sources);
    assert!(
        dead.is_empty(),
        "build dependencies build.rs never names: {dead:?}"
    );
}

/// `[dev-dependencies]` names only crates the tests, examples or sources use.
///
/// One that repeats a normal dependency adds a feature, or gives the tests an optional crate.
#[test]
fn every_dev_dependency_is_used_and_adds_something() {
    let manifest = manifest();
    let sources: Vec<String> = ["tests", "examples", "src"]
        .into_iter()
        .flat_map(|dir| codes_of(&sources(dir, "rs")))
        .collect();
    let dev = all_keys(&manifest, "dev-dependencies");
    assert!(!dev.is_empty(), "no dev dependencies found");
    let dead = unused(&dev, &sources);
    assert!(dead.is_empty(), "dev dependencies nothing names: {dead:?}");
    let normal = all_keys(&manifest, "dependencies");
    for (name, value) in &dev {
        for (_, entry) in normal.iter().filter(|(other, _)| other == name) {
            assert!(
                is_optional(entry) || !added_features(entry, value).is_empty(),
                "dev-dependency {name} repeats a normal dependency without adding a feature"
            );
        }
    }
}

/// The names of the entries of `app` that the workspace pins and that pin a version again.
fn pinned_again(app: &toml::Table, workspace: &toml::Table) -> Vec<String> {
    ["dependencies", "build-dependencies", "dev-dependencies"]
        .iter()
        .flat_map(|table| all_keys(app, table))
        .filter(|(name, value)| {
            workspace.contains_key(name)
                && value.get("workspace").and_then(toml::Value::as_bool) != Some(true)
        })
        .map(|(name, _)| name)
        .collect()
}

#[test]
fn a_crate_the_workspace_pins_is_not_pinned_again() {
    const SHARED: [&str; 3] = ["socket2", "tempfile", "windows-sys"];
    let root = manifest_of("../../Cargo.toml");
    let workspace = root
        .get("workspace")
        .and_then(|table| table.get("dependencies"))
        .and_then(toml::Value::as_table)
        .expect("the workspace dependency table");
    for name in SHARED {
        assert!(workspace.contains_key(name), "{name}");
    }
    assert_eq!(pinned_again(&manifest(), workspace), [] as [String; 0]);
    for other in [
        "pleochroma-converter",
        "pleochroma-worker",
        "pleochroma-worker-console",
    ] {
        let mut found = pinned_again(&manifest_of(&format!("../{other}/Cargo.toml")), workspace);
        found.retain(|name| SHARED.contains(&name.as_str()));
        assert_eq!(found, [] as [String; 0], "{other}");
    }
}

#[test]
fn the_check_for_a_second_pin_can_fail() {
    let table = |text: &str| text.parse::<toml::Table>().expect("the sample parses");
    let workspace = table("a = \"1\"\nb = \"1\"\nc = \"1\"\nd = \"1\"\n");
    let app = table(
        r#"
[dependencies]
a = "1"
b = { version = "1" }
c = { workspace = true, features = ["x"] }
e = "1"

[target.'cfg(windows)'.dependencies]
d = "1"
"#,
    );
    assert_eq!(pinned_again(&app, &workspace), ["a", "b", "d"]);
}

/// The runs of comment lines of the manifest, each without its markers and on one line.
fn comment_blocks() -> Vec<String> {
    let mut blocks = Vec::new();
    let mut block = String::new();
    for line in read("Cargo.toml").lines() {
        if let Some(comment) = line.trim_start().strip_prefix('#') {
            block.push_str(comment);
            block.push(' ');
        } else if !block.is_empty() {
            blocks.push(flat(&block));
            block.clear();
        }
    }
    if !block.is_empty() {
        blocks.push(flat(&block));
    }
    blocks
}

/// The texts between backticks.
fn backticked(text: &str) -> impl Iterator<Item = &str> {
    text.split('`').skip(1).step_by(2)
}

/// `name` when the path leads to no code: modules below `src`, then at most one word of the last.
fn unknown_module(name: &str) -> Option<String> {
    let segments: Vec<&str> = name.split("::").collect();
    let mut below = String::from("src");
    let mut module = None;
    let mut used = 0;
    for segment in &segments {
        if *segment == "mod" {
            break;
        }
        below = format!("{below}/{segment}");
        let found = [format!("{below}.rs"), format!("{below}/mod.rs")]
            .into_iter()
            .find(|path| app_root().join(path).is_file());
        let Some(found) = found else {
            break;
        };
        module = Some(found);
        used += 1;
    }
    let known = module.is_some_and(|path| match &segments[used..] {
        [] => true,
        [item] => {
            *item != "mod"
                && source(&path)
                    .code()
                    .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .any(|word| word == *item)
        }
        _ => false,
    });
    (!known).then(|| name.to_owned())
}

#[test]
fn the_manifest_comments_name_modules_that_exist() {
    let blocks = comment_blocks();
    let names: Vec<&str> = blocks
        .iter()
        .flat_map(|block| backticked(block))
        .filter(|name| name.starts_with("bridge::") || name.starts_with("gui::"))
        .collect();
    assert!(names.len() >= 10, "only {names:?}");
    let unknown: Vec<String> = names
        .iter()
        .filter_map(|name| unknown_module(name))
        .collect();
    assert_eq!(unknown, [] as [String; 0]);

    for known in ["gui::pickers", "gui::main_window::build_main_window"] {
        assert_eq!(unknown_module(known), None);
    }
    for wrong in [
        "gui::mod::build_main_window",
        "bridge::remote_render",
        "bridge::render_thread::GpuBackend",
        "gui::pickers::a::b",
    ] {
        assert_eq!(unknown_module(wrong).as_deref(), Some(wrong));
    }
}

/// Each test target that runs only on command: its name, whether it has its own `main`, and
/// whether it needs the harness feature.
fn on_command(manifest: &toml::Table) -> Vec<(String, bool, bool)> {
    let mut found: Vec<_> = manifest
        .get("test")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|target| target.get("test").and_then(toml::Value::as_bool) == Some(false))
        .map(|target| {
            let name = target
                .get("name")
                .and_then(toml::Value::as_str)
                .unwrap_or_default();
            let own_main = target.get("harness").and_then(toml::Value::as_bool) == Some(false);
            let needs_harness = target
                .get("required-features")
                .and_then(toml::Value::as_array)
                .is_some_and(|features| {
                    features
                        .iter()
                        .any(|feature| feature.as_str() == Some("ui-harness"))
                });
            (name.to_owned(), own_main, needs_harness)
        })
        .collect();
    found.sort();
    found
}

/// A target that opens no window stays in the normal test run.
#[test]
fn only_the_targets_that_open_windows_run_on_command() {
    const WINDOWED: [&str; 3] = ["tutorial_videos", "ui_harness", "ui_screens"];
    let manifest = manifest();
    let expected: Vec<_> = WINDOWED
        .iter()
        .map(|&name| (name.to_owned(), true, true))
        .collect();
    assert_eq!(on_command(&manifest), expected);
    assert!(app_root().join("tests/ui_static/main.rs").is_file());
    let declared_static = manifest
        .get("test")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .any(|target| target.get("name").and_then(toml::Value::as_str) == Some("ui_static"));
    assert!(!declared_static, "ui_static is found by cargo itself");

    let sample = "[[test]]\nname = \"a\"\ntest = false\n[[test]]\nname = \"b\"\n"
        .parse::<toml::Table>()
        .expect("the sample parses");
    assert_eq!(on_command(&sample), [("a".to_owned(), false, false)]);

    let script = read("../../scripts/run_all_checks.sh");
    let line = script
        .lines()
        .find(|line| line.starts_with("    ui_tests=("))
        .expect("the list of the UI test targets");
    let mut linted: Vec<&str> = line
        .split([' ', '(', ')'])
        .skip_while(|word| *word != "--test")
        .filter(|word| !word.is_empty() && *word != "--test")
        .collect();
    linted.sort_unstable();
    assert_eq!(linted, WINDOWED);
}

#[test]
fn the_manifest_names_the_targets_that_run_on_command() {
    let blocks = comment_blocks();
    let block = blocks
        .iter()
        .find(|block| block.contains("run only on command"))
        .expect("the comment on the targets that run on command");
    let (before, after) = block
        .split_once("run only on command")
        .expect("the phrase was just found");
    let manifest = manifest();
    let mut on_command: Vec<&str> = manifest
        .get("test")
        .and_then(toml::Value::as_array)
        .expect("the test targets")
        .iter()
        .filter(|target| target.get("test").and_then(toml::Value::as_bool) == Some(false))
        .filter_map(|target| target.get("name").and_then(toml::Value::as_str))
        .collect();
    on_command.sort_unstable();
    let mut named: Vec<&str> = backticked(before).collect();
    named.sort_unstable();
    assert_eq!(named, on_command);
    assert_eq!(named, ["tutorial_videos", "ui_harness", "ui_screens"]);

    let (_, listed) = after.split_once("Aliases").expect("the list of aliases");
    let aliases: Vec<&str> = backticked(listed)
        .filter_map(|name| name.strip_prefix("cargo "))
        .collect();
    assert_eq!(aliases.len(), 6, "{aliases:?}");
    for alias in ["tutorial-videos", "tutorial-series"] {
        assert!(aliases.contains(&alias), "{aliases:?}");
    }
    let config = app_root().join("../../.cargo/config.toml");
    if config.is_file() {
        let config = manifest_of("../../.cargo/config.toml");
        let known = config
            .get("alias")
            .and_then(toml::Value::as_table)
            .expect("the alias table");
        for alias in &aliases {
            assert!(known.contains_key(*alias), "cargo {alias} is no alias");
        }
    }
}

/// Whether `text` holds a number of three parts, like `1.2.3`.
fn holds_a_version(text: &str) -> bool {
    text.split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .any(|run| run.split('.').filter(|part| !part.is_empty()).count() >= 3)
}

#[test]
fn the_manifest_comments_tell_no_history() {
    let comments = comment_blocks().join(" ");
    for gone in [
        "slint 1.17.1",
        "was briefly a",
        "added alongside the pre-existing",
        "The single exception",
        "std::thread::spawn",
        "The Edit tab is always wired up",
        "deliberately scoped to this crate alone",
    ] {
        assert!(!comments.contains(gone), "{gone}");
    }
    assert!(holds_a_version("slint 1.17.1's own set"));
    assert!(!holds_a_version("about 9 MB of PNG, protocol v37."));
    assert!(!holds_a_version(&comments), "{comments}");
}

#[test]
fn the_build_script_watches_only_paths_that_exist() {
    const PREFIX: &str = "cargo:rerun-if-changed=";
    let build = source("build.rs");
    let fixed: Vec<String> = build
        .literals()
        .into_iter()
        .filter_map(|literal| literal.text.strip_prefix(PREFIX).map(str::to_owned))
        .filter(|path| !path.is_empty() && !path.contains('{'))
        .collect();
    assert_eq!(fixed, ["assets/icon.ico"]);
    let manifest = manifest();
    let excluded: Vec<&str> = manifest
        .get("package")
        .and_then(|package| package.get("exclude"))
        .and_then(toml::Value::as_array)
        .expect("the exclude list")
        .iter()
        .filter_map(toml::Value::as_str)
        .collect();
    for path in &fixed {
        assert!(app_root().join(path).exists(), "{path}");
        assert!(
            !excluded
                .iter()
                .any(|folder| Path::new(path).starts_with(folder)),
            "{path} is below an excluded folder"
        );
    }
    assert_eq!(build.code().matches("watched_path(").count(), 1);
}

#[test]
fn the_build_script_doc_says_where_the_icon_is_set() {
    let module_doc: Vec<String> = source("build.rs")
        .comments()
        .into_iter()
        .enumerate()
        .take_while(|(at, comment)| comment.doc && comment.line == at + 1)
        .map(|(_, comment)| comment.text)
        .collect();
    let doc = flat(&module_doc.join(" "));
    assert!(
        !doc.contains("set on each Slint window in `ui/app.slint`"),
        "{doc}"
    );
    assert!(
        doc.contains("which each window sets in its own `.slint` file"),
        "{doc}"
    );

    let mut windows = 0;
    for file in sources("ui", "slint") {
        let tree = SlintTree::new(&file);
        for (id, block) in tree.blocks().iter().enumerate() {
            if block.component.is_some() && block.kind == "Window" {
                windows += 1;
                assert!(
                    tree.bindings(id)
                        .iter()
                        .any(|binding| binding.name == "icon"),
                    "{}: a window without an icon",
                    file.path()
                );
            }
        }
    }
    assert!(windows >= 10, "only {windows} windows found");
}
