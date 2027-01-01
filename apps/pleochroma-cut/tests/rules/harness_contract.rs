//! Source facts shared by the UI test harnesses.

use pleochroma_cut_test_support::app_source::{production_sources, read, source, sources};
use pleochroma_rules::{Breach, SourceText, flat};

use super::{hits, known::assert_known, name_character};

mod coverage;
mod kit;
mod routes;
mod scenarios;

#[test]
fn a_file_that_should_be_harness_only_ships_nothing() {
    let harness_files: Vec<_> = production_sources()
        .into_iter()
        .filter(|file| file.path().starts_with("src/harness_"))
        .map(|file| file.path().to_owned())
        .collect();
    assert!(harness_files.is_empty(), "harness files in the shipped app: {harness_files:?}");

    let lib = source("src/lib.rs");
    let lines: Vec<_> = lib.text().lines().map(str::trim).collect();
    for (name, attribute) in [
        ("harness_effects", r#"#[cfg(any(test, feature = "ui-harness"))]"#),
        ("harness_lessons", r#"#[cfg(any(test, feature = "ui-harness"))]"#),
        ("harness_privacy", r#"#[cfg(any(test, feature = "ui-harness"))]"#),
        ("harness_kit", r#"#[cfg(feature = "ui-harness")]"#),
        ("harness_routes", r#"#[cfg(feature = "ui-harness")]"#),
        ("harness_support", r#"#[cfg(feature = "ui-harness")]"#),
    ] {
        let declaration = format!("pub mod {name};");
        assert!(
            lines.windows(2).any(|pair| pair[0] == attribute && pair[1] == declaration),
            "{name} must have gate {attribute}",
        );
    }

    let plain = lines.windows(2)
        .position(|pair| {
            pair == [r#"#[cfg(all(test, not(feature = "ui-harness")))]"#, "mod harness_support {"]
        })
        .expect("the plain test build mounts the window-free harness seams");
    for name in [
        "delivery_desk", "fault_guard", "holds", "messages", "thread_fault", "thread_gate", "view_work",
    ] {
        let declaration = format!("mod {name};");
        let mounted = lines[plain + 2..].iter().copied()
            .take_while(|line| *line != "}")
            .any(|line| line == declaration);
        assert!(mounted, "plain test module {name} is missing");
    }
}

fn step_line(script: &str, step: &str) -> Option<String> {
    let mut command = String::new();
    for line in script.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let continued = line.strip_suffix('\\');
        let part = continued.map_or(line, str::trim_end);
        if !command.is_empty() {
            command.push(' ');
        }
        command.push_str(part);
        if continued.is_some() {
            continue;
        }

        let mut words = command.split_ascii_whitespace();
        if words.next() == Some("test_step") && words.next() == Some(step) {
            return Some(command);
        }
        command.clear();
    }
    None
}

#[test]
fn the_round_runs_the_harness_unit_tests() {
    let script = read("../../scripts/run_all_checks.sh");
    let step = step_line(&script, "ui-lib").expect("the check round must run ui-lib");
    for flag in ["cargo test -p pleochroma-cut", "--features ui-harness", "--profile harness", "--lib", "--no-fail-fast"] {
        assert!(step.contains(flag), "ui-lib is missing {flag}: {step}");
    }
    assert!(step.ends_with("-- harness_"), "ui-lib must filter for harness tests: {step}");
    // The filter takes in the table check of the lessons, which also checks the routes there.
    let tables = source("src/harness_lessons/pure_tables_tests.rs");
    assert!(tables.code().contains("fn every_guide_passes_the_table_checks("));

    let sample = r"test_step ui-lib cargo test \
        --lib \
        -- harness_";
    assert_eq!(
        step_line(sample, "ui-lib").as_deref(),
        Some("test_step ui-lib cargo test --lib -- harness_"),
    );
    assert_eq!(step_line(sample, "ui"), None);
    assert_eq!(step_line("# test_step ui-lib cargo test --lib", "ui-lib"), None);
    assert_eq!(step_line("", "ui-lib"), None);
}

#[test]
fn the_harness_modules_say_how_they_are_built() {
    let said = |path: &str| {
        let comments: Vec<_> = source(path).comments().into_iter().map(|c| c.text).collect();
        flat(&comments.join(" ")).to_lowercase()
    };
    for path in [
        "src/harness_effects.rs",
        "src/harness_lessons.rs",
        "src/harness_privacy.rs",
    ] {
        assert!(said(path).contains("for tests and for the harness only"), "{path}");
    }
    assert_eq!(said("src/lib.rs").matches("for tests and the harness").count(), 3);
    assert!(!said("src/harness_kit/effects.rs").contains("feature gate"));
}

struct Contract {
    name: &'static str,
    forms: &'static [&'static str],
    allowed: &'static [&'static str],
}

const CONTRACTS: &[Contract] = &[
    Contract {
        name: "harness_designs",
        forms: &["sample_designs("],
        allowed: &["src/harness_kit/fixtures.rs"],
    },
    Contract {
        name: "harness_discarded-wait",
        forms: &[
            "let _ = wait_until",
            "let _ = crate::support::app::wait_until",
            "let _ = ctx.wait_for",
            "let _ = wait_open",
            "let _ = Sc::wait",
            "let _ = Self::wait",
        ],
        allowed: &[],
    },
    Contract {
        name: "harness_credit",
        forms: &["record_callback(", "record_activation("],
        allowed: &["src/harness_kit/"],
    },
    // A row that only reached its callback claims no effect, and only the direct-invoke rows
    // end so. The form names the binding, because an armed fault's `reached` is asked anywhere.
    Contract {
        name: "harness_reached",
        forms: &["credit.reached()"],
        allowed: &["tests/ui_harness/scenarios/coverage.rs", "src/harness_kit/"],
    },
    Contract {
        name: "harness_keys",
        forms: &["WindowEvent::KeyPressed"],
        allowed: &[
            "src/harness_kit/driving/",
            "tests/tutorial_videos/operator.rs",
            "tests/tutorial_videos/debug_driver.rs",
        ],
    },
    Contract {
        name: "harness_dialogs",
        forms: &["take_picker_failures("],
        allowed: &[
            "src/harness_kit/",
            "src/harness_support.rs",
            "tests/ui_harness/scenarios/coverage.rs",
            "tests/ui_harness/scenarios/coverage/rows_window_safety.rs",
        ],
    },
];

fn contract_breaches(sources: &[SourceText]) -> Vec<Breach> {
    let mut breaches = Vec::new();
    for contract in CONTRACTS {
        for source in sources {
            if !contract.allowed.iter().any(|&allowed| {
                if allowed.ends_with('/') {
                    source.path().starts_with(allowed)
                } else {
                    source.path() == allowed
                }
            }) {
                breaches.extend(hits(contract.name, source, contract.forms));
            }
        }
    }
    breaches
}

fn harness_sources() -> Vec<SourceText> {
    let mut files: Vec<_> = sources("src", "rs").into_iter()
        .filter(|file| file.path().starts_with("src/harness_"))
        .collect();
    for folder in ["tests/ui_harness", "tests/ui_screens", "tests/tutorial_videos"] {
        files.extend(sources(folder, "rs"));
    }
    files
}

#[test]
fn the_harness_keeps_its_contract() {
    for contract in CONTRACTS {
        let path = "tests/ui_harness/a.rs";
        let code = contract.forms.join("\n");
        let sample = SourceText::new(path, &code).expect("a Rust source sample");
        let breaches = contract_breaches(&[sample]);
        assert_eq!(breaches.len(), contract.forms.len(), "{code}");
        assert!(breaches.iter().all(|breach| breach.rule == contract.name && breach.path == path));

        let inert = contract.forms.iter()
            .map(|form| format!("// {form}\nlet description = {form:?};"))
            .collect::<Vec<_>>().join("\n");
        let sample = SourceText::new(path, &inert).expect("a Rust source sample");
        assert!(contract_breaches(&[sample]).is_empty(), "{inert}");

        for allowed in contract.allowed {
            let path = if allowed.ends_with('/') {
                format!("{allowed}a.rs")
            } else {
                (*allowed).to_owned()
            };
            let sample = SourceText::new(&path, &code).expect("an allowed Rust source sample");
            assert!(contract_breaches(&[sample]).is_empty(), "{path}: {code}");
        }
    }
    let long = SourceText::new(
        "tests/ui_harness/a.rs",
        "let _ = crate::support::app::wait_until(d, || true);",
    )
    .expect("a Rust source sample");
    let breaches = contract_breaches(&[long]);
    assert!(matches!(breaches.as_slice(), [breach] if breach.rule == "harness_discarded-wait"));

    let beside = SourceText::new(
        "tests/ui_harness/scenarios/coverage/reach_presses.rs",
        "let _ = take_picker_failures();",
    ).expect("a Rust source next to the allowed file");
    let breaches = contract_breaches(&[beside]);
    assert!(matches!(breaches.as_slice(), [breach] if breach.rule == "harness_dialogs"));

    let breaches = contract_breaches(&harness_sources());
    for contract in CONTRACTS {
        assert_known(contract.name, &breaches);
    }
}

const OWNER_PREFIXES: &[&str] = &[
    "hold_", "fail_next_", "refuse_next_", "panic_next_", "set_next_", "force_",
];

fn ownerless_seams(source: &SourceText) -> Vec<String> {
    let code = source.code();
    let mut names = Vec::new();
    for (at, _) in code.match_indices("pub") {
        if code[..at].chars().next_back().is_some_and(name_character) {
            continue;
        }
        let after_pub = &code[at + "pub".len()..];
        if !after_pub.starts_with(char::is_whitespace) {
            continue;
        }
        let Some(after_fn) = after_pub.trim_start().strip_prefix("fn")
            .filter(|rest| rest.starts_with(char::is_whitespace)) else {
            continue;
        };
        let declaration = after_fn.trim_start();
        let name_end = declaration.find(|ch| !name_character(ch)).unwrap_or(declaration.len());
        let (name, signature) = declaration.split_at(name_end);
        if OWNER_PREFIXES.iter().any(|&prefix| name.starts_with(prefix)) && !has_return_type(signature) {
            names.push(name.to_owned());
        }
    }
    names
}

fn has_return_type(signature: &str) -> bool {
    let (mut angles, mut parens) = (0_usize, 0_usize);
    let mut previous = '\0';
    for (at, ch) in signature.char_indices() {
        match ch {
            '<' if parens == 0 => angles += 1,
            '>' if parens == 0 && previous != '-' => angles = angles.saturating_sub(1),
            '(' if angles == 0 => parens += 1,
            ')' if parens > 0 => {
                parens -= 1;
                if parens == 0 {
                    return signature[at + 1..].trim_start().starts_with("->");
                }
            }
            '{' | ';' if parens == 0 && angles == 0 => return false,
            _ => {}
        }
        previous = ch;
    }
    false
}

#[test]
fn every_seam_is_a_guard() {
    for (code, expected) in [
        ("pub fn hold_x() {}", &["hold_x"][..]),
        ("pub fn hold_x() -> SwitchHold {", &[][..]),
        ("pub fn fail_next_y(\n    a: u8,\n) {", &["fail_next_y"][..]),
        ("pub(crate) fn hold_z() {}", &[][..]),
        ("fn hold_q() {}", &[][..]),
        ("pub fn holds() {}", &[][..]),
        ("pub fn force_case(callback: fn() -> bool) {}", &["force_case"][..]),
        ("pub fn hold_case<F: Fn() -> bool>(f: F) -> Hold {}", &[][..]),
    ] {
        let sample = SourceText::new("src/harness_support/a.rs", code).expect("a Rust source sample");
        assert_eq!(ownerless_seams(&sample), expected, "{code}");
    }

    let mut seams = sources("src/harness_support", "rs");
    seams.push(source("src/harness_support.rs"));
    let ownerless: Vec<_> = seams.iter().flat_map(|file| {
        ownerless_seams(file).into_iter().map(move |name| format!("{}: {name}", file.path()))
    }).collect();
    assert!(ownerless.is_empty(), "seams without owners: {}", ownerless.join("\n"));
}
