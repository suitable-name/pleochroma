//! the published error enums can gain a variant without breaking a caller.
//!
//! A `match` that has no wildcard arm compiles against an exhaustive enum and breaks the day a
//! variant is added; `#[non_exhaustive]` forces every outside caller to write the arm now. Inside
//! this crate the attribute has no effect, so the rule is pinned by reading the declaration: the
//! attribute must sit in the attribute block right above the `pub enum` line.

use std::path::Path;

/// The published error enums, with the file that declares each.
const ERROR_ENUMS: &[(&str, &str)] = &[
    ("FramingError", "src/framing/mod.rs"),
    ("HelloReadError", "src/handshake/mod.rs"),
    ("Incompatible", "src/handshake/mod.rs"),
    ("TlsError", "src/tls/mod.rs"),
    ("TokenError", "src/token/mod.rs"),
    ("ClaimError", "src/enroll/mod.rs"),
    ("ClaimAnyError", "src/enroll/claim_any.rs"),
    ("PairingLinkError", "src/pairing/mod.rs"),
    ("NetError", "src/messages/codec.rs"),
    ("ZoningPayloadError", "src/messages/zoning.rs"),
    ("JobResultError", "src/messages/job.rs"),
    ("LivePassError", "src/messages/live_pass.rs"),
    ("EnvmapAssetError", "src/messages/envmap_asset.rs"),
    ("ContributionError", "src/messages/contribution.rs"),
    ("AssetError", "src/messages/asset.rs"),
    ("RadianceError", "src/radiance/mod.rs"),
    ("ClientError", "src/client/mod.rs"),
    ("DisplayError", "src/display/mod.rs"),
];

/// The attribute lines (and doc lines) directly above the line `pub enum <name>`.
fn attributes_above(text: &str, name: &str) -> Option<Vec<String>> {
    let declaration = format!("pub enum {name} ");
    let lines: Vec<&str> = text.lines().collect();
    let at = lines
        .iter()
        .position(|line| line.starts_with(&declaration))?;
    let mut block = Vec::new();
    for line in lines[..at].iter().rev() {
        let line = line.trim();
        // The block ends at the end of the previous item (or a blank line); everything between,
        // including the lines of a multi-line attribute, belongs to it.
        if line.is_empty() || line.ends_with(['{', '}', ';']) {
            break;
        }
        block.push(line.to_owned());
    }
    Some(block)
}

/// `ClientError`, `RadianceError` and `DisplayError` (and the other named enums) are
/// `#[non_exhaustive]`.
#[test]
fn every_named_error_enum_is_non_exhaustive() {
    let base = Path::new(env!("CARGO_MANIFEST_DIR"));
    for (name, file) in ERROR_ENUMS {
        let text = std::fs::read_to_string(base.join(file)).expect("the source can be read");
        let block = attributes_above(&text, name)
            .unwrap_or_else(|| panic!("{file} declares no `pub enum {name}`"));
        assert!(
            block.iter().any(|line| line == "#[non_exhaustive]"),
            "{name} in {file} lacks #[non_exhaustive]"
        );
    }
}

/// Every `.rs` file under `dir`, in no particular order.
fn rust_files(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("the source folder can be read") {
        let path = entry.expect("a folder entry can be read").path();
        if path.is_dir() {
            rust_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "rs") {
            out.push(path);
        }
    }
}

/// Every public enum of the crate whose name ends in `Error` or is `Incompatible` is
/// `#[non_exhaustive]`, so a new error enum cannot slip in without it.
#[test]
fn every_public_error_enum_of_the_crate_is_non_exhaustive() {
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut files = Vec::new();
    rust_files(&src, &mut files);
    let mut seen = 0;
    for file in files {
        let text = std::fs::read_to_string(&file).expect("the source can be read");
        for line in text.lines() {
            let Some(rest) = line.strip_prefix("pub enum ") else {
                continue;
            };
            let name: String = rest
                .chars()
                .take_while(|ch| ch.is_ascii_alphanumeric() || *ch == '_')
                .collect();
            if !name.ends_with("Error") && name != "Incompatible" {
                continue;
            }
            seen += 1;
            let block = attributes_above(&text, &name).expect("the declaration is found");
            assert!(
                block.iter().any(|attr| attr == "#[non_exhaustive]"),
                "{name} in {} lacks #[non_exhaustive]",
                file.display()
            );
        }
    }
    assert!(
        seen >= ERROR_ENUMS.len(),
        "the scan found {seen} error enums, fewer than the list names"
    );
}

#[test]
fn the_declaration_reader_sees_a_missing_attribute() {
    let with = "/// Doc.\n#[derive(Debug)]\n#[non_exhaustive]\npub enum A {\n    X,\n}\n";
    let without = "/// Doc.\n#[derive(Debug)]\npub enum A {\n    X,\n}\n";
    let block = attributes_above(with, "A").unwrap();
    assert!(block.iter().any(|line| line == "#[non_exhaustive]"));
    let block = attributes_above(without, "A").unwrap();
    assert!(!block.iter().any(|line| line == "#[non_exhaustive]"));
    assert!(attributes_above(without, "B").is_none());
}
