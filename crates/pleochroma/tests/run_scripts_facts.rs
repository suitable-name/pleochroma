//! Source facts of the run scripts. The scripts are read as text and never executed. A
//! `cargo test` filter that matches nothing passes silently, so a renamed module or test would
//! turn a pin step into a step that runs zero tests; these tests read the names out of the
//! sources instead, for every package of the workspace. Paths are relative to the workspace
//! root.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use pleochroma_rules::{
    Scan, TestTarget, cargo_test_commands, dead_script_filters, filters_of, package_of,
    test_inventory, unreached_pins, unwanted_ignored, workspace_members,
};

const SCRIPT: &str = "scripts/run_pins.sh";

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The text of the pin script.
fn script_text() -> String {
    let path = workspace_root().join(SCRIPT);
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("reading {}: {e}", path.display()))
}

/// The folder of every workspace member, by package name.
fn packages() -> BTreeMap<String, PathBuf> {
    let root = workspace_root();
    let members = workspace_members(&root).expect("the member list of the workspace");
    members
        .into_iter()
        .map(|member| {
            let folder = root.join(member);
            let manifest = fs::read_to_string(folder.join("Cargo.toml"))
                .unwrap_or_else(|e| panic!("reading {}: {e}", folder.display()));
            let name = manifest
                .split_once("[package]")
                .and_then(|(_, table)| {
                    table
                        .lines()
                        .find_map(|line| line.trim_end().strip_prefix("name = \""))
                })
                .unwrap_or_else(|| panic!("{} names no package", folder.display()));
            (name.trim_end_matches('"').to_owned(), folder)
        })
        .collect()
}

/// Every filter of every `cargo test` line of `scripts/run_pins.sh` is a substring of the full
/// path of a `#[test]` fn that the step's target (`--lib`, `--test NAME`, or every target) of
/// the named package compiles. A filter that matches no path would run no test and pass.
#[test]
fn every_filter_of_the_pin_script_matches_a_test() {
    let script = script_text();
    let packages = packages();
    let commands = cargo_test_commands(&script);
    assert!(commands.len() >= 30, "only {} steps found", commands.len());
    for command in &commands {
        let package = package_of(command).unwrap_or_else(|| panic!("no -p in {command}"));
        assert!(packages.contains_key(package), "unknown package: {command}");
    }
    let (mut checked, mut dead) = (0, Vec::new());
    for (name, folder) in &packages {
        let (count, lines) = dead_script_filters(&script, name, folder);
        checked += count;
        dead.extend(lines.into_iter().map(|line| format!("{name} {line}")));
    }
    assert!(checked >= 50, "only {checked} filters found");
    assert!(
        dead.is_empty(),
        "filters that match nothing:\n{}",
        dead.join("\n")
    );
}

/// Every test pinned to x86_64 Linux (by its ignore reason, or by a platform gate in its body)
/// is run by a step of the pin script, so a new pin cannot be forgotten.
#[test]
fn every_linux_pin_is_reached_by_the_pin_script() {
    let script = script_text();
    let (mut pinned, mut unreached) = (0, Vec::new());
    for (name, folder) in packages() {
        pinned += test_inventory(&folder, &TestTarget::Any).pinned.len();
        unreached.extend(
            unreached_pins(&script, &name, &folder)
                .into_iter()
                .map(|path| format!("{name} {path}")),
        );
    }
    assert!(pinned >= 15, "only {pinned} Linux pins found");
    assert!(
        unreached.is_empty(),
        "Linux pins that {SCRIPT} does not run:\n{}",
        unreached.join("\n")
    );
}

/// The solid pins of the desktop app read the shared platform constant, so the rules still see
/// them as pins, and a step of the pin script runs them.
#[test]
fn the_solid_identity_pins_are_run_on_the_pinned_platform() {
    let script = script_text();
    let packages = packages();
    let folder = &packages["pleochroma-cut"];
    let pinned = |target: &str| -> Vec<String> {
        test_inventory(folder, &TestTarget::Test(target.to_owned()))
            .pinned
            .into_iter()
            .collect()
    };
    assert_eq!(
        pinned("solid_identity_pins"),
        [
            "solid_identity_pin_box",
            "solid_identity_pin_crackotto_step_full_pipeline",
            "solid_identity_pin_rbc_445",
        ]
    );
    assert_eq!(
        pinned("concave_tier_round_trip"),
        ["the_solid_pick_buffer_is_the_same_before_and_after_the_native_file_and_shows_the_tools"]
    );
    assert_eq!(
        unreached_pins(&script, "pleochroma-cut", folder),
        [] as [String; 0]
    );
}

/// The switches, `PLEOCHROMA_REQUIRE_` and the capitals behind it, that `text` names.
fn switches(text: &str) -> BTreeSet<String> {
    const PREFIX: &str = "PLEOCHROMA_REQUIRE_";
    text.match_indices(PREFIX)
        .filter_map(|(at, _)| {
            let rest = &text[at + PREFIX.len()..];
            let end = rest
                .find(|ch: char| !ch.is_ascii_uppercase())
                .unwrap_or(rest.len());
            (end > 0).then(|| format!("{PREFIX}{}", &rest[..end]))
        })
        .collect()
}

/// A switch that forbids a skip is set by a script, or it does not exist.
#[test]
fn every_require_switch_is_set_by_a_round() {
    let gpu = "PLEOCHROMA_REQUIRE_GPU";
    assert_eq!(
        switches(&format!("{gpu}=1 and {gpu}")),
        BTreeSet::from([gpu.to_owned()])
    );
    assert_eq!(switches("PLEOCHROMA_REQUIRE_"), BTreeSet::new());

    let root = workspace_root();
    let mut named = BTreeSet::new();
    for folder in packages().into_values() {
        let sources = Scan::new(&folder)
            .dir(".")
            .walk()
            .expect("the sources can be read");
        named.extend(
            sources
                .iter()
                .filter(|file| Path::new(&file.path).extension().is_some_and(|end| end == "rs"))
                .flat_map(|file| switches(file.text().unwrap_or_default())),
        );
    }
    let expected = ["GPU", "PWSH", "PYTHON"].map(|name| format!("PLEOCHROMA_REQUIRE_{name}"));
    assert_eq!(named, BTreeSet::from(expected));

    let scripts: Vec<String> = fs::read_dir(root.join("scripts"))
        .expect("the scripts folder can be read")
        .map(|entry| entry.expect("a folder entry").path())
        .filter(|path| {
            path.extension()
                .is_some_and(|extension| extension == "sh" || extension == "ps1")
        })
        .map(|path| fs::read_to_string(path).expect("a script is UTF-8"))
        .collect();
    for name in &named {
        let forms = [format!("{name}="), format!("$env:{name} =")];
        assert!(
            scripts
                .iter()
                .any(|script| forms.iter().any(|form| script.contains(form.as_str()))),
            "no script sets {name}"
        );
    }
}

/// The text of the shell function `name` of `script`, from its head to the closing brace.
fn shell_function<'a>(script: &'a str, name: &str) -> &'a str {
    let head = format!("\n{name}() {{");
    let start = script
        .find(&head)
        .unwrap_or_else(|| panic!("no function {name}"));
    let body = &script[start..];
    let end = body
        .find("\n}\n")
        .unwrap_or_else(|| panic!("{name} does not end"));
    &body[..end]
}

/// The shared step runner counts and prints the skips, without turning the round red, and sets
/// the switches of the programs the machine has.
#[test]
fn a_round_shows_its_skips() {
    let script = fs::read_to_string(workspace_root().join("scripts/lib_checks.sh"))
        .expect("the shared step runner can be read")
        .replace("\r\n", "\n");

    let setup = shell_function(&script, "checks_setup");
    let (_, after_features) = setup
        .split_once("check_tool.py\" features")
        .expect("the features call");
    assert!(after_features.contains("export PLEOCHROMA_REQUIRE_PYTHON=1"));
    assert!(setup.lines().any(|line| {
        line.contains("pwsh -NoProfile") && line.contains("export PLEOCHROMA_REQUIRE_PWSH=1")
    }));

    let step = shell_function(&script, "test_step");
    let (before_row, _) = step
        .split_once("row \"$name\" \"$result\"")
        .expect("the summary row");
    let (_, skips) = before_row
        .split_once("local skipped")
        .expect("the lines about the skips");
    assert!(skips.contains("check_tool.py\" skips \"$log\""));
    assert!(skips.contains("skipped.txt"));
    assert!(!skips.contains("RED=1"), "a skip does not fail the round");

    assert!(shell_function(&script, "checks_finish").contains("Skipped tests:"));
}

/// No step that includes ignored tests runs one that writes a golden or reference file, and no
/// filter catches an ignored test of another crate (the steps share one build of the whole
/// workspace); the explore writer is named by its own step only.
#[test]
fn no_check_step_of_the_pin_script_writes_a_golden() {
    let script = script_text();
    for (name, folder) in packages() {
        let unwanted = unwanted_ignored(&script, &name, &folder);
        assert!(unwanted.is_empty(), "{name}: {unwanted:?}");
    }
    let guard = "if [ \"$WRITE_GOLDENS\" -eq 1 ]; then";
    let (_, guarded) = script.split_once(guard).expect("the write option");
    let (guarded, _) = guarded
        .split_once("\nfi")
        .expect("the end of the write option");
    assert_eq!(cargo_test_commands(guarded).len(), 1, "{guarded}");
    let writing = cargo_test_commands(&script)
        .into_iter()
        .filter(|command| command.contains(" --ignored "))
        .count();
    assert_eq!(writing, 1, "one step writes");
}

/// Every step runs on the one shared test build: the script builds each command from the
/// shared arguments, and no line of it calls cargo on its own.
#[test]
fn every_step_of_the_pin_script_uses_the_shared_test_build() {
    let script = script_text();
    let calls: Vec<&str> = script
        .lines()
        .filter(|line| !line.trim_start().starts_with('#') && line.contains("cargo test"))
        .collect();
    assert_eq!(calls.len(), 1, "{calls:?}");
    assert!(calls[0].contains("\"${BUILD_ARGS[@]}\""), "{}", calls[0]);
    let shared = fs::read_to_string(workspace_root().join("scripts/lib_checks.sh"))
        .expect("the shared step runner can be read");
    let arguments =
        "BUILD_ARGS=(--workspace --features \"$MAIN_FEATURES\" --profile quick-release)";
    assert!(shared.contains(arguments));
}

/// The Linux byte pin evidence uses the same invocation for listing and running, including
/// the ignored cutting-sheet pin.
#[test]
fn the_linux_pin_script_lists_and_checks_the_same_selection() {
    let script = script_text().replace("\r\n", "\n");
    let step = shell_function(&script, "pin_step");
    assert!(step.contains("cpu-accumulate-pins|sheet-bytes|solid-identity-pins)"));
    assert!(step.contains(r#"step "$label.list" "${command[@]}" --list"#));
    assert!(step.contains(r#"test_step "$label" "${command[@]}" "${flags[@]}""#));
    assert!(step.contains(r#"check_tool.py" pin-signoff"#));
    assert!(step.contains(r#"scripts/linux_pin_cases.txt" "$name" "$selection""#));

    let sheet = cargo_test_commands(&script)
        .into_iter()
        .find(|command| command.contains("cutting_sheet_and_diagram_bytes_are_pinned"))
        .expect("the cutting-sheet pin has a step");
    assert!(sheet.contains("--include-ignored"), "{sheet}");
}

/// A GPU step of the script runs the zoned megakernel's twins (`gpu_backend::zoned_tests`),
/// with `--include-ignored` because most of them are ignored in the workspace run, and the
/// module exists.
#[test]
fn the_pin_script_runs_the_zoned_kernel() {
    let zoned: Vec<String> = cargo_test_commands(&script_text())
        .into_iter()
        .filter(|command| {
            filters_of(command)
                .iter()
                .any(|filter| filter.ends_with("gpu_backend::zoned_tests"))
        })
        .collect();
    assert_eq!(zoned.len(), 1, "one step runs the zoned twins: {zoned:?}");
    assert!(zoned[0].contains("--include-ignored"), "{}", zoned[0]);
    let source = fs::read_to_string(
        workspace_root().join("crates/pleochroma/src/renderer/gpu_backend/mod.rs"),
    )
    .expect("the gpu_backend module file");
    assert!(source.contains("mod zoned_tests;"));
}

/// The feature-off part of the workspace round runs the tests that exist only without the
/// `gpu` feature of pleochroma (the stub backend), behind a guard that keeps an empty filter list
/// from running every library test.
#[test]
fn the_workspace_round_runs_the_gpu_off_tests_of_pleochroma() {
    let text = fs::read_to_string(workspace_root().join("scripts/run_all_checks.sh"))
        .expect("the check round script can be read");
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.trim_start().starts_with("test_step off-gpu "))
        .expect("the round has no off-gpu step");
    let mut command = String::new();
    for line in &lines[at..] {
        command.push_str(line.trim_end_matches('\\'));
        command.push(' ');
        if !line.trim_end().ends_with('\\') {
            break;
        }
    }
    for needle in ["cargo test -p pleochroma", "--no-default-features", "--lib"] {
        assert!(
            command.contains(needle),
            "off-gpu lacks `{needle}`: {command}"
        );
    }
    assert!(
        !command.contains("--features"),
        "off-gpu names a feature: {command}"
    );
    assert!(
        lines[at - 1].contains("[ \"${#filters[@]}\" -gt 0 ]"),
        "the guard does not stand directly above off-gpu: {}",
        lines[at - 1]
    );
    assert!(
        lines[at - 2].contains("off_filters crates/pleochroma gpu"),
        "the filters of off-gpu are not read from crates/pleochroma for gpu: {}",
        lines[at - 2]
    );
    let tool = fs::read_to_string(workspace_root().join("scripts/check_tool.py"))
        .expect("check_tool.py can be read");
    assert!(tool.contains("module whose file holds tests"));
}
