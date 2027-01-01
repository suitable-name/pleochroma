//! QUAL-03: the AI package inherits the workspace Clippy policy, and its exception list stays
//! exactly as approved.

const MANIFEST: &str = include_str!("../Cargo.toml");

const WORKSPACE_CLIPPY: &str = r#"[workspace.lints.clippy]
pedantic = { level = "warn", priority = -1 }
nursery = { level = "warn", priority = -1 }
cast_precision_loss = { level = "allow" }
cast_sign_loss = { level = "allow" }
cast_possible_wrap = { level = "allow" }
cast_possible_truncation = { level = "allow" }
float_cmp = { level = "allow" }
inline_always = { level = "allow" }
implicit_hasher = { level = "allow" }
struct_excessive_bools = { level = "allow" }
result_large_err = { level = "allow" }
similar_names = { level = "allow" }"#;

/// QUAL-03: without `[lints] workspace = true` Cargo ignores the workspace lint table for this
/// package, so the policy must be selected explicitly in the manifest.
#[test]
fn package_inherits_the_workspace_lint_policy() {
    assert_eq!(
        MANIFEST.matches("[lints]\nworkspace = true").count(),
        1,
        "the AI package must select the workspace lint policy with `[lints] workspace = true`"
    );
}

/// QUAL-03: the workspace Clippy table enables pedantic and nursery warnings and keeps exactly the
/// existing allow list; any added, removed or reordered exception fails this test.
#[test]
fn workspace_clippy_policy_and_exceptions_are_unchanged() {
    let start = MANIFEST
        .find("[workspace.lints.clippy]\n")
        .expect("the manifest must declare the `[workspace.lints.clippy]` table");
    let rest = &MANIFEST[start..];
    let end = rest
        .find("\n\n")
        .expect("the `[workspace.lints.clippy]` table must end with a blank line");
    assert_eq!(
        &rest[..end],
        WORKSPACE_CLIPPY,
        "the workspace Clippy policy changed"
    );
}
