//! Rules about the tokens of the theme.

use pleochroma_cut_test_support::app_source::source;
use pleochroma_rules::{SlintTree, flat};

use super::KIT_UI;

/// The values bound to `name` in the component or global `owner` of `tree`.
fn values_in(tree: &SlintTree, owner: &str, name: &str) -> Vec<String> {
    (0..tree.blocks().len())
        .filter(|&id| tree.blocks()[id].component.as_deref() == Some(owner))
        .flat_map(|id| tree.bindings(id))
        .filter(|binding| binding.name == name)
        .map(|binding| binding.value)
        .collect()
}

/// The dot of a weakness row of Paths has the color of the verdict's note.
#[test]
fn the_paths_dot_and_the_verdicts_note_share_one_color() {
    let view = SlintTree::new(&source(
        "ui/components/editor_inspector/paths_view.slint",
    ));
    let row = (0..view.blocks().len())
        .find(|&id| view.blocks()[id].component.as_deref() == Some("WeaknessRow"))
        .expect("the weakness row");
    let backgrounds: Vec<String> = std::iter::once(row)
        .chain(view.descendants(row))
        .flat_map(|id| view.bindings(id))
        .filter(|binding| binding.name == "background")
        .map(|binding| binding.value)
        .collect();
    let noted: Vec<&String> = backgrounds
        .iter()
        .filter(|value| value.contains("VerdictModel.note_color"))
        .collect();
    assert_eq!(noted.len(), 1, "{backgrounds:?}");
    assert!(noted[0].contains("Theme.text-muted"), "{backgrounds:?}");
    assert!(noted[0].contains("reported_only"), "{backgrounds:?}");
    assert!(
        backgrounds
            .iter()
            .all(|value| !value.contains("Theme.accent-cyan")),
        "{backgrounds:?}"
    );

    let verdict = source("ui/models/verdict.slint").code();
    assert!(flat(&verdict).contains("out property <color> note_color"));
}

/// The marks over a picture are white in both palettes; only their shadow gets stronger in high
/// contrast.
#[test]
fn the_marks_on_a_picture_stay_white() {
    let palette = SlintTree::new(&source(&format!("{KIT_UI}/shared/palette.slint")));
    for (token, value) in [
        ("picture-mark", "#ffffff"),
        (
            "picture-mark-shadow",
            "root.high-contrast ? #000000 : #000000aa",
        ),
    ] {
        let found: Vec<String> = values_in(&palette, "PleoPalette", token)
            .iter()
            .map(|value| flat(value).trim().to_owned())
            .collect();
        assert_eq!(found, [value], "{token}");
    }
}

#[test]
fn the_backdrop_dots_are_theme_colors() {
    let palette = SlintTree::new(&source(&format!("{KIT_UI}/shared/palette.slint")));
    for (token, value) in [("swatch-gray", "#808080"), ("swatch-paper", "#f5f5f5")] {
        assert_eq!(values_in(&palette, "PleoPalette", token), [value], "{token}");
    }

    let tab = SlintTree::new(&source("ui/components/parameters_panel/lighting_tab.slint"));
    let dots: Vec<(Option<String>, Option<String>)> = (0..tab.blocks().len())
        .filter(|&id| {
            tab.blocks()[id].component.is_none() && tab.blocks()[id].kind == "BackdropSeg"
        })
        .map(|id| {
            let bound = |name: &str| {
                tab.bindings(id)
                    .into_iter()
                    .find(|binding| binding.name == name)
                    .map(|binding| binding.value)
            };
            (bound("text"), bound("dot"))
        })
        .collect();
    let dots: Vec<(Option<&str>, Option<&str>)> = dots
        .iter()
        .map(|(text, dot)| (text.as_deref(), dot.as_deref()))
        .collect();
    assert_eq!(
        dots,
        [
            (Some("\"As Lit\""), None),
            (Some("\"Black\""), Some("Theme.swatch-black")),
            (Some("\"Gray\""), Some("Theme.swatch-gray")),
            (Some("\"White\""), Some("Theme.swatch-paper")),
        ]
    );
}
