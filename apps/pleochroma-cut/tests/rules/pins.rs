//! Two kinds of pin. A depth pin is one rule of the editor session: it also removes a target
//! and a picked corner, so no app builds the edit by hand. The platform of the recorded picture
//! pins is named once, in `pleochroma_solid::preview::test_pins`.

use pleochroma_cut_test_support::app_source::{production_sources, source, sources};
use pleochroma_rules::{Breach, SourceText};

use crate::hits;

/// Breaches of the one-platform rule: a second constant of the platform anywhere, and a second
/// platform condition in a file that uses the constant.
fn platform_choices(source: &SourceText) -> Vec<Breach> {
    const RULE: &str = "PIN_PLATFORM";
    let mut found = hits(RULE, source, &["const PINNED_PLATFORM"]);
    if source.code().contains("PINNED_PLATFORM") {
        let conditions = [
            "cfg!(",
            "#[cfg(unix)]",
            "#[cfg(windows)]",
            "target_os",
            "target_env",
            "target_family",
            "target_arch",
        ];
        found.extend(hits(RULE, source, &conditions));
    }
    found
}

#[test]
fn the_pinned_platform_is_named_once() {
    const USE: &str = "use pleochroma_solid::preview::test_pins::PINNED_PLATFORM;\n\
                       fn t() { if PINNED_PLATFORM { a(); } }\n";
    let samples = [
        (
            "const PINNED_PLATFORM: bool = cfg!(all(target_os = \"linux\"));".to_owned(),
            3,
        ),
        (USE.to_owned(), 0),
        (format!("{USE}#[cfg(unix)]\nfn u() {{}}"), 1),
        (format!("{USE}fn u() {{ if cfg!(target_family = \"unix\") {{}} }}"), 2),
        ("#[cfg(unix)] fn f() {}".to_owned(), 0),
        ("// const PINNED_PLATFORM".to_owned(), 0),
    ];
    for (text, expected) in samples {
        let sample = SourceText::new("a.rs", &text).expect("a Rust sample");
        assert_eq!(platform_choices(&sample).len(), expected, "{text}");
    }
    let breaches: Vec<Breach> = ["src", "tests"]
        .into_iter()
        .flat_map(|dir| sources(dir, "rs"))
        .flat_map(|file| platform_choices(&file))
        .collect();
    assert_eq!(breaches, [] as [Breach; 0]);
}

/// The desktop and the browser Pin call the session and build no constraint edit.
#[test]
fn pin_uses_the_shared_rule() {
    for path in [
        "src/gui/editor/callbacks/tier_actions/adopt.rs",
        "../pleochroma-web/src/editor/edit.rs",
    ] {
        let code = source(path).without_test_items(&[]).code();
        assert!(code.contains("pin_tier("), "{path}");
        assert_eq!(code.matches("SetConstraint").count(), 0, "{path}");
    }
}

/// No callback builds a depth pin by hand: every Pin goes through the session's rule.
#[test]
fn no_pin_of_the_editor_builds_its_own_edit() {
    const FORMS: &[&str] = &["constraint: MeetConstraint::ScaleReference("];
    let found = |source: &SourceText| hits("PIN_EDIT", source, FORMS);
    let edit = "fn a() { f(Edit::SetConstraint { index, constraint: MeetConstraint::ScaleReference(m) }); }";
    let counted = SourceText::new("sample.rs", edit).expect("a Rust sample");
    assert_eq!(found(&counted).len(), 1);
    let test_only = SourceText::new("sample.rs", &format!("#[cfg(test)]\n{edit}"))
        .expect("a Rust sample")
        .without_test_items(&[]);
    assert_eq!(found(&test_only), [] as [Breach; 0]);
    let breaches: Vec<_> = production_sources()
        .iter()
        .filter(|source| source.path().starts_with("src/gui/editor/callbacks/"))
        .flat_map(found)
        .collect();
    assert!(breaches.is_empty(), "{breaches:?}");
}
