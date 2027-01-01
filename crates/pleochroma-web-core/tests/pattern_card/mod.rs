//! The Color Pattern card on the browser's Stone tab: the card sits under COLOR and before SIZE,
//! carries the desktop's words and is gated like the tab's other controls and never behind
//! Advanced.
//!
//! The panels are checked as text here; what the card's controls do is driven by the page tests
//! (`apps/pleochroma-web/tests/page/color_pattern.rs`).

use pleochroma_editor::guide::GuideCatalog;

use super::{common::web_app, read_source};

/// The Stone tab draws the Color Pattern card under COLOR and before SIZE, as on the desktop;
/// the zoned-material note points at it; `PatternCardModel` and `StonePatternCard` live in the
/// card's own Slint file, which `app.slint` exports as a Rust type.
#[test]
fn the_stone_tab_draws_the_color_pattern_card_under_color_before_size() {
    let Some(app) = web_app() else {
        return;
    };
    let tab = read_source(&app, "ui/editor/stone_tab.slint");
    assert!(
        tab.contains("import { StonePatternCard } from \"stone_pattern_card.slint\";"),
        "stone_tab.slint does not import the Color Pattern card"
    );
    assert!(
        tab.contains("StonePatternCard {}"),
        "stone_tab.slint does not draw the Color Pattern card"
    );
    let color = tab
        .find("SectionTitle { text: \"COLOR\"; }")
        .expect("COLOR");
    let card = tab
        .find("StonePatternCard {}")
        .expect("the Color Pattern card");
    let size = tab.find("SectionTitle { text: \"SIZE\"; }").expect("SIZE");
    assert!(
        color < card && card < size,
        "the Color Pattern card is not under COLOR and before SIZE"
    );
    assert!(
        !tab.contains("Still to add on this tab: the Color Pattern card."),
        "the Stone tab still lists the Color Pattern card as missing"
    );
    assert!(
        tab.contains(
            "This material's color comes from its zones. Use Color Pattern below to change this stone's zones."
        ),
        "the zoned-material note does not point at the Color Pattern card"
    );
    let app_slint = read_source(&app, "ui/app.slint");
    assert!(
        app_slint.contains("import { PatternCardModel } from \"editor/stone_pattern_card.slint\";"),
        "app.slint does not import PatternCardModel"
    );
    assert!(
        app_slint.contains("export { PatternCardModel }"),
        "app.slint does not export PatternCardModel as a Rust type"
    );
}

/// The card is not behind Advanced, carries the desktop's caption, labels and hints, and every
/// control that edits is gated by `GuideModel.allows-design-settings()` and the Color Pattern
/// window being closed.
#[test]
fn the_pattern_card_carries_the_desktops_words_and_guards_every_control() {
    let Some(app) = web_app() else {
        return;
    };
    let card = read_source(&app, "ui/editor/stone_pattern_card.slint");
    for banned in ["allows-advanced", "shows-advanced"] {
        assert!(
            !card.contains(banned),
            "stone_pattern_card.slint reads {banned:?}: the card is not Advanced-only"
        );
    }
    for wanted in [
        "text: \"Color Pattern\";",
        "PatternCardModel.stone-pattern-hint",
        "text: \"Edit...\";",
        "label: \"Color Pattern...\";",
        "PatternCardModel.typical-busy ? \"Matching...\" : \"Typical Zoning for \" + PatternCardModel.typical-species",
        "for entry[i] in PatternCardModel.typical-chips: PatternChip {",
        "PatternCardModel.typical-index == i",
        "PatternCardModel.layers-across-axis && PatternCardModel.axis-tilt < 30.0",
        "text: \"Lay Axis in Table Plane\";",
        "PatternCardModel.stone-pattern-overridden",
        "text: \"Reset to Material Pattern\";",
        "ColorPatternModel.open",
    ] {
        assert!(
            card.contains(wanted),
            "stone_pattern_card.slint lacks {wanted:?}"
        );
    }
    for hint in [
        "Zone this stone the way a ",
        "It uses the stone's own color, replaces its zones and can be undone.\\nEdit it afterward with Color Pattern.",
        "The color layers lie parallel to the table, so face up the colors blend. Lay the Crystal Axis in the table plane to show them side by side.",
        "Set this stone's Crystal Axis to In the Table Plane.\\nThe color layers then stand upright and show side by side face up.",
        "Remove this stone's pattern override and use\\nits material's original color and zones.",
    ] {
        assert!(
            card.contains(hint),
            "stone_pattern_card.slint lacks the desktop hint {hint:?}"
        );
    }
    let gates = card.matches("GuideModel.allows-design-settings()").count();
    assert!(gates >= 4, "only {gates} controls carry the guide gate");
    let closed = card.matches("!ColorPatternModel.open").count();
    assert!(
        closed >= 3,
        "only {closed} controls close while the Color Pattern window is open"
    );
    let edit_gate = "GuideModel.allows-design-settings() && PatternCardModel.stone-pattern-enabled && !ColorPatternModel.open";
    assert!(
        card.contains(edit_gate),
        "Edit... is not gated by the guide, the capture state and the closed window"
    );
    let chip_gate = "GuideModel.allows-design-settings() && PatternCardModel.stone-pattern-enabled && !ColorPatternModel.open && !PatternCardModel.typical-busy";
    assert!(
        card.contains(chip_gate),
        "the typical chips are not disabled while matching or while the window is open"
    );
}

/// The `PatternCardModel` global and the `StonePatternCard` component live in the card's own
/// Slint file and carry the properties and callbacks `src/editor/stone/pattern.rs` shares with
/// them.
#[test]
fn the_pattern_card_model_is_exported_with_its_controls() {
    let Some(app) = web_app() else {
        return;
    };
    let card = read_source(&app, "ui/editor/stone_pattern_card.slint");
    assert!(card.contains("export global PatternCardModel"));
    assert!(card.contains("export component StonePatternCard"));
    for member in [
        "in property <bool> stone-pattern-enabled",
        "in property <string> stone-pattern-hint",
        "in property <bool> stone-pattern-overridden",
        "in property <[string]> typical-chips",
        "in property <string> typical-species",
        "in property <int> typical-index",
        "in property <bool> typical-busy",
        "in property <bool> layers-across-axis",
        "in property <float> axis-tilt",
        "callback pattern-edit()",
        "callback pattern-reset()",
        "callback typical-chosen(int)",
        "callback lay-axis-chosen()",
    ] {
        assert!(card.contains(member), "PatternCardModel lacks {member:?}");
    }
}

/// The Color Pattern lessons outline the Stone tab, which the Stone pill in `inspector.slint`
/// draws; the card has no highlight target of its own.
#[test]
fn the_color_pattern_lessons_outline_the_stone_tab_the_pill_draws() {
    let Some(app) = web_app() else {
        return;
    };
    let inspector = read_source(&app, "ui/editor/inspector.slint");
    assert!(
        inspector.contains("highlight-target == \"stone_tab\""),
        "the Stone pill draws no outline for stone_tab"
    );
    assert!(
        inspector.contains("label: \"Stone\";"),
        "the inspector has no Stone pill"
    );
    let catalogue = GuideCatalog::new();
    for (id, titles) in [
        (
            "viewing-color-pattern",
            &["What a Color Pattern is", "Make a material with a color"][..],
        ),
        (
            "materials-zone-colors-from-variants",
            &[
                "A zone color from a variant",
                "Open the Color Pattern window",
            ][..],
        ),
    ] {
        let guide = catalogue
            .get(id)
            .unwrap_or_else(|| panic!("the catalogue has no lesson {id}"));
        for title in titles {
            let step = guide
                .steps
                .iter()
                .find(|step| step.title == *title)
                .unwrap_or_else(|| panic!("{id} has no step {title:?}"));
            assert_eq!(step.highlight_target, "stone_tab", "{id} / {title}");
        }
    }
}
