//! Runs the screenshot driver (`scripts/ui-screens.ps1`) where it cannot start, and its helpers.

use crate::{app_source, pwsh, test_root::TestRoot};
use pleochroma_rules::{Fact, Rel, check_facts, flat};
use std::{
    collections::BTreeSet,
    ffi::OsString,
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
};

fn app() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("..")
}

fn scripts() -> PathBuf {
    app().join("scripts")
}

fn text_of(name: &str) -> String {
    let path = scripts().join(name);
    fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

/// Starts `script` with `path` as the whole `PATH`.
fn run(pwsh: &Path, script: &Path, path: &Path, args: &[&str]) -> Output {
    let mut command = Command::new(pwsh);
    command.args(["-NoProfile", "-File"]).arg(script).args(args);
    // Windows calls the variable `Path`.
    for (name, _) in std::env::vars_os() {
        if name.eq_ignore_ascii_case("PATH") {
            command.env_remove(&name);
        }
    }
    command
        .env("PATH", path)
        .output()
        .expect("the probed pwsh starts")
}

/// The entries of the folder the real script writes into; none when it is missing.
fn screen_folders() -> BTreeSet<OsString> {
    fs::read_dir(app().join("../../target/ui-screens"))
        .into_iter()
        .flatten()
        .map(|entry| entry.expect("a readable entry").file_name())
        .collect()
}

fn assert_set_up_failure(output: &Output, sentence: &str) {
    let errors = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(2), "{errors}");
    assert!(errors.contains(sentence), "{errors}");
    assert_eq!(errors.trim().lines().count(), 1, "{errors}");
}

#[test]
fn a_run_that_cannot_start_ends_with_code_two() {
    let Some(pwsh) = pwsh::pwsh() else {
        return;
    };
    let script = scripts().join("ui-screens.ps1");
    let root = TestRoot::new();
    let empty = root.path().join("empty");
    fs::create_dir(&empty).unwrap();
    let inherited = PathBuf::from(std::env::var_os("PATH").unwrap_or_default());
    let unknown = ["-Only", "NoSuchWindow"];
    let before = screen_folders();

    let output = run(&pwsh, &script, &inherited, &unknown);
    assert_set_up_failure(&output, "No window named 'NoSuchWindow'.");
    let output = run(&pwsh, &script, &empty, &[]);
    assert_set_up_failure(&output, "slint-viewer is not on PATH");
    let output = run(&pwsh, &script, &empty, &unknown);
    assert_set_up_failure(&output, "No window named 'NoSuchWindow'.");

    assert_eq!(screen_folders(), before);
}

/// A program of the stand-in tree that does nothing but end with `code`.
fn stand_in_program(bin: &Path, name: &str, code: i32) {
    #[cfg(windows)]
    fs::write(
        bin.join(format!("{name}.cmd")),
        format!("@exit /b {code}\r\n"),
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let file = bin.join(name);
        fs::write(&file, format!("#!/bin/sh\nexit {code}\n")).unwrap();
        fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
    }
}

/// A small copy of the tree below `root` with `programs` in `bin`; the path of its script.
fn stand_in(root: &TestRoot, programs: &[(&str, i32)]) -> PathBuf {
    let base = root.path();
    let app = base.join("apps/pleochroma-cut");
    let copied = app.join("scripts");
    let ui = app.join("ui");
    let kit = base.join("crates/pleochroma-ui-kit/ui");
    let bin = base.join("bin");
    for folder in [&copied.join("ui_fixtures"), &ui, &kit, &bin] {
        fs::create_dir_all(folder).unwrap();
    }
    for entry in fs::read_dir(scripts()).unwrap() {
        let file = entry.unwrap().path();
        if file.extension().is_some_and(|extension| extension == "ps1") {
            fs::copy(&file, copied.join(file.file_name().unwrap())).unwrap();
        }
    }
    let fixtures = "ui_fixtures/rough_planner.py";
    fs::copy(scripts().join(fixtures), copied.join(fixtures)).unwrap();
    fs::write(
        ui.join("a.slint"),
        "export component AWindow inherits Window {\n    min-width: 100px;\n    min-height: 80px;\n}\n",
    )
    .unwrap();
    fs::write(kit.join("theme.slint"), "").unwrap();
    for &(name, code) in programs {
        stand_in_program(&bin, name, code);
    }
    copied.join("ui-screens.ps1")
}

/// One set-up failure of the stand-in tree.
struct SetUp {
    window: bool,
    programs: &'static [(&'static str, i32)],
    sentence: &'static str,
}

#[test]
fn each_set_up_failure_has_its_own_sentence() {
    let Some(pwsh) = pwsh::pwsh() else {
        return;
    };
    let cases = [
        SetUp {
            window: false,
            programs: &[("slint-viewer", 0), ("python", 0)],
            sentence: "No 'inherits Window' components found under",
        },
        SetUp {
            window: true,
            programs: &[("python", 0)],
            sentence: "slint-viewer is not on PATH",
        },
        SetUp {
            window: true,
            programs: &[("slint-viewer", 0)],
            sentence: "python is not on PATH (Python 3.10 or later is needed).",
        },
        SetUp {
            window: true,
            programs: &[("slint-viewer", 0), ("python", 1)],
            sentence: "Could not reserve",
        },
    ];
    for case in cases {
        let root = TestRoot::new();
        let script = stand_in(&root, case.programs);
        if !case.window {
            let slint = root.path().join("apps/pleochroma-cut/ui/a.slint");
            fs::write(slint, "export component A inherits Rectangle {\n}\n").unwrap();
        }
        let output = run(&pwsh, &script, &root.path().join("bin"), &[]);
        assert_set_up_failure(&output, case.sentence);
    }
}

#[test]
fn the_exit_codes_are_documented() {
    let script = text_of("ui-screens.ps1");
    assert_eq!(script.matches("Write-Error").count(), 0);
    assert_eq!(script.matches("exit 2").count(), 1);
    assert!(script.matches("Stop-Setup ").count() >= 5);
    let (header, _) = script.split_once("#>").expect("the help comment");
    for text in [flat(header), flat(&text_of("README-ui-screens.md"))] {
        for code in [
            "0: every check passed and every window fits",
            "1: a check, a render or a size failed",
            "2: the script could not start",
        ] {
            assert!(text.contains(code), "{code}: {text}");
        }
    }
}

/// A path as a single-quoted PowerShell string.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', "''"))
}

/// What `Get-PlannerScenarios` answers for `fixtures`.
fn scenarios_of(pwsh: &Path, fixtures: &Path) -> Vec<String> {
    let command = format!(
        ". {}; $names = Get-PlannerScenarios {}; \
         ConvertTo-Json @(foreach ($name in $names) {{ $name }})",
        quoted(&scripts().join("slint_viewer.ps1")),
        quoted(fixtures),
    );
    strings_of(pwsh, &command)
}

/// The list of strings that the PowerShell `command` prints as JSON.
fn strings_of(pwsh: &Path, command: &str) -> Vec<String> {
    let output = Command::new(pwsh)
        .args(["-NoProfile", "-Command", command])
        .output()
        .expect("the probed pwsh starts");
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!("{error}: {}", String::from_utf8_lossy(&output.stderr));
    })
}

#[test]
fn the_viewer_gets_the_kit_as_a_library() {
    let Some(pwsh) = pwsh::pwsh() else {
        return;
    };
    let kit = pleochroma_ui_kit::ui_dir();
    let library = format!("{}={}", pleochroma_ui_kit::LIBRARY, kit.display());
    let start = [
        "-L",
        library.as_str(),
        "--style",
        "fluent-dark",
        "--component",
        "MainWindow",
    ];
    let cases: [(&str, &[&str]); 2] = [
        ("@('--check')", &["--check"]),
        (
            "@('--size', '900x900', '--screenshot', 'a b.png')",
            &["--size", "900x900", "--screenshot", "a b.png"],
        ),
    ];
    for (extra, expected) in cases {
        let command = format!(
            ". {}; ConvertTo-Json (Get-ViewerArguments {} 'fluent-dark' 'MainWindow' \
             'app.slint' {extra})",
            quoted(&scripts().join("slint_viewer.ps1")),
            quoted(&kit),
        );
        let mut wanted = start.to_vec();
        wanted.extend_from_slice(expected);
        wanted.push("app.slint");
        assert_eq!(strings_of(&pwsh, &command), wanted, "{extra}");
    }
}

#[test]
fn every_viewer_call_uses_the_shared_arguments() {
    let driver = text_of("ui-screens.ps1");
    let calls: Vec<&str> = driver.split("& slint-viewer").skip(1).collect();
    assert_eq!(calls.len(), 2);
    for call in calls {
        assert!(call.starts_with(" @arguments"), "{call}");
    }
    let built = "Get-ViewerArguments $kit $style $component $file";
    assert_eq!(driver.matches(built).count(), 2);
    let kit = "$kit = Join-Path $repo 'crates/pleochroma-ui-kit/ui'";
    assert_eq!(driver.matches(kit).count(), 1);
    let theme = app().join("../../crates/pleochroma-ui-kit/ui/theme.slint");
    assert!(theme.is_file(), "{}", theme.display());
}

#[test]
fn a_run_without_the_kit_ends_with_code_two() {
    let Some(pwsh) = pwsh::pwsh() else {
        return;
    };
    let root = TestRoot::new();
    let script = stand_in(&root, &[("slint-viewer", 0), ("python", 0)]);
    let theme = root
        .path()
        .join("crates/pleochroma-ui-kit/ui/theme.slint");
    fs::remove_file(theme).unwrap();
    let output = run(&pwsh, &script, &root.path().join("bin"), &[]);
    assert_set_up_failure(&output, "The UI kit was not found at ");
    let errors = String::from_utf8_lossy(&output.stderr)
        .trim()
        .replace('\\', "/");
    assert!(errors.ends_with("crates/pleochroma-ui-kit/ui."), "{errors}");

    let root = TestRoot::new();
    let script = stand_in(&root, &[("slint-viewer", 0), ("python", 1)]);
    let output = run(&pwsh, &script, &root.path().join("bin"), &[]);
    assert_set_up_failure(
        &output,
        "Could not reserve screenshot output and work directories.",
    );
}

/// The quoted values of the PowerShell list `name = @(...)` in `script`.
fn list_of(script: &str, name: &str) -> Vec<String> {
    let (_, rest) = script
        .split_once(&format!("{name} = @("))
        .unwrap_or_else(|| panic!("no list {name}"));
    let (list, _) = rest
        .split_once(')')
        .unwrap_or_else(|| panic!("{name} is not closed"));
    list.split('\'')
        .skip(1)
        .step_by(2)
        .map(str::to_owned)
        .collect()
}

/// The words that begin with a digit, from `start` to the end of its sentence.
fn sizes_after(text: &str, start: &str) -> Vec<String> {
    let rest = text.split_once(start).map_or("", |(_, rest)| rest);
    let sentence = rest.split_once('.').map_or(rest, |(sentence, _)| sentence);
    sentence
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|word| word.starts_with(|c: char| c.is_ascii_digit()))
        .map(str::to_owned)
        .collect()
}

#[test]
fn the_readme_states_the_sizes_and_the_search_of_the_driver() {
    let script = text_of("ui-screens.ps1");
    let readme = flat(&text_of("README-ui-screens.md"));
    let rows = [
        (
            "common sizes",
            "then rendered at its declared minimum, ",
            "$commonSizes",
        ),
        (
            "main window sizes",
            "`MainWindow` is also rendered at ",
            "$mainExtra",
        ),
        (
            "planner scenario sizes",
            "Each Rough Planner scenario is rendered at the minimum of the window, ",
            "$plannerSizes",
        ),
    ];
    let facts = rows.map(|(row, sentence, list)| Fact {
        row,
        file: "scripts/README-ui-screens.md",
        stated: sizes_after(&readme, sentence),
        rel: Rel::Equal,
        code: list_of(&script, list),
    });
    check_facts(&facts);
    assert_eq!(
        list_of(&script, "$commonSizes"),
        ["1366x768", "1920x1080", "2560x1440"]
    );
    assert_eq!(list_of(&script, "$mainExtra"), ["900x900", "1024x640"]);
    assert_eq!(
        list_of(&script, "$plannerSizes"),
        ["1366x768", "1920x1080"]
    );

    assert!(readme.contains("`ui/**/*.slint`"), "{readme}");
    let folder = "It must not exist yet and must not overlap `target/ui-screens/work/`.";
    assert!(readme.contains(folder), "{readme}");
    assert!(!readme.contains("outside the work tree"), "{readme}");
    let recursions: Vec<usize> = script
        .lines()
        .filter(|line| line.starts_with("$slintFiles"))
        .map(|line| line.matches("-Recurse").count())
        .collect();
    assert_eq!(recursions, [1]);
}

/// Whether the script can count `term`: a number of pixels, or a length of a global.
fn is_length(term: &str) -> bool {
    term.strip_suffix("px").map_or_else(
        || {
            term.split_once('.').is_some_and(|(global, name)| {
                global.starts_with(|c: char| c.is_ascii_uppercase())
                    && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
            })
        },
        |number| number.parse::<f64>().is_ok(),
    )
}

/// Whether one of `lines` gives the window itself a size `property` that the script reads.
fn has_size(lines: &[&str], property: &str) -> bool {
    let start = format!("    {property}: ");
    lines.iter().any(|line| {
        line.trim_end()
            .strip_prefix(&start)
            .and_then(|value| value.strip_suffix(';'))
            .is_some_and(|value| value.split('+').all(|term| is_length(term.trim())))
    })
}

#[test]
fn the_search_finds_every_window_of_the_app() {
    let mut found = BTreeSet::new();
    for source in app_source::sources("ui", "slint") {
        let code = source.code();
        let lines: Vec<&str> = code.lines().collect();
        for (at, line) in lines.iter().enumerate() {
            if !line.contains("inherits Window") {
                continue;
            }
            let name = line
                .trim()
                .strip_prefix("export component ")
                .and_then(|rest| rest.split_once(" inherits Window {"))
                .filter(|(_, behind)| behind.is_empty())
                .map(|(name, _)| name.to_owned());
            let name = name.unwrap_or_else(|| {
                panic!(
                    "{}: the script does not read {line:?}",
                    source.path()
                )
            });
            let body = &lines[at + 1..lines.len().min(at + 81)];
            for property in ["min-width", "min-height"] {
                assert!(has_size(body, property), "{name}: no {property}");
            }
            found.insert(name);
        }
    }
    for window in [
        "ColorPatternWindow",
        "CompareWindow",
        "HelpWindow",
        "LocateWindow",
        "MainWindow",
        "MaterialReferenceWindow",
        "PathsWindow",
        "RigWindow",
        concat!("RoughCol", "ourWindow"),
        "RoughPlannerWindow",
    ] {
        assert!(found.contains(window), "{window}: {found:?}");
    }
}

#[test]
fn a_declared_length_is_a_number_or_a_sum_of_global_lengths() {
    let Some(pwsh) = pwsh::pwsh() else {
        return;
    };
    let command = format!(
        ". {}; $file = {}; ConvertTo-Json @(foreach ($value in '12.5px', \
         'PathsMetrics.card_min + PathsMetrics.chrome', 'PathsMetrics.gone', 'parent.width') \
         {{ [string](Get-DeclaredLength $value @($file)) }})",
        quoted(&scripts().join("slint_viewer.ps1")),
        quoted(&app().join("ui/components/paths_gallery.slint")),
    );
    assert_eq!(strings_of(&pwsh, &command), ["12.5", "378", "", ""]);
}

#[test]
fn a_window_in_a_sub_folder_is_seen() {
    let Some(pwsh) = pwsh::pwsh() else {
        return;
    };
    let root = TestRoot::new();
    let script = stand_in(&root, &[("python", 0)]);
    let deep = root.path().join("apps/pleochroma-cut/ui/components/deep");
    fs::create_dir_all(&deep).unwrap();
    fs::write(
        deep.join("b.slint"),
        "export component BWindow inherits Window {\n    min-width: 100px;\n    min-height: 80px;\n}\n",
    )
    .unwrap();
    let output = run(
        &pwsh,
        &script,
        &root.path().join("bin"),
        &["-Only", "BWindow"],
    );
    assert_set_up_failure(&output, "slint-viewer is not on PATH");
}

#[test]
fn the_driver_reads_the_scenario_names_from_the_fixture_script() {
    let driver = text_of("ui-screens.ps1");
    assert_eq!(
        driver
            .matches("Get-PlannerScenarios $fixtureScript")
            .count(),
        1
    );
    for text in [driver, text_of("README-ui-screens.md")] {
        assert!(!text.contains("inclusions_ellipsoid"), "{text}");
    }

    let Some(pwsh) = pwsh::pwsh() else {
        return;
    };
    // The function calls `python`, so no other name of the interpreter helps.
    let python = Command::new("python")
        .arg("--version")
        .output()
        .is_ok_and(|probe| probe.status.success());
    if !python {
        assert!(
            std::env::var_os("PLEOCHROMA_REQUIRE_PYTHON").is_none(),
            "PLEOCHROMA_REQUIRE_PYTHON is set but no working python was found"
        );
        crate::skip::report(
            "the_driver_reads_the_scenario_names_from_the_fixture_script",
            "no working python on PATH",
        );
        return;
    }

    let names = scenarios_of(&pwsh, &scripts().join("ui_fixtures/rough_planner.py"));
    assert_eq!(names.len(), 8, "{names:?}");
    assert_eq!(names[..2], ["results", "saved_plans"]);

    let root = TestRoot::new();
    for (name, body) in [("fails.py", "raise SystemExit(3)\n"), ("silent.py", "")] {
        let fixtures = root.path().join(name);
        fs::write(&fixtures, body).unwrap();
        assert_eq!(scenarios_of(&pwsh, &fixtures), [] as [String; 0], "{name}");
    }
}
