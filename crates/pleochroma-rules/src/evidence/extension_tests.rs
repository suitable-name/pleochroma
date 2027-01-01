//! A ledger over several packages with a page target, and what it asks of replaced records.

use std::path::PathBuf;

use super::{
    fixture::changed,
    inventory::{self, Manifest},
    records::{self, Demands, Ledger},
    source::Sources,
};

const PAGE_PACKAGE: &str = r#"[package]
name = "fixture-web"

[features]
ui-harness = ["dep:probe", "fixture-core/native"]

[[test]]
name = "page"
path = "tests/page/main.rs"
required-features = ["ui-harness"]

[[test]]
name = "windows"
path = "tests/windows/main.rs"
harness = false
"#;
const CORE_PACKAGE: &str = "[package]\nname = \"fixture-core\"\n";

const PAGE_ROOT: &str = "apps/fixture-web/tests/page/main.rs";
const PAGE_FILE: &str = "apps/fixture-web/tests/page/dialog.rs";
const PAGE_ROOT_TEXT: &str = "#![cfg(not(target_arch = \"wasm32\"))]\nmod dialog;\nmod other;\n";
const PAGE: &str = r"
#[test]
fn the_dialog_saves() {
    assert_eq!(saved(), 1);
}

#[test]
fn the_dialog_cancels() {
    assert_eq!(saved(), 0);
}
";
const OTHER: &str = "#[test]\nfn the_dialog_saves() {\n    assert!(unrelated());\n}\n";
const WINDOWS: &str = "mod scenarios;\n";
const SCENARIOS: &str = r#"
fn all() -> Vec<Piece> {
    let table = Scenario { name: "opens", seed: first_run, run: opens };
    let computed = Piece::new("saves", first_run, saves);
    let inline = Piece::new("closes", first_run, |ctx| { assert!(ctx.closed()); });
    vec![table.into(), computed, inline]
}

fn opens() {
    assert!(window().is_open());
}

fn saves() {
    assert!(window().is_saved());
}
"#;
const RULE: &str = "#[cfg(test)]\nmod tests {\n    #[test]\n    fn rounds() {\n        \
    assert_eq!(rule(), 2);\n    }\n}\npub fn rule() {}\n";

const HIERARCHY: &str = "W1\t00000000000000c1 00000000000000c2";
const INVENTORY: &str = "\
00000000000000c1\tW1\tWEB-1\tdialog-saves\trequired\tThe dialog saves the value
00000000000000c1\tW1\tWEB-1\trule-rounds\trequired\tThe rule rounds
00000000000000c2\tW1\tWEB-2\tremote-worker\tsuperseded\tA remote worker is offered";

const SAVE_ID: &str = "00000000000000c1/dialog-saves (WEB-1)";

fn record(key: &str, package: &str, target: &str, features: &str, test: &str) -> Vec<String> {
    [
        "00000000000000c1",
        key,
        package,
        target,
        features,
        test,
        "crates/fixture-core/src/lib.rs::rule",
        "assert_eq!(saved(), 1)",
        "a saved dialog",
        "one value, counted by hand",
        "same:the count is read back",
        "the dialog drops the value",
        "reviewed",
    ]
    .iter()
    .map(ToString::to_string)
    .collect()
}

fn rows() -> [String; 3] {
    let page = record(
        "dialog-saves",
        "fixture-web",
        "test:page",
        "ui-harness",
        "dialog::the_dialog_saves",
    );
    let mut rule = record(
        "rule-rounds",
        "fixture-core",
        "lib",
        "default",
        "tests::rounds",
    );
    rule[7] = "assert_eq!(rule(), 2)".to_owned();
    let mut gone = vec!["-".to_owned(); 13];
    gone[0] = "00000000000000c2".to_owned();
    gone[1] = "remote-worker".to_owned();
    gone[10] = "record:00000000000000c1/dialog-saves".to_owned();
    gone[11] = "the owner removed remote workers in the browser".to_owned();
    gone[12] = "superseded".to_owned();
    [page.join("\t"), rule.join("\t"), gone.join("\t")]
}

fn sources() -> Sources {
    let mut sources = Sources::new(PathBuf::from("no-such-workspace"));
    for (path, text) in [
        ("apps/fixture-web/Cargo.toml", PAGE_PACKAGE),
        (PAGE_ROOT, PAGE_ROOT_TEXT),
        (PAGE_FILE, PAGE),
        ("apps/fixture-web/tests/page/other.rs", OTHER),
        ("apps/fixture-web/tests/windows/main.rs", WINDOWS),
        ("apps/fixture-web/tests/windows/scenarios.rs", SCENARIOS),
        ("crates/fixture-core/Cargo.toml", CORE_PACKAGE),
        ("crates/fixture-core/src/lib.rs", RULE),
    ] {
        sources.replace(path, text);
    }
    sources
}

fn manifest() -> Manifest {
    let leaves = inventory::hierarchy(HIERARCHY).expect("the fixture hierarchy");
    inventory::manifest(&leaves, INVENTORY, "WEB-").expect("the fixture inventory")
}

fn audit(rows: &[String], sources: &mut Sources) -> Result<Ledger, String> {
    records::audit(&manifest(), &Demands::new(), &rows.join("\n"), sources)
        .map_err(|problems| problems.join("\n"))
}

/// Refused with the scenario id and the missing behavior in the message.
fn refused(rows: &[String], sources: &mut Sources, why: &str) {
    let message = audit(rows, sources).expect_err(why);
    for part in [SAVE_ID, "The dialog saves the value", why] {
        assert!(message.contains(part), "{part} is not in: {message}");
    }
}

/// One ledger holds tests of two packages, a feature-gated page target and a
/// library; fails when a package or the target's feature list is not resolved.
#[test]
fn one_ledger_covers_several_packages() {
    let ledger = audit(&rows(), &mut sources()).expect("clean fixture");
    let packages: Vec<_> = ledger.reviewed.iter().map(|r| r.package.as_str()).collect();
    assert_eq!(packages, ["fixture-web", "fixture-core"]);
    assert_eq!(ledger.superseded.len(), 1);
}

/// A page target without its feature compiles no test.
#[test]
fn a_target_without_its_feature_is_refused() {
    let [page, rule, gone] = rows();
    let off = changed(&page, "\tui-harness\t", "\tdefault\t");
    refused(
        &[off, rule, gone],
        &mut sources(),
        "needs the feature ui-harness",
    );
}

/// A removed test is not replaced by the same name elsewhere, by its name in
/// a comment or by a copy of another test that keeps the total.
#[test]
fn a_substitute_for_a_removed_test_is_refused() {
    let without = changed(
        PAGE,
        "#[test]\nfn the_dialog_saves() {\n    assert_eq!(saved(), 1);\n}\n",
        "// fn the_dialog_saves() { assert_eq!(saved(), 1); }\n\
         #[test]\nfn a_copy_of_the_cancel_test() {\n    assert_eq!(saved(), 0);\n}\n",
    );
    let mut reader = sources();
    reader.replace(PAGE_FILE, &without);
    refused(&rows(), &mut reader, "no function the_dialog_saves");

    let [page, rule, gone] = rows();
    let elsewhere = changed(&page, "dialog::the_dialog_saves", "other::the_dialog_saves");
    refused(
        &[elsewhere, rule, gone],
        &mut sources(),
        "assertion not in the test",
    );
}

/// A renamed test with an updated record passes; with the old record it does
/// not.
#[test]
fn a_renamed_test_with_its_record_passes() {
    let renamed = changed(PAGE, "fn the_dialog_saves", "fn the_dialog_keeps_the_value");
    let mut reader = sources();
    reader.replace(PAGE_FILE, &renamed);
    refused(&rows(), &mut reader, "no function the_dialog_saves");

    let [page, rule, gone] = rows();
    let updated = changed(&page, "the_dialog_saves", "the_dialog_keeps_the_value");
    let ledger = audit(&[updated, rule, gone], &mut reader).expect("the updated record");
    assert_eq!(ledger.reviewed.len(), 2);
}

/// A guard the ledger has ruled out does not hide the assertions; any other
/// early return still does.
#[test]
fn only_a_ruled_out_guard_may_return_before_the_assertion() {
    let guarded = |guard: &str| {
        changed(
            PAGE,
            "    assert_eq!(saved(), 1);\n",
            &format!(
                "    let Some(app) = {guard}() else {{\n        return;\n    }};\n    \
                 assert_eq!(saved(), 1);\n"
            ),
        )
    };
    let mut reader = sources();
    reader.replace(PAGE_FILE, &guarded("web_app"));
    refused(&rows(), &mut reader, "early return");

    reader.rule_out_skip("web_app");
    audit(&rows(), &mut reader).expect("the ledger vouches for web_app");

    reader.replace(PAGE_FILE, &guarded("test_design"));
    refused(&rows(), &mut reader, "early return");
}

/// A superseded record names a standing record or the board node.
#[test]
fn a_superseded_record_names_its_replacement() {
    let manifest = manifest();
    let [_, _, gone] = rows();
    assert_eq!(records::replacements(&manifest, &gone), [] as [String; 0]);
    let board = changed(
        &gone,
        "record:00000000000000c1/dialog-saves",
        "board:0123456789abcdef",
    );
    assert_eq!(records::replacements(&manifest, &board), [] as [String; 0]);
    for (to, why) in [
        ("-", "names record:LEAF/KEY or board:ID"),
        ("board:later", "is not a board node id"),
        ("record:00000000000000c1/nothing", "does not exist"),
        (
            "record:00000000000000c2/remote-worker",
            "is superseded itself",
        ),
    ] {
        let row = changed(&gone, "record:00000000000000c1/dialog-saves", to);
        let problems = records::replacements(&manifest, &row);
        assert!(
            problems.len() == 1 && problems[0].contains(why),
            "{problems:?}"
        );
    }
}

/// A check of a target with its own `main` is found by the name it is
/// registered under, as a table entry, a constructor call or a closure.
#[test]
fn registered_checks_are_found_by_name() {
    let mut reader = sources();
    let target = reader
        .target("fixture-web", "test:windows", "default")
        .expect("the windows target");
    assert!(!target.libtest);
    for (name, assertion) in [
        ("opens", "is_open"),
        ("saves", "is_saved"),
        ("closes", "closed"),
    ] {
        let test = reader.test(&target, name).expect(name);
        assert!(test.body.iter().any(|token| token == assertion), "{name}");
    }
    let why = reader.test(&target, "exports").expect_err("not registered");
    assert!(why.contains("no check named exports"), "{why}");
}

/// A label of the ledger's own numbering stands at one leaf, and a number
/// without a scenario is named.
#[test]
fn a_ledger_checks_its_own_numbering() {
    let expected = ["WEB-1", "WEB-2", "WEB-3"].map(str::to_owned);
    assert_eq!(inventory::missing_labels(&manifest(), &expected), ["WEB-3"]);
    let twice = changed(INVENTORY, "\tWEB-2\t", "\tWEB-1\t");
    let leaves = inventory::hierarchy(HIERARCHY).expect("the fixture hierarchy");
    let problems = inventory::manifest(&leaves, &twice, "WEB-").expect_err("one leaf a label");
    assert!(
        problems[0].contains("WEB-1 names two leaves"),
        "{problems:?}"
    );
    inventory::manifest(&leaves, &twice, "WK-").expect("another numbering is not constrained");
}
