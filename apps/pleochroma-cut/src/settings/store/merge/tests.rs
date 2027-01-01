use super::{
    HeldRecord, RecordList, Saved, SettingsWriteError, check_revision, encode, is_elsewhere,
    lists, merge_document, records::Named,
};
use crate::settings::model::{RemoteEndpoint, WorkerSettings};
use std::{collections::BTreeSet, io};
use toml::{Table, Value};

mod record_lists;

fn doc(text: &str) -> Value {
    Value::Table(toml::from_str(text).expect("a table"))
}

#[test]
fn a_document_that_could_not_be_read_again_is_not_written() {
    let text = encode(&doc("[settings]\nexposure = 2.5\n")).expect("written");
    assert!(text.contains("exposure = 2.5"), "{text}");
    let refused = encode(&doc("presets = false\n")).expect_err("wrong shape");
    assert_eq!(refused.kind(), io::ErrorKind::InvalidData);
    assert_eq!(
        refused.to_string(),
        "The merged settings could not be read."
    );
    let scalar = encode(&Value::Integer(7)).expect_err("no table");
    assert_eq!(scalar.kind(), io::ErrorKind::InvalidData);
}

#[test]
fn the_old_list_stays_until_there_is_a_coordinator() {
    let base = doc("[settings]\nexposure = 1.0\n");
    let changed = doc("[settings]\nexposure = 2.0\n");
    let raw = doc("[settings]\nexposure = 1.0\n\
         remote_workers = [{ address = \"a.lan:7878\", cert_dir = 5 }]\n");
    let with_remote = |exposure: &str, fixed: bool| {
        doc(&format!(
            "[settings]\nexposure = {exposure}\nremote = {{ fixed_name = {fixed} }}\n"
        ))
    };
    let merge = |local: &Value, current: &Value| {
        merge_document(&base, local, current, &raw).expect("merged").0
    };
    let remote = |merged: &Value| merged["settings"].get("remote").cloned();
    let list = |merged: &Value| merged["settings"].get("remote_workers").is_some();

    let merged = merge(&changed, &base);
    assert_eq!(merged["settings"]["exposure"].as_float(), Some(2.0));
    assert!(list(&merged));
    assert_eq!(remote(&merged), None);

    let current = with_remote("1.0", false);
    let merged = merge(&changed, &current);
    assert_eq!(merged["settings"]["exposure"].as_float(), Some(2.0));
    assert!(!list(&merged));
    assert_eq!(remote(&merged), current["settings"].get("remote").cloned());

    let local = with_remote("2.0", true);
    let merged = merge(&local, &base);
    assert!(!list(&merged));
    assert_eq!(remote(&merged), local["settings"].get("remote").cloned());

    assert_eq!(merge(&base, &base), raw);
}

#[test]
fn a_record_list_reads_what_has_a_name() {
    assert_eq!(Named::parse(None, true).keys().count(), 0);
    let scalar = Value::Integer(1);
    assert_eq!(Named::parse(Some(&scalar), false).keys().count(), 0);
    let list = doc("rigs = [{ name = \"Rig 1\" }, { stone_n = 1.5 }, 5]\n");
    let named = Named::parse(list.get("rigs"), false);
    assert_eq!(named.keys().collect::<Vec<_>>(), ["Rig 1"]);
}

/// A settings document that is not a table is a typed `Io` error the writer reports and
/// retries, not an `expect` panic inside the merge.
#[test]
fn a_document_that_is_not_a_table_is_an_error_not_a_panic() {
    let table = Value::Table(Table::new());
    let scalar = Value::Integer(7);
    let documents = [
        (&scalar, &table, &table, &table),
        (&table, &scalar, &table, &table),
        (&table, &table, &scalar, &table),
        (&table, &table, &table, &scalar),
    ];
    for (base, local, current, raw) in documents {
        match merge_document(base, local, current, raw) {
            Err(SettingsWriteError::Io(error)) => {
                assert_eq!(error.kind(), io::ErrorKind::InvalidData);
                assert!(error.to_string().contains("not a table"), "{error}");
            }
            other => panic!("expected an invalid-data error, got {other:?}"),
        }
    }
    assert!(merge_document(&table, &table, &table, &table).is_ok());
}

fn texts(entries: &[&str]) -> Vec<String> {
    entries.iter().map(|&entry| entry.to_owned()).collect()
}

#[test]
fn the_merged_recent_list_keeps_the_order_of_use_and_the_cap() {
    let ten: Vec<String> = (0..10).map(|n| format!("f{n}")).collect();
    let ten: Vec<&str> = ten.iter().map(String::as_str).collect();
    let after_ten: Vec<&str> = std::iter::once("x").chain(ten[..9].iter().copied()).collect();
    let now_ten: Vec<&str> = std::iter::once("y").chain(ten[..9].iter().copied()).collect();
    let merged_ten: Vec<&str> = ["x", "y"]
        .into_iter()
        .chain(ten[..8].iter().copied())
        .collect();
    let rows: [[&[&str]; 4]; 9] = [
        [&[], &[], &[], &[]],
        [&["a", "b"], &["x", "a", "b"], &["y", "a", "b"], &["x", "y", "a", "b"]],
        [&["a", "b"], &["x", "a", "b"], &["a", "b"], &["x", "a", "b"]],
        [&["a", "b"], &["x", "a", "b"], &["x", "a", "b"], &["x", "a", "b"]],
        [
            &["a", "b", "c"],
            &["c", "a", "b"],
            &["y", "a", "b", "c"],
            &["c", "y", "a", "b"],
        ],
        [&["a", "b", "c"], &["a", "c"], &["y", "a", "b", "c"], &["y", "a", "c"]],
        [&["a", "b"], &["a"], &["b", "a"], &["b", "a"]],
        [&["s"], &["t", "s"], &["u", "v", "w"], &["t", "u", "v", "w"]],
        [&ten, &after_ten, &now_ten, &merged_ten],
    ];
    for (row, [before, after, now, expected]) in rows.into_iter().enumerate() {
        let merged = lists::merge_recent(&texts(before), &texts(after), &texts(now));
        assert_eq!(merged, texts(expected), "row {row}");
    }
}

#[test]
fn two_windows_that_spell_one_file_differently_leave_one_entry() {
    let merged = lists::merge_recent(
        &texts(&[]),
        &texts(&["/d/a.psdd"]),
        &texts(&["/d//a.psdd", "/d/b.psdd"]),
    );
    assert_eq!(merged, texts(&["/d/a.psdd", "/d/b.psdd"]));
}

#[test]
fn the_merged_set_applies_what_this_window_added_and_removed() {
    let set = |entries: &[&str]| BTreeSet::from_iter(texts(entries));
    let rows: [[&[&str]; 4]; 4] = [
        [&[], &[], &[], &[]],
        [&["a", "b"], &[], &["a", "b", "c"], &["c"]],
        [&["a"], &["a", "b"], &["a", "c"], &["a", "b", "c"]],
        [&["a", "b"], &["a"], &["b"], &[]],
    ];
    for (row, [before, after, now, expected]) in rows.into_iter().enumerate() {
        let merged = lists::merge_set(&set(before), &set(after), &set(now));
        assert_eq!(merged, set(expected), "row {row}");
    }
}

fn settings(keys: &str) -> Value {
    doc(&format!("[settings]\n{keys}\n"))
}

/// Base, local, current, raw when it is not current, and the merged keys.
type SettingsRow = (
    &'static str,
    &'static str,
    &'static str,
    Option<&'static str>,
    &'static str,
);

/// The rows of single values and tables.
fn value_rows() -> Vec<SettingsRow> {
    vec![
        ("x = 1", "x = 1", "x = 3", None, "x = 3"),
        ("x = 1", "x = 2", "x = 1", None, "x = 2"),
        ("x = 1", "x = 2", "x = 2", None, "x = 2"),
        ("x = 1", "x = 2", "x = 3", None, "x = 2"),
        ("x = 1", "", "x = 3", None, ""),
        ("", "x = 2", "x = 3", None, "x = 2"),
        (
            "t = { a = 1 }",
            "t = { a = 2 }",
            "t = { a = 1 }",
            Some("t = { a = 1, future = 7 }"),
            "t = { a = 2, future = 7 }",
        ),
        (
            "t = { a = 1, b = 1 }",
            "t = { a = 2, b = 1 }",
            "t = { a = 1, b = 3 }",
            Some("t = { a = 1, b = 3, future = 7 }"),
            "t = { a = 2, b = 3, future = 7 }",
        ),
        (
            "custom_quality = { samples = 64, width = 640 }",
            "custom_quality = { samples = 128, width = 640 }",
            "custom_quality = { samples = 64, width = 800 }",
            None,
            "custom_quality = { samples = 128, width = 640 }",
        ),
        (
            "render_body_color_variant = { key = 'a', label = 'A' }",
            "render_body_color_variant = { key = 'b', label = 'A' }",
            "render_body_color_variant = { key = 'a', label = 'C' }",
            None,
            "render_body_color_variant = { key = 'b', label = 'A' }",
        ),
        (
            "custom_quality = { samples = 64 }",
            "custom_quality = { samples = 128 }",
            "custom_quality = { samples = 64 }",
            Some("custom_quality = { samples = 64, future = 7 }"),
            "custom_quality = { samples = 128, future = 7 }",
        ),
        ("x = 1", "x = 1", "x = 1", None, "x = 1"),
        ("", "x = 2", "", None, "x = 2"),
        ("x = 1", "", "x = 1", None, ""),
    ]
}

/// The rows of the lists both windows extend.
fn list_rows() -> Vec<SettingsRow> {
    vec![
        (
            "recent_native_files = ['a']",
            "recent_native_files = ['x', 'a']",
            "recent_native_files = ['y', 'a']",
            None,
            "recent_native_files = ['x', 'y', 'a']",
        ),
        (
            "recent_native_files = ['a']",
            "recent_native_files = ['x', 'a']",
            "recent_native_files = 5",
            None,
            "recent_native_files = ['x']",
        ),
        (
            "recent_native_files = ['a']",
            "recent_native_files = ['x', 'a']",
            "recent_native_files = ['a', 5]",
            None,
            "recent_native_files = ['x', 'a']",
        ),
        (
            "suppressed_confirmations = ['a']",
            "suppressed_confirmations = []",
            "suppressed_confirmations = ['a', 'b']",
            None,
            "suppressed_confirmations = ['b']",
        ),
        (
            "tutorials_completed = ['a']",
            "tutorials_completed = ['a', 'b']",
            "tutorials_completed = ['a', 'c']",
            None,
            "tutorials_completed = ['a', 'b', 'c']",
        ),
        (
            "tutorials_completed = ['a']",
            "",
            "tutorials_completed = ['a', 'b']",
            None,
            "tutorials_completed = ['b']",
        ),
    ]
}

#[test]
fn each_kind_of_setting_is_merged_by_its_own_rule() {
    let rows = value_rows().into_iter().chain(list_rows());
    for (row, (base, local, current, raw, expected)) in rows.enumerate() {
        let (merged, saved) = merge_document(
            &settings(base),
            &settings(local),
            &settings(current),
            &settings(raw.unwrap_or(current)),
        )
        .expect("merged");
        assert_eq!(merged, settings(expected), "row {row}");
        assert_eq!(saved, Saved::default(), "row {row}");
    }
}

fn coordinator(cert_dir: &str, address: &str, cadence_ms: u32) -> Value {
    let endpoint = RemoteEndpoint::new(WorkerSettings {
        name: "w".into(),
        address: address.into(),
        cert_dir: cert_dir.into(),
        cadence_ms,
        ..Default::default()
    });
    Value::try_from(endpoint).expect("a coordinator")
}

#[test]
fn only_an_unknown_coordinator_is_elsewhere() {
    let x = coordinator("certs/x", "x:1", 250);
    let x_moved = coordinator("certs/x", "x:2", 250);
    let x_slower = coordinator("certs/x", "x:1", 900);
    let y = coordinator("certs/y", "y:1", 250);
    let m = coordinator("", "m:1", 250);
    let m_slower = coordinator("", "m:1", 900);
    let n = coordinator("", "n:1", 250);
    let (x, x_moved, x_slower, y) = (Some(&x), Some(&x_moved), Some(&x_slower), Some(&y));
    let (m, m_slower, n) = (Some(&m), Some(&m_slower), Some(&n));
    let rows = [
        (x, x_moved, x, false),
        (x, y, y, false),
        (x, None, x_moved, false),
        (x, x_moved, x_slower, false),
        (x, y, x_moved, false),
        (None, x, y, false),
        (x, None, y, true),
        (x, x_moved, y, true),
        (x, x_moved, None, true),
        (x, None, None, false),
        (m, m_slower, n, true),
        (m, n, m_slower, false),
    ];
    for (row, (base, local, current, expected)) in rows.into_iter().enumerate() {
        assert_eq!(is_elsewhere(base, local, current), expected, "row {row}");
    }
}

#[test]
fn every_save_error_says_what_to_do_and_names_no_key() {
    assert_eq!(
        SettingsWriteError::Conflict.to_string(),
        "The remote coordinator was changed meanwhile, by another window of Pleochroma Cut or \
         by another step in this one. This window uses the stored one now. Look at it, and \
         save again if you still want your change."
    );
    assert_eq!(
        SettingsWriteError::NotSaved(vec!["A.".into(), "B.".into()]).to_string(),
        "A. B."
    );
    let held = HeldRecord {
        list: RecordList::Presets,
        before: None,
        after: "Bench".into(),
    };
    assert_eq!(
        held.sentence(),
        "The saved lighting \"Bench\" is not saved: another window of Pleochroma Cut has \
         stored another one under this name. Give yours another name."
    );
}

#[test]
fn a_file_that_changed_during_the_save_is_an_io_error_and_no_clash() {
    const CHANGED: &str = "The settings file changed while it was being saved.";
    type Row<'a> = (Option<&'a [u8]>, Option<&'a [u8]>, bool);
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("settings.toml");
    let rows: [Row<'_>; 5] = [
        (Some(b"a"), Some(b"a"), true),
        (None, None, true),
        (Some(b"b"), Some(b"a"), false),
        (None, Some(b"a"), false),
        (Some(b"a"), None, false),
    ];
    for (row, (file, revision, unchanged)) in rows.into_iter().enumerate() {
        match file {
            Some(bytes) => std::fs::write(&path, bytes).expect("written"),
            None => {
                let _ = std::fs::remove_file(&path);
            }
        }
        match check_revision(&path, revision) {
            Ok(()) => assert!(unchanged, "row {row}"),
            Err(SettingsWriteError::Io(error)) => {
                assert!(!unchanged, "row {row}");
                assert_eq!(error.to_string(), CHANGED, "row {row}");
            }
            other => panic!("row {row}: {other:?}"),
        }
    }
    std::fs::remove_file(&path).expect("removed");
    std::fs::create_dir(&path).expect("a folder in its place");
    let answer = check_revision(&path, None);
    assert!(
        matches!(&answer, Err(SettingsWriteError::Io(error)) if error.to_string() != CHANGED),
        "{answer:?}"
    );
}
