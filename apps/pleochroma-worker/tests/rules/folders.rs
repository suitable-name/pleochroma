//! Only first setup may replace a whole directory, because it owns that directory.

use std::path::Path;

use pleochroma_rules::{Breach, code_view};

use super::{assert_samples, breach};

const FOLDER_REPLACED: &str = "FOLDER_REPLACED";

/// Finds whole-directory replacement calls outside setup.
pub fn folder_breaches(path: &str, text: &str) -> Vec<Breach> {
    let is_rust = Path::new(path).extension().is_some_and(|ext| ext == "rs");
    if !path.starts_with("src/") || !is_rust || path == "src/gui/pages/wizard_setup.rs" {
        return Vec::new();
    }
    let code = code_view(path, text);
    code.match_indices("replace_dir_atomic")
        .filter(|&(at, name)| {
            !code[..at]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_')
                && {
                    let rest = &code[at + name.len()..];
                    let rest = rest.strip_prefix("_then").unwrap_or(rest);
                    rest.trim_start().starts_with('(')
                }
        })
        .map(|(at, _)| {
            let line = code[..at].matches('\n').count() + 1;
            let source = text.lines().nth(line - 1).unwrap_or_default();
            breach(path, line, FOLDER_REPLACED, source)
        })
        .collect()
}

#[test]
fn only_the_setup_replaces_a_whole_folder() {
    let call = "fn f() { replace_dir_atomic(p, b); }";
    assert_samples(
        FOLDER_REPLACED,
        folder_breaches,
        &[
            ("src/a.rs", call),
            ("src/a.rs", "fn f() { x::replace_dir_atomic\n(p, b); }"),
            ("src/a.rs", "fn f() { x::replace_dir_atomic /* comment */ (p, b); }"),
            ("src/a.rs", "fn f() { replace_dir_atomic_then(p, b, c); }"),
        ],
        &[
            ("src/gui/pages/wizard_setup.rs", call),
            ("src/a.rs", "// replace_dir_atomic(x)"),
            ("src/a.rs", "pub use x::replace_dir_atomic;"),
            ("src/a.rs", r#"const TEXT: &str = "replace_dir_atomic(p, b)";"#),
            ("src/a.rs", "fn f() { stage_replace_dir_atomic(p, b); }"),
            ("tests/a.rs", call),
        ],
    );
}
