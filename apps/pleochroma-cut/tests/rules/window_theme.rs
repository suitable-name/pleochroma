//! Every window the app builds follows the high-contrast preference, and one place sets the
//! palette.

use std::collections::BTreeSet;

use pleochroma_cut_test_support::app_source::production_sources;
use pleochroma_rules::SourceText;

use crate::hits;

/// A window bound in another file than the one that builds it: (window, file, reason).
const BOUND_ELSEWHERE: &[(&str, &str, &str)] = &[(
    "Main",
    "src/gui/preferences.rs",
    "the saved choice is loaded there, and the window is bound with it",
)];

/// The identifier that ends right before byte `end` of `code`.
fn name_before(code: &str, end: usize) -> &str {
    code[..end]
        .rsplit(|ch: char| !(ch.is_alphanumeric() || ch == '_'))
        .next()
        .unwrap_or_default()
}

/// The names before `Window::new()` in `code`.
fn windows_built(code: &str) -> Vec<&str> {
    code.match_indices("Window::new()")
        .map(|(at, _)| name_before(code, at))
        .filter(|name| !name.is_empty())
        .collect()
}

fn binds(source: &SourceText) -> bool {
    source.code().contains("bind_window_theme(")
}

#[test]
fn every_window_follows_high_contrast() {
    let sources: Vec<SourceText> = production_sources()
        .into_iter()
        .filter(|source| !source.path().starts_with("src/harness_"))
        .collect();
    let mut built = BTreeSet::new();
    for source in &sources {
        let code = source.code();
        for name in windows_built(&code) {
            built.insert(name.to_owned());
            let bound = BOUND_ELSEWHERE
                .iter()
                .find(|&&(window, _, _)| window == name)
                .map_or_else(
                    || binds(source),
                    |&(_, file, _)| {
                        sources
                            .iter()
                            .any(|other| other.path() == file && binds(other))
                    },
                );
            assert!(bound, "{name}Window built in {}", source.path());
        }
        for (at, form) in code.match_indices("_window_theme(") {
            let called = format!("{}{form}", name_before(&code, at));
            assert_eq!(called, "bind_window_theme(", "{}", source.path());
        }
    }
    let expected = [
        "ColorPattern",
        "Compare",
        "Help",
        "Locate",
        "Main",
        "MaterialReference",
        "Paths",
        "Rig",
        "RoughColour",
        "RoughPlanner",
    ];
    assert_eq!(built, expected.map(str::to_owned).into_iter().collect());

    let set: Vec<_> = sources
        .iter()
        .flat_map(|source| {
            hits(
                "window-theme",
                source,
                &["global::<Theme>().set_high_contrast("],
            )
        })
        .collect();
    assert_eq!(set.len(), 1, "{set:?}");
}
