//! The files of the Color Pattern window take every color from a token, so the high-contrast
//! palette reaches them without a choice of their own.

use pleochroma_cut_test_support::app_source::{source, sources};
use pleochroma_rules::{SlintTree, flat};

use super::{binding, component};

const FOLDER: &str = "ui/components/color_pattern";

/// The value bound to `name` in block `id`, with its white space folded.
fn value(tree: &SlintTree, id: usize, name: &str) -> String {
    binding(tree, id, name).map_or_else(String::new, |found| flat(&found).trim().to_owned())
}

/// The blocks of `tree` that bind `name` to a value holding `part`.
fn bound_to(tree: &SlintTree, name: &str, part: &str) -> Vec<usize> {
    (0..tree.blocks().len())
        .filter(|&id| value(tree, id, name).contains(part))
        .collect()
}

#[test]
fn the_pattern_files_leave_high_contrast_to_the_tokens() {
    let files = sources(FOLDER, "slint");
    assert!(files.len() >= 8, "only {} pattern files were read", files.len());
    let asking: Vec<String> = files
        .iter()
        .filter(|file| {
            let code = file.code();
            code.contains("Theme.high-contrast") || code.contains("Theme.high_contrast")
        })
        .map(|file| file.path().to_owned())
        .collect();
    assert_eq!(asking, Vec::<String>::new());

    let panel = SlintTree::new(&source(&format!("{FOLDER}/preview_panel.slint")));
    let handles = bound_to(&panel, "background", "h.kind");
    assert_eq!(handles.len(), 1, "{handles:?}");
    for (name, wanted) in [
        (
            "background",
            "h.kind == 1 ? Theme.accent-cyan : Theme.picture-mark",
        ),
        (
            "border-color",
            "h.kind == 1 ? Theme.picture-mark : Theme.accent-cyan",
        ),
        ("drop-shadow-color", "Theme.picture-mark-shadow"),
    ] {
        assert_eq!(value(&panel, handles[0], name), wanted, "{name}");
    }
    let rail = bound_to(&panel, "border-color", "rail_keys.has-focus");
    assert_eq!(rail.len(), 1, "{rail:?}");
    assert_eq!(
        value(&panel, rail[0], "border-color"),
        "rail_keys.has-focus ? Theme.accent-cyan-hover : Theme.glass-edge"
    );
    let inset = bound_to(&panel, "drop-shadow-color", "Theme.shadow-medium");
    assert_eq!(inset.len(), 1, "{inset:?}");
    assert_eq!(value(&panel, inset[0], "border-color"), "Theme.chip-edge");

    let picker = SlintTree::new(&source(&format!("{FOLDER}/color_picker.slint")));
    for keys in ["plane_keys", "hue_keys"] {
        let marker = bound_to(&picker, "border-color", &format!("{keys}.has-focus"));
        assert_eq!(marker.len(), 1, "{keys}: {marker:?}");
        assert_eq!(
            value(&picker, marker[0], "border-color"),
            format!("{keys}.has-focus ? Theme.accent-cyan-hover : Theme.picture-mark")
        );
        assert_eq!(
            value(&picker, marker[0], "drop-shadow-color"),
            "Theme.picture-mark-shadow",
            "{keys}"
        );
    }

    let parts = SlintTree::new(&source(&format!("{FOLDER}/parts.slint")));
    let divider = component(&parts, "PatternDivider");
    assert_eq!(value(&parts, divider, "background"), "Theme.glass-edge");

    let card = SlintTree::new(&source(&format!("{FOLDER}/zone_properties.slint")));
    let tile = component(&card, "PatternColorButton");
    assert!(value(&card, tile, "border-color").ends_with(": Theme.chip-edge))"));
    let ground = bound_to(&card, "background", "Theme.glass-bg");
    assert_eq!(ground.len(), 1, "{ground:?}");

    let model = source("ui/models/color_pattern.slint");
    assert!(
        flat(&model.code_and_strings()).contains("import { Theme } from \"../theme.slint\""),
        "the model does not import the theme"
    );
    let tree = SlintTree::new(&model);
    for name in [
        "header-along",
        "header-across",
        "picker-result-from",
        "picker-result-to",
    ] {
        let found: Vec<usize> = bound_to(&tree, name, "Theme.swatch-empty");
        assert_eq!(found.len(), 1, "{name}");
    }
}
