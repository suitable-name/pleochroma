//! The shape of the control layer's surface, read from its sources: what only tests call is
//! compiled for tests only, fields nothing read are gone, and names and docs say what the code
//! does. No behaviour can show these, so the sources are the evidence.

/// The text of `file`, a path below `src/`.
fn source(file: &str) -> String {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join(file);
    std::fs::read_to_string(&path).expect("a source file of this crate")
}

/// Whether the item whose line holds `needle` carries `#[cfg(test)]` among its attributes.
fn test_only(file: &str, needle: &str) -> bool {
    let text = source(file);
    let lines: Vec<&str> = text.lines().map(str::trim).collect();
    let Some(at) = lines.iter().position(|line| line.contains(needle)) else {
        return false;
    };
    lines[..at]
        .iter()
        .rev()
        .take_while(|line| line.starts_with("#[") || line.starts_with("//"))
        .any(|line| *line == "#[cfg(test)]")
}

/// The lines between the braces of the struct that `head` opens.
fn struct_body(file: &str, head: &str) -> String {
    let text = source(file);
    let (_, rest) = text.split_once(head).expect("the struct is declared");
    let (body, _) = rest.split_once("\n}").expect("the struct ends");
    body.to_owned()
}

/// Items no production code calls exist in test builds only, or not at all. Fails when one of
/// them is compiled into the program again.
#[test]
fn what_only_tests_call_is_compiled_for_tests_only() {
    for (file, needle) in [
        ("control/table.rs", "pub fn silent()"),
        ("control/table.rs", "pub fn len(&self)"),
        ("control/table.rs", "pub fn is_empty(&self)"),
        ("control/events.rs", "pub fn subscriber_count(&self)"),
        ("control/shutdown.rs", "pub fn len(&self)"),
        ("control/shutdown.rs", "pub fn is_empty(&self)"),
        ("control/shutdown.rs", "pub fn is_set(&self)"),
        ("control/state.rs", "fn new(parts: ControlParts)"),
        ("control/renders.rs", "impl RenderGuard {"),
    ] {
        assert!(test_only(file, needle), "{file}: {needle}");
    }
    for (file, gone) in [
        ("control/jobs.rs", "fn wire_id"),
        ("control/jobs.rs", "fn id_text"),
        ("control/actions.rs", "fn apply_live("),
        ("control/actions.rs", "fn connections("),
    ] {
        assert!(!source(file).contains(gone), "{file}: {gone}");
    }
}

/// The start-up display name nothing read is not kept: the status reads the configured name.
#[test]
fn no_start_up_display_name_is_kept() {
    for (file, head) in [
        ("control/status.rs", "pub struct ServeInfo {"),
        ("control/state.rs", "pub struct ControlParts {"),
    ] {
        let body = struct_body(file, head);
        assert!(!body.contains("display_name"), "{file}: {body}");
    }
}

/// A pairing code's record names the role it is for, and `kill_connection` says it also closes
/// a connection that is not listed yet.
#[test]
fn the_token_record_and_the_kill_doc_say_what_they_mean() {
    let record = struct_body("control/pairing.rs", "struct TokenRecord {");
    assert!(record.contains("role: PeerRole,"), "{record}");
    assert!(!record.contains("side:"), "{record}");

    let table = source("control/table.rs");
    let (before, _) = table
        .split_once("pub fn kill_connection(")
        .expect("the method is declared");
    // The text before the signature ends in the signature line's indentation, which would be
    // read as an empty first line above the item.
    let doc: Vec<&str> = before
        .trim_end()
        .lines()
        .rev()
        .map(str::trim)
        .take_while(|line| line.starts_with("///") || line.starts_with("#["))
        .collect();
    assert!(
        doc.iter()
            .any(|line| line.contains("connection that is not listed yet")),
        "{doc:?}"
    );
}
