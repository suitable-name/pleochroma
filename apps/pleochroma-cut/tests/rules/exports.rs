//! What Rust gets from the interface is listed in `ui/exports.slint`: every global of the
//! models is there, or has a reason to be read by Slint only.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::SourceText;

/// The globals of `ui/models` that Rust does not get, with the reason.
const SLINT_ONLY: &[(&str, &str)] = &[
    ("HelpTopics", "the topic ids of the help buttons, read by Slint"),
    ("FlatDraft", "the pure helpers of the Tier form's draft, called by Slint"),
    ("ConcaveDraft", "the pure helpers of the concave draft, called by Slint"),
];

/// The names between the braces of each `export { .. } from`, an `A as B` as `B`.
fn exported(source: &SourceText) -> Vec<String> {
    source
        .code()
        .split("export")
        .skip(1)
        .filter_map(|rest| rest.trim_start().strip_prefix('{')?.split_once('}'))
        .filter(|(_, after)| after.trim_start().starts_with("from"))
        .flat_map(|(list, _)| {
            list.split(',')
                .filter_map(|entry| entry.split_whitespace().next_back())
                .map(str::to_owned)
        })
        .collect()
}

/// One sentence for each global that is not exported and not excused, or both, for each
/// excuse that names no global or has no reason, and for each name exported twice.
fn problems(globals: &[String], exported: &[String], slint_only: &[(&str, &str)]) -> Vec<String> {
    let mut found = Vec::new();
    for global in globals {
        let listed = slint_only.iter().any(|&(name, _)| name == global);
        match (exported.contains(global), listed) {
            (false, false) => found.push(format!("{global}: neither exported nor listed")),
            (true, true) => found.push(format!("{global}: exported and listed")),
            _ => {}
        }
    }
    for &(name, reason) in slint_only {
        if !globals.iter().any(|global| global == name) {
            found.push(format!("{name}: no such global"));
        }
        if reason.trim().is_empty() {
            found.push(format!("{name}: no reason"));
        }
    }
    let mut twice: Vec<&String> = exported
        .iter()
        .enumerate()
        .filter(|&(at, name)| exported[..at].contains(name))
        .map(|(_, name)| name)
        .collect();
    twice.sort_unstable();
    twice.dedup();
    found.extend(
        twice
            .into_iter()
            .map(|name| format!("{name}: exported twice")),
    );
    found
}

/// The names of the globals that `file` declares.
fn declared_globals(file: &SourceText) -> Vec<String> {
    file.code()
        .split("export global ")
        .skip(1)
        .map(|rest| {
            rest.trim_start()
                .chars()
                .take_while(|&ch| ch.is_alphanumeric() || ch == '_' || ch == '-')
                .collect()
        })
        .collect()
}

#[test]
fn every_global_of_the_models_is_a_rust_type_or_says_why_not() {
    struct Case<'a> {
        exported: &'a [&'a str],
        slint_only: &'a [(&'a str, &'a str)],
        expected: &'a [&'a str],
    }
    let owned = |names: &[&str]| names.iter().map(|&name| name.to_owned()).collect::<Vec<_>>();
    let globals = owned(&["A", "B"]);
    let why = "read by Slint only";
    for case in [
        Case {
            exported: &["A"],
            slint_only: &[("B", why)],
            expected: &[],
        },
        Case {
            exported: &["A"],
            slint_only: &[],
            expected: &["B: neither exported nor listed"],
        },
        Case {
            exported: &["A", "B"],
            slint_only: &[("B", why)],
            expected: &["B: exported and listed"],
        },
        Case {
            exported: &["A", "B"],
            slint_only: &[("C", why)],
            expected: &["C: no such global"],
        },
        Case {
            exported: &["A", "A", "B"],
            slint_only: &[],
            expected: &["A: exported twice"],
        },
        Case {
            exported: &["A"],
            slint_only: &[("B", " ")],
            expected: &["B: no reason"],
        },
    ] {
        assert_eq!(
            problems(&globals, &owned(case.exported), case.slint_only),
            owned(case.expected),
            "{:?}",
            case.exported
        );
    }

    let sample = SourceText::new(
        "a.slint",
        r#"export { A, B } from "x.slint"; export { C as D } from "y.slint";"#,
    )
    .expect("a Slint sample");
    assert_eq!(exported(&sample), ["A", "B", "D"]);

    let globals: Vec<String> = sources("ui/models", "slint")
        .iter()
        .flat_map(declared_globals)
        .collect();
    assert!(globals.len() > 70, "only {} globals were read", globals.len());
    let found = problems(&globals, &exported(&source("ui/exports.slint")), SLINT_ONLY);
    assert!(found.is_empty(), "{}", found.join("\n"));

    let window = source("ui/app.slint").code();
    assert_eq!(window.matches("export * from").count(), 1);
    assert!(!window.contains("export {"));
}
