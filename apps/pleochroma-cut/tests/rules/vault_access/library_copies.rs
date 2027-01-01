//! Library copies use the vault SQL functions on the connection that reads the source.

use pleochroma_cut_test_support::app_source::{production_sources, source};
use pleochroma_rules::{SourceText, squeezed};

const COPY_SQL: &str = "VACUUM INTO ?1";
const EXPORT_SQL: &str = "VACUUM main INTO ?1";

/// Code before the one selected VACUUM, which must be the argument of this receiver's execute.
fn before_vacuum(body: &SourceText, sql: &str, receiver: &str) -> Option<String> {
    let literals = body.literals();
    let mut statements = literals.iter().filter(|literal| literal.text == sql);
    let at = statements.next()?.span.start;
    if statements.next().is_some() {
        return None;
    }
    let code = squeezed(&body.code_in(0..at));
    let before = code.strip_suffix(receiver)?;
    if before.ends_with(|ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.')) {
        return None;
    }
    Some(before.to_owned())
}

fn registered(code: &str, connection: &str) -> bool {
    let call = format!("register_sql_functions(&{connection})");
    code.match_indices(&call).any(|(at, _)| {
        !code[..at].ends_with(|ch: char| ch.is_ascii_alphanumeric() || matches!(ch, '_' | '.'))
    })
}

/// The GUI helper must register the functions on the same connection it returns.
fn registered_reader(code: &str) -> bool {
    code.split_once(
        "letconnection=Connection::open_with_flags(path,OpenFlags::SQLITE_OPEN_READ_ONLY)",
    )
    .is_some_and(|(_, after)| registered(after, "connection") && after.ends_with("Ok(connection)"))
}

#[test]
fn the_copy_rule_checks_connection_and_order() {
    for (text, breach) in [
        (r#"fn f() { c.execute("VACUUM INTO ?1", []); }"#, true),
        (
            r#"fn f() { register_sql_functions(&c); c.execute("VACUUM INTO ?1", []); }"#,
            false,
        ),
        ("// VACUUM\nfn f() {}", false),
        (
            r#"fn f() { c.execute("VACUUM INTO ?1", []); register_sql_functions(&c); }"#,
            true,
        ),
        (
            r#"fn f() { register_sql_functions(&other); c.execute("VACUUM INTO ?1", []); }"#,
            true,
        ),
        (
            r#"fn f() { /* register_sql_functions(&c); */ c.execute("VACUUM INTO ?1", []); }"#,
            true,
        ),
        (
            r#"fn f() { register_sql_functions(&c); another_c.execute("VACUUM INTO ?1", []); }"#,
            true,
        ),
    ] {
        let sample = SourceText::new("a.rs", text).expect("a Rust sample");
        let copies = sample
            .literals()
            .iter()
            .any(|literal| literal.text == COPY_SQL);
        let before = before_vacuum(&sample, COPY_SQL, "c.execute(");
        let safe = before.is_some_and(|code| registered(&code, "c"));
        assert_eq!(copies && !safe, breach, "{text}");
    }
}

/// Library copies rebuild indexes that call the vault's SQL functions.
#[test]
fn every_copy_of_a_library_knows_its_functions() {
    const GUI: &str = "src/gui/main_window/library_session.rs";
    const VAULT: &str = "../../crates/pleochroma-vault/src/test_designs.rs";
    let harness = source("src/harness_kit/library_source.rs").without_test_items(&[]);
    let vault = source(VAULT).without_test_items(&[]);

    // Check both actual VACUUM sites and reject any new uninspected site in the app.
    let mut sites = Vec::new();
    for file in production_sources().iter().chain([&harness, &vault]) {
        for literal in file.literals() {
            if literal.text.to_ascii_uppercase().contains("VACUUM") {
                sites.push((file.path().to_owned(), literal.text));
            }
        }
    }
    sites.sort_unstable();
    assert_eq!(
        sites,
        [
            (VAULT.to_owned(), COPY_SQL.to_owned()),
            (GUI.to_owned(), EXPORT_SQL.to_owned())
        ]
    );

    let copy =
        crate::settle::body(&harness, "fn copy_database_observed(").expect("the harness copy");
    assert!(squeezed(&copy).contains(
        "pleochroma_vault::test_designs::snapshot_library_observed(original,target,observe)?"
    ));

    let snapshot = vault
        .block_after("fn snapshot_library_observed(")
        .expect("the vault snapshot");
    let snapshot = SourceText::new(VAULT, &snapshot).expect("the vault snapshot source");
    let before = before_vacuum(&snapshot, COPY_SQL, "source.execute(")
        .expect("the vault must copy on its source connection");
    let (_, after_open) = before
        .split_once(
            "letmutsource=Connection::open_with_flags(original,OpenFlags::SQLITE_OPEN_READ_ONLY)",
        )
        .expect("the vault opens a read-only source");
    assert!(registered(after_open, "source"), "{}", snapshot.text());

    let gui = source(GUI);
    let reader = gui
        .block_after("fn open_reader(")
        .expect("the GUI copy reader");
    let reader = SourceText::new(GUI, &reader).expect("the GUI reader source");
    let reader = squeezed(&reader.code());
    assert!(registered_reader(&reader), "{reader}");
    assert!(!registered_reader(
        &reader.replace("&connection", "&elsewhere")
    ));
    assert!(!registered_reader(
        &reader.replace("Ok(connection)", "Ok(elsewhere)")
    ));

    let export = gui
        .block_after("fn export_snapshot(")
        .expect("the GUI export");
    let raw_open = export.replace("open_reader(source)?", "Connection::open(source)?");
    assert_ne!(
        raw_open, export,
        "the control replaces the registered helper"
    );
    for (export, expected) in [(export, true), (raw_open, false)] {
        let body = SourceText::new(GUI, &export).expect("the GUI export source");
        let has_reader =
            before_vacuum(&body, EXPORT_SQL, "open_reader(source)?.execute(").is_some();
        assert_eq!(has_reader, expected, "{export}");
    }
}
