//! The version constants of cache and engine formats carry a doc ladder,
//! one `/// N:` line per step, so a bump without a line fails here. A text scan of the sources;
//! it needs no feature.

use std::path::Path;

/// The value of `pub const <name>: u32 = <N>;` in `relative` (a path from the crate root), and
/// the contiguous `///` lines directly above it.
fn ladder(relative: &str, name: &str) -> (u32, String) {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(relative);
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|error| panic!("cannot read {}: {error}", path.display()));
    let lines: Vec<&str> = text.lines().collect();
    let head = format!("pub const {name}: u32 = ");
    let at = lines
        .iter()
        .position(|line| line.trim_start().starts_with(&head))
        .unwrap_or_else(|| panic!("{relative} has no `{head}`"));
    let value = lines
        .get(at)
        .expect("the position is a line")
        .trim_start()
        .strip_prefix(&head)
        .and_then(|rest| rest.strip_suffix(';'))
        .and_then(|number| number.trim().parse::<u32>().ok())
        .unwrap_or_else(|| panic!("{relative}: `{name}` is not a plain number"));
    let mut doc: Vec<&str> = lines
        .iter()
        .take(at)
        .rev()
        .map(|line| line.trim_start())
        .take_while(|line| line.starts_with("///"))
        .collect();
    doc.reverse();
    (value, doc.join("\n"))
}

/// Whether some doc line starts with `/// <step>:`.
fn has_step(doc: &str, step: u32) -> bool {
    let prefix = format!("/// {step}:");
    doc.lines().any(|line| line.starts_with(&prefix))
}

/// The path cache format is 6 and its doc has a line for each step from 5. A guard: the next
/// bump fails here until it adds its line.
#[test]
fn the_path_cache_format_is_six_and_its_doc_names_every_step_from_five() {
    let (value, doc) = ladder("src/renderer/path_cache/key.rs", "CACHE_FORMAT_VERSION");
    assert_eq!(value, 6);
    for step in 5..=value {
        assert!(has_step(&doc, step), "no `/// {step}:` line in\n{doc}");
    }
}

/// The Ray-Traced version is 6 and its doc has a line for each step from 5. A
/// guard: the next bump fails here until it adds its line.
#[test]
fn the_whitted_version_is_six_and_its_doc_names_every_step_from_five() {
    let (value, doc) = ladder("src/renderer/whitted/mod.rs", "WHITTED_VERSION");
    assert_eq!(value, 6);
    for step in 5..=value {
        assert!(has_step(&doc, step), "no `/// {step}:` line in\n{doc}");
    }
}
