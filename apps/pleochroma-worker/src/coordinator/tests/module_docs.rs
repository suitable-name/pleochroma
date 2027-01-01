//! What the coordinator tests' folder says and holds: the module list of its module doc, and
//! the one place its scripted workers come from.

/// The scripted workers are built in `fake_workers`; the only other registration is the silent
/// peer of the liveness test in `e2e`.
///
/// Fails when another test file grows its own fake worker.
#[test]
fn only_the_fake_workers_register_a_scripted_worker() {
    let folder = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/coordinator/tests");
    let needle = concat!("local_worker", "_hello(");
    let mut registering: Vec<String> = std::fs::read_dir(&folder)
        .expect("the test folder is read")
        .filter_map(Result::ok)
        .filter(|entry| {
            std::fs::read_to_string(entry.path()).is_ok_and(|text| text.contains(needle))
        })
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    registering.sort();
    assert_eq!(registering, ["e2e.rs", "fake_workers.rs"]);
}

/// Every module `mod.rs` declares is named in its module doc.
///
/// Fails when a test file is added without a line in the doc.
#[test]
fn the_module_doc_names_every_declared_module() {
    let source = include_str!("mod.rs");
    let (doc, code): (Vec<&str>, Vec<&str>) =
        source.lines().partition(|line| line.starts_with("//!"));
    let doc = doc.join(" ");
    let declared: Vec<&str> = code
        .iter()
        .filter_map(|line| line.strip_prefix("mod ")?.strip_suffix(';'))
        .collect();
    assert!(
        declared.len() >= 15,
        "the declarations were not found: {declared:?}"
    );
    let unnamed: Vec<&str> = declared
        .into_iter()
        .filter(|name| !doc.contains(&format!("`{name}`")))
        .collect();
    assert_eq!(unnamed, [] as [&str; 0]);
}
