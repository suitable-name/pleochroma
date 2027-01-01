//! Source rules for component test windows and their Slint backend.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SourceText, flat};

const UNIT_UI: &str = "test-support/ui-units/ui";
const UNIT_SRC: &str = "test-support/ui-units/src";
const UNIT_TESTS: &str = "tests/ui_units";
const THREAD: &str = "test-support/ui-units/src/thread.rs";

fn sample(path: &str, text: &str) -> SourceText {
    SourceText::new(path, text).expect("a supported source extension")
}

fn name_character(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

fn names_before<'a>(code: &'a str, name: &'a str) -> impl Iterator<Item = (&'a str, &'a str)> {
    code.match_indices(name).filter_map(move |(start, _)| {
        let before = &code[..start];
        let after = &code[start + name.len()..];
        (!before.ends_with(name_character) && !after.starts_with(name_character))
            .then_some((before, after))
    })
}

fn bare_take_lines(source: &SourceText) -> Vec<usize> {
    source.code().lines().enumerate().filter_map(|(line, code)| {
        let receiver = code.trim().strip_suffix(".take();")?;
        receiver
            .split('.')
            .all(|piece| !piece.is_empty() && piece.chars().all(name_character))
            .then_some(line + 1)
    }).collect()
}

#[test]
fn no_component_test_throws_away_a_bare_take_result() {
    let source = sample(
        "sample.rs",
        "calls.take();\nlet calls = wanted.take();\n// calls.take();\nreport(calls.take());",
    );
    assert_eq!(bare_take_lines(&source), [1]);

    let problems: Vec<_> = sources(UNIT_TESTS, "rs")
        .iter()
        .flat_map(|file| {
            bare_take_lines(file).into_iter().map(|line| format!("{}:{line}", file.path()))
        })
        .collect();
    assert!(problems.is_empty(), "use Calls::clear() to discard calls:\n{}", problems.join("\n"));
}

/// The contents after the opening parenthesis of a constructor call.
fn new_arguments(after_type: &str) -> Option<&str> {
    let after_separator = after_type.trim_start().strip_prefix("::")?;
    let after_method = after_separator.trim_start().strip_prefix("new")?;
    after_method.trim_start().strip_prefix('(')
}

/// The statements of a component's own block, without whitespace and what its children hold.
fn own_statements(code: &str, component: &str) -> Vec<String> {
    let Some((_, after)) = names_before(code, component)
        .find(|(before, _)| before.trim_end().ends_with("component"))
    else {
        return Vec::new();
    };
    let mut depth = 0_u32;
    let mut own = String::new();
    for ch in after.chars() {
        match ch {
            '{' => {
                depth += 1;
                if depth == 2 {
                    own.push(';');
                }
            }
            '}' => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    break;
                }
            }
            _ if depth == 1 && !ch.is_whitespace() => own.push(ch),
            _ => {}
        }
    }
    own.split(';').map(str::to_owned).collect()
}

/// What a unit that can be resized gets wrong: a fixed size there ignores every resize.
fn size_problems(file: &str, component: &str, statements: &[String]) -> Vec<String> {
    let declares = |side: &str| {
        let property = format!(">unit_{side}");
        statements.iter().any(|line| line.contains(&property))
    };
    if !declares("width") && !declares("height") {
        return Vec::new();
    }
    ["width", "height"]
        .into_iter()
        .filter(|side| {
            let property = format!("inproperty<length>unit_{side}:");
            let binding = format!("{side}:root.unit_{side}");
            !statements.iter().any(|line| line.starts_with(&property))
                || !statements.contains(&binding)
        })
        .map(|side| format!("{file}: {component} has a {side} that a resize cannot change"))
        .collect()
}

/// The window resizes of a unit test that go past `resize!`, which a fixed size would ignore.
fn direct_resizes(path: &str, code: &str) -> Vec<String> {
    let code: String = code.split_whitespace().collect();
    [
        "window().set_size(",
        "window.set_size(",
        "WindowEvent::Resized",
    ]
    .into_iter()
    .filter(|form| code.contains(form))
    .map(|form| format!("{path}: resizes a window with {form}"))
    .collect()
}

/// Checks the form, imports and use of the exported units of one Slint file.
fn unit_problems(file: &str, slint: &str, tests: &str) -> Vec<String> {
    let source = sample(file, slint);
    let code = source.code();
    let tests = sample("tests.rs", tests).code();
    let words: Vec<_> = code
        .split(|ch| !name_character(ch) && ch != '-')
        .filter(|word| !word.is_empty())
        .collect();
    let mut problems = Vec::new();
    for (index, declaration) in words.windows(3).enumerate() {
        let ["export", "component", component] = declaration else {
            continue;
        };
        if !component.ends_with("Unit") {
            problems.push(format!("{file}: {component} does not end with Unit"));
        }
        if words.get(index + 3..index + 5) != Some(&["inherits", "Window"][..]) {
            problems.push(format!("{file}: {component} does not inherit Window"));
        }
        let built = names_before(&tests, component).any(|(_, after)| {
            new_arguments(after).is_some_and(|args| args.trim_start().starts_with(')'))
        });
        if !built {
            problems.push(format!("{file}: no test builds {component}"));
        }
        let statements = own_statements(&code, component);
        problems.extend(size_problems(file, component, &statements));
    }

    let mut ships_component = false;
    let mut invalid_import = false;
    for literal in source.literals().into_iter().filter(|literal| literal.import) {
        let path = &literal.text;
        let shipped_path = path.strip_prefix("../../../ui/")
            .or_else(|| path.strip_prefix("@pleochroma-kit/"));
        let beside = path.strip_prefix("./").unwrap_or(path);
        let allowed = shipped_path.map_or_else(
            || !beside.contains(['/', '\\']) && !matches!(beside, "" | "." | ".."),
            |relative| {
                !relative.contains('\\')
                    && relative.split('/').all(|part| !matches!(part, "" | "." | ".."))
            },
        );
        let filename = path.rsplit('/').next().unwrap_or(path);
        if !allowed || filename == "app.slint" || filename.ends_with("_window.slint") {
            problems.push(format!("{file}: imports {path}"));
            invalid_import = true;
        } else {
            ships_component |= shipped_path.is_some()
                && std::path::Path::new(path).extension().is_some_and(|ext| ext == "slint");
        }
    }
    if !ships_component && !invalid_import && !matches!(file, "helper.slint" | "units.slint") {
        problems.push(format!("{file}: shows no shipped component"));
    }
    problems
}

/// The text that may build a unit: the component tests, and the files of `src` that use the unit
/// crate, whose own tests reach private items of the app.
fn unit_users(tests: &[SourceText], src: &[SourceText]) -> String {
    let own = src
        .iter()
        .filter(|file| file.code().contains("pleochroma_cut_ui_units::"));
    tests
        .iter()
        .chain(own)
        .map(SourceText::code_and_strings)
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn every_unit_shows_a_shipped_component_and_has_a_test() {
    type UnitCase<'a> = (&'a str, &'a str, &'a str, &'a str, &'a [&'a str]);
    let kit = r#"import { KitButton } from "@pleochroma-kit/components/kit/kit.slint";"#;
    let app = r#"import { ValueSlider } from "../../../ui/components/value_slider.slint";"#;
    let standard = r#"import { LineEdit } from "std-widgets.slint";"#;
    let good = "export component AUnit inherits Window { }";
    let used = "let ui = AUnit::new();";
    let cases: &[UnitCase<'_>] = &[
        ("kit.slint", kit, good, used, &[]),
        ("kit.slint", kit, good, "AUnit\n :: new\n (\n )", &[]),
        ("kit.slint", app, good, used, &[]),
        ("kit.slint", kit, "export component Button inherits Window { }", "Button::new()",
            &["kit.slint: Button does not end with Unit"]),
        ("kit.slint", kit, "export component AUnit inherits Rectangle { }", used,
            &["kit.slint: AUnit does not inherit Window"]),
        ("kit.slint", r#"import { MainWindow } from "../../../ui/app.slint";"#, good, used,
            &["kit.slint: imports ../../../ui/app.slint"]),
        ("kit.slint", r#"import { PathsWindow } from "../../../ui/paths_window.slint";"#, good, used,
            &["kit.slint: imports ../../../ui/paths_window.slint"]),
        ("kit.slint", r#"import { X } from "../../other/x.slint";"#, good, used,
            &["kit.slint: imports ../../other/x.slint"]),
        ("kit.slint", r#"import { KitButton } from "@pleochroma-kit/components/kit/kit.slint"; import { X } from "../../other/x.slint";"#, good, used,
            &["kit.slint: imports ../../other/x.slint"]),
        ("kit.slint", r#"import { X } from "../../../ui/../x.slint";"#, good, used,
            &["kit.slint: imports ../../../ui/../x.slint"]),
        ("kit.slint", standard, good, used, &["kit.slint: shows no shipped component"]),
        ("helper.slint", standard, good, used, &[]),
        ("units.slint", standard, good, used, &[]),
        ("units.slint", r#"export { AUnit } from "kit.slint";"#, "", "", &[]),
        ("units.slint", r#"export { AUnit } from "app.slint";"#, "", "",
            &["units.slint: imports app.slint"]),
        ("kit.slint", kit, good, "", &["kit.slint: no test builds AUnit"]),
        ("kit.slint", kit, good, "// AUnit::new()", &["kit.slint: no test builds AUnit"]),
        ("kit.slint", kit, "component Other inherits Rectangle { }", "", &[]),
    ];
    for &(file, imports, declarations, tests, expected) in cases {
        let slint = format!("{imports}\n{declarations}");
        assert_eq!(unit_problems(file, &slint, tests), expected, "{slint}\n{tests}");
    }

    let users = [
        sample("a.rs", "use pleochroma_cut_ui_units::AUnit; fn t() { AUnit::new(); }"),
        sample("b.rs", "fn t() { BUnit::new(); } // pleochroma_cut_ui_units::"),
    ];
    let read = unit_users(&[], &users);
    assert_eq!(unit_problems("kit.slint", &format!("{kit}\n{good}"), &read), [] as [String; 0]);
    let other = "export component BUnit inherits Window { }";
    assert_eq!(
        unit_problems("kit.slint", &format!("{kit}\n{other}"), &read),
        ["kit.slint: no test builds BUnit"]
    );

    let tests = unit_users(&sources(UNIT_TESTS, "rs"), &sources("src", "rs"));
    let units = sources(UNIT_UI, "slint");
    for name in ["units.slint", "helper.slint", "kit.slint", "fields.slint"] {
        assert!(units.iter().any(|file| file.path().ends_with(&format!("/{name}"))), "missing {name}");
    }
    for file in units {
        let name = file.path().rsplit('/').next().expect("a file name");
        let problems = unit_problems(name, &file.code_and_strings(), &tests);
        assert!(problems.is_empty(), "{}", problems.join("\n"));
    }
}

#[test]
fn a_unit_that_is_resized_takes_its_size_from_its_properties() {
    const PROPERTIES: &str = "in property <length> unit_width: 4px; \
         in property <length> unit_height: 3px;";
    const BOUND: &str = "width: root.unit_width; height: root.unit_height;";
    let width = "a.slint: AUnit has a width that a resize cannot change";
    let height = "a.slint: AUnit has a height that a resize cannot change";
    let cases: &[(String, &[&str])] = &[
        (format!("{PROPERTIES} {BOUND}"), &[]),
        ("width: 4px; height: 3px;".into(), &[]),
        (format!("{PROPERTIES} width: 4px; height: 3px;"), &[width, height]),
        (
            format!("{PROPERTIES} width: root.unit_width; height: 3px;"),
            &[height],
        ),
        (PROPERTIES.into(), &[width, height]),
        (
            format!("{PROPERTIES} Rectangle {{ {BOUND} }}"),
            &[width, height],
        ),
        (
            format!("area := Rectangle {{ }} {PROPERTIES} {BOUND}"),
            &[],
        ),
        (
            format!("{} {BOUND}", PROPERTIES.replace("in property", "property")),
            &[width, height],
        ),
    ];
    for (body, expected) in cases {
        let slint = format!("export component AUnit inherits Window {{ {body} }}");
        let statements = own_statements(&slint, "AUnit");
        assert_eq!(
            size_problems("a.slint", "AUnit", &statements),
            *expected,
            "{body}"
        );
    }
}

#[test]
fn unit_tests_resize_windows_only_through_the_macro() {
    let cases = [
        ("ui.window().set_size(size);", Some("window().set_size(")),
        (
            "ui.window()\n    .set_size(size);",
            Some("window().set_size("),
        ),
        ("window.set_size(size);", Some("window.set_size(")),
        (
            "send(WindowEvent::Resized { size });",
            Some("WindowEvent::Resized"),
        ),
        ("pleochroma_cut_ui_units::resize!(ui, 4.0, 3.0);", None),
        ("ui.set_size(size); model.set_size(0.35);", None),
        ("// ui.window().set_size(size);", None),
    ];
    for (text, form) in cases {
        let expected: Vec<_> = form
            .into_iter()
            .map(|form| format!("a.rs: resizes a window with {form}"))
            .collect();
        let code = sample("a.rs", text).code();
        assert_eq!(direct_resizes("a.rs", &code), expected, "{text}");
    }

    let problems: Vec<_> = sources(UNIT_TESTS, "rs")
        .iter()
        .flat_map(|file| direct_resizes(file.path(), &file.code()))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

/// Finds the arguments of a builder method. Delimiters in strings and comments are masked.
fn call_args<'a>(source: &'a SourceText, code: &str, method: &str) -> Option<&'a str> {
    let (_, after) = names_before(code, method).find(|(before, after)| {
        before.trim_end().ends_with('.') && after.trim_start().starts_with('(')
    })?;
    let args = after.trim_start().strip_prefix('(')?;
    let start = code.len() - args.len();
    let mut depth = 1;
    for (offset, ch) in args.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => {
                depth -= 1;
                if depth == 0 {
                    let start_char = code[..start].chars().count();
                    let end_char = start_char + args[..offset].chars().count();
                    let byte_at = |index| {
                        source.text().char_indices().nth(index)
                            .map_or_else(|| source.text().len(), |(byte, _)| byte)
                    };
                    return Some(&source.text()[byte_at(start_char)..byte_at(end_char)]);
                }
            }
            _ => {}
        }
    }
    None
}

fn compile_problems(app: &str, units: &str) -> Vec<String> {
    let app = sample("build.rs", app);
    let app_code = app.code();
    let units = sample("build.rs", units);
    let units_code = units.code();

    ["with_style", "with_library_paths", "with_edition"]
        .into_iter()
        .filter(|method| {
            call_args(&app, &app_code, method).map(flat)
                != call_args(&units, &units_code, method).map(flat)
        })
        .map(|method| format!("the build scripts differ in {method}"))
        .collect()
}

#[test]
fn units_are_compiled_like_the_app() {
    let base = r#"config.with_style("fluent-dark".to_string()).with_library_paths(kit::paths())"#;
    let spaced = "config\n.with_style(\n\"fluent-dark\".to_string()\n)\n.with_library_paths(kit::paths())";
    let edition = format!("{base}.with_edition(edition())");
    let debug = format!("{base}.with_debug_info(true)");
    let cases: &[(&str, &[&str])] = &[
        (base, &[]),
        (spaced, &[]),
        (&base.replace("fluent-dark", "material"), &["the build scripts differ in with_style"]),
        (".with_library_paths(kit::paths())", &["the build scripts differ in with_style"]),
        (r#".with_style("fluent-dark".to_string())"#, &["the build scripts differ in with_library_paths"]),
        (&edition, &["the build scripts differ in with_edition"]),
        (&debug, &[]),
    ];
    for &(units, expected) in cases {
        assert_eq!(compile_problems(base, units), expected, "{units}");
    }
    assert_eq!(compile_problems(&edition, &edition), [] as [String; 0]);
    assert_eq!(
        compile_problems(
            r#"let note = "Größe"; config.with_style("éclat (sombre)".to_string())"#,
            r#"let note = "石"; config.with_style("éclat (clair)".to_string())"#,
        ),
        ["the build scripts differ in with_style"],
    );
    let app = source("build.rs").code_and_strings();
    let units = source("test-support/ui-units/build.rs").code_and_strings();
    let problems = compile_problems(&app, &units);
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}

fn backend_starts(path: &str, code: &str) -> Vec<String> {
    if path == THREAD || path.starts_with("src/harness_") {
        return Vec::new();
    }
    let names: Vec<_> = code
        .split(|ch| !name_character(ch))
        .filter(|name| !name.is_empty())
        .collect();
    let forms = [
        ("init_no_event_loop", names.contains(&"init_no_event_loop")),
        ("init_integration_test", names.iter().any(|name| {
            *name == "init_integration_test" || name.starts_with("init_integration_test_")
        })),
        ("init_backend", names.contains(&"init_backend")),
        ("Harness::new", names_before(code, "Harness")
            .any(|(_, after)| new_arguments(after).is_some())),
    ];
    forms.into_iter().filter(|&(_, found)| found)
        .map(|(form, _)| format!("{path}: starts a Slint backend with {form}"))
        .collect()
}

#[test]
fn only_the_helper_starts_a_backend() {
    let integration = "init_integration_test_with_mock_time();";
    let backend = "uiprobe::backend::init_backend();";
    let no_loop = "i_slint_backend_testing::init_no_event_loop();";
    let harness = "Harness::new()";
    let comment = format!("// {backend} {no_loop} {integration} {harness}");
    let string = format!("let example = \"{backend} {no_loop} {integration} {harness}\";");
    let cases = [
        ("tests/ui_units/a.rs", backend, Some("init_backend")),
        ("tests/ui_units/a.rs", no_loop, Some("init_no_event_loop")),
        ("tests/ui_units/a.rs", integration, Some("init_integration_test")),
        ("tests/ui_units/a.rs", harness, Some("Harness::new")),
        ("tests/ui_units/a.rs", "Harness\n :: new\n()", Some("Harness::new")),
        ("tests/ui_units/a.rs", &comment, None),
        ("tests/ui_units/a.rs", &string, None),
        ("src/gui/a.rs", backend, Some("init_backend")),
        ("src/harness_kit/a.rs", backend, None),
        (THREAD, no_loop, None),
        ("test-support/ui-units/src/drive.rs", no_loop, Some("init_no_event_loop")),
    ];
    for (path, text, form) in cases {
        let expected: Vec<_> = form.into_iter()
            .map(|form| format!("{path}: starts a Slint backend with {form}"))
            .collect();
        assert_eq!(backend_starts(path, &sample(path, text).code()), expected, "{text}");
    }

    let problems: Vec<_> = [UNIT_TESTS, "src", UNIT_SRC]
        .into_iter()
        .flat_map(|dir| sources(dir, "rs"))
        .flat_map(|file| backend_starts(file.path(), &file.code()))
        .collect();
    assert!(problems.is_empty(), "{}", problems.join("\n"));
    let thread = source(THREAD).code();
    assert!(names_before(&thread, "init_no_event_loop").next().is_some(), "{THREAD}");
}
