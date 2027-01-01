//! Single defects of the manifest, the records and the sources. Each message names its id.

use super::fixture::{
    A, B, CODE, CODE_FILE, CONTROL, CONTROL_TEST, INVENTORY, ROOT_FILE, SPLIT, SPLIT_TEST, audit,
    changed, records, sources,
};

/// The message of an audit that has to fail, holding every part of `parts`.
fn refused(inventory: &[&str], rows: &[String], code: &str, parts: &[&str]) {
    let mut sources = sources();
    sources.replace(CODE_FILE, code);
    let why = audit(inventory, rows, &mut sources).expect_err(parts[0]);
    for part in parts {
        assert!(why.contains(part), "{part} is not in: {why}");
    }
}

/// The control of every fixture below.
#[test]
fn the_known_good_fixture_passes() {
    let ledger = audit(&INVENTORY, &records(), &mut sources()).expect("clean fixture");
    let ids: Vec<_> = ledger.reviewed.iter().map(|row| row.id.as_str()).collect();
    assert_eq!(ids, [SPLIT, CONTROL]);
}

/// A count-only audit accepts a same-size duplicate plus omission.
#[test]
fn a_same_size_duplicate_and_omission_name_both_ids() {
    let [split, _] = records();
    let rows = [split.clone(), split];
    let duplicate = format!("duplicate record for {SPLIT}");
    let missing = format!("missing scenario {B}/cpu-only-has-no-gpu-samples");
    refused(&INVENTORY, &rows, CODE, &[&duplicate, &missing]);

    let inventory = [INVENTORY[0], INVENTORY[0]];
    let duplicate = format!("duplicate inventory scenario {SPLIT}");
    let missing = format!("source leaf {B} of T8.2-P3 has no scenario");
    refused(&inventory, &records(), CODE, &[&duplicate, &missing]);
}

/// A dropped, repeated or renamed scenario keeps its id in the message.
#[test]
fn dropped_and_renamed_scenarios_are_named() {
    let [split, control] = records();
    let missing = format!("missing scenario {B}/cpu-only-has-no-gpu-samples");
    refused(&INVENTORY, std::slice::from_ref(&split), CODE, &[&missing]);

    let renamed = changed(&control, "cpu-only-has-no-gpu-samples", "cpu-alone");
    let unknown = format!("unknown scenario {B}/cpu-alone");
    refused(&INVENTORY, &[split, renamed], CODE, &[&unknown, &missing]);
}

/// A test that cannot run, or does not assert, is not evidence.
#[test]
fn ineffective_tests_are_refused() {
    let marked = |attribute: &str| {
        changed(
            CODE,
            "    #[test]\n    fn both_engines_trace",
            &format!("    #[test]\n    {attribute}\n    fn both_engines_trace"),
        )
    };
    for (code, why) in [
        (marked("#[ignore]"), "is ignored"),
        (marked("#[cfg_attr(unix, ignore)]"), "is ignored"),
        (marked("#[cfg(feature = \"gpu\")]"), "is not compiled"),
        (marked("#[cfg(windows)]"), "is not compiled"),
        (
            changed(
                CODE,
                "    #[test]\n    fn both_engines_trace",
                "    fn both_engines_trace",
            ),
            "is not a #[test]",
        ),
        (
            changed(CODE, "fn both_engines_trace", "fn renamed"),
            "no function both_engines_trace",
        ),
        (
            changed(
                CODE,
                "assert!(served.cpu > 0);",
                "let _ = \"assert!(served.cpu > 0)\";",
            ),
            "assertion not in the test",
        ),
        (
            changed(
                CODE,
                "assert!(served.gpu > 0);",
                "if served.gpu == 0 { return; }\nassert!(served.gpu > 0);",
            ),
            "early return before the assertion",
        ),
        (
            changed(CODE, "pub fn serve()", "pub fn served()"),
            "no production symbol",
        ),
    ] {
        refused(&INVENTORY, &records(), &code, &[SPLIT, why]);
    }
}

/// A disconnected module or a missing feature compiles no test.
#[test]
fn unregistered_and_unavailable_tests_are_refused() {
    let mut reader = sources();
    reader.replace(ROOT_FILE, "// mod hybrid;\n");
    let why = audit(&INVENTORY, &records(), &mut reader).expect_err("unregistered");
    assert!(
        why.contains(SPLIT) && why.contains("not registered"),
        "{why}"
    );

    let [split, control] = records();
    let narrowed = changed(&split, "\tdefault\t", "\tnone\t");
    refused(
        &INVENTORY,
        &[narrowed, control],
        CODE,
        &[SPLIT, "is not compiled"],
    );
}

/// A correctly registered but unrelated test is not evidence.
#[test]
fn an_irrelevant_test_is_refused() {
    let [split, control] = records();
    let elsewhere = changed(
        &split,
        &format!("\t{SPLIT_TEST}\t"),
        &format!("\t{CONTROL_TEST}\t"),
    );
    refused(
        &INVENTORY,
        &[elsewhere, control],
        CODE,
        &[SPLIT, "assertion not in the test"],
    );
}

/// A check that an entirely CPU-rendered request passes is refused.
#[test]
fn a_hybrid_check_without_a_gpu_assertion_is_refused() {
    let [split, control] = records();
    let weak = changed(&split, "assert!(served.gpu > 0) ;; ", "");
    refused(
        &INVENTORY,
        &[weak, control],
        CODE,
        &[SPLIT, "lacks the demanded served.gpu"],
    );
}

/// Empty fields and a status that dodges the class are refused.
#[test]
fn empty_fields_and_unfitting_statuses_are_refused() {
    let [split, control] = records();
    for (from, to, why) in [
        ("a hybrid request", "", "empty field input"),
        ("samples of both engines", "-", "empty field expected"),
        ("reviewed", "superseded", "does not fit the class"),
    ] {
        let rows = [changed(&split, from, to), control.clone()];
        refused(&INVENTORY, &rows, CODE, &[A, why]);
    }
}
