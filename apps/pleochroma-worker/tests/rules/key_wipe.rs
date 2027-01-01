//! The key-wiping rule of the private CA code (`src/pki/`): a private key's text lives in a
//! wiping wrapper from the moment it exists.
//!
//! - every `serialize_pem()` call is wrapped in `Zeroizing::new(` (on the same line or the line
//!   before), so the key text is never a plain `String` temporary;
//! - every `read_to_string(..)` call is wrapped the same way, except the reads of public
//!   certificate files (the argument names a certificate or the CA source file);
//! - the workspace builds `rcgen` with its `zeroize` feature, so a key pair wipes itself.
//!
//! The rule reads the non-test files of `src/pki/`. There is no allow list: it must end clean.

use std::path::Path;

use pleochroma_rules::{Breach, code_view};

use super::{Sample, assert_samples, breach};

/// The rule name of the forms above.
pub const KEY_WIPE: &str = "KEY_WIPE";

/// The wrapper every key text must be in.
const WRAPPER: &str = "Zeroizing::new(";

/// Whether the file is non-test code of the CA module.
fn is_pki_source(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    path.starts_with("src/pki/")
        && Path::new(name)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("rs"))
        && !name.starts_with("tests")
}

/// Whether the read is of a public certificate file (its text is no secret).
fn reads_public_file(argument: &str) -> bool {
    argument.contains("cert") || argument.contains("ca_source_path")
}

/// The breaches of the key-wiping rule in one file.
pub fn key_wipe_breaches(path: &str, text: &str) -> Vec<Breach> {
    if !is_pki_source(path) {
        return Vec::new();
    }
    let code = code_view(path, text);
    let lines: Vec<&str> = code.lines().collect();
    let raw: Vec<&str> = text.lines().collect();
    let mut out = Vec::new();
    for (index, line) in lines.iter().enumerate() {
        for needle in ["serialize_pem()", "read_to_string("] {
            let Some(at) = line.find(needle) else {
                continue;
            };
            let argument = line[at + needle.len()..].split(')').next().unwrap_or("");
            if needle == "read_to_string(" && reads_public_file(argument) {
                continue;
            }
            let before_on_line = line[..at].contains(WRAPPER);
            let opened_above = index
                .checked_sub(1)
                .and_then(|above| lines.get(above))
                .is_some_and(|above| above.trim_end().ends_with(WRAPPER));
            if !before_on_line && !opened_above {
                out.push(breach(
                    path,
                    index + 1,
                    KEY_WIPE,
                    raw.get(index).unwrap_or(&""),
                ));
            }
        }
    }
    out
}

#[test]
fn key_wipe_rule_reports_its_samples() {
    let positives: &[Sample<'_>] = &[
        (
            "src/pki/mod.rs",
            "fn f() { let pem = key_pair.serialize_pem(); }",
        ),
        (
            "src/pki/files.rs",
            "fn f() {\n    let pem = std::fs::read_to_string(path)?;\n}",
        ),
        (
            "src/pki/mod.rs",
            "let ca_key_pem = std::fs::read_to_string(&ca_key_path)?;",
        ),
        (
            "src/pki/mod.rs",
            "let pem = Zeroizing::new(1);\nlet other = key.serialize_pem();",
        ),
    ];
    let negatives: &[Sample<'_>] = &[
        (
            "src/pki/mod.rs",
            "write(&Zeroizing::new(key_pair.serialize_pem()));",
        ),
        (
            "src/pki/files.rs",
            "let pem = Zeroizing::new(\n    std::fs::read_to_string(path)?,\n);",
        ),
        (
            "src/pki/mod.rs",
            "let ca = std::fs::read_to_string(&ca_cert_path)?;",
        ),
        (
            "src/pki/mod.rs",
            "let ca = std::fs::read_to_string(&ca_source_path)?;",
        ),
        ("src/pki/mod.rs", "// key.serialize_pem() in a comment"),
        ("src/pki/tests.rs", "let pem = key.serialize_pem();"),
        (
            "src/pki/tests_halfway.rs",
            "let t = std::fs::read_to_string(p);",
        ),
        ("src/certs/mod.rs", "let pem = key.serialize_pem();"),
    ];
    assert_samples("key wipe rule", key_wipe_breaches, positives, negatives);
}

#[test]
fn key_wipe_rule_names_the_line_of_the_call() {
    let found = key_wipe_breaches(
        "src/pki/mod.rs",
        "fn a() {}\n\nfn b() { let k = pair.serialize_pem(); }\n",
    );
    assert_eq!(found.iter().map(|b| b.line).collect::<Vec<_>>(), [3]);
    assert!(found.iter().all(|b| b.rule == KEY_WIPE));
}

/// Would fail if the workspace built `rcgen` without its `zeroize` feature: a key pair would
/// then not wipe itself when it drops.
#[test]
fn rcgen_is_built_with_its_zeroize_feature() {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.toml");
    let text = std::fs::read_to_string(&manifest).expect("the workspace manifest can be read");
    let rcgen: Vec<&str> = text
        .lines()
        .filter(|line| !line.trim_start().starts_with('#') && line.contains("rcgen = {"))
        .collect();
    assert_eq!(rcgen.len(), 1, "{rcgen:?}");
    assert!(
        rcgen[0].contains("\"zeroize\""),
        "rcgen must be built with its zeroize feature: {}",
        rcgen[0]
    );
}
